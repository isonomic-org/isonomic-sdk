// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Async client for the Isonomic engine.
//!
//! One connection per process, multiplexed. A background task owns it: it
//! connects, negotiates the version, subscribes to service status, and
//! reconnects with backoff whenever the engine goes away. Callers get two
//! things:
//!
//! - `Client::live()`: a watch on the connection and the latest system
//!   status, kept current from the subscription. Views await changes on it;
//!   nothing polls.
//! - request methods (`status`, `logs`, `profile`, `shutdown`), which fail
//!   fast with `Disconnected` while the engine is unreachable.
//! - `Client::scoped(token)`: an [`AppClient`] that names one app's
//!   capability token on every call. This is the only client an app sees.
//! - subscriptions: a call whose reply opens a subscription hands back a
//!   [`Subscription`] that yields its events. Events are routed before the
//!   reply is delivered, so none can be missed.
//!
//! The background task needs a Tokio runtime. The request methods and the
//! watch do not, so they can be awaited from any executor, including a UI
//! framework's own.

mod actor;
mod agents;
mod blobs;
mod connections;
mod events;
mod models;
mod permissions;
mod routes;
mod scoped;
mod sql;
mod transport;

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use isonomic_proto::agents::SchemaVersion;
use isonomic_proto::{
    Call, Event, HardwareProfile, Manifest, Reply, SystemStatus, Token, WireError,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot, watch};

/// A connected byte stream of any kind.
pub trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}
pub type BoxedStream = Box<dyn AsyncStream>;
pub type Connecting = Pin<Box<dyn Future<Output = io::Result<BoxedStream>> + Send>>;

/// How to open a connection. Called again for every reconnect.
pub type Connector = Arc<dyn Fn() -> Connecting + Send + Sync>;

#[derive(Debug, Clone)]
pub struct Options {
    /// Sent in `hello`, for the engine's logs.
    pub name: String,
    /// First wait before reconnecting; doubles up to `reconnect_max`.
    pub reconnect_min: Duration,
    pub reconnect_max: Duration,
    /// How long one attempt may take to connect and be welcomed. Calls
    /// made meanwhile wait for it; when it runs out they fail with
    /// `Disconnected` and the client tries again.
    pub connect_timeout: Duration,
}

impl Options {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            reconnect_min: Duration::from_millis(100),
            reconnect_max: Duration::from_secs(2),
            connect_timeout: Duration::from_secs(10),
        }
    }
}

/// What a view needs to draw: are we connected, and what is running.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Live {
    pub connected: bool,
    /// Engine version from the last `welcome`.
    pub engine: Option<String>,
    /// `None` while disconnected or before the first snapshot arrives.
    pub system: Option<SystemStatus>,
    /// The agent session event schema the engine writes, from `welcome`.
    /// A newer revision still renders: unknown events decode as unknown.
    pub schema: Option<SchemaVersion>,
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("not connected to the engine")]
    Disconnected,
    #[error("engine error {:?}: {}", .0.code, .0.message)]
    Engine(WireError),
    #[error("the engine sent a reply of the wrong kind")]
    UnexpectedReply,
}

pub use agents::{Agents, SessionStream, SessionUpdate};
pub use blobs::Blobs;
pub use connections::{ConnectionStates, Connections};
pub use events::{EventStream, Events};
pub use models::{DownloadStream, ModelStream, Models};
pub use permissions::Permissions;
pub use scoped::AppClient;
pub use sql::{LiveQuery, Sql};
#[cfg(windows)]
pub use transport::pipe_connector;
#[cfg(unix)]
pub use transport::unix_connector;

pub(crate) struct Request {
    pub(crate) token: Option<Token>,
    pub(crate) call: Call,
    pub(crate) reply: oneshot::Sender<Result<Reply, ClientError>>,
    /// Where to deliver events if the reply opens a subscription.
    pub(crate) events: Option<mpsc::UnboundedSender<Event>>,
}

/// A subscription whose stream was dropped, for the background task to
/// close. It carries the stream's receiver: while the connection that
/// opened the subscription lives, the task holds the sender, so the
/// receiver is open; once that connection is gone it is closed, and the
/// close must not be sent, because on a later connection the same id is
/// some other stream's.
pub(crate) struct Closing {
    pub(crate) token: Option<Token>,
    pub(crate) call: Call,
    pub(crate) events: mpsc::UnboundedReceiver<Event>,
}

/// A subscribing call that has been sent and not yet answered to its
/// caller. If the caller's future is dropped in the moment between the
/// reply's delivery and its being read, nobody holds the stream whose
/// `Drop` would close the subscription, so this closes it.
struct Opening<'a> {
    answer: oneshot::Receiver<Result<Reply, ClientError>>,
    events: Option<mpsc::UnboundedReceiver<Event>>,
    closings: &'a mpsc::UnboundedSender<Closing>,
    token: &'a Option<Token>,
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let Some(events) = self.events.take() else {
            return;
        };
        // Closed first: a reply not yet delivered then fails to deliver,
        // and the background task closes what it opened.
        self.answer.close();
        if let Ok(Ok(reply)) = self.answer.try_recv() {
            if let Some(call) = routes::closing(&reply) {
                let _ = self.closings.send(Closing {
                    token: self.token.clone(),
                    call,
                    events,
                });
            }
        }
    }
}

/// The events of one subscription, in order. Ends (`None`) when the
/// subscription's last event has arrived or the connection drops.
/// Dropping it closes the subscription at the engine (a download goes on:
/// it belongs to the engine, not to who follows it).
#[derive(Debug)]
pub struct Subscription {
    id: u64,
    events: mpsc::UnboundedReceiver<Event>,
    /// How to close it at the engine when dropped; `None` once a typed
    /// stream has closed it itself, or when there is nothing to close.
    close: Option<Closer>,
}

#[derive(Debug)]
struct Closer {
    closings: mpsc::UnboundedSender<Closing>,
    token: Option<Token>,
    call: Call,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(closer) = self.close.take() {
            let (_, ended) = mpsc::unbounded_channel();
            let events = std::mem::replace(&mut self.events, ended);
            let _ = closer.closings.send(Closing {
                token: closer.token,
                call: closer.call,
                events,
            });
        }
    }
}

impl Subscription {
    /// The engine's id for this subscription.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub async fn next(&mut self) -> Option<Event> {
        self.events.recv().await
    }
}

/// A handle to the connection. Cheap to clone; the connection closes when
/// the last handle is dropped.
#[derive(Clone)]
pub struct Client {
    requests: mpsc::Sender<Request>,
    /// Unbounded: a `Drop` cannot wait, and a close that is lost leaves a
    /// subscription running at the engine with nobody to end it.
    closings: mpsc::UnboundedSender<Closing>,
    live: watch::Receiver<Live>,
    connections_live: watch::Receiver<ConnectionStates>,
}

impl Client {
    /// Start the background task on `runtime` and return at once. The first
    /// connection attempt happens in the background.
    pub fn start(runtime: &tokio::runtime::Handle, connector: Connector, options: Options) -> Self {
        let (requests, inbox) = mpsc::channel(64);
        let (closings, dropped) = mpsc::unbounded_channel();
        let (live_tx, live) = watch::channel(Live::default());
        let (connections_tx, connections_live) = watch::channel(ConnectionStates::new());
        let watches = routes::Watches {
            live: live_tx,
            connections: connections_tx,
        };
        runtime.spawn(actor::run(connector, options, (inbox, dropped), watches));
        Self {
            requests,
            closings,
            live,
            connections_live,
        }
    }

    /// The live view. Await `changed()` on it; never poll. Copy what you
    /// need out of `borrow()` or `wait_for()` and drop the guard at once:
    /// while one is held, the client cannot update the view, and calls wait.
    pub fn live(&self) -> watch::Receiver<Live> {
        self.live.clone()
    }

    /// Make one call as the shell and wait for its reply.
    pub async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.send(None, call, None).await
    }

    /// Make one call as the shell whose reply opens a subscription.
    pub async fn subscribe(&self, call: Call) -> Result<(Reply, Subscription), ClientError> {
        self.open(None, call).await
    }

    /// The `models` interface, as the shell.
    pub fn models(&self) -> Models {
        Models::new(self.clone(), None)
    }

    /// The `blobs` interface, as the shell.
    pub fn blobs(&self) -> Blobs {
        Blobs::new(self.clone(), None)
    }

    /// The `events` interface, as the shell.
    pub fn events(&self) -> Events {
        Events::new(self.clone(), None)
    }

    /// The `sql` interface, as the shell (which must name each schema).
    pub fn sql(&self) -> Sql {
        Sql::new(self.clone(), None)
    }

    /// The `connections` interface: tool servers the person connects.
    /// Shell only.
    pub fn connections(&self) -> Connections {
        Connections::new(self.clone())
    }

    /// The `permissions` interface, as the shell: grant, list and revoke
    /// any app's linked folders, kit switches and remembered approvals.
    pub fn permissions(&self) -> Permissions {
        Permissions::new(self.clone(), None)
    }

    /// The agents interface, as the shell: every app's sessions.
    pub fn agents(&self) -> Agents {
        Agents::new(self.clone(), None)
    }

    /// A client that names `token` on every call: what an app is given.
    pub fn scoped(&self, token: Token) -> AppClient {
        AppClient::new(self.clone(), token)
    }

    /// Shell only: record an app's approved manifest and get its token.
    ///
    /// A token the engine says is another app's is not taken: every call
    /// under it would count as that app's.
    pub async fn grant(&self, manifest: Manifest) -> Result<Token, ClientError> {
        let id = manifest.id.clone();
        let manifest = Box::new(manifest);
        match self.call(Call::AppsGrant { manifest }).await? {
            Reply::Granted { app, token } if app == id => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub(crate) async fn send(
        &self,
        token: Option<Token>,
        call: Call,
        events: Option<mpsc::UnboundedSender<Event>>,
    ) -> Result<Reply, ClientError> {
        let (reply, answer) = oneshot::channel();
        let request = Request {
            token,
            call,
            reply,
            events,
        };
        self.requests
            .send(request)
            .await
            .map_err(|_| ClientError::Disconnected)?;
        answer.await.map_err(|_| ClientError::Disconnected)?
    }

    pub(crate) async fn open(
        &self,
        token: Option<Token>,
        call: Call,
    ) -> Result<(Reply, Subscription), ClientError> {
        let (sender, events) = mpsc::unbounded_channel();
        let (reply, answer) = oneshot::channel();
        let request = Request {
            token: token.clone(),
            call,
            reply,
            events: Some(sender),
        };
        self.requests
            .send(request)
            .await
            .map_err(|_| ClientError::Disconnected)?;
        // From here the reply may open a subscription whether or not this
        // future is still polled: `Opening` closes it if the caller leaves.
        let mut opening = Opening {
            answer,
            events: Some(events),
            closings: &self.closings,
            token: &token,
        };
        let reply = (&mut opening.answer)
            .await
            .map_err(|_| ClientError::Disconnected)??;
        let events = opening.events.take().expect("taken only here");
        drop(opening);
        let id = reply
            .opened_subscription()
            .ok_or(ClientError::UnexpectedReply)?;
        let close = routes::closing(&reply).map(|call| Closer {
            closings: self.closings.clone(),
            token,
            call,
        });
        Ok((reply, Subscription { id, events, close }))
    }

    /// Close a dropped stream's subscription with `call`, without waiting
    /// (a `Drop` cannot). Never lost while the client lives, and never sent
    /// on a connection other than the one the stream was opened on.
    pub(crate) fn close_now(&self, token: Option<Token>, call: Call, stream: &mut Subscription) {
        let (_, ended) = mpsc::unbounded_channel();
        let events = std::mem::replace(&mut stream.events, ended);
        stream.close = None;
        let _ = self.closings.send(Closing {
            token,
            call,
            events,
        });
    }

    pub async fn status(&self) -> Result<SystemStatus, ClientError> {
        match self.call(Call::SystemStatus).await? {
            Reply::Status(status) => Ok(status),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The person's Isonomic ID, made by the engine on first need. Shell
    /// only. `identity_unavailable` carries a plain message to show as is.
    pub async fn identity(&self) -> Result<isonomic_proto::identity::Identity, ClientError> {
        let call = Call::IdentityGet(Default::default());
        match self.call(call).await? {
            Reply::Identity(identity) => Ok(identity),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The recovery kit: the 24 words and the kit document. Shell only.
    /// `person_asked` must be true, set only when the person asked for the
    /// kit in the window; otherwise `recovery_refused`. The words'
    /// `Debug` is redacted; never log `words.reveal()`.
    pub async fn kit_export(
        &self,
        person_asked: bool,
    ) -> Result<isonomic_proto::identity::RecoveryKit, ClientError> {
        let call = Call::IdentityKitExport(isonomic_proto::identity::KitExport { person_asked });
        match self.call(call).await? {
            Reply::RecoveryKit(kit) => Ok(kit),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Take the person's ID back from a saved kit and its words. The kit is
    /// spent: the reply's new words and document replace it. Shell only;
    /// refusals are `recovery_refused` with a plain message.
    pub async fn kit_restore(
        &self,
        restore: isonomic_proto::identity::KitRestore,
    ) -> Result<isonomic_proto::identity::KitRestored, ClientError> {
        match self.call(Call::IdentityKitRestore(restore)).await? {
            Reply::KitRestored(restored) => Ok(restored),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The person confirmed they saved the current kit. Shell only.
    pub async fn kit_saved(&self) -> Result<(), ClientError> {
        match self
            .call(Call::IdentityKitSaved(Default::default()))
            .await?
        {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Whether the current kit was saved and exported, and when. Shell only.
    pub async fn kit_status(&self) -> Result<isonomic_proto::identity::KitStatus, ClientError> {
        match self
            .call(Call::IdentityKitStatus(Default::default()))
            .await?
        {
            Reply::KitStatus(status) => Ok(status),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub async fn profile(&self) -> Result<HardwareProfile, ClientError> {
        match self.call(Call::SystemProfile).await? {
            Reply::Profile(profile) => Ok(profile),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The most recent log lines of one service.
    pub async fn logs(
        &self,
        service: &str,
        limit: Option<u32>,
    ) -> Result<Vec<String>, ClientError> {
        let call = Call::SystemLogs {
            service: service.to_string(),
            limit,
        };
        match self.call(call).await? {
            // Lines of another service are not what was asked for.
            Reply::Logs {
                service: answered,
                lines,
            } if answered == service => Ok(lines),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Start a degraded service again. The outcome arrives as
    /// `service_status` events; refused with `not_degraded` otherwise.
    pub async fn retry(&self, service: &str) -> Result<(), ClientError> {
        let call = Call::SystemRetry {
            service: service.to_string(),
        };
        match self.call(call).await? {
            Reply::Retrying {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Ask the engine to stop every service in order, then itself.
    pub async fn shutdown(&self) -> Result<(), ClientError> {
        match self.call(Call::SystemShutdown).await? {
            Reply::ShuttingDown {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}
