// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A node: one transport, the handshake on every connection, the services
//! on every stream after it, and the limits.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use isonomic_client::{BoxedStream, Connector};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::link::{LinkFrame, Service};
use isonomic_proto::remote::Role;
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, watch, Semaphore};

use crate::handshake::{self, LinkError};
use crate::streams::{ServiceStream, Slot};
use crate::{Access, Connection, Limits, Membership, Transport, TransportKey};

/// Connections whose handshake passed, by an id of their own, with the
/// device each came from.
type Live = HashMap<u64, (String, Arc<dyn Connection>)>;

/// This engine's end of the device link. Cheap to clone.
#[derive(Clone)]
pub struct Node {
    inner: Arc<Inner>,
}

struct Inner {
    transport: Arc<dyn Transport>,
    membership: Arc<dyn Membership>,
    access: Arc<dyn Access>,
    limits: Limits,
    live: Mutex<Live>,
    /// Handshakes running now, each holding a place under the device limit
    /// until it registers or fails.
    pending: Arc<AtomicUsize>,
    next: AtomicU64,
    /// The devices connected now, sorted, for the engine to show.
    connected: watch::Sender<Vec<String>>,
}

impl Node {
    pub fn new(
        transport: Arc<dyn Transport>,
        membership: Arc<dyn Membership>,
        access: Arc<dyn Access>,
    ) -> Self {
        Self::with_limits(transport, membership, access, Limits::default())
    }

    pub fn with_limits(
        transport: Arc<dyn Transport>,
        membership: Arc<dyn Membership>,
        access: Arc<dyn Access>,
        limits: Limits,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                transport,
                membership,
                access,
                limits,
                live: Mutex::new(HashMap::new()),
                pending: Arc::new(AtomicUsize::new(0)),
                next: AtomicU64::new(1),
                connected: watch::channel(Vec::new()).0,
            }),
        }
    }

    /// This device's transport key.
    pub fn key(&self) -> TransportKey {
        self.inner.transport.key()
    }

    /// Transport keys seen on the local network. Not yet trusted.
    pub fn nearby(&self) -> watch::Receiver<Vec<TransportKey>> {
        self.inner.transport.nearby()
    }

    /// The device key fingerprints connected now, either way, sorted and
    /// listed once each.
    pub fn connected(&self) -> watch::Receiver<Vec<String>> {
        self.inner.connected.subscribe()
    }

    /// Close every connection of `device` at once: it was removed from the
    /// key log, or this host revoked its access.
    pub fn disconnect(&self, device: &str) {
        let gone: Vec<Arc<dyn Connection>> = {
            let mut live = self.inner.live.lock().unwrap();
            let ids: Vec<u64> = (live.iter())
                .filter(|(_, (d, _))| d == device)
                .map(|(id, _)| *id)
                .collect();
            ids.iter()
                .filter_map(|id| live.remove(id))
                .map(|(_, c)| c)
                .collect()
        };
        for conn in gone {
            conn.close();
        }
        self.inner.publish();
    }

    /// Dial the device holding `peer` and run the handshake as the caller.
    pub async fn connect(&self, peer: TransportKey) -> Result<Link, LinkError> {
        let Some(_place) = self.inner.reserve() else {
            return Err(LinkError::Unavailable("at the limit of connected devices"));
        };
        let conn: Arc<dyn Connection> = self.inner.transport.dial(peer).await?.into();
        let mut first = conn.open().await?;
        let wait = self.inner.limits.handshake;
        let membership = self.inner.membership.as_ref();
        match handshake::call(&mut first, &conn.peer(), membership, wait).await {
            Ok(outcome) => Ok(self.inner.register(conn, outcome, false)),
            Err(error) => {
                if matches!(error, LinkError::Rejected(_)) {
                    linger(conn.as_ref()).await;
                }
                conn.close();
                Err(error)
            }
        }
    }

    /// The next connection another device opened, before its handshake.
    /// `None` once the transport is closed.
    pub async fn accept(&self) -> Option<Incoming> {
        let conn = self.inner.transport.accept().await?;
        Some(Incoming {
            conn: conn.into(),
            node: self.clone(),
        })
    }
}

impl Inner {
    /// A place under the device limit for one handshake, or `None` when
    /// the connections registered and the handshakes running fill it. The
    /// count is taken under the lock `register` inserts under, so
    /// handshakes that run at once never go over the limit.
    fn reserve(&self) -> Option<Slot> {
        let live = self.live.lock().unwrap();
        let room = self.limits.devices.saturating_sub(live.len());
        Slot::take(&self.pending, room)
    }

    fn publish(&self) {
        let mut devices: Vec<String> = (self.live.lock().unwrap().values())
            .map(|(d, _)| d.clone())
            .collect();
        devices.sort();
        devices.dedup();
        self.connected.send_if_modified(|now| {
            let changed = *now != devices;
            *now = devices;
            changed
        });
    }

    /// Keep a connection whose handshake passed until it closes.
    fn register(
        self: &Arc<Self>,
        conn: Arc<dyn Connection>,
        outcome: handshake::Outcome,
        acceptor: bool,
    ) -> Link {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let may_open = (outcome.roles.clone(), acceptor);
        let open = Arc::new(AtomicUsize::new(0));
        let incoming = incoming(Arc::clone(&conn), may_open, Arc::clone(&open), self.limits);
        let entry = (outcome.device.clone(), Arc::clone(&conn));
        self.live.lock().unwrap().insert(id, entry);
        self.publish();
        let inner = Arc::downgrade(self);
        let watched = Arc::clone(&conn);
        tokio::spawn(async move {
            watched.closed().await;
            if let Some(inner) = inner.upgrade() {
                inner.live.lock().unwrap().remove(&id);
                inner.publish();
            }
        });
        Link {
            inner: Arc::new(LinkInner {
                conn,
                device: outcome.device,
                roles: outcome.roles,
                version: outcome.version,
                acceptor,
                open,
                incoming: tokio::sync::Mutex::new(incoming),
                limits: self.limits,
            }),
        }
    }
}

/// May the other device open `service` here? `wire` only toward the host,
/// and only for a device it gives a role; `roster` for any member.
fn may_open((roles, acceptor): &(Vec<Role>, bool), service: Service) -> bool {
    match service {
        Service::Wire => *acceptor && !roles.is_empty(),
        Service::Roster => true,
        _ => false,
    }
}

/// Accept the other device's streams until the connection closes. Each
/// stream's `net.open` is read on a task of its own, so a stream that
/// stays silent holds up no other; at most `limits.streams` are read at
/// once, and a stream past that is closed.
fn incoming(
    conn: Arc<dyn Connection>,
    allowed: (Vec<Role>, bool),
    open: Arc<AtomicUsize>,
    limits: Limits,
) -> mpsc::Receiver<(Service, ServiceStream)> {
    let width = limits.streams.max(1);
    let (sender, receiver) = mpsc::channel(width);
    let reading = Arc::new(Semaphore::new(width));
    let allowed = Arc::new(allowed);
    tokio::spawn(async move {
        while let Some(mut stream) = conn.accept().await {
            let Ok(permit) = Arc::clone(&reading).try_acquire_owned() else {
                continue;
            };
            let (sender, allowed, open) = (sender.clone(), allowed.clone(), open.clone());
            tokio::spawn(async move {
                let _permit = permit;
                let read = tokio::time::timeout(limits.handshake, read_frame(&mut stream));
                let service = match read.await {
                    Ok(Ok(Some(body))) => match serde_json::from_slice(&body) {
                        Ok(LinkFrame::Open { service }) => service,
                        _ => return,
                    },
                    _ => return,
                };
                if !may_open(&allowed, service) {
                    return;
                }
                if let Some(slot) = Slot::take(&open, limits.streams) {
                    let _ = sender
                        .send((service, ServiceStream::new(stream, slot)))
                        .await;
                }
            });
        }
    });
    receiver
}

/// How long a side that refused waits for the other to read the refusal
/// and close, before closing itself.
const LINGER: std::time::Duration = std::time::Duration::from_secs(1);

async fn linger(conn: &dyn Connection) {
    let _ = tokio::time::timeout(LINGER, conn.closed()).await;
}

/// A connection another device opened, before its handshake.
pub struct Incoming {
    conn: Arc<dyn Connection>,
    node: Node,
}

impl Incoming {
    /// The transport key that dialled. Not yet trusted.
    pub fn peer(&self) -> TransportKey {
        self.conn.peer()
    }

    /// Run the handshake as the acceptor. A refused device is told only the
    /// code, and the connection is closed.
    pub async fn handshake(self) -> Result<Link, LinkError> {
        let inner = &self.node.inner;
        let wait = inner.limits.handshake;
        let first = tokio::time::timeout(wait, self.conn.accept()).await;
        let Ok(Some(mut first)) = first else {
            self.conn.close();
            return Err(LinkError::Timeout);
        };
        let (membership, access) = (inner.membership.as_ref(), inner.access.as_ref());
        let place = inner.reserve();
        let full = place.is_none();
        let peer = self.conn.peer();
        match handshake::answer(&mut first, &peer, membership, access, full, wait).await {
            Ok(outcome) => Ok(inner.register(self.conn, outcome, true)),
            Err(error) => {
                // Closing a connection drops what it has not sent: give the
                // refusal a moment to arrive.
                let _ = first.shutdown().await;
                if matches!(error, LinkError::Rejected(_)) {
                    linger(self.conn.as_ref()).await;
                }
                self.conn.close();
                Err(error)
            }
        }
    }
}

/// One connection whose handshake passed. Cheap to clone; dropping the
/// last clone closes the connection.
#[derive(Clone)]
pub struct Link {
    inner: Arc<LinkInner>,
}

struct LinkInner {
    conn: Arc<dyn Connection>,
    device: String,
    roles: Vec<Role>,
    version: u32,
    acceptor: bool,
    open: Arc<AtomicUsize>,
    /// The other device's streams whose `net.open` passed.
    incoming: tokio::sync::Mutex<mpsc::Receiver<(Service, ServiceStream)>>,
    limits: Limits,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("device", &self.inner.device)
            .field("roles", &self.inner.roles)
            .field("accepted", &self.inner.acceptor)
            .finish()
    }
}

impl Drop for LinkInner {
    fn drop(&mut self) {
        self.conn.close();
    }
}

impl Link {
    /// The other device's key fingerprint, as its record proved.
    pub fn device(&self) -> &str {
        &self.inner.device
    }

    /// What the host end lets the calling end do: on the calling side, what
    /// the other device lets this one do; on the accepting side, what this
    /// host gives the other device.
    pub fn roles(&self) -> &[Role] {
        &self.inner.roles
    }

    /// The handshake version both sides speak.
    pub fn version(&self) -> u32 {
        self.inner.version
    }

    /// This side accepted the connection (it is the host for it).
    pub fn accepted(&self) -> bool {
        self.inner.acceptor
    }

    /// Open a stream of `service` to the other device.
    pub async fn open(&self, service: Service) -> io::Result<ServiceStream> {
        let slot = Slot::take(&self.inner.open, self.inner.limits.streams)
            .ok_or_else(|| io::Error::other("at the limit of streams on this connection"))?;
        let mut stream = self.inner.conn.open().await?;
        write_message(&mut stream, &LinkFrame::Open { service })
            .await
            .map_err(io::Error::other)?;
        Ok(ServiceStream::new(stream, slot))
    }

    /// A connector for the engine client that opens a new `wire` stream to
    /// the host on each connect. The client's own reconnects open the next.
    pub fn wire_connector(&self) -> Connector {
        let link = self.clone();
        Arc::new(move || {
            let link = link.clone();
            Box::pin(async move {
                let stream = link.open(Service::Wire).await?;
                Ok(Box::new(stream) as BoxedStream)
            })
        })
    }

    /// The next stream the other device opened, with its service, once its
    /// `net.open` passed: a known service, one the other device may open
    /// here, within the stream limit. Any other stream is closed. Streams
    /// are named in the order their `net.open` arrives, each read on its
    /// own, so a silent one holds up none. `None` once the connection is
    /// closed.
    pub async fn next(&self) -> Option<(Service, ServiceStream)> {
        self.inner.incoming.lock().await.recv().await
    }

    /// Close the connection.
    pub fn close(&self) {
        self.inner.conn.close();
    }

    /// Resolves once the connection is closed, by either end.
    pub async fn closed(&self) {
        self.inner.conn.closed().await
    }
}
