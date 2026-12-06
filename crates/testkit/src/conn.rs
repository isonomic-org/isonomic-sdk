// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! One in-memory connection: the handshake, then each request checked
//! against its token and answered by the interface it names.

use std::collections::HashMap;
use std::sync::Arc;

use isonomic_proto::auth::{authorize, Caller, Interface};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    negotiate, Call, ClientMessage, ErrorCode, Event, Outcome, Reply, ServerMessage, Token,
    WireError, PROTOCOL_VERSION,
};
use tokio::io::DuplexStream;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::faults::Fault;
use crate::{
    agents, blobs, connections, events, faults, models, permissions, sql, system, CallRecord,
    Grant, State,
};

/// One open subscription: the task feeding it, how to stop it gracefully,
/// and the token it was opened under.
struct Sub {
    task: JoinHandle<()>,
    stop: Option<oneshot::Sender<()>>,
    owner: Option<Token>,
    kind: Kind,
}

/// What a subscription carries. Each kind is closed by its own interface's
/// method only: `events.unsubscribe` does not end a live query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Status,
    Events,
    Query,
    Session,
    Stream,
    Download,
}

/// What a connection owns: its outbox and its open subscriptions.
pub(crate) struct Conn {
    pub(crate) out: mpsc::Sender<ServerMessage>,
    subs: HashMap<u64, Sub>,
    next_subscription: u64,
}

impl Conn {
    /// Reserve the next subscription id.
    pub(crate) fn open_subscription(&mut self) -> u64 {
        let id = self.next_subscription;
        self.next_subscription += 1;
        id
    }

    /// Keep the task that feeds a subscription, so it can be stopped.
    pub(crate) fn track(
        &mut self,
        subscription: u64,
        task: JoinHandle<()>,
        stop: Option<oneshot::Sender<()>>,
        owner: Option<Token>,
        kind: Kind,
    ) {
        self.subs.retain(|_, sub| !sub.task.is_finished());
        let sub = Sub {
            task,
            stop,
            owner,
            kind,
        };
        self.subs.insert(subscription, sub);
    }

    /// Abort a subscription's task. `false` if there was none.
    pub(crate) fn close(&mut self, subscription: u64) -> bool {
        match self.subs.remove(&subscription) {
            Some(sub) => {
                sub.task.abort();
                true
            }
            None => false,
        }
    }

    /// Abort a subscription of `kind`, if `token` opened it: apps share the
    /// window's connection, so one app must not end another's subscription.
    pub(crate) fn close_owned(
        &mut self,
        subscription: u64,
        token: Option<&Token>,
        kind: Kind,
    ) -> bool {
        match self.subs.get(&subscription) {
            Some(sub) if sub.owner.as_ref() == token && sub.kind == kind => {
                self.close(subscription)
            }
            _ => false,
        }
    }

    /// Abort a status subscription, whoever of the shell's callers opened
    /// it. `false` for a subscription of any other kind.
    fn close_status(&mut self, subscription: u64) -> bool {
        match self.subs.get(&subscription) {
            Some(sub) if sub.kind == Kind::Status => self.close(subscription),
            _ => false,
        }
    }

    /// Ask a running subscription to finish, if `token` opened it. Apps
    /// share the window's connection, so one app must not stop another's.
    pub(crate) fn cancel(&mut self, subscription: u64, token: Option<&Token>) -> bool {
        let Some(sub) = self.subs.get_mut(&subscription) else {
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

pub(crate) fn failure(id: u64, error: WireError) -> ServerMessage {
    ServerMessage::Response {
        id,
        outcome: Outcome::Error(error),
    }
}

pub(crate) fn result(id: u64, reply: Reply) -> ServerMessage {
    ServerMessage::Response {
        id,
        outcome: Outcome::Result(reply),
    }
}

/// The grant behind a request's token, once the call is recorded and
/// found allowed; or the refusal to answer it with.
fn admit(state: &State, token: Option<&Token>, call: &Call) -> Result<Option<Grant>, WireError> {
    let grant: Option<Grant> = match token {
        None => None,
        Some(token) => match state.grants.lock().unwrap().get(token).cloned() {
            Some(grant) => Some(grant),
            None => {
                let message = "no app holds this token";
                return Err(WireError::new(ErrorCode::UnknownToken, message));
            }
        },
    };
    let caller = match &grant {
        None => Caller::Shell,
        Some(grant) => Caller::App {
            id: &grant.manifest.id,
            capabilities: &grant.manifest.capabilities,
        },
    };
    state.calls.lock().unwrap().push(CallRecord {
        app: grant.as_ref().map(|g| g.manifest.id.clone()),
        method: call.method().to_string(),
    });
    authorize(caller, call)?;
    Ok(grant)
}

/// An admitted request waiting out its interface's delay. Only it waits:
/// the connection goes on reading, so calls on other interfaces, and by
/// other apps of the same window, are answered meanwhile.
struct Parked {
    due: Instant,
    id: u64,
    token: Option<Token>,
    grant: Option<Grant>,
    call: Call,
    error: Option<WireError>,
}

/// Answer one admitted request, or `None` when the interface answered it
/// itself.
async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    token: Option<Token>,
    grant: Option<Grant>,
    call: Call,
) -> Option<ServerMessage> {
    let caller = match &grant {
        None => Caller::Shell,
        Some(grant) => Caller::App {
            id: &grant.manifest.id,
            capabilities: &grant.manifest.capabilities,
        },
    };
    let app = grant.as_ref().map(|g| g.manifest.id.as_str());
    match call.interface() {
        Interface::Models => return models::dispatch(state, conn, id, caller, token, call).await,
        Interface::Identity => {
            return Some(match crate::identity::answer(state, call) {
                Ok(reply) => result(id, reply),
                Err(error) => failure(id, error),
            })
        }
        Interface::Blobs => {
            return Some(match blobs::answer(state, app, call) {
                Ok(reply) => result(id, reply),
                Err(error) => failure(id, error),
            })
        }
        Interface::Events => {
            let app = app.map(str::to_string);
            return events::dispatch(state, conn, id, app.as_deref(), token, call).await;
        }
        Interface::Sql => {
            let manifest = grant.as_ref().map(|g| g.manifest.clone());
            return sql::dispatch(state, conn, id, manifest.as_ref(), token, call).await;
        }
        Interface::Agents => return agents::dispatch(state, conn, id, caller, token, call).await,
        Interface::Connections => return connections::dispatch(state, conn, id, call).await,
        Interface::Permissions => {
            return Some(match permissions::answer(state, app, call) {
                Ok(reply) => result(id, reply),
                Err(error) => failure(id, error),
            })
        }
        _ => {}
    }
    Some(match call {
        Call::SystemSubscribe => {
            let subscription = conn.open_subscription();
            let mut changes = state.changes.subscribe();
            let mut connection_changes = state.connection_changes.subscribe();
            let snapshot = state.system.lock().unwrap().clone();
            let _ = conn
                .out
                .send(result(
                    id,
                    Reply::Subscribed {
                        subscription,
                        snapshot,
                    },
                ))
                .await;
            let events = conn.out.clone();
            let state = Arc::clone(state);
            // Service changes, and connection changes for the shell. A
            // receiver that fell behind lost what it missed, and the
            // last change to a service may be among it: it is told where
            // everything stands now, so its view still ends up right,
            // and takes changes from there on only (they are sent under
            // the lock the state is read under), so none older follows.
            let task = tokio::spawn(async move {
                use broadcast::error::RecvError::Lagged;
                loop {
                    let changed: Vec<Event> = tokio::select! {
                        change = changes.recv() => match change {
                            Ok(change) => vec![Event::ServiceStatus(change)],
                            Err(Lagged(_)) => {
                                let system = state.system.lock().unwrap();
                                changes = changes.resubscribe();
                                let services = system.services.iter().cloned();
                                services.map(Event::ServiceStatus).collect()
                            }
                            Err(_) => return,
                        },
                        change = connection_changes.recv() => match change {
                            Ok(change) => vec![Event::Connection(change)],
                            Err(Lagged(_)) => {
                                let all = connections::all(&state, &mut connection_changes);
                                all.into_iter().map(Event::Connection).collect()
                            }
                            Err(_) => return,
                        },
                    };
                    for event in changed {
                        let event = ServerMessage::Event {
                            subscription,
                            event,
                        };
                        if events.send(event).await.is_err() {
                            return;
                        }
                    }
                }
            });
            conn.track(subscription, task, None, token, Kind::Status);
            return None;
        }
        Call::SystemUnsubscribe { subscription } => match conn.close_status(subscription) {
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
        call => match system::answer(state, call) {
            Ok(reply) => result(id, reply),
            Err(error) => failure(id, error),
        },
    })
}

/// What is written for `message`: itself when it fits a frame. An answer
/// that does not fit becomes `too_large` under the same id, so its caller
/// still hears back; an event that does not fit is not delivered (events
/// are at most once). Either way the connection goes on.
fn framable(message: ServerMessage) -> Option<ServerMessage> {
    match (isonomic_proto::frame::encode(&message), &message) {
        (Ok(_), _) => Some(message),
        (Err(_), ServerMessage::Response { id, .. }) => {
            let error = WireError::new(ErrorCode::TooLarge, "the answer does not fit a frame");
            Some(failure(*id, error))
        }
        (Err(_), _) => None,
    }
}

pub(crate) async fn serve(stream: DuplexStream, state: Arc<State>) {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (out, mut outbox) = mpsc::channel::<ServerMessage>(256);
    let writing = tokio::spawn(async move {
        while let Some(message) = outbox.recv().await {
            let Some(message) = framable(message) else {
                continue;
            };
            if write_message(&mut writer, &message).await.is_err() {
                return;
            }
        }
    });
    // Frames are read by a task of their own: reading one is not safe to
    // abandon half way, and the loop below also waits for delayed calls.
    let (frames, mut bodies) = mpsc::channel::<Vec<u8>>(1);
    let reading = tokio::spawn(async move {
        while let Ok(Some(body)) = read_frame(&mut reader).await {
            if frames.send(body).await.is_err() {
                return;
            }
        }
    });
    let mut online = state.online.subscribe();
    let mut conn = Conn {
        out,
        subs: HashMap::new(),
        next_subscription: 1,
    };
    let mut greeted = false;
    let mut parked: Vec<Parked> = Vec::new();
    loop {
        // The first of the calls due soonest: calls delayed alike are
        // answered in the order they came.
        let next = (0..parked.len()).min_by_key(|at| parked[*at].due);
        let due = next.map_or_else(Instant::now, |at| parked[at].due);
        // Going offline ends the connection whatever it waits for.
        let body = tokio::select! {
            _ = online.wait_for(|up| !*up) => break,
            _ = tokio::time::sleep_until(due), if next.is_some() => None,
            body = bodies.recv() => match body {
                Some(body) => Some(body),
                None => break,
            },
        };
        let reply = match body.as_deref().map(decode_client) {
            None => {
                let waited = parked.remove(next.unwrap_or_default());
                match waited.error {
                    Some(error) => Some(failure(waited.id, error)),
                    None => {
                        let Parked {
                            id,
                            token,
                            grant,
                            call,
                            ..
                        } = waited;
                        dispatch(&state, &mut conn, id, token, grant, call).await
                    }
                }
            }
            Some(FromClient::Garbage(error)) => Some(failure(0, error)),
            Some(FromClient::Rejected { id, error }) => Some(failure(id, error)),
            Some(FromClient::Message(ClientMessage::Hello { versions, .. })) => {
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
            Some(FromClient::Message(ClientMessage::Request { id, .. })) if !greeted => {
                Some(failure(
                    id,
                    WireError::new(ErrorCode::HelloRequired, "send hello first"),
                ))
            }
            Some(FromClient::Message(ClientMessage::Request { id, token, call })) => {
                let fault = faults::of(&state, call.interface());
                match (admit(&state, token.as_ref(), &call), fault) {
                    (Err(refusal), _) => Some(failure(id, refusal)),
                    (Ok(grant), Some(fault)) if fault.delay.is_some() => {
                        parked.push(Parked {
                            due: Instant::now() + fault.delay.unwrap_or_default(),
                            id,
                            token,
                            grant,
                            call,
                            error: fault.error,
                        });
                        None
                    }
                    (
                        Ok(_),
                        Some(Fault {
                            error: Some(error), ..
                        }),
                    ) => Some(failure(id, error)),
                    (Ok(grant), _) => dispatch(&state, &mut conn, id, token, grant, call).await,
                }
            }
        };
        if let Some(reply) = reply {
            let _ = conn.out.send(reply).await;
        }
    }
    for sub in conn.subs.into_values() {
        sub.task.abort();
    }
    reading.abort();
    writing.abort();
}
