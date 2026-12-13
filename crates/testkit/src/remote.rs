// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Connections from another of the person's devices: what the engine
//! serves on a `wire` stream of the device link.
//!
//! The caller is the device, never the shell: every call goes through the
//! same allow-list the engine uses (`isonomic_proto::remote`), and a request
//! that carries an app token is refused before the token is looked up. The
//! device drives the sessions of one app in its scope as their owner, and
//! its blobs are that app's; with no app in scope the session and blob
//! calls are refused.

use std::io;
use std::sync::Arc;

use isonomic_client::{BoxedStream, Connector};
use isonomic_proto::auth::Interface;
use isonomic_proto::remote::{self, Role};
use isonomic_proto::{Call, ErrorCode, Token, WireError};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::{conn, CallRecord, State, TestEngine};

/// Another device, as this host's access list knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePeer {
    /// The fingerprint of the device key its handshake proved.
    pub device: String,
    /// What this host lets it do.
    pub roles: Vec<Role>,
    /// The app whose sessions it sees and drives here, as their owner for
    /// the session calls of the allow-list and nothing else. `None` gives
    /// it no sessions.
    pub app: Option<String>,
}

impl RemotePeer {
    /// A device with `control`, driving the sessions of `app`.
    pub fn control(device: &str, app: &str) -> Self {
        Self {
            device: device.to_string(),
            roles: vec![Role::Control],
            app: Some(app.to_string()),
        }
    }
}

impl TestEngine {
    /// Serve one `wire` stream of the device link: the stream a device
    /// opened after its handshake, already past `net.open`. Must be called
    /// inside a Tokio runtime.
    pub fn serve_remote<S>(&self, stream: S, peer: RemotePeer)
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let state = Arc::clone(&self.state);
        if let Some(app) = &peer.app {
            let mut agents = state.agents.lock().unwrap();
            agents.remote_apps.insert(peer.device.clone(), app.clone());
        }
        tokio::spawn(conn::serve(stream, state, Some(Arc::new(peer))));
    }

    /// How a client reaches this engine as `peer`, as if over the device
    /// link: for tests of a caller that need no link.
    pub fn remote_connector(&self, peer: RemotePeer) -> Connector {
        let engine = self.clone();
        Arc::new(move || {
            let (engine, peer) = (engine.clone(), peer.clone());
            Box::pin(async move {
                if !*engine.state.online.borrow() {
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionRefused,
                        "engine offline",
                    ));
                }
                let (client_side, engine_side) = tokio::io::duplex(256 * 1024);
                engine.serve_remote(engine_side, peer);
                Ok(Box::new(client_side) as BoxedStream)
            })
        })
    }
}

/// Check one request from a device, and record it under no app.
pub(crate) fn admit(
    state: &State,
    peer: &RemotePeer,
    token: Option<&Token>,
    call: &Call,
) -> Result<(), WireError> {
    state.calls.lock().unwrap().push(CallRecord {
        app: None,
        method: call.method().to_string(),
    });
    state.call_count.send_modify(|n| *n += 1);
    if token.is_some() {
        return Err(remote::token_refused(&peer.device));
    }
    remote::authorize(&peer.device, &peer.roles, call)?;
    let scoped = matches!(call.interface(), Interface::Agents | Interface::Blobs);
    if scoped && peer.app.is_none() {
        let message = format!("device {} has no app in its scope here", peer.device);
        return Err(WireError::new(ErrorCode::DeviceNotAllowed, message));
    }
    Ok(())
}
