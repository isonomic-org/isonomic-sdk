// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Calls the test engine answers later: the reply goes out from a task of
//! its own once a watched value is ready, so the connection keeps serving
//! other calls meanwhile.

use isonomic_proto::{Reply, ServerMessage, WireError};
use tokio::sync::{mpsc, watch};

use crate::conn::respond;

/// Answer call `id` once `ready` finds what it waits for in the watched
/// value: `reply` gets it then, or `None` if the sender went. A
/// connection that closes first gets no reply.
pub(crate) fn reply_when<T, V, R>(
    out: mpsc::Sender<ServerMessage>,
    id: u64,
    watched: watch::Receiver<T>,
    ready: impl FnMut(&T) -> Option<V> + Send + 'static,
    reply: R,
) where
    T: Send + Sync + 'static,
    V: Send + 'static,
    R: FnOnce(Option<V>) -> Result<Reply, WireError> + Send + 'static,
{
    reply_when_or(out, id, watched, ready, reply, || {});
}

/// [`reply_when`], and `dropped` runs if the connection closes first.
pub(crate) fn reply_when_or<T, V, R, D>(
    out: mpsc::Sender<ServerMessage>,
    id: u64,
    mut watched: watch::Receiver<T>,
    mut ready: impl FnMut(&T) -> Option<V> + Send + 'static,
    reply: R,
    dropped: D,
) where
    T: Send + Sync + 'static,
    V: Send + 'static,
    R: FnOnce(Option<V>) -> Result<Reply, WireError> + Send + 'static,
    D: FnOnce() + Send + 'static,
{
    tokio::spawn(async move {
        let mut found = None;
        tokio::select! {
            _ = watched.wait_for(|value| {
                found = ready(value);
                found.is_some()
            }) => {}
            () = out.closed() => return dropped(),
        }
        // Best effort: the connection may still close between this check
        // and the reply.
        if out.is_closed() {
            return dropped();
        }
        let _ = out.send(respond(id, reply(found))).await;
    });
}
