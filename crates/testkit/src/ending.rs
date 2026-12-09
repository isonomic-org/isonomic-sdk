// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! How the test engine ends a subscription itself: on a revoked token, on
//! a manifest that takes away read access, or for every subscription at
//! once. Each gets the last event an engine sends it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};

use isonomic_proto::agents::{EndReason, SessionEnded, SessionId};
use isonomic_proto::{Event, ServerMessage, SubscriptionEndReason, SubscriptionEnded, Token};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::State;

/// What a subscription follows, for the end the engine sends it.
pub(crate) enum Kind {
    /// Ends with `subscription_ended`.
    Plain,
    /// A session stream: a revoke ends it with `session_ended`.
    Session(SessionId),
    /// A live query on this schema: it ends `access_lost` when an approved
    /// manifest no longer lets its app read the schema.
    LiveQuery { schema: String },
}

/// One open subscription: the task feeding it, how to stop it gracefully,
/// the token it was opened under, and where its end goes.
pub(crate) struct Sub {
    pub(crate) task: JoinHandle<()>,
    pub(crate) stop: Option<oneshot::Sender<()>>,
    pub(crate) owner: Option<Token>,
    pub(crate) kind: Kind,
    pub(crate) id: u64,
    pub(crate) out: mpsc::Sender<ServerMessage>,
}

impl Sub {
    /// End the subscription: a stream with an end of its own (a
    /// generation) is stopped and sends it; a session stream ended by a
    /// revoke sends `session_ended`; any other sends `subscription_ended`.
    /// One that already ended on its own sends nothing more.
    fn end(self, reason: SubscriptionEndReason) {
        if self.task.is_finished() {
            return;
        }
        if let Some(stop) = self.stop {
            if stop.send(()).is_ok() {
                return;
            }
        }
        self.task.abort();
        let event = match (self.kind, reason) {
            (Kind::Session(session), SubscriptionEndReason::Revoked) => {
                Event::SessionEnded(SessionEnded {
                    session,
                    reason: EndReason::Revoked,
                })
            }
            _ => Event::SubscriptionEnded(SubscriptionEnded { reason }),
        };
        let message = ServerMessage::Event {
            subscription: self.id,
            event,
        };
        // Called without a runtime only when the outbox is full; then wait
        // for room on one, as any other event does.
        if let Err(mpsc::error::TrySendError::Full(message)) = self.out.try_send(message) {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let out = self.out;
                runtime.spawn(async move { out.send(message).await });
            }
        }
    }
}

/// A connection's open subscriptions, by id.
pub(crate) type Subs = Mutex<HashMap<u64, Sub>>;

/// Every open connection's subscriptions; connections that are gone are
/// forgotten.
fn live_streams(state: &State) -> Vec<Arc<Subs>> {
    let mut streams = state.streams.lock().unwrap();
    streams.retain(|subs| subs.strong_count() > 0);
    streams.iter().filter_map(Weak::upgrade).collect()
}

/// End every subscription opened under a token no app holds any more, on
/// every open connection, with `revoked`.
pub(crate) fn end_revoked(state: &State) {
    let live = live_streams(state);
    let grants: HashSet<Token> = state.grants.lock().unwrap().keys().cloned().collect();
    for subs in live {
        end_where(&subs, SubscriptionEndReason::Revoked, |sub| {
            sub.owner
                .as_ref()
                .is_some_and(|owner| !grants.contains(owner))
        });
    }
}

/// End every live query of `manifest`'s app on a schema the manifest no
/// longer lets it read, with `access_lost`.
pub(crate) fn end_unreadable(state: &State, manifest: &isonomic_proto::Manifest) {
    let live = live_streams(state);
    let mine: HashSet<Token> = state
        .grants
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, grant)| grant.manifest.id == manifest.id)
        .map(|(token, _)| token.clone())
        .collect();
    let readable = |schema: &str| {
        isonomic_proto::auth::authorize_schema(Some(manifest), Some(schema), false).is_ok()
    };
    for subs in live {
        end_where(&subs, SubscriptionEndReason::AccessLost, |sub| {
            let Kind::LiveQuery { schema } = &sub.kind else {
                return false;
            };
            sub.owner.as_ref().is_some_and(|owner| mine.contains(owner)) && !readable(schema)
        });
    }
}

/// End every subscription, on every open connection, with `reason`.
pub(crate) fn end_all(state: &State, reason: SubscriptionEndReason) {
    for subs in live_streams(state) {
        end_where(&subs, reason, |_| true);
    }
}

/// End every subscription `pick` chooses, with `reason`.
pub(crate) fn end_where(subs: &Subs, reason: SubscriptionEndReason, pick: impl Fn(&Sub) -> bool) {
    let mut subs = subs.lock().unwrap();
    let ids: Vec<u64> = subs
        .iter()
        .filter(|(_, sub)| pick(sub))
        .map(|(id, _)| *id)
        .collect();
    for id in ids {
        if let Some(sub) = subs.remove(&id) {
            sub.end(reason);
        }
    }
}
