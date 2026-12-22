// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Two of one person's computers on an in-process network.

#![allow(dead_code)]

use std::sync::Arc;

use isonomic_device_link::fake::{FakeNetwork, FakeRoster, FakeTransport};
use isonomic_device_link::{Node, Role, TransportKey};

pub const PERSON: &str = "id-7k3m9q";
pub const DESKTOP: &str = "desktop-4f2a";
pub const LAPTOP: &str = "laptop-91c7";

pub fn key(n: u8) -> TransportKey {
    TransportKey([n; 32])
}

/// One device: its transport, its roster and its node.
pub struct Device {
    pub transport: Arc<FakeTransport>,
    pub roster: FakeRoster,
    pub node: Node,
}

pub fn device(network: &FakeNetwork, name: &str, n: u8, roles: Vec<Role>) -> Device {
    let transport = network.join(key(n));
    let roster = FakeRoster::new(PERSON, name, key(n));
    let node = Node::new(transport.clone(), Arc::new(roster.clone()), Arc::new(roles));
    Device {
        transport,
        roster,
        node,
    }
}

/// A desktop that gives `control` to every member, and a laptop that
/// gives nothing, both in one key log.
pub fn pair(network: &FakeNetwork) -> (Device, Device) {
    let desktop = device(network, DESKTOP, 1, vec![Role::Control]);
    let laptop = device(network, LAPTOP, 2, vec![]);
    desktop.roster.add(DESKTOP);
    desktop.roster.add(LAPTOP);
    laptop.roster.copy_log(&desktop.roster);
    (desktop, laptop)
}

/// Accept connections on `device` until its transport closes, keeping
/// every link that came up, and serving each `wire` stream on `engine`.
pub fn serve(device: &Device, engine: Option<isonomic_testkit::TestEngine>) {
    let node = device.node.clone();
    tokio::spawn(async move {
        while let Some(incoming) = node.accept().await {
            let engine = engine.clone();
            tokio::spawn(async move {
                let Ok(link) = incoming.handshake().await else {
                    return;
                };
                while let Some((_service, stream)) = link.next().await {
                    if let Some(engine) = &engine {
                        let peer = isonomic_testkit::RemotePeer {
                            device: link.device().to_string(),
                            roles: link.roles().to_vec(),
                            app: Some("com.isonomic.chat".into()),
                        };
                        engine.serve_remote(stream, peer);
                    }
                }
            });
        }
    });
}
