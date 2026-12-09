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
}

/// How a connection was opened: by the window, which may speak for the
/// shell, or for an app, every one of whose calls must carry its token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opened {
    Window,
    App,
}

/// What a connection owns: its outbox and its open subscriptions.
pub(crate) struct Conn {
    pub(crate) out: mpsc::Sender<ServerMessage>,
    opened: Opened,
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
    ) {
        self.subs.retain(|_, sub| !sub.task.is_finished());
        self.subs.insert(subscription, Sub { task, stop, owner });
    }

    /// Abort a subscription's task. `false` if there was none or it had
    /// already ended on its own: a finished subscription is not open. A
    /// stream that has sent its end but whose task has not yet returned
    /// still counts as open for that moment.
    pub(crate) fn close(&mut self, subscription: u64) -> bool {
        match self.subs.remove(&subscription) {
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
        match self.subs.get(&subscription) {
            Some(sub) if sub.owner.as_ref() == token => self.close(subscription),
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

/// Answer one request, or `None` when the interface answered it itself.
async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    token: Option<Token>,
    call: Call,
) -> Option<ServerMessage> {
    let grant: Option<Grant> = match &token {
        // Only the window's own connection speaks for the shell: a call
        // without a token anywhere else is nobody's.
        None if conn.opened == Opened::App => {
            let message = "a call on an app's connection must carry the app's token";
            return Some(failure(
                id,
                WireError::new(ErrorCode::CapabilityDenied, message),
            ));
        }
        None => None,
        Some(token) => match state.grants.lock().unwrap().get(token).cloned() {
            Some(grant) => Some(grant),
            None => {
                let error = WireError::new(ErrorCode::UnknownToken, "no app holds this token");
                return Some(failure(id, error));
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
    if let Err(error) = authorize(caller, &call) {
        return Some(failure(id, error));
    }
    if let Err(error) = faults::apply(state, call.interface()).await {
        return Some(failure(id, error));
    }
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
            // Service changes, and connection changes for the shell.
            let task = tokio::spawn(async move {
                loop {
                    let event = tokio::select! {
                        // A lagged receiver skips what it missed and
                        // goes on; only a closed one ends the stream.
                        change = changes.recv() => match change {
                            Ok(change) => Event::ServiceStatus(change),
                            Err(broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(_) => return,
                        },
                        change = connection_changes.recv() => match change {
                            Ok(change) => Event::Connection(change),
                            Err(broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(_) => return,
                        },
                    };
                    let event = ServerMessage::Event {
                        subscription,
                        event,
                    };
                    if events.send(event).await.is_err() {
                        return;
                    }
                }
            });
            conn.track(subscription, task, None, token);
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
        call => match system::answer(state, call) {
            Ok(reply) => result(id, reply),
            Err(error) => failure(id, error),
        },
    })
}

pub(crate) async fn serve(stream: DuplexStream, state: Arc<State>, opened: Opened) {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (out, mut outbox) = mpsc::channel::<ServerMessage>(256);
    let writing = tokio::spawn(async move {
        while let Some(message) = outbox.recv().await {
            if write_message(&mut writer, &message).await.is_err() {
                return;
            }
        }
    });
    let mut online = state.online.subscribe();
    let mut conn = Conn {
        out,
        opened,
        subs: HashMap::new(),
        next_subscription: 1,
    };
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
                dispatch(&state, &mut conn, id, token, call).await
            }
        };
        if let Some(reply) = reply {
            let _ = conn.out.send(reply).await;
        }
    }
    for sub in conn.subs.into_values() {
        sub.task.abort();
    }
    writing.abort();
}
