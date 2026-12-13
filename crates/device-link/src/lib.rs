// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The device link: encrypted connections between one person's engines.
//!
//! Two computers of one person, on one local network, find each other and
//! connect. The link carries Isonomic's own protocols only: it is not a
//! private network, has no address range, and reaches no port but its own.
//!
//! Layers, top to bottom:
//!
//! - **Services** ([`Service`]): each stream after the handshake names one.
//!   `wire` carries the engine wire with the caller set to
//!   [`Caller::Remote`](isonomic_proto::auth::Caller::Remote); `roster`
//!   carries device records and key-log entries. Any other name closes the
//!   stream.
//! - **Access** ([`Access`]): each host keeps, per device key, the roles it
//!   gives that device. Being a member grants nothing.
//! - **Membership** ([`Membership`]): the `net.hello` exchange of
//!   [`isonomic_proto::link`], with a device record checked against the
//!   person's key log by the identity library. A stranger is refused before
//!   any service and told nothing about the host.
//! - **Connection** ([`Transport`], [`Connection`]): QUIC between two
//!   transport keys, dialled by key ([`quic::QuicTransport`]), or an
//!   in-process network for tests ([`fake::FakeNetwork`]).
//! - **Discovery**: the local network only, announcing the transport key
//!   and nothing else, and only while the transport is open.
//!
//! Nothing here contacts a server: no relay, no address lookup service, no
//! router port mapping. The transport is open only while the engine
//! allows connections or controls another host; dropping it closes the
//! socket. The engine owns that switch, the access list and the key log;
//! this crate holds no key but the transport key it is given.

pub mod fake;
mod handshake;
mod key;
mod membership;
mod node;
#[cfg(feature = "quic")]
pub mod quic;
mod streams;
mod transport;

pub use handshake::LinkError;
pub use isonomic_proto::link::{RefuseCode, Service, ALPN, LINK_VERSIONS};
pub use isonomic_proto::remote::Role;
pub use key::{KeyError, TransportKey};
pub use membership::{Access, Membership, OwnHello, TipOrder};
pub use node::{Incoming, Link, Node};
pub use streams::ServiceStream;
pub use transport::{BoxFuture, Connection, Transport};

use std::time::Duration;

/// Limits a node holds every connection to. Targets, not measurements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Devices connected at once, both ways together.
    pub devices: usize,
    /// Streams open at once on one connection, `wire` and `roster`
    /// together.
    pub streams: usize,
    /// How long a side waits for each handshake frame.
    pub handshake: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            devices: 8,
            streams: 16,
            handshake: Duration::from_secs(10),
        }
    }
}
