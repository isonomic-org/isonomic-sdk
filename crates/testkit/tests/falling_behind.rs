// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Subscribers that fall behind, and changes made at the same moment. A
//! view or a live query may miss changes on the way, but once things are
//! quiet it must say what the engine says: a change lost for good leaves
//! it wrong until the next reconnect.

use std::time::Duration;

use isonomic_client::Client;
use isonomic_proto::connections::{AddConnection, ConnectionState, Server};
use isonomic_proto::sql::Column;
use isonomic_proto::{Rows, ServiceState, ServiceStatus, SqlValue};
use isonomic_testkit::{healthy, TestEngine};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

async fn connected(engine: &TestEngine) -> Client {
    let client = engine.client();
    let mut live = client.live();
    let ready = live.wait_for(|view| view.system.is_some());
    timeout(LIMIT, ready).await.unwrap().unwrap();
    client
}

fn service(name: &str, state: ServiceState, restarts: u32) -> ServiceStatus {
    ServiceStatus {
        state,
        restart_count: restarts,
        ..healthy(name, 1)
    }
}

/// Wait until the client's view of the services is the engine's.
async fn view_matches(client: &Client, engine: &TestEngine, what: &str) {
    let mut live = client.live();
    let wanted = engine.system();
    let same = live.wait_for(|view| view.system.as_ref() == Some(&wanted));
    if timeout(LIMIT, same).await.is_err() {
        let view = client.live().borrow().system.clone();
        panic!("{what}: the view stayed at {view:?}, the engine is at {wanted:?}");
    }
}

fn remote(name: &str) -> AddConnection {
    AddConnection {
        name: name.to_string(),
        key: None,
        server: Server::Remote {
            url: "https://tools.example.com/api".into(),
        },
        secret: None,
    }
}

/// Wait until the client's folded connection states are the engine's.
async fn connections_match(client: &Client, engine: &TestEngine, what: &str) {
    let wanted = engine.connections().list();
    let mut changes = client.connections().changes();
    let same = changes.wait_for(|states| wanted.iter().all(|c| states.get(&c.id) == Some(c)));
    if timeout(LIMIT, same).await.is_err() {
        let states = client.connections().changes().borrow().clone();
        panic!("{what}: the client holds {states:?}, the engine {wanted:?}");
    }
}

/// On one thread nothing of the engine or the client runs between two
/// lines of a test without an `await`, so a burst written that way is
/// larger than any stream by the time its subscriber next looks.
#[tokio::test(flavor = "current_thread")]
async fn a_change_followed_by_a_burst_elsewhere_still_reaches_the_view() {
    let engine = TestEngine::new();
    engine.set_service(healthy("cache", 2));
    let client = connected(&engine).await;
    // One change to the database, then hundreds to the cache: the first
    // is long gone from the stream when the subscriber reads it.
    engine.set_service(service("postgres", ServiceState::Degraded, 4));
    for restarts in 0..300 {
        engine.set_service(service("cache", ServiceState::Starting, restarts));
    }
    view_matches(&client, &engine, "after the burst").await;
    let view = client.live().borrow().system.clone().unwrap();
    assert_eq!(view.aggregate, ServiceState::Degraded);
    // And the stream is still live afterwards.
    engine.set_state("postgres", ServiceState::Healthy);
    view_matches(&client, &engine, "after the next change").await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_connection_change_followed_by_a_burst_elsewhere_still_reaches_the_shell() {
    let engine = TestEngine::new();
    let client = connected(&engine).await;
    let quiet = client.connections().add(remote("Design")).await.unwrap();
    let busy = client.connections().add(remote("Notes")).await.unwrap();
    let fake = engine.connections();
    fake.set_state(
        &quiet.id,
        ConnectionState::Failed,
        Some("It did not answer."),
    );
    for round in 0..300 {
        let state = match round % 2 {
            0 => ConnectionState::Connecting,
            _ => ConnectionState::Ready,
        };
        fake.set_state(&busy.id, state, None);
    }
    connections_match(&client, &engine, "after the burst").await;
    let states = client.connections().changes().borrow().clone();
    assert_eq!(states[&quiet.id].state, ConnectionState::Failed);
    assert_eq!(states[&busy.id].state, ConnectionState::Ready);
}

fn rows(text: &str) -> Rows {
    Rows {
        columns: vec![Column {
            name: "title".into(),
            kind: "text".into(),
        }],
        rows: vec![vec![SqlValue::Text(text.to_string())]],
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_live_query_that_fell_behind_other_queries_ends_on_its_newest_result() {
    let engine = TestEngine::new();
    let client = connected(&engine).await;
    let sql = engine.sql();
    sql.respond("trips", "select title from trips", rows("first"));
    let trips = client.sql().in_schema("trips");
    let mut live = trips.live("select title from trips", vec![]).await.unwrap();
    assert_eq!(live.rows(), &rows("first"));
    // Its result changes once; then another query's changes hundreds of
    // times, pushing that one change out of the engine's stream.
    sql.respond("trips", "select title from trips", rows("newest"));
    for n in 0..600 {
        sql.respond("trips", "select count(*) from trips", rows(&n.to_string()));
    }
    let newest = async {
        while let Some(result) = live.changed().await {
            if result == &rows("newest") {
                return;
            }
        }
        panic!("the live query ended");
    };
    if timeout(LIMIT, newest).await.is_err() {
        panic!("the live query stayed at {:?}", live.rows());
    }
    // Still live: the next change arrives too.
    sql.respond("trips", "select title from trips", rows("after"));
    let after = timeout(LIMIT, live.changed()).await.unwrap().cloned();
    assert_eq!(after, Some(rows("after")));
}

/// Changes made by many threads at once are applied in some order; every
/// subscriber must hear them in that order, or its last word differs
/// from the engine's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changes_made_at_once_reach_every_view_in_the_order_they_were_applied() {
    const THREADS: u32 = 8;
    const EACH: u32 = 40;
    for round in 0..150 {
        let engine = TestEngine::new();
        let client = connected(&engine).await;
        let other = connected(&engine).await;
        let added = client.connections().add(remote("Design")).await.unwrap();
        std::thread::scope(|scope| {
            for thread in 0..THREADS {
                let (engine, id) = (&engine, added.id.as_str());
                scope.spawn(move || {
                    for n in 0..EACH {
                        let restarts = thread * 1000 + n;
                        engine.set_service(service("postgres", ServiceState::Starting, restarts));
                        let error = format!("attempt {restarts}");
                        let fake = engine.connections();
                        fake.set_state(id, ConnectionState::Failed, Some(&error));
                    }
                });
            }
        });
        let what = format!("round {round}");
        view_matches(&client, &engine, &what).await;
        view_matches(&other, &engine, &what).await;
        connections_match(&client, &engine, &what).await;
        connections_match(&other, &engine, &what).await;
    }
}
