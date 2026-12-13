// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Messages that do not fit in one frame. No single message may stop the
//! connection: a reply over the limit is answered with `too_large`, and an
//! event over it is left out in the way its stream can tell (see
//! `docs/versioning.md`, "Messages over the frame limit"). Each one
//! is recorded, so tests can see what was not sent.

use std::collections::HashSet;

use isonomic_proto::frame::{self, FrameError};
use isonomic_proto::models::{ModelChunk, StopReason};
use isonomic_proto::{ErrorCode, Event, Outcome, Reply, ServerMessage, WireError, MAX_FRAME_BYTES};
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::conn::failure;

/// One message the engine did not send as it was, for assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsent {
    /// The answer to call `id` was over the limit; the call was answered
    /// with `too_large` instead.
    Reply { id: u64, bytes: usize },
    /// An event of `kind` (its wire name) on `subscription` was over the
    /// limit and was not sent.
    Event {
        subscription: u64,
        kind: &'static str,
        bytes: usize,
    },
}

/// What a connection's writer remembers between messages.
#[derive(Default)]
pub(crate) struct Writer {
    /// Streams this writer ended itself: their later events go nowhere.
    ended: HashSet<u64>,
}

impl Writer {
    /// Write one message, or what stands for it when it does not fit.
    /// `Err` only when the stream itself failed.
    pub(crate) async fn write<W>(
        &mut self,
        writer: &mut W,
        unsent: &std::sync::Mutex<Vec<Unsent>>,
        message: ServerMessage,
    ) -> std::io::Result<()>
    where
        W: AsyncWrite + Unpin,
    {
        if let ServerMessage::Event { subscription, .. } = &message {
            if self.ended.contains(subscription) {
                return Ok(());
            }
        }
        let bytes = match frame::encode(&message) {
            Ok(bytes) => bytes,
            Err(FrameError::Io(error)) => return Err(error),
            Err(error) => match self.instead(message, &error, unsent) {
                Some(instead) => frame::encode(&instead).map_err(std::io::Error::other)?,
                None => return Ok(()),
            },
        };
        writer.write_all(&bytes).await?;
        writer.flush().await
    }

    /// What to send in place of a message that could not be encoded.
    fn instead(
        &mut self,
        message: ServerMessage,
        error: &FrameError,
        unsent: &std::sync::Mutex<Vec<Unsent>>,
    ) -> Option<ServerMessage> {
        let bytes = match error {
            FrameError::TooLarge(bytes) => *bytes,
            _ => 0,
        };
        let refusal = || match error {
            FrameError::TooLarge(bytes) => WireError::new(
                ErrorCode::TooLarge,
                format!("the answer is {bytes} bytes, over the {MAX_FRAME_BYTES}-byte frame limit"),
            ),
            _ => WireError::new(ErrorCode::Internal, "the answer could not be encoded"),
        };
        match message {
            ServerMessage::Response {
                id,
                outcome: Outcome::Result(_),
            } => {
                unsent.lock().unwrap().push(Unsent::Reply { id, bytes });
                Some(failure(id, refusal()))
            }
            // An error is a code and a short message; one that does not
            // fit is answered as an internal error.
            ServerMessage::Response { id, .. } => {
                unsent.lock().unwrap().push(Unsent::Reply { id, bytes });
                let error = WireError::new(ErrorCode::Internal, "the error could not be sent");
                Some(failure(id, error))
            }
            ServerMessage::Event {
                subscription,
                event,
            } => {
                let kind = kind(&event);
                let record = Unsent::Event {
                    subscription,
                    kind,
                    bytes,
                };
                unsent.lock().unwrap().push(record);
                match event {
                    // A model stream ends with an error chunk saying why.
                    Event::ModelChunk(_) => {
                        self.ended.insert(subscription);
                        let chunk = ModelChunk {
                            stop: Some(StopReason::Error),
                            error: Some(refusal()),
                            ..ModelChunk::default()
                        };
                        Some(ServerMessage::Event {
                            subscription,
                            event: Event::ModelChunk(chunk),
                        })
                    }
                    // A durable session event is left out: the next one
                    // shows the reader a gap at its seq. Deltas are lossy
                    // by contract, and a live query's next result replaces
                    // the whole of this one.
                    _ => None,
                }
            }
            // `welcome` is a few fields and always fits.
            ServerMessage::Welcome { .. } => None,
        }
    }
}

/// Room in a frame for a response's `id` and the fields around its result.
const ENVELOPE: usize = 64;

/// One page of a list, as large as asked but no larger than one frame:
/// when `list(limit)` answers too many bytes, it is asked again for half as
/// many items, down to one. `items` counts a reply's items. The cursor the
/// shorter page answers goes on from its own last item, so nothing is
/// skipped.
pub(crate) fn paged<E>(
    limit: u32,
    items: impl Fn(&Reply) -> usize,
    mut list: impl FnMut(u32) -> Result<Reply, E>,
) -> Result<Reply, E> {
    let mut limit = limit;
    loop {
        let reply = list(limit)?;
        let count = items(&reply);
        if count <= 1 || fits(&reply) {
            return Ok(reply);
        }
        limit = (count / 2) as u32;
    }
}

/// Whether a reply fits in one frame as a response, measured without
/// building the frame.
fn fits(reply: &Reply) -> bool {
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, reply).is_ok() && counter.0 + ENVELOPE <= MAX_FRAME_BYTES
}

/// Counts bytes written to it.
struct Counter(usize);

impl std::io::Write for Counter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An event's wire name, as `event` carries it.
fn kind(event: &Event) -> &'static str {
    match event {
        Event::ServiceStatus(_) => "service_status",
        Event::ModelChunk(_) => "model_chunk",
        Event::DownloadProgress(_) => "download_progress",
        Event::AppEvent(_) => "app_event",
        Event::RowsChanged(_) => "rows_changed",
        Event::SessionEvent(_) => "session_event",
        Event::LiveDelta(_) => "live_delta",
        Event::SessionEnded(_) => "session_ended",
        Event::Connection(_) => "connection",
        Event::MemoryChanged(_) => "memory_changed",
        Event::MemoryBehind {} => "memory_behind",
        _ => "unrecognized",
    }
}
