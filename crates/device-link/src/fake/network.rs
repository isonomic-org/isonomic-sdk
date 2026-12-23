// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Transports joined in memory. A connection is a pair of inboxes of
//! in-memory streams; closing it ends every stream on it at once.

use std::collections::BTreeMap;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};

use isonomic_client::BoxedStream;
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};
use tokio::sync::{mpsc, watch, Mutex as AsyncMutex};

use crate::{BoxFuture, Connection, Transport, TransportKey};

/// Bytes an in-memory stream holds before its writer waits.
const STREAM_BUFFER: usize = 256 * 1024;

/// Where each joined transport takes its incoming connections.
type Inboxes = BTreeMap<TransportKey, mpsc::Sender<Box<dyn Connection>>>;

/// One in-process network. Cheap to clone.
#[derive(Clone, Default)]
pub struct FakeNetwork {
    joined: Arc<Mutex<Inboxes>>,
    nearby: Arc<watch::Sender<Vec<TransportKey>>>,
}

impl FakeNetwork {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open a transport for `key` on this network. Dropping it leaves.
    pub fn join(&self, key: TransportKey) -> Arc<FakeTransport> {
        let (tx, rx) = mpsc::channel(16);
        self.joined.lock().unwrap().insert(key, tx);
        self.announce();
        Arc::new(FakeTransport {
            key,
            network: self.clone(),
            incoming: AsyncMutex::new(rx),
        })
    }

    fn announce(&self) {
        let keys: Vec<TransportKey> = self.joined.lock().unwrap().keys().copied().collect();
        self.nearby.send_replace(keys);
    }
}

/// One device's transport on a [`FakeNetwork`].
pub struct FakeTransport {
    key: TransportKey,
    network: FakeNetwork,
    incoming: AsyncMutex<mpsc::Receiver<Box<dyn Connection>>>,
}

impl Drop for FakeTransport {
    fn drop(&mut self) {
        self.network.joined.lock().unwrap().remove(&self.key);
        self.network.announce();
    }
}

impl Transport for FakeTransport {
    fn key(&self) -> TransportKey {
        self.key
    }

    fn dial(&self, peer: TransportKey) -> BoxFuture<'_, io::Result<Box<dyn Connection>>> {
        Box::pin(async move {
            let inbox = self.network.joined.lock().unwrap().get(&peer).cloned();
            let refused = || io::Error::new(io::ErrorKind::ConnectionRefused, "no such device");
            let inbox = inbox.ok_or_else(refused)?;
            let (ours, theirs) = FakeConnection::pair(self.key, peer);
            inbox.send(Box::new(theirs)).await.map_err(|_| refused())?;
            Ok(Box::new(ours) as Box<dyn Connection>)
        })
    }

    fn accept(&self) -> BoxFuture<'_, Option<Box<dyn Connection>>> {
        Box::pin(async move { self.incoming.lock().await.recv().await })
    }

    fn nearby(&self) -> watch::Receiver<Vec<TransportKey>> {
        let own = self.key;
        let (tx, rx) = watch::channel(Vec::new());
        let mut all = self.network.nearby.subscribe();
        tokio::spawn(async move {
            loop {
                let others: Vec<TransportKey> = all
                    .borrow_and_update()
                    .iter()
                    .copied()
                    .filter(|k| *k != own)
                    .collect();
                tx.send_if_modified(|now| {
                    let changed = *now != others;
                    *now = others;
                    changed
                });
                tokio::select! {
                    changed = all.changed() => if changed.is_err() { return },
                    _ = tx.closed() => return,
                }
            }
        });
        rx
    }
}

/// Shared by both ends of one connection.
#[derive(Default)]
struct Shutter {
    closed: AtomicBool,
    /// The wakers of every stream on the connection, to wake on close.
    streams: Mutex<Vec<Weak<Wakers>>>,
    done: watch::Sender<bool>,
}

/// The last task that read and wrote one stream.
#[derive(Default)]
struct Wakers {
    read: Mutex<Option<Waker>>,
    write: Mutex<Option<Waker>>,
}

impl Shutter {
    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        for wakers in self.streams.lock().unwrap().drain(..) {
            if let Some(wakers) = wakers.upgrade() {
                let read = wakers.read.lock().unwrap().take();
                let write = wakers.write.lock().unwrap().take();
                read.into_iter().chain(write).for_each(Waker::wake);
            }
        }
        self.done.send_replace(true);
    }

    fn watch(&self) -> Arc<Wakers> {
        let wakers = Arc::new(Wakers::default());
        let mut streams = self.streams.lock().unwrap();
        streams.retain(|w| w.strong_count() > 0);
        streams.push(Arc::downgrade(&wakers));
        wakers
    }

    /// Closed, or else `slot` holds this task's waker for the close.
    fn is_closed(&self, slot: &Mutex<Option<Waker>>, cx: &mut Context<'_>) -> bool {
        if self.closed.load(Ordering::SeqCst) {
            return true;
        }
        *slot.lock().unwrap() = Some(cx.waker().clone());
        self.closed.load(Ordering::SeqCst)
    }
}

struct FakeConnection {
    peer: TransportKey,
    shutter: Arc<Shutter>,
    outbox: mpsc::Sender<DuplexStream>,
    inbox: AsyncMutex<mpsc::Receiver<DuplexStream>>,
}

impl FakeConnection {
    fn pair(a: TransportKey, b: TransportKey) -> (Self, Self) {
        let shutter = Arc::new(Shutter::default());
        let (to_b, from_a) = mpsc::channel(64);
        let (to_a, from_b) = mpsc::channel(64);
        let at_a = Self {
            peer: b,
            shutter: Arc::clone(&shutter),
            outbox: to_b,
            inbox: AsyncMutex::new(from_b),
        };
        let at_b = Self {
            peer: a,
            shutter,
            outbox: to_a,
            inbox: AsyncMutex::new(from_a),
        };
        (at_a, at_b)
    }

    fn stream(&self, inner: DuplexStream) -> BoxedStream {
        Box::new(FakeStream {
            inner,
            wakers: self.shutter.watch(),
            shutter: Arc::clone(&self.shutter),
        })
    }
}

impl Connection for FakeConnection {
    fn peer(&self) -> TransportKey {
        self.peer
    }

    fn open(&self) -> BoxFuture<'_, io::Result<BoxedStream>> {
        Box::pin(async move {
            if self.shutter.closed.load(Ordering::SeqCst) {
                return Err(io::Error::from(io::ErrorKind::NotConnected));
            }
            let (ours, theirs) = tokio::io::duplex(STREAM_BUFFER);
            let sent = self.outbox.send(theirs).await;
            sent.map_err(|_| io::Error::from(io::ErrorKind::NotConnected))?;
            Ok(self.stream(ours))
        })
    }

    fn accept(&self) -> BoxFuture<'_, Option<BoxedStream>> {
        Box::pin(async move {
            let mut done = self.shutter.done.subscribe();
            let mut inbox = self.inbox.lock().await;
            tokio::select! {
                _ = done.wait_for(|closed| *closed) => None,
                stream = inbox.recv() => stream.map(|s| self.stream(s)),
            }
        })
    }

    fn close(&self) {
        self.shutter.close();
    }

    fn closed(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let mut done = self.shutter.done.subscribe();
            let _ = done.wait_for(|closed| *closed).await;
        })
    }
}

/// An in-memory stream that ends when its connection closes.
struct FakeStream {
    inner: DuplexStream,
    wakers: Arc<Wakers>,
    shutter: Arc<Shutter>,
}

impl AsyncRead for FakeStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.shutter.is_closed(&self.wakers.read, cx) {
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for FakeStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.shutter.is_closed(&self.wakers.write, cx) {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
