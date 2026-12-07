// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A slow interface delays its own calls and nothing else. Every app in
//! a window shares the window's connection, so a delay on one interface
//! must not hold calls on another, the engine going offline, or the
//! order of what it does delay.

use std::time::{Duration, Instant};

use isonomic_client::ClientError;
use isonomic_proto::manifest::{BlobAccess, Schema, SqlAccess};
use isonomic_proto::{Call, Capabilities, ErrorCode, Json, Manifest, Reply, WireError};
use isonomic_testkit::{Interface, TestEngine};
use tokio::time::timeout;

/// Longer than any test waits: a call still held when this would end
/// has failed its test long before.
const HELD: Duration = Duration::from_secs(120);
const SOON: Duration = Duration::from_secs(5);

fn manifest(name: &str) -> Manifest {
    Manifest {
        id: format!("com.isonomic.{name}"),
        name: name.into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess::default()),
            blobs: Some(BlobAccess::default()),
            ..Capabilities::default()
        },
        schemas: vec![Schema { name: name.into() }],
    }
}

fn publish(topic: &str) -> Call {
    Call::EventsPublish {
        topic: topic.into(),
        data: Json(serde_json::json!({"n": 1})),
        sender: None,
        app: None,
    }
}

/// While one app's `sql` call waits out a long delay, the shell and
/// another app, on the same connection, are answered at once on every
/// other interface, a subscription opened before goes on delivering, the
/// same app's calls elsewhere are answered, and once the delay is lifted
/// the held call is still held (it keeps the delay it met) while a new
/// `sql` call is answered at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_interface_holds_only_its_own_calls() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let slow = shell.scoped(engine.grant(&manifest("slow")));
    let other = shell.scoped(engine.grant(&manifest("other")));
    let mut heard = other.events().subscribe(&[]).await.unwrap();
    engine.slow(Interface::Sql, HELD);
    let held = {
        let slow = slow.clone();
        tokio::spawn(async move { slow.sql().query("select 1", vec![]).await })
    };
    // The held call has reached the engine before the others are made.
    let reached = async {
        while !engine.calls().iter().any(|c| c.method == "sql.query") {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    timeout(SOON, reached).await.expect("the sql call arrives");

    let started = Instant::now();
    let answered = async {
        shell.status().await.unwrap();
        shell.call(publish("shell.topic")).await.unwrap();
        other.call(publish("other.topic")).await.unwrap();
        other.blobs().put("text/plain", b"x").await.unwrap();
        slow.blobs().put("text/plain", b"y").await.unwrap();
        slow.call(publish("slow.topic")).await.unwrap();
        assert_eq!(heard.next().await.unwrap().topic, "other.topic");
    };
    timeout(SOON, answered)
        .await
        .expect("calls on other interfaces are not held by a slow one");
    assert!(started.elapsed() < SOON);
    assert!(!held.is_finished(), "the slow call is still held");

    engine.recover(Interface::Sql);
    let fresh = timeout(SOON, other.sql().query("select 2", vec![])).await;
    fresh
        .expect("a call made after recovery is not delayed")
        .unwrap();
    assert!(!held.is_finished(), "a held call keeps the delay it met");
    held.abort();
}

/// Calls delayed alike are answered in the order they were made, each
/// after the delay; a failing interface answers its error after the
/// delay too, and a call made behind them on a faster interface
/// overtakes them all.
#[tokio::test(flavor = "multi_thread")]
async fn delayed_calls_keep_their_order_and_a_faster_one_overtakes() {
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("ordered"));
    let delay = Duration::from_millis(120);
    engine.slow(Interface::Blobs, delay);
    engine.slow(Interface::Sql, delay);
    engine.fail(Interface::Sql, WireError::new(ErrorCode::Internal, "down"));
    let (done, mut order) = tokio::sync::mpsc::unbounded_channel::<(usize, bool)>();
    let started = Instant::now();
    let mut tasks = Vec::new();
    for n in 0..12usize {
        // One after another, so the engine receives them in this order.
        let (app, done) = (app.clone(), done.clone());
        let before = engine.calls().len();
        tasks.push(tokio::spawn(async move {
            let ok = match n % 3 {
                0 => app.blobs().put("text/plain", &[n as u8]).await.is_ok(),
                1 => matches!(
                    app.sql().query("select 1", vec![]).await,
                    Err(ClientError::Engine(e)) if e.code == ErrorCode::Internal
                ),
                _ => app.call(publish("quick")).await.is_ok(),
            };
            let _ = done.send((n, ok));
        }));
        let arrived = async {
            while engine.calls().len() == before {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        timeout(SOON, arrived).await.expect("the call arrives");
    }
    drop(done);
    let mut seen = Vec::new();
    while let Some((n, ok)) = timeout(SOON, order.recv()).await.expect("an answer") {
        assert!(ok, "call {n} was not answered as its interface says");
        if n % 3 != 2 {
            assert!(started.elapsed() >= delay, "call {n} was answered early");
        }
        seen.push(n);
    }
    let quick: Vec<usize> = seen.iter().copied().filter(|n| n % 3 == 2).collect();
    let slow: Vec<usize> = seen.iter().copied().filter(|n| n % 3 != 2).collect();
    assert_eq!(quick, [2, 5, 8, 11], "undelayed calls in order");
    assert_eq!(slow, [0, 1, 3, 4, 6, 7, 9, 10], "delayed calls in order");
    assert_eq!(
        &seen[..4],
        [2, 5, 8, 11],
        "the undelayed overtake: {seen:?}"
    );
    // Stored in the order made, each once.
    assert_eq!(engine.blobs().count(), 4);
}

/// An engine that goes offline drops a connection whose call waits out
/// a delay: the caller hears `Disconnected` at once instead of when the
/// delay ends, nothing of the call ran, and after the engine is back
/// and the delay lifted the same client is served again.
#[tokio::test(flavor = "multi_thread")]
async fn going_offline_ends_a_call_a_slow_interface_holds() {
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("offline"));
    engine.slow(Interface::Blobs, HELD);
    let held = {
        let app = app.clone();
        tokio::spawn(async move { app.blobs().put("text/plain", b"never").await })
    };
    let reached = async {
        while !engine.calls().iter().any(|c| c.method == "blobs.put") {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    timeout(SOON, reached).await.expect("the call arrives");
    engine.go_offline();
    let ended = timeout(SOON, held).await;
    let ended = ended.expect("the held call ends when the engine goes offline");
    assert!(matches!(ended.unwrap(), Err(ClientError::Disconnected)));
    assert_eq!(engine.blobs().count(), 0, "the held call never ran");

    engine.recover(Interface::Blobs);
    engine.go_online();
    let mut live = app.live();
    let back = timeout(SOON, live.wait_for(|l| l.connected)).await;
    drop(back.expect("the client reconnects").unwrap());
    let reply = timeout(SOON, app.call(publish("back"))).await;
    assert_eq!(reply.expect("served again").unwrap(), Reply::Published {});
    assert_eq!(engine.blobs().count(), 0);
}
