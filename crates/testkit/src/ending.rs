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
    /// A session stream: it ends with `session_ended` for a reason
    /// sessions have.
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
    /// Where to wait for room in a full outbox, so the end is never lost.
    pub(crate) runtime: tokio::runtime::Handle,
    /// A remote model's stream: the person's switch ends it.
    pub(crate) remote: bool,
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
        // A shutdown ends a session stream with the general end: a client
        // from before these reasons skips it and resumes from `last_seq()`
        // after the connection drops, where `session_ended` would read to
        // it as the session being gone.
        let session_reason = match reason {
            SubscriptionEndReason::Revoked => Some(EndReason::Revoked),
            SubscriptionEndReason::AccessLost => Some(EndReason::AccessLost),
            _ => None,
        };
        let event = match (self.kind, session_reason) {
            (Kind::Session(session), Some(reason)) => {
                Event::SessionEnded(SessionEnded { session, reason })
            }
            _ => Event::SubscriptionEnded(SubscriptionEnded::new(reason)),
        };
        let message = ServerMessage::Event {
            subscription: self.id,
            event,
        };
        // The end is the last event, so it may wait for room behind the
        // events already queued; nothing comes after it.
        if let Err(mpsc::error::TrySendError::Full(message)) = self.out.try_send(message) {
            let out = self.out;
            self.runtime.spawn(async move { out.send(message).await });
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

/// End every remote model's stream, on every open connection: each is a
/// generation, so it ends with its last chunk, `stop: cancelled`.
pub(crate) fn end_remote(state: &State) {
    for subs in live_streams(state) {
        end_where(&subs, SubscriptionEndReason::Other, |sub| sub.remote);
    }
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
/// longer lets it read (a listed schema dropped, an own schema no longer
/// declared, or the `sql` capability gone), with `access_lost`.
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
    for subs in live {
        end_where(&subs, SubscriptionEndReason::AccessLost, |sub| {
            let Kind::LiveQuery { schema } = &sub.kind else {
                return false;
            };
            sub.owner.as_ref().is_some_and(|owner| mine.contains(owner))
                && !readable(manifest, schema)
        });
    }
}

/// Whether `manifest` lets its app read `schema`. The `sql` capability
/// first: without it no schema is readable, its own included, as every
/// `sql` call is refused.
fn readable(manifest: &isonomic_proto::Manifest, schema: &str) -> bool {
    manifest.capabilities.sql.is_some()
        && isonomic_proto::auth::authorize_schema(Some(manifest), Some(schema), false).is_ok()
}

/// A subscription just tracked, whose reply went out before it was.
pub(crate) struct SubOpened<'a> {
    pub(crate) subscription: u64,
    pub(crate) owner: Option<&'a Token>,
    /// The schema, for a live query.
    pub(crate) schema: Option<&'a str>,
    /// How many times every subscription had been ended when its id was
    /// reserved.
    pub(crate) ends: Option<u64>,
}

/// End a subscription that an end may have missed while its reply was
/// sent: its token revoked, its schema no longer readable, or every
/// subscription ended. Each end looks only after it changed what is
/// checked here, so between the two nothing is missed.
pub(crate) fn recheck(state: &State, subs: &Subs, open: SubOpened<'_>) {
    let this = |sub: &Sub| sub.id == open.subscription;
    if let Some(token) = open.owner {
        let grants = state.grants.lock().unwrap();
        let reason = match grants.get(token) {
            None => Some(SubscriptionEndReason::Revoked),
            Some(grant) => open
                .schema
                .filter(|schema| !readable(&grant.manifest, schema))
                .map(|_| SubscriptionEndReason::AccessLost),
        };
        drop(grants);
        if let Some(reason) = reason {
            return end_where(subs, reason, this);
        }
    }
    let (ends, reason) = *state.ended_all.lock().unwrap();
    if let (true, Some(reason)) = (open.ends.is_some_and(|seen| seen != ends), reason) {
        end_where(subs, reason, this);
    }
}

/// End every subscription, on every open connection, with `reason`.
pub(crate) fn end_all(state: &State, reason: SubscriptionEndReason) {
    {
        let mut ended = state.ended_all.lock().unwrap();
        ended.0 += 1;
        ended.1 = Some(reason);
    }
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

impl crate::TestEngine {
    /// Withdraw every token, like an engine that lost its grants. Calls
    /// under them answer `unknown_token` from then on, and every stream
    /// they opened ends: a generation with its `cancelled` chunk, a session
    /// stream with `session_ended` (`revoked`), any other with
    /// `subscription_ended` (`revoked`).
    pub fn revoke_all(&self) {
        self.state.grants.lock().unwrap().clear();
        end_revoked(&self.state);
    }

    /// End every open subscription, the shell's too, with
    /// `subscription_ended` and `reason`, as an engine does before it shuts
    /// down (`EngineShutdown`); follow with `go_offline` for the exit. A
    /// generation ends with its `cancelled` chunk instead.
    pub fn end_subscriptions(&self, reason: isonomic_proto::SubscriptionEndReason) {
        end_all(&self.state, reason);
    }
}
