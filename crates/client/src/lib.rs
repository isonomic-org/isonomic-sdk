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
//!   fast with `Disconnected` while the engine is unreachable (after at
//!   most five seconds for an engine that connects and never answers), and
//!   with `TimedOut` when a connected engine does not answer within
//!   `Options::call_timeout` (30 seconds unless set; see `waits_long` for
//!   the calls it does not time, and `reaches_service` for those that
//!   wait `Options::service_call_timeout`, 90 seconds unless set).
//! - `Client::scoped(token)`: an [`AppClient`] that names one app's
//!   capability token on every call. This is the only client an app sees.
//! - subscriptions: a call whose reply opens a subscription hands back a
//!   [`Subscription`] that yields its events. Events are routed before the
//!   reply is delivered, so none can be missed.
//!
//! The background task needs a Tokio runtime. The request methods and the
//! watch do not, so they can be awaited from any executor, including a UI
//! framework's own.

/// Await a call's reply and take the one reply it should be.
macro_rules! expect {
    ($reply:expr, $pattern:pat => $out:expr) => {
        match $reply.await? {
            $pattern => Ok($out),
            _ => Err($crate::ClientError::UnexpectedReply),
        }
    };
}

#[cfg(all(unix, feature = "cortex"))]
pub mod cortex;

mod account;
mod actor;
mod agent;
mod agents;
mod backup;
mod blobs;
mod connections;
mod documents;
mod events;
mod files;
mod identity;
mod makers;
mod memory;
mod models;
mod options;
mod permissions;
mod queue;
mod scoped;
mod settings;
mod shared;
mod skills;
mod sql;
mod transport;
mod wallet;

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use isonomic_proto::agents::SchemaVersion;
use isonomic_proto::{
    Call, Event, HardwareProfile, Manifest, Reply, SubscriptionEndReason, SystemStatus, Token,
    WireError,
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

/// What a view needs to draw: are we connected, and what is running.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Live {
    pub connected: bool,
    /// Engine version from the last `welcome`.
    pub engine: Option<String>,
    /// `None` while disconnected, before the first snapshot arrives, and
    /// after the engine ended the status subscription (until the next
    /// connection subscribes again).
    pub system: Option<SystemStatus>,
    /// The agent session event schema the engine writes, from `welcome`.
    /// A newer revision still renders: unknown events decode as unknown.
    pub schema: Option<SchemaVersion>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ClientError {
    #[error("not connected to the engine")]
    Disconnected,
    #[error("engine error {:?}: {}", .0.code, .0.message)]
    Engine(WireError),
    #[error("the engine sent a reply of the wrong kind")]
    UnexpectedReply,
    /// The call holds a value the wire has no form for, such as a NaN or
    /// infinite float in SQL parameters. Nothing was sent; the connection
    /// stays up.
    #[error("the call holds a value the wire cannot carry")]
    Unencodable,
    /// The call is larger than one frame may be (`bytes` over `limit`,
    /// which is `isonomic_proto::MAX_FRAME_BYTES`). Nothing was sent; the
    /// connection and every other call and subscription stay up.
    #[error("the call is {bytes} bytes, over the {limit}-byte frame limit")]
    TooLarge { bytes: usize, limit: usize },
    /// No reply came within the call timeout. The call may still take
    /// effect in the engine; its late reply is dropped, and a subscription
    /// it opens is closed again. The connection stays up.
    #[error("the engine did not answer in time")]
    TimedOut,
    /// The engine ended the stream (`subscription_ended`), for this reason:
    /// the token was revoked, access was lost, or the engine is shutting
    /// down. Open it again if the reason allows.
    #[error("the engine ended the stream ({0:?})")]
    Ended(SubscriptionEndReason),
    /// A stream was not read fast enough: it held as many unread events
    /// as the client keeps for one, so it was closed. Start it again.
    #[error("the stream was not read fast enough and was closed")]
    Overflowed,
}

pub use account::AccountCalls;
pub use agent::Agent;
pub use agents::{Agents, SessionStream, SessionUpdate};
pub use backup::BackupCalls;
pub use blobs::Blobs;
pub use connections::{ConnectionStates, Connections};
pub use documents::{Documents, Incoming, OpenDocument, Start};
pub use events::{EventStream, Events};
pub use files::{ChangesPage, FileChangeStates, Files};
pub use makers::Makers;
pub use memory::{Memory, MemoryStream};
pub use models::{DownloadStream, ModelStream, Models};
pub use options::{
    reaches_service, waits_long, Options, DEFAULT_CALL_TIMEOUT, SERVICE_CALL_TIMEOUT,
};
pub use permissions::Permissions;
pub use queue::{MAX_QUEUED, MAX_QUEUED_BYTES};
pub use scoped::AppClient;
pub use settings::{Settings, SettingsStream};
pub use shared::{Shared, SharedCopy};
pub use skills::{SkillStates, Skills};
pub use sql::{LiveQuery, Sql};
#[cfg(windows)]
pub use transport::pipe_connector;
#[cfg(unix)]
pub use transport::unix_connector;
pub use wallet::{WalletAsks, WalletCalls};

pub(crate) struct Request {
    pub(crate) token: Option<Token>,
    pub(crate) call: Call,
    /// The reply, with the number of the connection that answered it.
    pub(crate) reply: oneshot::Sender<Result<(Reply, u64), ClientError>>,
    /// Where to deliver events if the reply opens a subscription.
    pub(crate) events: Option<queue::Sender>,
    /// Send only on this connection, and fail with `Disconnected` on any
    /// other. Calls that name a subscription set it: ids are numbered per
    /// connection, so on a later one the same id is a different stream.
    pub(crate) connection: Option<u64>,
    /// How long to wait for the reply once sent; `None` for no limit.
    pub(crate) timeout: Option<Duration>,
}

/// The events of one subscription, in order. Ends (`None`) when the
/// subscription's last event has arrived, the connection drops, or it
/// overflowed: the client holds at most [`MAX_QUEUED`] unread events and
/// [`MAX_QUEUED_BYTES`] of their frames for it, and closes it on the engine
/// when a new event does not fit (see [`Subscription::overflowed`]). After a
/// `subscription_ended`, [`Subscription::ended`] says why.
#[derive(Debug)]
pub struct Subscription {
    id: u64,
    /// The connection the subscription was opened on.
    connection: u64,
    events: queue::Receiver,
    ended: Option<SubscriptionEndReason>,
}

impl Subscription {
    /// The engine's id for this subscription.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The connection it was opened on; calls about it go only there.
    pub(crate) fn connection(&self) -> u64 {
        self.connection
    }

    /// The next event. A `subscription_ended` is passed on, and is the
    /// last.
    pub async fn next(&mut self) -> Option<Event> {
        let event = self.events.recv().await?;
        if let Event::SubscriptionEnded(end) = &event {
            self.ended = Some(end.reason);
        }
        Some(event)
    }

    /// Why the engine ended this subscription, once its
    /// `subscription_ended` has been read. `None` while it runs, after a
    /// dropped connection, and after an end of its own kind (a model
    /// stream's last chunk, `session_ended`).
    pub fn ended(&self) -> Option<SubscriptionEndReason> {
        self.ended
    }

    /// Whether it ended because it was not read fast enough: events after
    /// those still queued were dropped, and the client closed it.
    pub fn overflowed(&self) -> bool {
        self.events.overflowed()
    }

    /// Events received and not yet read.
    pub fn queued(&self) -> usize {
        self.events.queued().0
    }

    /// The bytes of the frames that carried them.
    pub fn queued_bytes(&self) -> usize {
        self.events.queued().1
    }

    /// Stop taking events before the stream closes it; `false` when the
    /// client closed it already on overflow.
    pub(crate) fn release(&self) -> bool {
        self.events.release()
    }
}

/// A handle to the connection. Cheap to clone; the connection closes when
/// the last handle is dropped.
#[derive(Clone)]
pub struct Client {
    requests: mpsc::Sender<Request>,
    /// Calls that close a dropped stream. Unbounded, so a `Drop` never
    /// waits and never loses one; the actor takes these before anything
    /// else, so each goes out before any call made after the drop.
    closes: mpsc::UnboundedSender<Request>,
    live: watch::Receiver<Live>,
    connections_live: watch::Receiver<ConnectionStates>,
    /// The same watch's sender, so `connections().remove` can drop an id.
    connections_tx: std::sync::Arc<watch::Sender<ConnectionStates>>,
    skills_live: watch::Receiver<SkillStates>,
    files_live: watch::Receiver<FileChangeStates>,
    /// The same watch's sender, so a purge can drop an app's changes.
    files_tx: std::sync::Arc<watch::Sender<FileChangeStates>>,
    /// The account's and the remote switch's latest events.
    shell: std::sync::Arc<account::ShellWatches>,
    /// How long this handle's calls wait for a reply.
    timeout: options::CallTimeout,
}

impl Client {
    /// Start the background task on `runtime` and return at once. The first
    /// connection attempt happens in the background.
    pub fn start(runtime: &tokio::runtime::Handle, connector: Connector, options: Options) -> Self {
        let (requests, inbox) = mpsc::channel(64);
        let (closes, closing) = mpsc::unbounded_channel();
        let (live_tx, live) = watch::channel(Live::default());
        let (connections_tx, connections_live) = watch::channel(ConnectionStates::new());
        let connections_tx = std::sync::Arc::new(connections_tx);
        let (skills, skills_live) = watch::channel(SkillStates::new());
        let (files_tx, files_live) = watch::channel(FileChangeStates::new());
        let files_tx = std::sync::Arc::new(files_tx);
        let timeout = options.timeouts();
        let shell = std::sync::Arc::new(account::ShellWatches::default());
        let watches = actor::Watches {
            shell: std::sync::Arc::clone(&shell),
            live: live_tx,
            connections: std::sync::Arc::clone(&connections_tx),
            skills,
            files: std::sync::Arc::clone(&files_tx),
        };
        let inbox = actor::Inbox {
            requests: inbox,
            closes: closing,
        };
        runtime.spawn(actor::run(connector, options, inbox, watches));
        Self {
            requests,
            closes,
            live,
            connections_live,
            connections_tx,
            skills_live,
            files_live,
            files_tx,
            shell,
            timeout,
        }
    }

    /// The same connection, with every call made through the returned
    /// handle (and the interfaces and app clients taken from it) waiting
    /// `timeout` for a reply instead of `Options::call_timeout` and
    /// `service_call_timeout`, the long calls of [`waits_long`] included; `None` for no limit. For a call
    /// known to take long, such as a large query.
    pub fn with_call_timeout(&self, timeout: Option<Duration>) -> Self {
        Self {
            timeout: options::CallTimeout::Every(timeout),
            ..self.clone()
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

    /// The `documents` interface, as the shell: every app's documents.
    pub fn documents(&self) -> Documents {
        Documents::new(self.clone(), None)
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

    /// The `makers` interface: who makes a model or a connector. Shell
    /// only.
    pub fn makers(&self) -> Makers {
        Makers::new(self.clone())
    }

    /// The `permissions` interface, as the shell: grant, list and revoke
    /// any app's linked folders, kit switches and remembered approvals.
    pub fn permissions(&self) -> Permissions {
        Permissions::new(self.clone(), None)
    }

    /// The `memory` interface, as the shell: every memory, the person's
    /// export and switches.
    pub fn memory(&self) -> Memory {
        Memory::new(self.clone(), None)
    }

    /// The `skills` interface, as the shell: every kept skill, and the
    /// calls that approve, switch, pin and remove one.
    pub fn skills(&self) -> Skills {
        Skills::new(self.clone(), None)
    }

    /// The `files` interface, as the shell: any app's changes in linked
    /// folders, and their undo.
    pub fn files(&self) -> Files {
        Files::new(self.clone(), None)
    }

    /// The `settings` interface, as the shell: the window's own settings,
    /// or an app's with [`Settings::of`].
    pub fn settings(&self) -> Settings {
        Settings::new(self.clone(), None)
    }

    /// The `agent` interface, as the shell: the personal assistant's
    /// channels, threads and messages.
    pub fn agent(&self) -> Agent {
        Agent::new(self.clone(), None)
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
    pub async fn grant(&self, manifest: Manifest) -> Result<Token, ClientError> {
        match self
            .call(Call::AppsGrant {
                manifest: Box::new(manifest),
            })
            .await?
        {
            Reply::Granted { token, .. } => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub(crate) async fn send(
        &self,
        token: Option<Token>,
        call: Call,
        events: Option<queue::Sender>,
    ) -> Result<Reply, ClientError> {
        Ok(self.request(token, call, events, None).await?.0)
    }

    /// Make a call about a subscription, on the connection it lives on.
    pub(crate) async fn send_on(
        &self,
        connection: u64,
        token: Option<Token>,
        call: Call,
    ) -> Result<Reply, ClientError> {
        Ok(self.request(token, call, None, Some(connection)).await?.0)
    }

    async fn request(
        &self,
        token: Option<Token>,
        call: Call,
        events: Option<queue::Sender>,
        connection: Option<u64>,
    ) -> Result<(Reply, u64), ClientError> {
        let (reply, answer) = oneshot::channel();
        let request = Request {
            token,
            timeout: self.timeout.of(&call),
            call,
            reply,
            events,
            connection,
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
        let (sender, events) = queue::queue();
        let (reply, connection) = self.request(token, call, Some(sender), None).await?;
        let id = reply
            .opened_subscription()
            .ok_or(ClientError::UnexpectedReply)?;
        let subscription = Subscription {
            id,
            connection,
            events,
            ended: None,
        };
        Ok((reply, subscription))
    }

    /// Queue a call about a subscription without waiting, where awaiting is
    /// impossible (a `Drop`). Sent only on `connection`, ahead of any call
    /// made later; lost only if the client is gone or that connection has
    /// dropped, which ended the subscription anyway.
    pub(crate) fn send_now(&self, connection: u64, token: Option<Token>, call: Call) {
        let (reply, _) = oneshot::channel();
        let _ = self.closes.send(Request {
            token,
            timeout: self.timeout.of(&call),
            call,
            reply,
            events: None,
            connection: Some(connection),
        });
    }

    pub async fn status(&self) -> Result<SystemStatus, ClientError> {
        match self.call(Call::SystemStatus).await? {
            Reply::Status(status) => Ok(status),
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
            Reply::Logs { lines, .. } => Ok(lines),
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
