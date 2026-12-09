// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Streams dropped together, as when a window with many views closes: each
//! one is closed on the engine exactly once, however many there are.

use isonomic_proto::manifest::{AgentsAccess, Schema, SqlAccess};
use isonomic_proto::{Capabilities, Json, Manifest, Rows, SqlValue};
use isonomic_testkit::TestEngine;

fn manifest() -> Manifest {
    Manifest {
        id: "com.isonomic.drops".into(),
        name: "Drops app".into(),
        version: "0.1.0".into(),
        icon: "bolt".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            sql: Some(SqlAccess { schemas: vec![] }),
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
