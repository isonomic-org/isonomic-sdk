// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A hostile peer on the local network. Every refusal is one `net.refuse`
//! with a code and nothing else: no name, no person, no record. A canary
//! shows the same reading would see the host's record if it leaked.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{key, pair, serve, Device, DESKTOP, LAPTOP, PERSON};
use isonomic_device_link::fake::{record, FakeNetwork};
use isonomic_device_link::{Limits, Node, Role, Transport};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::link::{Hello, LinkFrame, LogTip, PeerKind, Service};
use isonomic_proto::Json;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

/// Everything the host sends on one raw stream until it ends.
async fn heard<S: tokio::io::AsyncRead + Unpin>(stream: &mut S) -> (Vec<Value>, String) {
    let mut frames = Vec::new();
    let mut text = String::new();
    loop {
        let next = tokio::time::timeout(Duration::from_secs(5), read_frame(stream)).await;
        match next.expect("the host answers or closes in time") {
            Ok(Some(body)) => {
                text.push_str(&String::from_utf8_lossy(&body));
                frames.push(serde_json::from_slice(&body).unwrap());
            }
            _ => return (frames, text),
        }
    }
}

fn hello(record: Json, tip: LogTip) -> LinkFrame {
    LinkFrame::Hello(Hello {
        versions: vec![0],
        kind: Some(PeerKind::Device),
        person: Some(PERSON.into()),
        record,
        tip,
    })
}

/// Dial the desktop from transport key `n` and send `frame` first.
async fn probe(desktop: &Device, network: &FakeNetwork, n: u8, frame: &LinkFrame) -> Vec<Value> {
    let raw = network.join(key(n));
    let conn = raw.dial(desktop.node.key()).await.unwrap();
    let mut stream = conn.open().await.unwrap();
    write_message(&mut stream, frame).await.unwrap();
    let (frames, text) = heard(&mut stream).await;
    if frames.iter().all(|f| f["type"] == "net.refuse") {
        assert!(!text.contains(DESKTOP), "the host's name leaked: {text}");
        assert!(!text.contains(PERSON), "the person leaked: {text}");
    }
    frames
}

fn refused(code: &str) -> Vec<Value> {
    vec![json!({"type": "net.refuse", "code": code})]
}

async fn host() -> (FakeNetwork, Device, Device) {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    serve(&desktop, None);
    (network, desktop, laptop)
}

#[tokio::test]
async fn canary_a_member_hears_the_hosts_record() {
    let (network, desktop, laptop) = host().await;
    // The laptop's own record from a raw dial with its own key: accepted,
    // so the host speaks, and the same reading sees who it is.
    let raw = network.join(key(7));
    let laptop_as_7 = record(LAPTOP, PERSON, &key(7), 999_999);
    let conn = raw.dial(desktop.node.key()).await.unwrap();
    let mut stream = conn.open().await.unwrap();
    let tip = isonomic_device_link::Membership::hello(&laptop.roster).tip;
    write_message(&mut stream, &hello(laptop_as_7, tip))
        .await
        .unwrap();
    let first = read_frame(&mut stream).await.unwrap().unwrap();
    let text = String::from_utf8_lossy(&first);
    assert!(
        text.contains(DESKTOP) && text.contains("net.hello"),
        "{text}"
    );
}

#[tokio::test]
async fn a_stranger_is_refused_blind() {
    let (network, desktop, _laptop) = host().await;
    let stranger = record("stranger-0000", PERSON, &key(5), 999_999);
    let tip = LogTip {
        position: 0,
        digest: "0".into(),
    };
    assert_eq!(
        probe(&desktop, &network, 5, &hello(stranger, tip)).await,
        refused("not_member")
    );
}

#[tokio::test]
async fn a_record_presented_by_another_key_is_refused() {
    let (network, desktop, laptop) = host().await;
    let copied = laptop.roster.own_record();
    let tip = isonomic_device_link::Membership::hello(&laptop.roster).tip;
    assert_eq!(
        probe(&desktop, &network, 5, &hello(copied, tip)).await,
        refused("not_member")
    );
}

#[tokio::test]
async fn expired_removed_and_other_person_records_are_refused() {
    let (network, desktop, laptop) = host().await;
    let tip = isonomic_device_link::Membership::hello(&laptop.roster).tip;
    let expired = record(LAPTOP, PERSON, &key(5), 10);
    assert_eq!(
        probe(&desktop, &network, 5, &hello(expired, tip.clone())).await,
        refused("expired_record")
    );
    let other = record(LAPTOP, "id-someone-else", &key(6), 999_999);
    assert_eq!(
        probe(&desktop, &network, 6, &hello(other, tip.clone())).await,
        refused("not_member")
    );
    desktop.roster.remove(LAPTOP);
    let removed = record(LAPTOP, PERSON, &key(7), 999_999);
    assert_eq!(
        probe(&desktop, &network, 7, &hello(removed, tip)).await,
        refused("removed")
    );
}

#[tokio::test]
async fn a_forked_log_is_refused() {
    let (network, desktop, laptop) = host().await;
    desktop.roster.add("phone-33aa");
    laptop.roster.add("tablet-77bb");
    let result = laptop.node.connect(desktop.node.key()).await;
    let error = result.unwrap_err();
    assert!(error.to_string().contains("Fork"), "{error}");
    let _ = network;
}

#[tokio::test]
async fn frames_out_of_turn_and_unknown_versions_are_refused() {
    let (network, desktop, laptop) = host().await;
    let open = LinkFrame::Open {
        service: Service::Wire,
    };
    assert_eq!(
        probe(&desktop, &network, 5, &open).await,
        refused("version")
    );
    let tip = isonomic_device_link::Membership::hello(&laptop.roster).tip;
    let mut later = Hello {
        versions: vec![7],
        kind: Some(PeerKind::Device),
        person: Some(PERSON.into()),
        record: record(LAPTOP, PERSON, &key(6), 999_999),
        tip,
    };
    let frame = LinkFrame::Hello(later.clone());
    assert_eq!(
        probe(&desktop, &network, 6, &frame).await,
        refused("version")
    );
    later.versions = vec![0];
    later.kind = Some(PeerKind::Unrecognized);
    let frame = LinkFrame::Hello(later);
    assert_eq!(
        probe(&desktop, &network, 7, &frame).await,
        refused("not_member"),
        "only devices dial an engine"
    );
}

#[tokio::test]
async fn garbage_and_oversize_frames_are_refused() {
    let (network, desktop, _laptop) = host().await;
    for (n, bytes) in [
        (5u8, b"\x00\x00\x00\x05nope!".to_vec()),
        (6u8, vec![0x7f, 0xff, 0xff, 0xff]),
    ] {
        let raw = network.join(key(n));
        let conn = raw.dial(desktop.node.key()).await.unwrap();
        let mut stream = conn.open().await.unwrap();
        stream.write_all(&bytes).await.unwrap();
        let (frames, _) = heard(&mut stream).await;
        assert_eq!(frames, refused("version"));
    }
}

#[tokio::test]
async fn a_silent_peer_is_dropped_after_the_handshake_limit() {
    let network = FakeNetwork::new();
    let (desktop, _laptop) = pair(&network);
    let limits = Limits {
        handshake: Duration::from_millis(50),
        ..Limits::default()
    };
    let roles = Arc::new(vec![Role::Control]);
    let roster = Arc::new(desktop.roster.clone());
    let node = Node::with_limits(desktop.transport.clone(), roster, roles, limits);
    let host = Device { node, ..desktop };
    serve(&host, None);
    let raw = network.join(key(5));
    let conn = raw.dial(host.node.key()).await.unwrap();
    let _stream = conn.open().await.unwrap();
    let closed = tokio::time::timeout(Duration::from_secs(5), conn.closed());
    closed.await.expect("the host hangs up on silence");
}

#[tokio::test]
async fn an_unknown_service_closes_its_stream_and_not_the_link() {
    let (_network, desktop, laptop) = host().await;
    let link = laptop.node.connect(desktop.node.key()).await.unwrap();
    let mut unknown = link.open(Service::Unknown).await.unwrap();
    let (frames, _) = heard(&mut unknown).await;
    assert!(frames.is_empty(), "closed without a word");
    let roster = link.open(Service::Roster).await;
    assert!(roster.is_ok(), "the link is still up");
    assert_eq!(*desktop.node.connected().borrow(), [LAPTOP]);
}

#[tokio::test]
async fn a_silent_stream_holds_up_no_other() {
    let network = FakeNetwork::new();
    let (desktop, laptop) = pair(&network);
    let node = desktop.node.clone();
    let (sender, mut opened) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        let link = node.accept().await.unwrap().handshake().await.unwrap();
        while let Some((service, _stream)) = link.next().await {
            let _ = sender.send(service);
        }
    });
    let raw = network.join(key(7));
    let conn = raw.dial(desktop.node.key()).await.unwrap();
    let mut first = conn.open().await.unwrap();
    let tip = isonomic_device_link::Membership::hello(&laptop.roster).tip;
    let as_7 = record(LAPTOP, PERSON, &key(7), 999_999);
    write_message(&mut first, &hello(as_7, tip)).await.unwrap();
    let (frames, _) = (read_frame(&mut first).await, read_frame(&mut first).await);
    assert!(frames.unwrap().is_some(), "net.ready");
    let _silent = conn.open().await.unwrap();
    let mut named = conn.open().await.unwrap();
    let open = LinkFrame::Open {
        service: Service::Roster,
    };
    write_message(&mut named, &open).await.unwrap();
    let next = tokio::time::timeout(Duration::from_secs(2), opened.recv()).await;
    assert_eq!(
        next.expect("served before the silent stream times out"),
        Some(Service::Roster)
    );
}

#[tokio::test]
async fn handshakes_at_once_stay_within_the_device_limit() {
    use isonomic_device_link::fake::FakeRoster;
    use isonomic_device_link::Membership;
    let network = FakeNetwork::new();
    let (desktop, _laptop) = pair(&network);
    let limits = Limits {
        devices: 1,
        ..Limits::default()
    };
    let roles = Arc::new(vec![Role::Control]);
    let roster = Arc::new(desktop.roster.clone());
    let node = Node::with_limits(desktop.transport.clone(), roster, roles, limits);
    let host = Device { node, ..desktop };
    serve(&host, None);
    let phone = common::device(&network, "phone-33aa", 3, vec![]);
    host.roster.add("phone-33aa");
    phone.roster.copy_log(&host.roster);
    // The laptop, dialling raw, holds a newer log: its handshake waits
    // mid-way for the entries it owes the host.
    let ahead = FakeRoster::new(PERSON, LAPTOP, key(7));
    ahead.copy_log(&host.roster);
    ahead.add("tablet-77bb");
    let raw = network.join(key(7));
    let conn = raw.dial(host.node.key()).await.unwrap();
    let mut first = conn.open().await.unwrap();
    let as_7 = record(LAPTOP, PERSON, &key(7), 999_999);
    let behind = host.roster.hello().tip;
    write_message(&mut first, &hello(as_7, ahead.hello().tip))
        .await
        .unwrap();
    assert!(read_frame(&mut first).await.unwrap().is_some(), "net.hello");
    // Meanwhile the phone: the one place is taken.
    let second = phone.node.connect(host.node.key()).await;
    assert!(second.is_err(), "{second:?}");
    let entries = ahead.entries_after(&behind);
    write_message(&mut first, &LinkFrame::Log { entries })
        .await
        .unwrap();
    let (frames, _) = heard(&mut first).await;
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert_eq!(*host.node.connected().borrow(), [LAPTOP]);
}
