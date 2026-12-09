// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The connection task's write path: calls from a `Client`, closes of
//! dropped streams, and the calls the task makes on its own.

use isonomic_proto::frame::{self, FrameError};
use isonomic_proto::io::write_message;
use isonomic_proto::lenient::FromServer;
use isonomic_proto::{ClientMessage, MAX_FRAME_BYTES};
use tokio::io::{AsyncWriteExt, WriteHalf};
use tokio::time::Instant;

use super::{route, Pending, Routes, Watches};
use crate::{BoxedStream, ClientError, Request};

/// How many closes go out in a row before the actor takes in what the
/// engine sent meanwhile.
pub(super) const CLOSE_BURST: usize = 32;

/// Where the actor writes a call of its own.
pub(super) struct Out<'a> {
    pub(super) connection: u64,
    pub(super) next_id: &'a mut u64,
    pub(super) writer: &'a mut WriteHalf<BoxedStream>,
}

/// Route one message from the engine, and make the call it needs, if any.
/// `false` when the connection failed.
pub(super) async fn deliver(
    message: FromServer,
    size: usize,
    out: &mut Out<'_>,
    routes: &mut Routes,
    watches: &Watches,
) -> bool {
    let Some((token, call)) = route(message, size, out.connection, routes, watches) else {
        return true;
    };
    // Its answer finds no pending call and is dropped.
    let message = ClientMessage::Request {
        id: *out.next_id,
        token,
        call,
    };
    *out.next_id += 1;
    write_message(out.writer, &message).await.is_ok()
}

/// Write one request and record it as pending. `false` when the
/// connection failed and must be dropped.
pub(super) async fn write(
    request: Request,
    connection: u64,
    next_id: &mut u64,
    writer: &mut WriteHalf<BoxedStream>,
    routes: &mut Routes,
) -> bool {
    let Request {
        token,
        call,
        reply,
        events,
        connection: only,
        timeout,
    } = request;
    if only.is_some_and(|only| only != connection) {
        // About a subscription of an earlier connection,
        // which ended with it. Its id may now be another's.
        let _ = reply.send(Err(ClientError::Disconnected));
        return true;
    }
    let id = *next_id;
    *next_id += 1;
    // Kept only when the reply may open a subscription.
    let kept = events.as_ref().and(token.clone());
    let message = ClientMessage::Request { id, token, call };
    let frame = match frame::encode(&message) {
        Ok(frame) => frame,
        // A value with no JSON form: this call fails alone.
        Err(FrameError::Json(_)) => {
            let _ = reply.send(Err(ClientError::Unencodable));
            return true;
        }
        // Over the frame limit: nothing is written, so the connection is
        // unharmed and this call fails alone.
        Err(FrameError::TooLarge(bytes)) => {
            let limit = MAX_FRAME_BYTES;
            let _ = reply.send(Err(ClientError::TooLarge { bytes, limit }));
            return true;
        }
        Err(FrameError::Io(_)) => {
            let _ = reply.send(Err(ClientError::Disconnected));
            return false;
        }
    };
    let written = async {
        writer.write_all(&frame).await?;
        writer.flush().await
    };
    if written.await.is_err() {
        let _ = reply.send(Err(ClientError::Disconnected));
        return false;
    }
    let deadline = timeout.map(|timeout| Instant::now() + timeout);
    if let Some(deadline) = deadline {
        routes.deadlines.insert((deadline, id));
    }
    let pending = Pending {
        reply: Some(reply),
        events,
        token: kept,
        deadline,
        timeout: timeout.unwrap_or_default(),
    };
    routes.pending.insert(id, pending);
    true
}
