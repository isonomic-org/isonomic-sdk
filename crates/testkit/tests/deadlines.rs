// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Calls that cannot be sent or are not answered fail alone: a call over
//! the frame limit fails `TooLarge` before a byte is written, and a call
//! with no reply within its timeout fails `TimedOut`. Neither touches the
//! connection, and a subscription never times out.

use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{
    AppClient, BoxedStream, Client, ClientError, Connector, Options, SessionStream, SessionUpdate,
    DEFAULT_CALL_TIMEOUT,
};
use isonomic_proto::io::read_frame;
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::{Capabilities, Json, Manifest, MAX_FRAME_BYTES};
use isonomic_testkit::{Interface, TestEngine};
use serde_json::json;
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Deadlines app".into(),
        version: "0.1.0".into(),
        icon: "clock".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            models: Some(ModelAccess {
                any: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

async fn publish(app: &AppClient) -> Result<(), ClientError> {
    let data = Json::new(&json!({})).unwrap();
    app.events().publish("t", data, None).await
}

/// Wait for the end of the turn on `stream`.
async fn turn_ends(stream: &mut SessionStream) {
    loop {
        let next = tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
        match next.expect("no event within 5 s").expect("stream ended") {
            SessionUpdate::Event(event) if event.event.type_name() == "turn.end" => return,
            SessionUpdate::Ended(reason) => panic!("ended: {reason:?}"),
            _ => {}
        }
    }
}

#[test]
fn a_call_waits_thirty_seconds_unless_told_otherwise() {
    assert_eq!(DEFAULT_CALL_TIMEOUT, Duration::from_secs(30));
    assert_eq!(Options::new("t").call_timeout, Some(DEFAULT_CALL_TIMEOUT));
    let none = Options::new("t").with_call_timeout(None);
    assert_eq!(none.call_timeout, None);
}

#[tokio::test(start_paused = true)]
async fn a_call_that_may_take_long_waits_unless_its_handle_sets_a_timeout() {
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("com.isonomic.chat"));
    engine.slow(Interface::Models, Duration::from_secs(120));
    let started = Instant::now();
    let vectors = app.models().embed(None, vec!["blue".into()]).await.unwrap();
    assert_eq!(vectors.len(), 1);
    assert!(started.elapsed() >= Duration::from_secs(120));

    let quick = app.with_call_timeout(Some(Duration::from_secs(1)));
    let refused = quick.models().embed(None, vec!["blue".into()]).await;
    assert!(matches!(refused, Err(ClientError::TimedOut)), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_over_the_frame_limit_fails_alone_and_every_stream_stays_open() {
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("com.isonomic.chat"));
    let agents = app.agents();
    let first = agents.create("test").await.unwrap();
    let second = agents.create("test").await.unwrap();
    let mut first_stream = agents.subscribe(&first, 0).await.unwrap();
    let mut second_stream = agents.subscribe(&second, 0).await.unwrap();

    let huge = "a".repeat(1_100_000);
    match agents.send_text(&first, &huge).await {
        Err(ClientError::TooLarge { bytes, limit }) => {
            assert_eq!(limit, MAX_FRAME_BYTES);
            assert!(bytes > limit, "{bytes} bytes");
        }
        other => panic!("expected TooLarge, got {other:?}"),
    }
    assert!(app.live().borrow().connected);

    // Both streams are still open on the same connection.
    agents.send_text(&second, "Hi").await.unwrap();
    turn_ends(&mut second_stream).await;
    agents.send_text(&first, "Hi").await.unwrap();
    turn_ends(&mut first_stream).await;
}

#[tokio::test(start_paused = true)]
async fn a_call_gives_up_when_the_engine_stays_silent() {
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("com.isonomic.chat"));
    publish(&app).await.unwrap();
    engine.slow(Interface::Events, Duration::from_secs(3_600));
    let started = Instant::now();
    let silent = publish(&app).await;
    assert!(matches!(silent, Err(ClientError::TimedOut)), "{silent:?}");
    let waited = started.elapsed();
    assert!(waited >= DEFAULT_CALL_TIMEOUT, "{waited:?}");
    assert!(waited < Duration::from_secs(3_600), "{waited:?}");
    assert!(app.live().borrow().connected);
    // The test engine answers in order, so the next call waits out the
    // silent one; its late reply is dropped and the connection kept.
    engine.recover(Interface::Events);
    publish(&app.with_call_timeout(None)).await.unwrap();
    assert!(started.elapsed() >= Duration::from_secs(3_600));
}

#[tokio::test(start_paused = true)]
async fn a_handle_sets_its_own_timeout_or_none() {
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("com.isonomic.chat"));
    publish(&app).await.unwrap();
    engine.slow(Interface::Events, Duration::from_secs(120));

    let quick = app.with_call_timeout(Some(Duration::from_secs(1)));
    let started = Instant::now();
    let refused = publish(&quick).await;
    assert!(matches!(refused, Err(ClientError::TimedOut)), "{refused:?}");
    assert!(started.elapsed() < DEFAULT_CALL_TIMEOUT);

    // No limit: the call is still waiting long after the default timeout,
    // and is answered when the engine is.
    let patient = app.with_call_timeout(None);
    let started = Instant::now();
    publish(&patient).await.unwrap();
    assert!(started.elapsed() >= Duration::from_secs(120));
}

#[tokio::test(start_paused = true)]
async fn a_subscription_outlives_the_call_timeout() {
    let engine = TestEngine::new();
    let app = engine
        .app_client(&manifest("com.isonomic.chat"))
        .with_call_timeout(Some(Duration::from_secs(1)));
    let mut stream = app.events().subscribe(&[]).await.unwrap();
    tokio::time::sleep(Duration::from_secs(600)).await;
    let other = engine.app_client(&manifest("com.isonomic.chat"));
    publish(&other).await.unwrap();
    let event = stream.next().await.expect("the stream is open");
    assert_eq!(event.topic, "t");
}

// A scripted engine, to answer late on cue.

async fn send_json(stream: &mut DuplexStream, value: serde_json::Value) {
    let body = value.to_string();
    let len = (body.len() as u32).to_be_bytes();
    stream.write_all(&len).await.unwrap();
    stream.write_all(body.as_bytes()).await.unwrap();
}

/// A client on one scripted connection, with a short call timeout. The
/// engine greets, then hands each request to the test on `requests` and
/// writes whatever the test sends on the returned sender.
fn scripted(
    timeout: Duration,
) -> (
    Client,
    mpsc::UnboundedReceiver<serde_json::Value>,
    mpsc::UnboundedSender<serde_json::Value>,
) {
    let (requests_tx, requests) = mpsc::unbounded_channel();
    let (answers, mut answers_rx) = mpsc::unbounded_channel::<serde_json::Value>();
    let (client_side, mut engine) = tokio::io::duplex(64 * 1024);
    let (stream_tx, stream_rx) = oneshot::channel();
    let _ = stream_tx.send(Box::new(client_side) as BoxedStream);
    let stream = Arc::new(std::sync::Mutex::new(Some(stream_rx)));
    let connector: Connector = Arc::new(move || {
        let stream = stream.lock().unwrap().take();
        Box::pin(async move {
            match stream {
                Some(stream) => Ok(stream.await.unwrap()),
                None => Err(std::io::Error::other("one connection only")),
            }
        })
    });
    tokio::spawn(async move {
        read_frame(&mut engine).await.unwrap().expect("hello");
        let welcome = json!({"type": "welcome", "version": 0, "engine": "scripted"});
        send_json(&mut engine, welcome).await;
        let (mut reader, mut writer) = tokio::io::split(engine);
        tokio::spawn(async move {
            while let Some(answer) = answers_rx.recv().await {
                let body = answer.to_string();
                let len = (body.len() as u32).to_be_bytes();
                writer.write_all(&len).await.unwrap();
                writer.write_all(body.as_bytes()).await.unwrap();
            }
        });
        loop {
            let Ok(Some(body)) = read_frame(&mut reader).await else {
                return;
            };
            let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
            if value["id"] != 0 && requests_tx.send(value).is_err() {
                return;
            }
        }
    });
    let options = Options::new("deadlines").with_call_timeout(Some(timeout));
    let client = Client::start(&tokio::runtime::Handle::current(), connector, options);
    (client, requests, answers)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_reply_is_dropped_and_the_connection_kept() {
    let (client, mut requests, answers) = scripted(Duration::from_millis(50));
    let events = client.events();
    let data = Json::new(&json!({})).unwrap();
    let late = events.publish("t", data.clone(), None).await;
    assert!(matches!(late, Err(ClientError::TimedOut)), "{late:?}");
    let first = requests.recv().await.unwrap();
    answers
        .send(json!({"type": "response", "id": first["id"], "result": {"published": {}}}))
        .unwrap();

    // The next call is answered only by its own reply.
    let events = client.with_call_timeout(None).events();
    let next = tokio::spawn(async move { events.publish("t", data, None).await });
    let second = requests.recv().await.unwrap();
    assert_ne!(second["id"], first["id"]);
    answers
        .send(json!({"type": "response", "id": second["id"], "result": {"published": {}}}))
        .unwrap();
    next.await.unwrap().unwrap();
    assert!(client.live().borrow().connected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subscription_that_opens_after_its_call_timed_out_is_closed() {
    let (client, mut requests, answers) = scripted(Duration::from_millis(50));
    let refused = client.events().subscribe(&[]).await;
    assert!(
        matches!(refused, Err(ClientError::TimedOut)),
        "{:?}",
        refused.err()
    );
    let subscribe = requests.recv().await.unwrap();
    assert_eq!(subscribe["method"], "events.subscribe");
    answers
        .send(json!({
            "type": "response",
            "id": subscribe["id"],
            "result": {"listening": {"subscription": 7}},
        }))
        .unwrap();
    let close = requests.recv().await.unwrap();
    assert_eq!(close["method"], "events.unsubscribe");
    assert_eq!(close["params"]["subscription"], 7);
}

#[tokio::test(start_paused = true)]
async fn a_subscribe_that_never_hears_back_is_forgotten_after_ten_timeouts() {
    let timeout = Duration::from_secs(1);
    let (client, mut requests, answers) = scripted(timeout);
    let refused = client.events().subscribe(&[]).await;
    assert!(
        matches!(refused, Err(ClientError::TimedOut)),
        "{:?}",
        refused.err()
    );
    let subscribe = requests.recv().await.unwrap();
    tokio::time::sleep(timeout * 10).await;

    // The late reply now finds no route, so nothing is closed: the next
    // request the engine sees is the publish, answered after it.
    let events = client.with_call_timeout(None).events();
    let data = Json::new(&json!({})).unwrap();
    let publish = tokio::spawn(async move { events.publish("t", data, None).await });
    let next = requests.recv().await.unwrap();
    assert_eq!(next["method"], "events.publish");
    answers
        .send(json!({
            "type": "response",
            "id": subscribe["id"],
            "result": {"listening": {"subscription": 7}},
        }))
        .unwrap();
    answers
        .send(json!({"type": "response", "id": next["id"], "result": {"published": {}}}))
        .unwrap();
    publish.await.unwrap().unwrap();
    // Let every task settle; a close would have been sent by now.
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(requests.try_recv().is_err(), "a close was sent");
}

#[tokio::test(start_paused = true)]
async fn a_subscribe_that_hears_back_within_ten_timeouts_is_closed() {
    let timeout = Duration::from_secs(1);
    let (client, mut requests, answers) = scripted(timeout);
    let refused = client.events().subscribe(&[]).await;
    assert!(
        matches!(refused, Err(ClientError::TimedOut)),
        "{:?}",
        refused.err()
    );
    let subscribe = requests.recv().await.unwrap();
    tokio::time::sleep(timeout * 8).await;
    answers
        .send(json!({
            "type": "response",
            "id": subscribe["id"],
            "result": {"listening": {"subscription": 7}},
        }))
        .unwrap();
    let close = requests.recv().await.unwrap();
    assert_eq!(close["method"], "events.unsubscribe");
}
