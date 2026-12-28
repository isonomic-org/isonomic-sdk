// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! One in-memory connection: the handshake, then each request checked
//! against its token and answered by the interface it names.
//!
//! Requests are answered in the order they arrive, so a call is a fence
//! for the calls sent before it, with one exception: a call on an
//! interface the test slowed (`TestEngine::slow`) is answered from a task
//! of its own once its delay is over, and the calls on other interfaces go
//! past it. Calls on one interface always stay in order.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use isonomic_proto::auth::{authorize, Caller, Interface};
use isonomic_proto::io::read_frame;
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    negotiate, Call, ClientMessage, ErrorCode, Outcome, Reply, ServerMessage, Token, WireError,
    PROTOCOL_VERSION,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot::error::TryRecvError;
use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinHandle, JoinSet};

use crate::ending::{recheck, Kind, Sub, SubOpened, Subs};
use crate::{
    agents, blobs, connections, events, faults, files, memory, models, oversize, permissions,
    presence, shared, sql, system, CallRecord, Grant, State,
};

/// How a connection was opened: by the window, which may speak for the
/// shell, or for an app, every one of whose calls must carry its token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opened {
    Window,
    App,
}

/// What a connection owns: its outbox, its open subscriptions and the apps
/// that have called on it. Clones share them: a delayed call is answered
/// from a task of its own with a clone.
#[derive(Clone)]
pub(crate) struct Conn {
    /// Unique among the engine's connections, never reused.
    pub(crate) id: u64,
    pub(crate) out: mpsc::Sender<ServerMessage>,
    opened: Opened,
    subs: Arc<Subs>,
    next_subscription: Arc<AtomicU64>,
    /// Each reserved, not yet tracked subscription: how many times every
    /// subscription had been ended when it was reserved.
    reserved: Arc<Mutex<HashMap<u64, u64>>>,
    /// The apps that have called on this connection, told to the agent
    /// host as gone when it drops.
    apps: Arc<Mutex<HashSet<String>>>,
    /// The device, on a connection that came over the device link.
    pub(crate) remote: Option<Arc<crate::RemotePeer>>,
    state: Arc<State>,
}

impl Conn {
    /// Reserve the next subscription id.
    pub(crate) fn open_subscription(&mut self) -> u64 {
        let id = self.next_subscription.fetch_add(1, Ordering::SeqCst);
        let ends = self.state.ended_all.lock().unwrap().0;
        self.reserved.lock().unwrap().insert(id, ends);
        id
    }

    /// Keep the task that feeds a subscription, so it can be stopped.
    pub(crate) fn track(
        &mut self,
        subscription: u64,
        task: JoinHandle<()>,
        stop: Option<oneshot::Sender<()>>,
        owner: Option<Token>,
    ) {
        self.track_kind(subscription, task, stop, owner, Kind::Plain);
    }

    /// The same, for a subscription whose end depends on what it follows.
    pub(crate) fn track_kind(
        &mut self,
        subscription: u64,
        task: JoinHandle<()>,
        stop: Option<oneshot::Sender<()>>,
        owner: Option<Token>,
        kind: Kind,
    ) {
        let check = owner.clone();
        let schema = match &kind {
            Kind::LiveQuery { schema } => Some(schema.clone()),
            _ => None,
        };
        let reserved = self.reserved.lock().unwrap().remove(&subscription);
        {
            let mut subs = self.subs.lock().unwrap();
            subs.retain(|_, sub| !sub.task.is_finished());
            let sub = Sub {
                task,
                stop,
                owner,
                kind,
                id: subscription,
                out: self.out.clone(),
                runtime: tokio::runtime::Handle::current(),
                remote: false,
            };
            subs.insert(subscription, sub);
        }
        // The reply went out before the subscription was here, so an end
        // in between may have missed it.
        let open = SubOpened {
            subscription,
            owner: check.as_ref(),
            schema: schema.as_deref(),
            ends: reserved,
        };
        recheck(&self.state, &self.subs, open);
    }

    /// Mark a tracked stream as a remote model's. It ends at once if
    /// remote models were switched off while the call was answered.
    pub(crate) fn mark_remote(&self, subscription: u64) {
        if let Some(sub) = self.subs.lock().unwrap().get_mut(&subscription) {
            sub.remote = true;
        }
        if !self.state.models.lock().unwrap().remote_enabled {
            let cancelled = isonomic_proto::SubscriptionEndReason::Other;
            crate::ending::end_where(&self.subs, cancelled, |sub| sub.remote);
        }
    }

    /// Abort a subscription's task. `false` if there was none or it had
    /// already ended on its own: a finished subscription is not open. A
    /// stream that has sent its end but whose task has not yet returned
    /// still counts as open for that moment.
    pub(crate) fn close(&mut self, subscription: u64) -> bool {
        let removed = self.subs.lock().unwrap().remove(&subscription);
        match removed {
            Some(sub) if !sub.task.is_finished() => {
                sub.task.abort();
                true
            }
            _ => false,
        }
    }

    /// Abort a subscription, if `token` opened it: apps share the window's
    /// connection, so one app must not end another's subscription. `false`
    /// as well when it had already ended on its own.
    pub(crate) fn close_owned(&mut self, subscription: u64, token: Option<&Token>) -> bool {
        let owned = match self.subs.lock().unwrap().get(&subscription) {
            Some(sub) => sub.owner.as_ref() == token,
            None => false,
        };
        owned && self.close(subscription)
    }

    /// Ask a running subscription to finish, if `token` opened it. Apps
    /// share the window's connection, so one app must not stop another's.
    pub(crate) fn cancel(&mut self, subscription: u64, token: Option<&Token>) -> bool {
        let mut subs = self.subs.lock().unwrap();
        let Some(sub) = subs.get_mut(&subscription) else {
            return false;
        };
        if sub.task.is_finished() || sub.owner.as_ref() != token {
            return false;
        }
        match sub.stop.take() {
            Some(stop) => stop.send(()).is_ok(),
            None => false,
        }
    }
}

static NEXT_CONN: AtomicU64 = AtomicU64::new(1);

pub(crate) fn failure(id: u64, error: WireError) -> ServerMessage {
    ServerMessage::Response {
        id,
        outcome: Outcome::Error(error),
    }
}

/// A call's outcome as the message that answers it.
pub(crate) fn respond(id: u64, outcome: Result<Reply, WireError>) -> ServerMessage {
    match outcome {
        Ok(reply) => result(id, reply),
        Err(error) => failure(id, error),
    }
}

pub(crate) fn result(id: u64, reply: Reply) -> ServerMessage {
    ServerMessage::Response {
        id,
        outcome: Outcome::Result(reply),
    }
}

fn caller_of<'a>(remote: Option<&'a crate::RemotePeer>, grant: &'a Option<Grant>) -> Caller<'a> {
    if let Some(peer) = remote {
        return Caller::Remote {
            device: &peer.device,
            roles: &peer.roles,
        };
    }
    match grant {
        None => Caller::Shell,
        Some(grant) => Caller::App {
            id: &grant.manifest.id,
            capabilities: &grant.manifest.capabilities,
        },
    }
}

/// Check a request's token and what it may call, and record it, as it
/// arrives: the grant it is answered under, or the refusal.
fn admit(
    state: &Arc<State>,
    conn: &Conn,
    token: Option<&Token>,
    call: &Call,
) -> Result<Option<Grant>, WireError> {
    if let Some(peer) = &conn.remote {
        crate::devices::admit(state, peer, token, call)?;
        return Ok(None);
    }
    let grant: Option<Grant> = match token {
        // Only the window's own connection speaks for the shell: a call
        // without a token anywhere else is nobody's.
        None if conn.opened == Opened::App => {
            let message = "a call on an app's connection must carry the app's token";
            return Err(WireError::new(ErrorCode::CapabilityDenied, message));
        }
        None => None,
        Some(token) => match state.grants.lock().unwrap().get(token).cloned() {
            Some(grant) => Some(grant),
            None => {
                let error = WireError::new(ErrorCode::UnknownToken, "no app holds this token");
                return Err(error);
            }
        },
    };
    if let Some(grant) = &grant {
        let app = &grant.manifest.id;
        if conn.apps.lock().unwrap().insert(app.clone()) {
            presence::arrived(state, app);
        }
    }
    state.calls.lock().unwrap().push(CallRecord {
        app: grant.as_ref().map(|g| g.manifest.id.clone()),
        method: call.method().to_string(),
    });
    state.call_count.send_modify(|n| *n += 1);
    authorize(caller_of(None, &grant), call)?;
    Ok(grant)
}

/// Answer one admitted request, or `None` when the interface answered it
/// itself.
async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    grant: Option<Grant>,
    token: Option<Token>,
    call: Call,
) -> Option<ServerMessage> {
    let remote = conn.remote.clone();
    let caller = caller_of(remote.as_deref(), &grant);
    if let Err(error) = faults::error(state, call.interface(), call.method()) {
        return Some(failure(id, error));
    }
    // A device's blobs are those of the app whose sessions it drives.
    let app = match remote.as_deref() {
        Some(peer) => peer.app.as_deref(),
        None => grant.as_ref().map(|g| g.manifest.id.as_str()),
    };
    match call.interface() {
        Interface::Models => return models::dispatch(state, conn, id, caller, token, call).await,
        Interface::Identity => return Some(respond(id, crate::identity::answer(state, call))),
        Interface::Blobs => return Some(respond(id, blobs::answer(state, app, call))),
        Interface::Events => {
            let app = app.map(str::to_string);
            return events::dispatch(state, conn, id, app.as_deref(), token, call).await;
        }
        Interface::Sql => {
            let manifest = grant.as_ref().map(|g| g.manifest.clone());
            return sql::dispatch(state, conn, id, manifest.as_ref(), token, call).await;
        }
        Interface::Agents => {
            // A turn may have changed files: tell the shell.
            let reply = agents::dispatch(state, conn, id, caller, token, call).await;
            files::sync(state);
            return reply;
        }
        Interface::Connections => return connections::dispatch(state, conn, id, call).await,
        Interface::Makers => return Some(respond(id, crate::catalogue::answer(state, call))),
        Interface::Memory => return memory::dispatch(state, conn, id, caller, token, call).await,
        Interface::Shared => return shared::dispatch(state, conn, id, caller, token, call).await,
        Interface::Permissions => {
            // An unlinked folder's changes can no longer be undone.
            let reply = permissions::answer(state, app, call);
            files::sync(state);
            return Some(respond(id, reply));
        }
        Interface::Settings => {
            let app = app.map(str::to_string);
            return crate::settings::dispatch(state, conn, id, app.as_deref(), token, call).await;
        }
        Interface::Agent => return Some(respond(id, crate::agent::answer(state, call))),
        Interface::Account => return crate::account::dispatch(state, conn.out.clone(), id, call),
        Interface::Backup => return crate::backup::dispatch(state, conn, id, call).await,
        Interface::Wallet => {
            return crate::wallet::dispatch(state, conn.out.clone(), id, app, call)
        }
        Interface::Files => {
            let reply = files::answer(state, app, call);
            files::sync(state);
            return Some(respond(id, reply));
        }
        Interface::Skills => return Some(respond(id, crate::skills::answer(state, app, call))),
        Interface::Documents => {
            let app = app.map(str::to_string);
            return crate::documents::dispatch(state, conn, id, app.as_deref(), token, call).await;
        }
        _ => {}
    }
    Some(match call {
        Call::SystemSubscribe => {
            crate::status::subscribe(state, conn, id, token).await;
            return None;
        }
        Call::SystemUnsubscribe { subscription } => match conn.close(subscription) {
            true => result(id, Reply::Unsubscribed {}),
            false => failure(
                id,
                WireError::new(ErrorCode::UnknownSubscription, "no such subscription"),
            ),
        },
        Call::AppsGrant { manifest } => match state.grant(*manifest) {
            Ok((app, token)) => result(id, Reply::Granted { app, token }),
            Err(error) => failure(id, error),
        },
        call => respond(id, system::answer(state, call)),
    })
}

/// The calls on each interface that wait for a delay, so the next call on
/// the same interface waits for them in turn.
#[derive(Default)]
struct Lanes {
    last: HashMap<Interface, oneshot::Receiver<()>>,
    jobs: JoinSet<()>,
}

impl Lanes {
    /// Answer an admitted request: here, in order, or from a task of its
    /// own when its interface is slowed or a slowed call on it is still
    /// waiting. A call admitted before its token was revoked and still
    /// waiting in a slowed lane is answered under the grant it was admitted
    /// with; a stream it opens is ended as it is tracked.
    async fn answer(
        &mut self,
        state: &Arc<State>,
        conn: &mut Conn,
        request: (u64, Option<Token>, Call),
        grant: Option<Grant>,
    ) -> Option<ServerMessage> {
        while self.jobs.try_join_next().is_some() {}
        let (id, token, call) = request;
        let interface = call.interface();
        let delay = faults::delay(state, interface);
        let ahead = self
            .last
            .remove(&interface)
            .and_then(|mut rx| matches!(rx.try_recv(), Err(TryRecvError::Empty)).then_some(rx));
        if delay.is_none() && ahead.is_none() {
            return dispatch(state, conn, id, grant, token, call).await;
        }
        let (done, next) = oneshot::channel::<()>();
        self.last.insert(interface, next);
        let (state, mut conn) = (Arc::clone(state), conn.clone());
        self.jobs.spawn(async move {
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            if let Some(ahead) = ahead {
                let _ = ahead.await;
            }
            if let Some(reply) = dispatch(&state, &mut conn, id, grant, token, call).await {
                let _ = conn.out.send(reply).await;
            }
            drop(done);
        });
        None
    }
}

pub(crate) async fn serve<S>(
    stream: S,
    state: Arc<State>,
    opened: Opened,
    remote: Option<Arc<crate::RemotePeer>>,
) where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (out, mut outbox) = mpsc::channel::<ServerMessage>(256);
    // One message that does not fit never ends the writer: it is answered
    // or left out (see `oversize`), and the frames after it still go.
    let unsent = state.clone();
    let writing = tokio::spawn(async move {
        let mut frames = oversize::Writer::default();
        while let Some(message) = outbox.recv().await {
            let written = frames.write(&mut writer, &unsent.unsent, message);
            if written.await.is_err() {
                return;
            }
        }
    });
    let mut online = state.online.subscribe();
    let mut conn = Conn {
        id: NEXT_CONN.fetch_add(1, Ordering::Relaxed),
        out,
        opened,
        subs: Arc::new(Mutex::new(HashMap::new())),
        next_subscription: Arc::new(AtomicU64::new(1)),
        reserved: Arc::default(),
        apps: Arc::default(),
        remote,
        state: Arc::clone(&state),
    };
    {
        let mut streams = state.streams.lock().unwrap();
        streams.retain(|subs| subs.strong_count() > 0);
        streams.push(Arc::downgrade(&conn.subs));
    }
    let mut lanes = Lanes::default();
    let mut greeted = false;
    loop {
        // Dropping a half-read frame is fine here: going offline ends the
        // connection anyway.
        let body = tokio::select! {
            _ = online.wait_for(|up| !*up) => break,
            body = read_frame(&mut reader) => match body {
                Ok(Some(body)) => body,
                _ => break,
            },
        };
        let reply = match decode_client(&body) {
            FromClient::Garbage(error) => Some(failure(0, error)),
            FromClient::Rejected { id, error } => Some(failure(id, error)),
            FromClient::Message(ClientMessage::Hello { versions, .. }) => {
                match negotiate(&versions, &[PROTOCOL_VERSION]) {
                    Some(version) => {
                        greeted = true;
                        Some(ServerMessage::Welcome {
                            version,
                            engine: "testkit".to_string(),
                            schema: Some(isonomic_proto::agents::SchemaVersion::CURRENT),
                        })
                    }
                    None => Some(failure(
                        0,
                        WireError::new(ErrorCode::UnsupportedVersion, "no common version"),
                    )),
                }
            }
            FromClient::Message(ClientMessage::Request { id, .. }) if !greeted => Some(failure(
                id,
                WireError::new(ErrorCode::HelloRequired, "send hello first"),
            )),
            FromClient::Message(ClientMessage::Request { id, token, call }) => {
                match admit(&state, &conn, token.as_ref(), &call) {
                    Err(error) => Some(failure(id, error)),
                    Ok(grant) => {
                        let request = (id, token, call);
                        lanes.answer(&state, &mut conn, request, grant).await
                    }
                }
            }
        };
        if let Some(reply) = reply {
            let _ = conn.out.send(reply).await;
        }
    }
    lanes.jobs.abort_all();
    // Wait for them, so no stream a delayed call opened outlives the
    // connection.
    while lanes.jobs.join_next().await.is_some() {}
    for (_, sub) in conn.subs.lock().unwrap().drain() {
        sub.task.abort();
    }
    // The host hears the apps went before the client sees the end.
    let apps = std::mem::take(&mut *conn.apps.lock().unwrap());
    presence::left(&state, apps);
    writing.abort();
}
