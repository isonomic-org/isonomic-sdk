// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The one seam to the transport. Everything above it (the handshake, the
//! access list, the services) is this crate's and names no transport, so
//! the QUIC transport and the in-process network run the same code.

use std::future::Future;
use std::io;
use std::pin::Pin;

use isonomic_client::BoxedStream;
use tokio::sync::watch;

use crate::TransportKey;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One open endpoint: this device's transport key, bound while the engine
/// needs it. Dropping it closes the socket.
pub trait Transport: Send + Sync + 'static {
    /// This device's transport key.
    fn key(&self) -> TransportKey;

    /// Connect to the device holding `peer`. The transport proves the peer
    /// holds the key; nothing else is known about it yet.
    fn dial(&self, peer: TransportKey) -> BoxFuture<'_, io::Result<Box<dyn Connection>>>;

    /// The next connection another device opened. `None` once the
    /// transport is closed.
    fn accept(&self) -> BoxFuture<'_, Option<Box<dyn Connection>>>;

    /// Transport keys seen on the local network now, sorted, this device's
    /// own left out. Seen is not trusted: a key is a device of the person's
    /// only once its handshake says so.
    fn nearby(&self) -> watch::Receiver<Vec<TransportKey>>;
}

/// One connection between two transport keys.
pub trait Connection: Send + Sync + 'static {
    /// The key the transport authenticated at the other end.
    fn peer(&self) -> TransportKey;

    /// Open a stream to the other end.
    fn open(&self) -> BoxFuture<'_, io::Result<BoxedStream>>;

    /// The next stream the other end opened. `None` once the connection is
    /// closed.
    fn accept(&self) -> BoxFuture<'_, Option<BoxedStream>>;

    /// Close the connection and every stream on it.
    fn close(&self);

    /// Resolves once the connection is closed, by either end.
    fn closed(&self) -> BoxFuture<'_, ()>;
}
