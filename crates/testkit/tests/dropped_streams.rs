// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Streams dropped together, as when a window with many views closes: each
//! one is closed on the engine exactly once, however many there are.

use std::time::Duration;

use isonomic_proto::manifest::{AgentsAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::{Capabilities, Json, Manifest, Message, Rows, SqlValue, StreamRequest};
use isonomic_testkit::{Gate, Step, TestEngine};

fn manifest() -> Manifest {
    Manifest {
        id: "com.isonomic.drops".into(),
        name: "Drops app".into(),
        version: "0.1.0".into(),
        icon: "bolt".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            sql: Some(SqlAccess { schemas: vec![] }),
            models: Some(ModelAccess {
                any: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![Schema {
            name: "drops".into(),
        }],
    }
}

fn count(engine: &TestEngine, method: &str) -> usize {
    engine
        .calls()
        .iter()
        .filter(|call| call.method == method)
        .count()
}

async fn drop_sessions_together(n: usize) {
    let engine = TestEngine::new();
    let agents = engine.app_client(&manifest()).agents();
    let session = agents.create("test").await.unwrap();
    let mut streams = Vec::with_capacity(n);
    for _ in 0..n {
        streams.push(agents.subscribe(&session, 0).await.unwrap());
    }
    drop(streams);
    // Each close goes out before any call made after the drop, and the
    // engine answers a connection's calls in order: once this returns,
    // every close has reached it.
    agents.open(&session).await.unwrap();
    assert_eq!(count(&engine, "sessions.unsubscribe"), n);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn three_hundred_session_streams_dropped_together_are_all_closed() {
    drop_sessions_together(300).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_thousand_session_streams_dropped_together_are_all_closed() {
    drop_sessions_together(2_000).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn event_streams_dropped_together_are_all_closed() {
    let engine = TestEngine::new();
    let events = engine.app_client(&manifest()).events();
    let mut streams = Vec::new();
    for _ in 0..300 {
        streams.push(events.subscribe(&["a"]).await.unwrap());
    }
    drop(streams);
    events
        .publish("b", Json::new(&1).unwrap(), None)
        .await
        .unwrap();
    assert_eq!(count(&engine, "events.unsubscribe"), 300);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_queries_dropped_together_are_all_closed() {
    let engine = TestEngine::new();
    let sql = engine.app_client(&manifest()).sql();
    let query = "select n from counts";
    let rows = Rows {
        columns: vec![],
        rows: vec![vec![SqlValue::Int(1)]],
    };
    engine.sql().respond("drops", query, rows);
    let mut streams = Vec::new();
    for _ in 0..300 {
        streams.push(sql.live(query, vec![]).await.unwrap());
    }
    drop(streams);
    sql.query(query, vec![]).await.unwrap();
    assert_eq!(count(&engine, "sql.unsubscribe"), 300);
}

async fn within<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("timed out")
}

/// The last streams dropped also drop the last client handle: their
/// closes still reach the engine before the connection ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn streams_holding_the_last_client_handle_are_all_closed() {
    for _ in 0..50 {
        let engine = TestEngine::new();
        engine
            .models()
            .script("chat-small", vec![Step::Hold(Gate::new())]);
        let client = engine.app_client(&manifest());
        let session = client.agents().create("test").await.unwrap();
        let mut sessions = Vec::new();
        let mut events = Vec::new();
        for _ in 0..40 {
            sessions.push(client.agents().subscribe(&session, 0).await.unwrap());
            events.push(client.events().subscribe(&["a"]).await.unwrap());
        }
        let request = StreamRequest {
            messages: vec![Message::user("hi")],
            ..Default::default()
        };
        let model = client.models().stream(request).await.unwrap();
        drop(client);
        drop((sessions, events));
        drop(model);
        within(engine.wait_for_calls("sessions.unsubscribe", 40)).await;
        within(engine.wait_for_calls("events.unsubscribe", 40)).await;
        within(engine.models().wait_for_cancels(1)).await;
    }
}

/// A model stream alone holding the last handle, as in `models.rs`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_model_stream_holding_the_last_handle_is_cancelled() {
    for _ in 0..50 {
        let engine = TestEngine::new();
        engine
            .models()
            .script("chat-small", vec![Step::Hold(Gate::new())]);
        let request = StreamRequest {
            messages: vec![Message::user("hi")],
            ..Default::default()
        };
        let models = engine.app_client(&manifest()).models();
        let stream = models.stream(request).await.unwrap();
        drop(models);
        drop(stream);
        within(engine.models().wait_for_cancels(1)).await;
    }
}
