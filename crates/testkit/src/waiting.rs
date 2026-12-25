// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Calls the test engine answers later: the reply goes out from a task of
//! its own once a watched value is ready, so the connection keeps serving
//! other calls meanwhile.

use isonomic_proto::{Reply, ServerMessage, WireError};
use tokio::sync::{mpsc, watch};

use crate::conn::{failure, result};

/// A call's outcome as the message that answers it.
pub(crate) fn respond(id: u64, outcome: Result<Reply, WireError>) -> ServerMessage {
    match outcome {
        Ok(reply) => result(id, reply),
        Err(error) => failure(id, error),
    }
}

/// Answer call `id` once `ready` holds for the watched value: `reply`
/// gets the value then, or `None` if its sender went. If the connection
/// closes first, `dropped` runs instead and nothing is sent.
pub(crate) fn reply_when<T, R, D>(
    out: mpsc::Sender<ServerMessage>,
    id: u64,
    mut watched: watch::Receiver<T>,
    ready: impl Fn(&T) -> bool + Send + Sync + 'static,
    reply: R,
    dropped: D,
) where
    T: Clone + Send + Sync + 'static,
    R: FnOnce(Option<T>) -> Result<Reply, WireError> + Send + 'static,
    D: FnOnce() + Send + 'static,
{
    tokio::spawn(async move {
        let seen = tokio::select! {
            seen = watched.wait_for(|value| ready(value)) => seen.ok().map(|v| v.clone()),
            () = out.closed() => return dropped(),
        };
        // Best effort: the connection may still close between this check
        // and the reply.
        if out.is_closed() {
            return dropped();
        }
        let _ = out.send(respond(id, reply(seen))).await;
    });
}
