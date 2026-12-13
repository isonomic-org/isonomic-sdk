// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Two of the person's computers find each other, connect, and the laptop
//! drives a session on the desktop's engine over the link, in one process.

mod common;

use std::time::Duration;

use common::{device, key, pair, serve, DESKTOP, LAPTOP};
use isonomic_client::{Client, ClientError, Options};
use isonomic_device_link::fake::FakeNetwork;
use isonomic_device_link::{Limits, LinkError, RefuseCode, Role, Service};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

fn chat() -> Manifest {
    Manifest {
        id: "com.isonomic.chat".into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

#[tokio::test]
async fn devices_on_one_network_see_each_other() {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    let mut nearby = laptop.node.nearby();
    let seen = nearby.wait_for(|keys| keys.contains(&desktop.node.key()));
    seen.await.unwrap();
    assert!(!nearby.borrow().contains(&laptop.node.key()), "not itself");
    drop(desktop);
    nearby.wait_for(|keys| keys.is_empty()).await.unwrap();
}

#[tokio::test]
async fn the_laptop_connects_and_learns_its_roles() {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    serve(&desktop, None);
    let link = laptop.node.connect(desktop.node.key()).await.unwrap();
    assert_eq!(link.device(), DESKTOP);
    assert_eq!(link.roles(), [Role::Control]);
    assert_eq!(link.version(), 0);
    assert!(!link.accepted());
    let mut connected = desktop.node.connected();
    connected.wait_for(|d| d == &[LAPTOP]).await.unwrap();
    assert_eq!(*laptop.node.connected().borrow(), [DESKTOP]);
}

#[tokio::test]
async fn a_session_is_driven_from_the_laptop_over_the_wire_service() {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    let engine = TestEngine::new();
    let window = engine.client().scoped(engine.grant(&chat())).agents();
    serve(&desktop, Some(engine.clone()));
    let link = laptop.node.connect(desktop.node.key()).await.unwrap();
    let runtime = tokio::runtime::Handle::current();
    let remote = Client::start(&runtime, link.wire_connector(), Options::new("laptop"));
    engine.agents().reply("Hello from the desktop.");
    let session = remote.agents().create("test").await.unwrap();
    remote.agents().send_text(&session, "Hi").await.unwrap();
    let snapshot = window.open(&session).await.unwrap();
    assert_eq!(snapshot.summary.app.to_string(), "com.isonomic.chat");
    match remote.identity().await {
        Err(ClientError::Engine(error)) => assert_eq!(error.code, ErrorCode::DeviceNotAllowed),
        other => panic!("expected device_not_allowed, got {other:?}"),
    }
}

#[tokio::test]
async fn a_device_given_no_role_connects_but_opens_no_wire() {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    serve(&laptop, None);
    // The laptop gives the desktop nothing: access is one way.
    let link = desktop.node.connect(laptop.node.key()).await.unwrap();
    assert!(link.roles().is_empty());
    let mut wire = link.open(Service::Wire).await.unwrap();
    let mut byte = [0u8; 1];
    let read = tokio::io::AsyncReadExt::read(&mut wire, &mut byte);
    let read = tokio::time::timeout(Duration::from_secs(5), read).await;
    assert_eq!(read.expect("the stream is closed").unwrap(), 0);
}

#[tokio::test]
async fn the_side_behind_on_the_key_log_catches_up() {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    desktop.roster.add("phone-33aa");
    serve(&desktop, None);
    laptop.node.connect(desktop.node.key()).await.unwrap();
    assert_eq!(laptop.roster.log(), desktop.roster.log());
    laptop.roster.add("tablet-77bb");
    laptop.node.connect(desktop.node.key()).await.unwrap();
    assert_eq!(desktop.roster.log(), laptop.roster.log());
}

#[tokio::test]
async fn a_removed_device_is_disconnected_at_once() {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    serve(&desktop, None);
    let link = laptop.node.connect(desktop.node.key()).await.unwrap();
    let mut connected = desktop.node.connected();
    connected.wait_for(|d| !d.is_empty()).await.unwrap();
    desktop.roster.remove(LAPTOP);
    desktop.node.disconnect(LAPTOP);
    let closed = tokio::time::timeout(Duration::from_secs(1), link.closed());
    closed.await.expect("closed within a second");
    assert!(desktop.node.connected().borrow().is_empty());
    let again = laptop.node.connect(desktop.node.key()).await;
    assert!(
        matches!(again, Err(LinkError::Refused(RefuseCode::Removed))),
        "{again:?}"
    );
}

#[tokio::test]
async fn a_full_host_refuses_the_next_device() {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    let limits = Limits {
        devices: 1,
        ..Limits::default()
    };
    let roster = std::sync::Arc::new(desktop.roster.clone());
    let roles = std::sync::Arc::new(vec![Role::Control]);
    let host = common::Device {
        node: isonomic_device_link::Node::with_limits(
            desktop.transport.clone(),
            roster,
            roles,
            limits,
        ),
        ..desktop
    };
    serve(&host, None);
    let first = laptop.node.connect(host.node.key()).await.unwrap();
    let phone = device(&network, "phone-33aa", 3, vec![]);
    host.roster.add("phone-33aa");
    phone.roster.copy_log(&host.roster);
    let second = phone.node.connect(host.node.key()).await;
    assert!(
        matches!(second, Err(LinkError::Refused(RefuseCode::NotAllowed))),
        "{second:?}"
    );
    drop(first);
    let mut connected = host.node.connected();
    connected.wait_for(|d| d.is_empty()).await.unwrap();
    phone.node.connect(host.node.key()).await.unwrap();
}

#[tokio::test]
async fn streams_past_the_limit_are_refused_on_both_ends() {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    serve(&desktop, None);
    let link = laptop.node.connect(desktop.node.key()).await.unwrap();
    let mut open = Vec::new();
    for _ in 0..Limits::default().streams {
        open.push(link.open(Service::Roster).await.unwrap());
    }
    assert!(link.open(Service::Roster).await.is_err());
    open.pop();
    link.open(Service::Roster).await.unwrap();
    let _ = key(9);
}

#[tokio::test]
async fn a_device_added_in_entries_the_host_lacks_is_admitted_after_catch_up() {
    let network = FakeNetwork::new();
    let desktop = device(&network, DESKTOP, 1, vec![Role::Control]);
    let laptop = device(&network, LAPTOP, 2, vec![]);
    desktop.roster.add(DESKTOP);
    laptop.roster.copy_log(&desktop.roster);
    laptop.roster.add(LAPTOP);
    serve(&desktop, None);
    let link = laptop.node.connect(desktop.node.key()).await.unwrap();
    assert_eq!(link.roles(), &[Role::Control]);
    assert_eq!(desktop.roster.log(), laptop.roster.log());
}

#[tokio::test]
async fn a_host_added_in_entries_the_caller_lacks_is_admitted_after_catch_up() {
    let network = FakeNetwork::new();
    let desktop = device(&network, DESKTOP, 1, vec![Role::Control]);
    let laptop = device(&network, LAPTOP, 2, vec![]);
    desktop.roster.add(LAPTOP);
    laptop.roster.copy_log(&desktop.roster);
    desktop.roster.add(DESKTOP);
    serve(&desktop, None);
    laptop.node.connect(desktop.node.key()).await.unwrap();
    assert_eq!(laptop.roster.log(), desktop.roster.log());
}

#[tokio::test]
async fn a_newer_log_that_does_not_add_the_caller_is_still_refused() {
    let network = FakeNetwork::new();
    let desktop = device(&network, DESKTOP, 1, vec![Role::Control]);
    let laptop = device(&network, LAPTOP, 2, vec![]);
    desktop.roster.add(DESKTOP);
    laptop.roster.copy_log(&desktop.roster);
    laptop.roster.add("tablet-77bb");
    serve(&desktop, None);
    let refused = laptop.node.connect(desktop.node.key()).await;
    assert!(
        matches!(refused, Err(LinkError::Refused(RefuseCode::NotMember))),
        "{refused:?}"
    );
}
