// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `shared` interface: one store per artifact, kept by
//! `proto::shared_state::Store`, the same rules the engine keeps. Each
//! app's artifacts are its own; `proto::auth` has already refused an app
//! naming another app.
//!
//! Each open copy is a subscription fed from its artifact's broadcast.
//! A copy never hears its own writes, and one that falls behind ends with
//! `subscription_ended` (`behind`).

use std::collections::HashMap;
use std::sync::Arc;

use isonomic_proto::agents::ArtifactId;
use isonomic_proto::auth::Caller;
use isonomic_proto::shared_state::{
    check_artifact, check_writes, OpenState, Opened, StateWrite, Store, WriteState, Writes,
};
use isonomic_proto::{
    Call, ErrorCode, Event, Reply, ServerMessage, SubscriptionEndReason, SubscriptionEnded, Token,
    WireError,
};
use tokio::sync::broadcast;

use crate::conn::{failure, respond, result, Conn};
use crate::State;

/// How many writes calls a copy may fall behind before its stream ends.
const FEED: usize = 256;

/// The writes one copy made, as the others hear them.
#[derive(Clone)]
struct Feed {
    replica: u64,
    writes: Vec<StateWrite>,
}

/// One artifact's state and the copies listening to it.
struct Entry {
    store: Store,
    feed: broadcast::Sender<Feed>,
}

/// One open copy: on which connection, under which token.
struct Copy {
    artifact: Key,
    replica: u64,
    owner: Option<Token>,
}

#[derive(Default)]
pub(crate) struct SharedStates {
    entries: HashMap<Key, Entry>,
    /// By connection and subscription.
    open: HashMap<(u64, u64), Copy>,
}

fn unknown() -> WireError {
    WireError::new(ErrorCode::UnknownSubscription, "no such subscription")
}

/// Whose artifact: an app's, or the window's own (`None`).
type Key = (Option<String>, ArtifactId);

/// The artifact `open` names, in the scope the caller reaches.
fn key(caller: Caller<'_>, open: OpenState) -> Result<Key, WireError> {
    check_artifact(&open.artifact)?;
    let app = match caller {
        Caller::App { id, .. } => Some(id.to_string()),
        _ => open.app.map(|app| app.as_str().to_string()),
    };
    Ok((app, open.artifact))
}

/// Takes a copy out of the open ones when its stream stops, however it
/// stops: on its own, closed or aborted.
struct Forget {
    state: Arc<State>,
    key: (u64, u64),
}

impl Drop for Forget {
    fn drop(&mut self) {
        self.state.shared.lock().unwrap().open.remove(&self.key);
    }
}

/// Answer one `shared.*` call, or `None` when `shared.open` answered
/// itself.
pub(crate) async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    caller: Caller<'_>,
    token: Option<Token>,
    call: Call,
) -> Option<ServerMessage> {
    match call {
        Call::SharedOpen(open) => {
            let artifact = match key(caller, open) {
                Ok(artifact) => artifact,
                Err(error) => return Some(failure(id, error)),
            };
            let subscription = conn.open_subscription();
            let key = (conn.id, subscription);
            let (opened, mut feed, replica) = {
                let mut shared = state.shared.lock().unwrap();
                let entry = shared
                    .entries
                    .entry(artifact.clone())
                    .or_insert_with(|| Entry {
                        store: Store::default(),
                        feed: broadcast::channel(FEED).0,
                    });
                let replica = entry.store.replica();
                let writes = entry.store.writes().to_vec();
                let feed = entry.feed.subscribe();
                let copy = Copy {
                    artifact,
                    replica,
                    owner: token.clone(),
                };
                shared.open.insert(key, copy);
                let opened = Opened {
                    subscription,
                    replica,
                    writes,
                };
                (opened, feed, replica)
            };
            let _ = conn.out.send(result(id, Reply::Shared(opened))).await;
            let out = conn.out.clone();
            let forget = Forget {
                state: Arc::clone(state),
                key,
            };
            let task = tokio::spawn(async move {
                let _forget = forget;
                loop {
                    let event = match feed.recv().await {
                        Ok(heard) if heard.replica == replica => continue,
                        Ok(heard) => Event::SharedWrites(Writes {
                            writes: heard.writes,
                        }),
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let end = SubscriptionEnded::new(SubscriptionEndReason::Behind);
                            Event::SubscriptionEnded(end)
                        }
                        Err(broadcast::error::RecvError::Closed) => return,
                    };
                    let last = event.is_final();
                    let message = ServerMessage::Event {
                        subscription,
                        event,
                    };
                    if out.send(message).await.is_err() || last {
                        return;
                    }
                }
            });
            conn.track(subscription, task, None, token);
            None
        }
        Call::SharedWrite(write) => Some(respond(id, apply(state, conn.id, &token, write))),
        Call::SharedClose(close) => {
            let owned = state
                .shared
                .lock()
                .unwrap()
                .open
                .get(&(conn.id, close.subscription))
                .is_some_and(|copy| copy.owner == token);
            Some(
                match owned && conn.close_owned(close.subscription, token.as_ref()) {
                    true => result(id, Reply::Unsubscribed {}),
                    false => failure(id, unknown()),
                },
            )
        }
        call => {
            let message = format!("{} is not a shared call", call.method());
            Some(failure(
                id,
                WireError::new(ErrorCode::UnknownMethod, message),
            ))
        }
    }
}

/// `shared.write`: checked, kept by the rules, and told to the other
/// copies. Nothing is kept when any write is refused.
fn apply(
    state: &State,
    conn: u64,
    token: &Option<Token>,
    write: WriteState,
) -> Result<Reply, WireError> {
    let mut shared = state.shared.lock().unwrap();
    let copy = shared
        .open
        .get(&(conn, write.subscription))
        .filter(|copy| &copy.owner == token)
        .ok_or_else(unknown)?;
    let (artifact, replica) = (copy.artifact.clone(), copy.replica);
    check_writes(replica, &write.writes)?;
    let entry = shared.entries.get_mut(&artifact).ok_or_else(unknown)?;
    let writes = entry.store.apply(write.writes)?;
    if !writes.is_empty() {
        let _ = entry.feed.send(Feed { replica, writes });
    }
    Ok(Reply::Done {})
}

impl crate::TestEngine {
    /// Every write that still counts in the shared state of `app`'s
    /// `artifact` (the window's own when `None`), oldest first: what a
    /// copy opening it now would get.
    pub fn shared_writes(&self, app: Option<&str>, artifact: &ArtifactId) -> Vec<StateWrite> {
        let shared = self.state.shared.lock().unwrap();
        let entry = shared
            .entries
            .get(&(app.map(str::to_string), artifact.clone()));
        entry.map(|e| e.store.writes().to_vec()).unwrap_or_default()
    }
}
