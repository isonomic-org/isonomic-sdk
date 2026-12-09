// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bounded queue between the connection task and one subscription.
//!
//! The task never waits for a reader. Each subscription's queue holds at
//! most [`MAX_QUEUED`] events and [`MAX_QUEUED_BYTES`] of their frames (one
//! event always fits, whatever its size). When a new event does not fit:
//!
//! - a newer `rows_changed`, or any download progress, replaces the queued
//!   ones of its kind that are not final: only the newest matters;
//! - a `live_delta` is dropped: deltas are lossy, and the durable event
//!   that follows them is the truth;
//! - any other event first makes room by dropping what may be dropped (the
//!   queued deltas, rows and progress that is not final);
//! - a stream's last event (a model's `stop` chunk, a download's outcome,
//!   `session_ended`) is then kept even over the bound, so a finished
//!   stream is never reported as overflowed;
//! - any other event that still does not fit overflows the queue: what it
//!   holds is still read, then it ends, and the subscription is closed on
//!   the engine.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use isonomic_proto::agents::Seq;
use isonomic_proto::Event;
use tokio::sync::Notify;

/// The most events one subscription holds unread.
pub const MAX_QUEUED: usize = 4096;
/// The most bytes of frames one subscription holds unread.
pub const MAX_QUEUED_BYTES: usize = 4 << 20;

/// Why a queue stopped taking events though its reader is still there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Overflow {
    /// The first session event that was not kept, when one was.
    pub(crate) first_lost: Option<Seq>,
}

#[derive(Default)]
struct Inner {
    items: VecDeque<(Event, usize)>,
    bytes: usize,
    /// No more events will come: the sender is gone.
    ended: bool,
    overflow: Option<Overflow>,
    /// The reader is gone, or has taken over closing the subscription.
    released: bool,
}

impl Inner {
    fn fits(&self, size: usize) -> bool {
        self.items.is_empty()
            || (self.items.len() < MAX_QUEUED && self.bytes + size <= MAX_QUEUED_BYTES)
    }

    fn retain(&mut self, keep: impl Fn(&Event) -> bool) {
        let mut bytes = 0;
        self.items.retain(|(event, size)| {
            let kept = keep(event);
            bytes += if kept { *size } else { 0 };
            kept
        });
        self.bytes = bytes;
    }
}

struct Shared {
    inner: Mutex<Inner>,
    /// Woken on every push and when the sender goes. One reader only, so a
    /// stored permit cannot be lost.
    ready: Notify,
}

/// What became of a pushed event.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pushed {
    /// Queued, merged or (a delta) dropped: the subscription goes on.
    Kept,
    /// The reader is gone: stop routing to it. Its stream closes it.
    Gone,
    /// The queue just overflowed: stop routing to it and close it.
    Overflowed,
}

/// Only the newest of these matters, so a newer one replaces them.
fn superseded_by(new: &Event) -> Option<fn(&Event) -> bool> {
    match new {
        Event::RowsChanged(_) => Some(|e| matches!(e, Event::RowsChanged(_))),
        Event::DownloadProgress(_) => Some(progress),
        _ => None,
    }
}

/// Download progress that is not the last.
fn progress(event: &Event) -> bool {
    matches!(event, Event::DownloadProgress(p) if p.outcome.is_none())
}

/// What may go to make room for an event that must be kept.
fn droppable(event: &Event) -> bool {
    matches!(event, Event::LiveDelta(_) | Event::RowsChanged(_)) || progress(event)
}

pub(crate) struct Sender(Arc<Shared>);

impl Sender {
    /// Queue `event`, whose frame was `size` bytes, never waiting.
    pub(crate) fn push(&self, event: Event, size: usize) -> Pushed {
        let mut inner = self.0.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.released {
            return Pushed::Gone;
        }
        if inner.overflow.is_some() {
            return Pushed::Overflowed;
        }
        if !inner.fits(size) {
            if let Some(old) = superseded_by(&event) {
                inner.retain(|e| !old(e));
            } else if matches!(event, Event::LiveDelta(_)) {
                return Pushed::Kept;
            } else {
                inner.retain(|e| !droppable(e));
            }
        }
        // Nothing comes after a stream's last event: it may go one over.
        if !inner.fits(size) && !event.is_final() {
            let first_lost = match &event {
                Event::SessionEvent(e) => Some(e.seq),
                _ => None,
            };
            inner.overflow = Some(Overflow { first_lost });
            drop(inner);
            self.0.ready.notify_one();
            return Pushed::Overflowed;
        }
        inner.bytes += size;
        inner.items.push_back((event, size));
        drop(inner);
        self.0.ready.notify_one();
        Pushed::Kept
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        let mut inner = self.0.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.ended = true;
        drop(inner);
        self.0.ready.notify_one();
    }
}

pub(crate) struct Receiver(Arc<Shared>);

impl Receiver {
    /// The next event; `None` once the sender is gone or the queue
    /// overflowed, and everything it held was read.
    pub(crate) async fn recv(&mut self) -> Option<Event> {
        loop {
            {
                let mut inner = self.0.inner.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((event, size)) = inner.items.pop_front() {
                    inner.bytes -= size;
                    // Give back what a burst took once it is mostly read.
                    let (len, capacity) = (inner.items.len(), inner.items.capacity());
                    if capacity > 256 && len < capacity / 4 {
                        inner.items.shrink_to(len * 2);
                    }
                    return Some(event);
                }
                if inner.ended || inner.overflow.is_some() {
                    return None;
                }
            }
            self.0.ready.notified().await;
        }
    }

    pub(crate) fn overflow(&self) -> Option<Overflow> {
        self.0
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .overflow
    }

    /// Events and frame bytes waiting unread.
    pub(crate) fn queued(&self) -> (usize, usize) {
        let inner = self.0.inner.lock().unwrap_or_else(|e| e.into_inner());
        (inner.items.len(), inner.bytes)
    }

    /// Stop taking events, before the stream closes its subscription.
    /// `false` when the queue overflowed and it was closed already, so the
    /// stream must not close it again.
    pub(crate) fn release(&self) -> bool {
        let mut inner = self.0.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.released = true;
        inner.overflow.is_none()
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.release();
    }
}

impl std::fmt::Debug for Receiver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (events, bytes) = self.queued();
        write!(f, "Queue({events} events, {bytes} bytes)")
    }
}

pub(crate) fn queue() -> (Sender, Receiver) {
    let shared = Arc::new(Shared {
        inner: Mutex::new(Inner::default()),
        ready: Notify::new(),
    });
    (Sender(Arc::clone(&shared)), Receiver(shared))
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
