// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The real transport: QUIC between two Ed25519 transport keys, dialled by
//! key, found on the local network.
//!
//! Built from nothing of the QUIC library's publisher: no relay servers,
//! no address lookup service, no router port mapping (the crate is built
//! without it). The only lookup is the local network's, under the service
//! name [`SERVICE_NAME`], and it announces the transport key and its
//! addresses only: no name, no person, no other data. One UDP socket per
//! address family; no TCP listener. Closing the transport closes the
//! socket.

use std::collections::BTreeSet;
use std::io;

use iroh::endpoint::{presets, Connection as QuicConnection};
use iroh::{Endpoint, EndpointId, RelayMode, SecretKey};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use isonomic_client::BoxedStream;
use isonomic_proto::link::ALPN;
use n0_future::StreamExt as _;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::{BoxFuture, Connection, Transport, TransportKey};

/// The name devices announce themselves under on the local network.
pub const SERVICE_NAME: &str = "isonomic-link";

/// How the transport is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuicOptions {
    /// Announce this device on the local network. On while this device
    /// allows connections; off while it only controls other hosts, which
    /// it can still find and dial.
    pub announce: bool,
}

impl Default for QuicOptions {
    fn default() -> Self {
        Self { announce: true }
    }
}

/// A bound QUIC endpoint for one transport key.
pub struct QuicTransport {
    endpoint: Endpoint,
    nearby: watch::Sender<Vec<TransportKey>>,
    watching: JoinHandle<()>,
}

fn other(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

impl QuicTransport {
    /// Bind the endpoint for the transport key whose secret is `secret`
    /// (32 bytes, kept by the engine). Must be called inside a Tokio
    /// runtime.
    pub async fn bind(secret: &[u8; 32], options: QuicOptions) -> io::Result<Self> {
        let endpoint = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::from_bytes(secret))
            .alpns(vec![ALPN.as_bytes().to_vec()])
            .relay_mode(RelayMode::Disabled)
            .clear_address_lookup()
            .bind()
            .await
            .map_err(other)?;
        let lookup = MdnsAddressLookup::builder()
            .service_name(SERVICE_NAME)
            .advertise(options.announce)
            .build(endpoint.id())
            .map_err(other)?;
        endpoint
            .address_lookup()
            .map_err(other)?
            .add(lookup.clone());
        let nearby = watch::channel(Vec::new()).0;
        let watching = tokio::spawn(watch_nearby(lookup, nearby.clone(), endpoint.id()));
        Ok(Self {
            endpoint,
            nearby,
            watching,
        })
    }

    /// The local addresses the endpoint is bound to.
    pub fn bound(&self) -> Vec<std::net::SocketAddr> {
        self.endpoint.bound_sockets()
    }

    /// Whether the endpoint lists any relay server. Always false here.
    pub fn uses_relays(&self) -> bool {
        self.endpoint.addr().relay_urls().next().is_some()
    }

    /// Close every connection and the socket.
    pub async fn close(&self) {
        self.watching.abort();
        self.endpoint.close().await;
    }
}

impl Drop for QuicTransport {
    fn drop(&mut self) {
        self.watching.abort();
    }
}

/// Keep `nearby` to the keys the local lookup has seen and not expired.
async fn watch_nearby(
    lookup: MdnsAddressLookup,
    nearby: watch::Sender<Vec<TransportKey>>,
    own: EndpointId,
) {
    let mut events = lookup.subscribe().await;
    let mut seen = BTreeSet::new();
    while let Some(event) = events.next().await {
        match event {
            DiscoveryEvent::Discovered { endpoint_info, .. } => {
                if endpoint_info.endpoint_id != own {
                    seen.insert(TransportKey(*endpoint_info.endpoint_id.as_bytes()));
                }
            }
            DiscoveryEvent::Expired { endpoint_id } => {
                seen.remove(&TransportKey(*endpoint_id.as_bytes()));
            }
            _ => continue,
        }
        let keys: Vec<TransportKey> = seen.iter().copied().collect();
        nearby.send_if_modified(|now| {
            let changed = *now != keys;
            *now = keys;
            changed
        });
    }
}

impl Transport for QuicTransport {
    fn key(&self) -> TransportKey {
        TransportKey(*self.endpoint.id().as_bytes())
    }

    fn dial(&self, peer: TransportKey) -> BoxFuture<'_, io::Result<Box<dyn Connection>>> {
        Box::pin(async move {
            let id = EndpointId::from_bytes(peer.as_bytes()).map_err(other)?;
            let conn = self.endpoint.connect(id, ALPN.as_bytes()).await;
            Ok(Box::new(Quic(conn.map_err(other)?)) as Box<dyn Connection>)
        })
    }

    fn accept(&self) -> BoxFuture<'_, Option<Box<dyn Connection>>> {
        Box::pin(async move {
            loop {
                let incoming = self.endpoint.accept().await?;
                // A failed handshake at the QUIC layer is that peer's
                // problem; wait for the next.
                let Ok(accepting) = incoming.accept() else {
                    continue;
                };
                if let Ok(conn) = accepting.await {
                    return Some(Box::new(Quic(conn)) as Box<dyn Connection>);
                }
            }
        })
    }

    fn nearby(&self) -> watch::Receiver<Vec<TransportKey>> {
        self.nearby.subscribe()
    }
}

struct Quic(QuicConnection);

impl Connection for Quic {
    fn peer(&self) -> TransportKey {
        TransportKey(*self.0.remote_id().as_bytes())
    }

    fn open(&self) -> BoxFuture<'_, io::Result<BoxedStream>> {
        Box::pin(async move {
            let (send, recv) = self.0.open_bi().await.map_err(other)?;
            Ok(Box::new(tokio::io::join(recv, send)) as BoxedStream)
        })
    }

    fn accept(&self) -> BoxFuture<'_, Option<BoxedStream>> {
        Box::pin(async move {
            let (send, recv) = self.0.accept_bi().await.ok()?;
            Some(Box::new(tokio::io::join(recv, send)) as BoxedStream)
        })
    }

    fn close(&self) {
        self.0.close(0u32.into(), b"closed");
    }

    fn closed(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            self.0.closed().await;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens real sockets, so it is outside the hermetic suite: run it
    /// with `cargo test -p isonomic-device-link -- --ignored`.
    #[tokio::test]
    #[ignore = "opens a UDP socket and announces on the local network"]
    async fn two_endpoints_find_each_other_and_carry_a_stream() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let a = QuicTransport::bind(&[1; 32], QuicOptions::default())
            .await
            .unwrap();
        let b = QuicTransport::bind(&[2; 32], QuicOptions::default())
            .await
            .unwrap();
        assert!(!a.uses_relays() && !b.uses_relays());
        let mut nearby = a.nearby();
        let found = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            nearby.wait_for(|keys| keys.contains(&b.key())),
        );
        found.await.expect("b announced in time").unwrap();
        let echo = tokio::spawn(async move {
            let conn = b.accept().await.unwrap();
            let mut stream = conn.accept().await.unwrap();
            let mut word = [0u8; 5];
            stream.read_exact(&mut word).await.unwrap();
            stream.write_all(&word).await.unwrap();
            stream.shutdown().await.unwrap();
            conn.closed().await;
        });
        let conn = a.dial(TransportKey(
            *SecretKey::from_bytes(&[2; 32]).public().as_bytes(),
        ));
        let conn = conn.await.unwrap();
        let mut stream = conn.open().await.unwrap();
        stream.write_all(b"hello").await.unwrap();
        let mut back = Vec::new();
        stream.read_to_end(&mut back).await.unwrap();
        assert_eq!(back, b"hello");
        conn.close();
        echo.await.unwrap();
    }
}
