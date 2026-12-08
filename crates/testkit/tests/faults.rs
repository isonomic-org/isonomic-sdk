// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Transport faults: the client against a scripted engine that misbehaves
//! on the wire. The client sees any stream the same way (a Unix socket, a
//! named pipe or an in-memory pipe), so these run over in-memory pipes and
//! need no socket.
//!
//! The tests marked `#[ignore]` assert what should happen and fail today;
//! each names the problem it shows. Run them with `-- --ignored`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::io::read_frame;
use isonomic_proto::Json;
use isonomic_testkit::TestEngine;
use serde_json::json;
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;

/// How the scripted engine behaves on its `n`th connection.
type Script = Arc<dyn Fn(usize, DuplexStream) -> tokio::task::JoinHandle<()> + Send + Sync>;

/// A connector whose every connection is served by `script`.
fn scripted(script: Script) -> Connector {
    let count = Arc::new(AtomicUsize::new(0));
    Arc::new(move || {
        let n = count.fetch_add(1, Ordering::SeqCst);
        let (client, engine) = tokio::io::duplex(64 * 1024);
        script(n, engine);
        Box::pin(async move { Ok(Box::new(client) as BoxedStream) })
    })
}

fn start(connector: Connector) -> Client {
    let mut options = Options::new("faults");
    options.reconnect_min = Duration::from_millis(5);
    options.reconnect_max = Duration::from_millis(20);
    Client::start(&tokio::runtime::Handle::current(), connector, options)
}

async fn send_raw(stream: &mut DuplexStream, body: &[u8]) {
    stream
        .write_all(&(body.len() as u32).to_be_bytes())
        .await
        .unwrap();
    stream.write_all(body).await.unwrap();
}

async fn send_json(stream: &mut DuplexStream, value: serde_json::Value) {
    send_raw(stream, value.to_string().as_bytes()).await;
}

/// Read `hello` and answer `welcome` at `version`.
async fn greet(stream: &mut DuplexStream, version: u32) {
    greet_as(stream, version, "scripted").await;
}

async fn greet_as(stream: &mut DuplexStream, version: u32, engine: &str) {
    read_frame(stream).await.unwrap().expect("hello");
    send_json(
        stream,
        json!({"type": "welcome", "version": version, "engine": engine}),
    )
    .await;
}

/// The next request's id and method, skipping the status subscription.
async fn next_request(stream: &mut DuplexStream) -> Option<(u64, String)> {
    loop {
        let body = read_frame(stream).await.ok()??;
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let id = value["id"].as_u64().unwrap();
        if id != 0 {
            return Some((id, value["method"].as_str().unwrap().to_string()));
        }
    }
}

async fn connected(client: &Client, up: bool) {
    let mut live = client.live();
    tokio::time::timeout(Duration::from_secs(5), live.wait_for(|l| l.connected == up))
        .await
        .unwrap_or_else(|_| panic!("connected never became {up}"))
        .unwrap();
}

/// The engine name a `healthy` connection gives in `welcome`.
const HEALTHY: &str = "healthy";

/// Wait until the client is up on a `healthy` connection. A failed call
/// can come back before the client marks the old connection down, so
/// `connected` alone could still be the old one.
async fn reconnected(client: &Client) {
    let mut live = client.live();
    let up = |l: &isonomic_client::Live| l.connected && l.engine.as_deref() == Some(HEALTHY);
    tokio::time::timeout(Duration::from_secs(5), live.wait_for(up))
        .await
        .expect("the client never reconnected")
        .unwrap();
}

fn publish(client: &Client) -> impl std::future::Future<Output = Result<(), ClientError>> {
    let events = client.events();
    async move {
        let data = Json::new(&json!({})).unwrap();
        events.publish("t", data, None).await
    }
}

/// A healthy second connection: answers every publish.
async fn healthy(mut stream: DuplexStream) {
    greet_as(&mut stream, 0, HEALTHY).await;
    while let Some((id, _)) = next_request(&mut stream).await {
        send_json(
            &mut stream,
            json!({"type": "response", "id": id, "result": {"published": {}}}),
        )
        .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_engine_that_dies_mid_frame_fails_the_call_and_the_client_reconnects() {
    let client = start(scripted(Arc::new(|n, mut stream| {
        tokio::spawn(async move {
            if n > 0 {
                return healthy(stream).await;
            }
            greet(&mut stream, 0).await;
            next_request(&mut stream).await.unwrap();
            // Half a frame, then gone.
            stream.write_all(&100u32.to_be_bytes()).await.unwrap();
            stream.write_all(b"{\"type\":\"resp").await.unwrap();
        })
    })));
    connected(&client, true).await;
    let first = tokio::time::timeout(Duration::from_secs(5), publish(&client)).await;
    assert!(
        matches!(first, Ok(Err(ClientError::Disconnected))),
        "{first:?}"
    );
    reconnected(&client).await;
    tokio::time::timeout(Duration::from_secs(5), publish(&client))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_frame_prefix_over_the_limit_drops_the_connection_without_allocating_it() {
    let client = start(scripted(Arc::new(|n, mut stream| {
        tokio::spawn(async move {
            if n > 0 {
                return healthy(stream).await;
            }
            greet(&mut stream, 0).await;
            next_request(&mut stream).await.unwrap();
            stream.write_all(&u32::MAX.to_be_bytes()).await.unwrap();
            // Keep the stream open: only the prefix must end it.
            tokio::time::sleep(Duration::from_secs(30)).await;
        })
    })));
    connected(&client, true).await;
    let first = tokio::time::timeout(Duration::from_secs(5), publish(&client)).await;
    assert!(
        matches!(first, Ok(Err(ClientError::Disconnected))),
        "{first:?}"
    );
    reconnected(&client).await;
    publish(&client).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_of_the_wrong_kind_or_unreadable_fails_only_that_call() {
    let client = start(scripted(Arc::new(|_, mut stream| {
        tokio::spawn(async move {
            greet(&mut stream, 0).await;
            let (one, _) = next_request(&mut stream).await.unwrap();
            send_json(
                &mut stream,
                json!({"type": "response", "id": one, "result": {"no_such_reply": {}}}),
            )
            .await;
            let (two, _) = next_request(&mut stream).await.unwrap();
            send_raw(&mut stream, b"not json at all").await;
            send_json(
                &mut stream,
                json!({"type": "response", "id": two, "result": {"published": {}}}),
            )
            .await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        })
    })));
    connected(&client, true).await;
    let first = publish(&client).await;
    assert!(
        matches!(first, Err(ClientError::UnexpectedReply)),
        "{first:?}"
    );
    publish(&client).await.unwrap();
    assert!(client.live().borrow().connected);
}

/// `Client` docs: requests fail fast with `Disconnected` while the engine
/// is unreachable. An engine that accepts and never says `welcome` leaves
/// every call waiting instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "the handshake has no time limit, and calls queue behind it (#87)"]
async fn an_engine_that_never_says_welcome_does_not_hold_calls() {
    let client = start(scripted(Arc::new(|_, mut stream| {
        tokio::spawn(async move {
            let _ = read_frame(&mut stream).await;
            tokio::time::sleep(Duration::from_secs(3600)).await;
        })
    })));
    let call = tokio::time::timeout(Duration::from_secs(10), publish(&client)).await;
    assert!(
        matches!(call, Ok(Err(ClientError::Disconnected))),
        "{call:?}"
    );
}

/// The client offers version 0 only; a `welcome` naming another version is
/// an engine it cannot speak to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "the client ignores the version in welcome (#88)"]
async fn a_welcome_for_a_version_never_offered_is_refused() {
    let client = start(scripted(Arc::new(|_, mut stream| {
        tokio::spawn(async move {
            greet(&mut stream, 99).await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        })
    })));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!client.live().borrow().connected);
}

/// Events for a subscription the client never opened must not be taken
/// for status events.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "an event for an unknown subscription is folded into the status view (#86)"]
async fn an_event_for_an_unknown_subscription_is_ignored() {
    let client = start(scripted(Arc::new(|_, mut stream| {
        tokio::spawn(async move {
            greet(&mut stream, 0).await;
            let (id, _) = next_request(&mut stream).await.unwrap();
            let event = json!({"type": "event", "subscription": 4242, "event": "connection",
                "data": {"id": "conn-9", "name": "Ghost", "server": {"kind": "remote",
                "url": "https://tools.example.com/api"}, "state": "ready", "tools": 1}});
            send_json(&mut stream, event).await;
            send_json(
                &mut stream,
                json!({"type": "response", "id": id, "result": {"published": {}}}),
            )
            .await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        })
    })));
    connected(&client, true).await;
    publish(&client).await.unwrap();
    assert!(client.connections().changes().borrow().is_empty());
}

/// `Client` docs: the connection closes when the last handle is dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "the reader task keeps the connection open after the last client is gone (#89)"]
async fn dropping_the_last_client_closes_the_connection() {
    let (closed_tx, mut closed) = mpsc::unbounded_channel();
    let client = start(scripted(Arc::new(move |_, mut stream| {
        let closed_tx = closed_tx.clone();
        tokio::spawn(async move {
            greet(&mut stream, 0).await;
            while next_request(&mut stream).await.is_some() {}
            let _ = closed_tx.send(());
        })
    })));
    connected(&client, true).await;
    drop(client);
    let heard = tokio::time::timeout(Duration::from_secs(2), closed.recv()).await;
    assert!(heard.is_ok(), "the engine never saw the connection close");
}

/// A connection that delivers a fast event stream while the same client
/// writes a large blob: neither side may stop reading while it writes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_write_during_an_event_flood_completes() {
    use isonomic_proto::manifest::BlobAccess;
    use isonomic_proto::{Capabilities, Manifest};
    let engine = TestEngine::new();
    let manifest = Manifest {
        id: "com.isonomic.flood".into(),
        name: "Flood".into(),
        version: "0.1.0".into(),
        icon: "bolt".into(),
        capabilities: Capabilities {
            blobs: Some(BlobAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    };
    let reader = engine.app_client(&manifest);
    let writer = engine.app_client(&manifest);
    let stream = reader.events().subscribe(&["flood"]).await.unwrap();
    let events = writer.events();
    let flood = tokio::spawn(async move {
        let data = Json::new(&json!({"pad": "x".repeat(4096)})).unwrap();
        for _ in 0..4000 {
            events.publish("flood", data.clone(), None).await.unwrap();
        }
    });
    let big = vec![7u8; 16 * 1024 * 1024];
    let put = tokio::time::timeout(
        Duration::from_secs(60),
        reader.blobs().put("application/octet-stream", &big),
    )
    .await;
    assert!(put.expect("the write stalled").is_ok());
    flood.await.unwrap();
    drop(stream);
}
