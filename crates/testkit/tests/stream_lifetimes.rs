// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Streams that outlive what they were opened on: a stream kept across a
//! reconnect and dropped afterwards, live queries flooded with changes,
//! and publishers racing on one scope.

use std::time::Duration;

use isonomic_client::{AppClient, Client};
use isonomic_proto::manifest::{Schema, SqlAccess};
use isonomic_proto::sql::Column;
use isonomic_proto::{Capabilities, Json, Manifest, Rows, SqlValue};
use isonomic_testkit::TestEngine;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

fn manifest(name: &str) -> Manifest {
    Manifest {
        id: format!("com.isonomic.{name}"),
        name: name.into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess::default()),
            ..Capabilities::default()
        },
        schemas: vec![Schema {
            name: name.replace('-', "_"),
        }],
    }
}

async fn restart(engine: &TestEngine, client: &Client) {
    let mut live = client.live();
    engine.go_offline();
    let down = live.wait_for(|l| !l.connected);
    timeout(LIMIT, down).await.unwrap().unwrap();
    engine.go_online();
    let up = live.wait_for(|l| l.connected);
    timeout(LIMIT, up).await.unwrap().unwrap();
}

fn number(n: i64) -> Json {
    Json(serde_json::json!(n))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_from_before_a_reconnect_does_not_close_its_successor_when_dropped() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let app: AppClient = shell.scoped(engine.grant(&manifest("lifetimes")));
    let mut old_events = app.events().subscribe(&[]).await.unwrap();
    let old_query = app.sql().live("select 1", vec![]).await.unwrap();

    restart(&engine, &shell).await;
    // The old streams ended with their connection.
    let ended = timeout(LIMIT, old_events.next()).await.unwrap();
    assert_eq!(ended, None);

    // The engine numbers each connection's subscriptions from the start,
    // so the successors carry the ids the old streams had.
    let mut events = app.events().subscribe(&[]).await.unwrap();
    let mut query = app.sql().live("select 1", vec![]).await.unwrap();
    assert_eq!(events.subscription(), old_events.subscription());
    assert_eq!(query.subscription(), old_query.subscription());

    // Dropping what the old connection held must close nothing on this one.
    drop(old_events);
    drop(old_query);
    app.events()
        .publish("after", number(7), None)
        .await
        .unwrap();
    let heard = timeout(LIMIT, events.next())
        .await
        .expect("the new event stream was closed by the old one's drop");
    assert_eq!(heard.map(|e| e.data), Some(number(7)));
    let rows = Rows {
        columns: vec![Column {
            name: "n".into(),
            kind: "integer".into(),
        }],
        rows: vec![vec![SqlValue::Int(7)]],
    };
    engine.sql().respond("lifetimes", "select 1", rows.clone());
    let changed = timeout(LIMIT, query.changed())
        .await
        .expect("the new live query was closed by the old one's drop");
    assert_eq!(changed, Some(&rows));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_query_flooded_with_changes_ends_on_the_last_result() {
    const CHANGES: i64 = 3_000;
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("flooded"));
    let mut query = app.sql().live("select n from t", vec![]).await.unwrap();
    let rows = |n: i64| Rows {
        columns: vec![Column {
            name: "n".into(),
            kind: "integer".into(),
        }],
        rows: vec![vec![SqlValue::Int(n)]],
    };
    // Far more changes than any queue on the way holds, with nobody reading.
    for n in 1..=CHANGES {
        engine
            .sql()
            .respond("flooded", "select  n\nfrom t", rows(n));
    }
    let mut seen = 0;
    let last = async {
        while seen != CHANGES {
            let changed = query.changed().await.expect("the live query ended");
            let Some(SqlValue::Int(n)) = changed.get(0, "n") else {
                panic!("{changed:?}");
            };
            // Results may be skipped, never replayed out of order.
            assert!(*n > seen, "{n} after {seen}");
            seen = *n;
        }
    };
    timeout(LIMIT, last)
        .await
        .expect("the live query never reached the newest result");
    assert_eq!(query.rows(), &rows(CHANGES));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_publishers_each_keep_their_order_for_every_subscriber() {
    const PUBLISHERS: usize = 8;
    const EACH: i64 = 150;
    let engine = TestEngine::new();
    let token = engine.grant(&manifest("racing"));
    // Two windows, each with two tabs listening.
    let windows = [engine.client(), engine.client()];
    let mut listeners = Vec::new();
    for window in &windows {
        for _ in 0..2 {
            let tab = window.scoped(token.clone());
            let mut events = tab.events().subscribe(&["tick", "done"]).await.unwrap();
            listeners.push(tokio::spawn(async move {
                let mut last = [0i64; PUBLISHERS];
                let mut heard = 0;
                loop {
                    let event = events.next().await.expect("the stream ended");
                    if event.topic == "done" {
                        return heard;
                    }
                    let from: usize = event.sender.unwrap().parse().unwrap();
                    let n: i64 = event.data.decode().unwrap();
                    assert!(n > last[from], "publisher {from}: {n} after {}", last[from]);
                    last[from] = n;
                    heard += 1;
                }
            }));
        }
    }
    let mut publishers = Vec::new();
    for from in 0..PUBLISHERS {
        let tab = windows[from % 2].scoped(token.clone());
        publishers.push(tokio::spawn(async move {
            let sender = from.to_string();
            for n in 1..=EACH {
                let events = tab.events();
                let sent = events.publish("tick", number(n), Some(&sender));
                sent.await.unwrap();
            }
        }));
    }
    for publisher in publishers {
        timeout(LIMIT, publisher).await.unwrap().unwrap();
    }
    let tab = windows[0].scoped(token);
    tab.events().publish("done", number(0), None).await.unwrap();
    for listener in listeners {
        let heard = timeout(LIMIT, listener)
            .await
            .expect("a listener never heard the last event")
            .unwrap();
        // At most once: some may be missed under load, none repeated.
        assert!(heard <= PUBLISHERS * EACH as usize, "{heard}");
        assert!(heard > 0);
    }
}
