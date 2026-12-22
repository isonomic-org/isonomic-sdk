// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Stress against the in-memory engine: many calls at once on one
//! connection, large blobs, a long session of calls with the engine going
//! away and coming back, and subscriptions across reconnects.
//!
//! The tests marked `#[ignore]` assert what should happen and fail today;
//! each names the problem it shows. Run them with `-- --ignored`.

use std::time::Duration;

use isonomic_client::{AppClient, Client, EventStream};
use isonomic_proto::manifest::BlobAccess;
use isonomic_proto::{Call, Capabilities, ErrorCode, Json, Manifest};
use isonomic_testkit::{Interface, TestEngine};
use serde_json::json;

fn app(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Stress app".into(),
        version: "0.1.0".into(),
        icon: "bolt".into(),
        capabilities: Capabilities {
            blobs: Some(BlobAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

/// An app linked into the window, on the window's connection: its live
/// view carries the status the window's connection subscribes to, so a
/// reconnect is complete once that has arrived again.
fn in_window(engine: &TestEngine, id: &str) -> AppClient {
    engine.client().scoped(engine.grant(&app(id)))
}

fn data(n: u64) -> Json {
    Json::new(&json!({ "n": n })).unwrap()
}

async fn connected(live: &mut tokio::sync::watch::Receiver<isonomic_client::Live>, up: bool) {
    let wait = live.wait_for(|l| l.connected == up && (!up || l.system.is_some()));
    tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .unwrap_or_else(|_| panic!("connected never became {up}"))
        .expect("the client stopped");
}

async fn next_n(stream: &mut EventStream) -> Option<u64> {
    let event = tokio::time::timeout(Duration::from_millis(500), stream.next())
        .await
        .ok()??;
    let value: serde_json::Value = event.data.decode().unwrap();
    value["n"].as_u64()
}

/// Take the engine away and bring it back, waiting for the client each way.
async fn bounce(engine: &TestEngine, client: &AppClient) {
    let mut live = client.live();
    engine.go_offline();
    connected(&mut live, false).await;
    engine.go_online();
    connected(&mut live, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_tasks_share_one_connection_and_every_call_is_answered() {
    let engine = TestEngine::new();
    let client = in_window(&engine, "com.isonomic.stress");
    let mut listener = client.events().subscribe(&["load"]).await.unwrap();
    let mut tasks = Vec::new();
    for t in 0..32u64 {
        let events = client.events();
        tasks.push(tokio::spawn(async move {
            for i in 0..50u64 {
                events
                    .publish("load", data(t * 1000 + i), None)
                    .await
                    .unwrap();
            }
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    // Every event arrives once, and each task's events in the order sent.
    let mut last = [None::<u64>; 32];
    for _ in 0..32 * 50 {
        let n = next_n(&mut listener).await.expect("an event");
        let (t, i) = ((n / 1000) as usize, n % 1000);
        assert!(last[t].is_none_or(|prev| prev < i), "task {t} out of order");
        last[t] = Some(i);
    }
    assert!(last.iter().all(|l| *l == Some(49)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn large_blobs_round_trip_byte_for_byte_while_other_calls_run() {
    let engine = TestEngine::new();
    let client = in_window(&engine, "com.isonomic.stress");
    let blobs = client.blobs();
    let original: Vec<u8> = (0..8 * 1024 * 1024u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let events = client.events();
    let chatter = tokio::spawn(async move {
        for i in 0..200 {
            events.publish("noise", data(i), None).await.unwrap();
        }
    });
    let info = blobs
        .put("application/octet-stream", &original)
        .await
        .unwrap();
    assert!(info.complete());
    let (_, back) = blobs.get(&info.handle).await.unwrap();
    assert!(back == original, "the bytes read back differ");
    chatter.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_session_of_calls_survives_the_engine_going_away_many_times() {
    let engine = TestEngine::new();
    let client = in_window(&engine, "com.isonomic.stress");
    let events = client.events();
    for round in 0..20u64 {
        for i in 0..100 {
            events
                .publish("long", data(round * 100 + i), None)
                .await
                .unwrap();
        }
        bounce(&engine, &client).await;
        // A fresh subscription after each reconnect hears what is sent.
        let mut stream = events.subscribe(&["long"]).await.unwrap();
        events.publish("long", data(round), None).await.unwrap();
        assert_eq!(next_n(&mut stream).await, Some(round));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn calls_made_while_the_engine_is_away_fail_fast() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let mut live = shell.live();
    connected(&mut live, true).await;
    engine.go_offline();
    connected(&mut live, false).await;
    let started = std::time::Instant::now();
    for _ in 0..100 {
        assert!(shell.status().await.is_err());
    }
    assert!(started.elapsed() < Duration::from_secs(2));
    engine.go_online();
    connected(&mut live, true).await;
    shell.status().await.unwrap();
}

/// Subscription ids are per connection, so a stream from before a
/// reconnect can carry the same id as a new one. Dropping the old stream
/// must not end the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_stream_from_before_a_reconnect_leaves_the_new_one_open() {
    let engine = TestEngine::new();
    let client = in_window(&engine, "com.isonomic.stress");
    let events = client.events();
    let old = events.subscribe(&["a"]).await.unwrap();
    bounce(&engine, &client).await;
    let mut new = events.subscribe(&["a"]).await.unwrap();
    assert_eq!(old.subscription(), new.subscription(), "ids are reused");
    drop(old);
    // A round trip, so the unsubscribe from the drop has been handled.
    events.publish("other", data(0), None).await.unwrap();
    events.publish("a", data(7), None).await.unwrap();
    assert_eq!(next_n(&mut new).await, Some(7));
}

/// A subscribe whose caller gave up (a timeout, a `select!`) still opens a
/// subscription on the engine. Nothing ever closes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subscribe_given_up_on_is_closed_on_the_engine() {
    let engine = TestEngine::new();
    let client = in_window(&engine, "com.isonomic.stress");
    engine.slow(Interface::Events, Duration::from_millis(200));
    let events = client.events();
    let gave_up = tokio::time::timeout(Duration::from_millis(50), events.subscribe(&["a"])).await;
    assert!(gave_up.is_err());
    engine.slow(Interface::Events, Duration::ZERO);
    tokio::time::sleep(Duration::from_millis(400)).await;
    events.publish("a", data(1), None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let unsubscribed = engine
        .calls()
        .into_iter()
        .filter(|c| c.method == "events.unsubscribe")
        .count();
    assert_eq!(unsubscribed, 1, "the engine still holds the subscription");
}

/// `events.md`: unsubscribing from a subscription that is not open answers
/// `unknown_subscription`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsubscribing_twice_answers_unknown_subscription() {
    let engine = TestEngine::new();
    let shell: Client = engine.client();
    let mut live = shell.live();
    connected(&mut live, true).await;
    let manifest = app("com.isonomic.stress");
    let token = shell.grant(manifest).await.unwrap();
    let call = Call::EventsSubscribe {
        topics: vec![],
        app: None,
    };
    let scoped = shell.scoped(token);
    let (_, sub) = scoped.subscribe(call).await.unwrap();
    let id = sub.id();
    let unsubscribe = Call::EventsUnsubscribe { subscription: id };
    scoped.call(unsubscribe.clone()).await.unwrap();
    match scoped.call(unsubscribe).await {
        Err(isonomic_client::ClientError::Engine(e)) => {
            assert_eq!(e.code, ErrorCode::UnknownSubscription)
        }
        other => panic!("expected unknown_subscription, got {other:?}"),
    }
}
