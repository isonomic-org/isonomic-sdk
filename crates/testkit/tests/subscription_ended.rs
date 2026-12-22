// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `subscription_ended`: the engine ends a live query when its token is
//! revoked or its app may no longer read the schema, and any stream when
//! it shuts down; the client ends the matching stream and says why.

use std::time::Duration;

use isonomic_client::{ClientError, LiveQuery, SessionUpdate};
use isonomic_proto::agents::EndReason;
use isonomic_proto::manifest::{AgentsAccess, Schema, SqlAccess};
use isonomic_proto::sql::Column;
use isonomic_proto::{Capabilities, Manifest, Rows, SqlValue, SubscriptionEndReason};
use isonomic_testkit::{DownloadStep, Gate, TestEngine};

fn app(reads: &[&str]) -> Manifest {
    Manifest {
        id: "com.isonomic.chat".into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess {
                schemas: reads.iter().map(|s| s.to_string()).collect(),
            }),
            ..Default::default()
        },
        schemas: vec![Schema {
            name: "chat".into(),
        }],
    }
}

fn count(n: i64) -> Rows {
    Rows {
        columns: vec![Column {
            name: "n".into(),
            kind: "integer".into(),
        }],
        rows: vec![vec![SqlValue::Int(n)]],
    }
}

async fn within<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("timed out")
}

async fn ended(live: &mut LiveQuery) -> Option<SubscriptionEndReason> {
    assert!(within(live.changed()).await.is_none(), "the query goes on");
    live.ended()
}

const QUERY: &str = "select count(*) as n from people";

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_token_ends_its_live_queries() {
    let engine = TestEngine::new();
    let sql = engine.app_client(&app(&[])).sql();
    let mut live = sql.live(QUERY, vec![]).await.unwrap();
    assert_eq!(live.ended(), None);
    engine.revoke_all();
    assert_eq!(ended(&mut live).await, Some(SubscriptionEndReason::Revoked));
    // Nothing more comes, and the reason stays.
    assert!(within(live.changed()).await.is_none());
    assert_eq!(live.ended(), Some(SubscriptionEndReason::Revoked));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manifest_that_drops_a_listed_schema_ends_queries_on_it() {
    let engine = TestEngine::new();
    let sql = engine.app_client(&app(&["contacts"])).sql();
    let mut theirs = sql.in_schema("contacts").live(QUERY, vec![]).await.unwrap();
    let mut own = sql.live(QUERY, vec![]).await.unwrap();

    // The same manifest again changes nothing.
    engine.grant(&app(&["contacts"]));
    engine.sql().respond("contacts", QUERY, count(3));
    assert_eq!(within(theirs.changed()).await.unwrap(), &count(3));

    // Without `contacts`, the query on it ends; the one on its own schema
    // goes on, and so does the token.
    engine.grant(&app(&[]));
    assert_eq!(
        ended(&mut theirs).await,
        Some(SubscriptionEndReason::AccessLost)
    );
    engine.sql().respond("chat", QUERY, count(5));
    assert_eq!(within(own.changed()).await.unwrap(), &count(5));
    assert_eq!(own.ended(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn ending_every_subscription_ends_queries_events_and_downloads() {
    let engine = TestEngine::new();
    let chat = engine.app_client(&app(&[]));
    let mut live = chat.sql().live(QUERY, vec![]).await.unwrap();
    let mut events = chat.events().subscribe(&["a"]).await.unwrap();
    engine.models().uninstall("chat-small");
    engine.models().script_download(
        "chat-small",
        vec![DownloadStep::Progress(1), DownloadStep::Hold(Gate::new())],
    );
    let mut download = engine
        .client()
        .models()
        .download("chat-small")
        .await
        .unwrap();

    engine.end_subscriptions(SubscriptionEndReason::EngineShutdown);
    let shutdown = Some(SubscriptionEndReason::EngineShutdown);
    assert_eq!(ended(&mut live).await, shutdown);
    assert!(within(events.next()).await.is_none());
    assert_eq!(events.ended(), shutdown);
    let end = loop {
        match within(download.next()).await {
            Some(Ok(progress)) => assert!(progress.outcome.is_none()),
            Some(Err(error)) => break error,
            None => panic!("the download stream ended with no reason"),
        }
    };
    assert!(matches!(
        end,
        ClientError::Ended(SubscriptionEndReason::EngineShutdown)
    ));
    assert!(within(download.next()).await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manifest_without_sql_ends_queries_on_its_own_schemas_too() {
    let engine = TestEngine::new();
    let sql = engine.app_client(&app(&[])).sql();
    let mut own = sql.live(QUERY, vec![]).await.unwrap();
    let mut without = app(&[]);
    without.capabilities.sql = None;
    engine.grant(&without);
    assert_eq!(
        ended(&mut own).await,
        Some(SubscriptionEndReason::AccessLost)
    );
    // An ended query is not unsubscribed when dropped.
    drop(own);
    let refused = sql.query(QUERY, vec![]).await;
    assert!(matches!(refused, Err(ClientError::Engine(_))));
    let unsubscribes = engine
        .calls()
        .iter()
        .filter(|c| c.method == "sql.unsubscribe")
        .count();
    assert_eq!(unsubscribes, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_stream_ends_with_its_own_reason_or_as_a_dropped_connection() {
    let engine = TestEngine::new();
    let manifest = Manifest {
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        ..app(&[])
    };
    let chat = engine.app_client(&manifest);
    let session = chat.agents().create("chat").await.unwrap();
    let from = engine.agents().log(&session).last().map(|e| e.seq).unwrap();

    let mut stream = chat.agents().subscribe(&session, from).await.unwrap();
    engine.end_subscriptions(SubscriptionEndReason::EngineShutdown);
    assert_eq!(
        within(stream.next()).await,
        Some(SessionUpdate::Ended(EndReason::EngineShutdown))
    );
    assert!(within(stream.next()).await.is_none());

    // A reason sessions do not have ends it with no `Ended`, so the caller
    // subscribes again from `last_seq()`.
    let mut stream = chat.agents().subscribe(&session, from).await.unwrap();
    engine.end_subscriptions(SubscriptionEndReason::Other);
    assert!(within(stream.next()).await.is_none());
    assert!(chat.agents().subscribe(&session, from).await.is_ok());
}

// The engine answers a subscribe before it keeps the subscription, so an
// end that comes right after the answer must still reach it.
#[tokio::test(flavor = "multi_thread")]
async fn an_end_right_after_the_answer_is_not_missed() {
    let engine = TestEngine::new();
    let manifest = Manifest {
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..app(&["contacts"]).capabilities
        },
        ..app(&["contacts"])
    };
    let chat = engine.app_client(&manifest);
    let session = chat.agents().create("chat").await.unwrap();
    for _ in 0..50 {
        let mut stream = chat.agents().subscribe(&session, 0).await.unwrap();
        let mut events = chat.events().subscribe(&["a"]).await.unwrap();
        engine.end_subscriptions(SubscriptionEndReason::EngineShutdown);
        let end = loop {
            match within(stream.next()).await {
                Some(SessionUpdate::Event(_)) => continue,
                other => break other,
            }
        };
        assert_eq!(end, Some(SessionUpdate::Ended(EndReason::EngineShutdown)));
        assert!(within(events.next()).await.is_none());
        assert_eq!(events.ended(), Some(SubscriptionEndReason::EngineShutdown));
    }
    for _ in 0..50 {
        engine.grant(&manifest);
        let sql = chat.sql().in_schema("contacts");
        let mut live = sql.live(QUERY, vec![]).await.unwrap();
        engine.grant(&Manifest {
            capabilities: Capabilities {
                sql: Some(SqlAccess { schemas: vec![] }),
                ..manifest.capabilities.clone()
            },
            ..manifest.clone()
        });
        assert_eq!(
            ended(&mut live).await,
            Some(SubscriptionEndReason::AccessLost)
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ended_session_stream_is_not_unsubscribed_when_dropped() {
    let engine = TestEngine::new();
    let manifest = Manifest {
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        ..app(&[])
    };
    let chat = engine.app_client(&manifest);
    let session = chat.agents().create("chat").await.unwrap();
    let from = engine.agents().log(&session).last().map(|e| e.seq).unwrap();
    let unsubscribes = || {
        engine
            .calls()
            .iter()
            .filter(|c| c.method == "sessions.unsubscribe")
            .count()
    };

    // `session_ended` (revoked), `subscription_ended` with a reason
    // sessions have, and one with a reason they do not: each ends the
    // stream on the engine, so dropping it sends nothing.
    for reason in [
        SubscriptionEndReason::Revoked,
        SubscriptionEndReason::EngineShutdown,
        SubscriptionEndReason::Other,
    ] {
        let mut stream = chat.agents().subscribe(&session, from).await.unwrap();
        engine.end_subscriptions(reason);
        loop {
            match within(stream.next()).await {
                Some(SessionUpdate::Event(_)) => continue,
                Some(SessionUpdate::Ended(_)) | None => break,
                Some(other) => panic!("unexpected {other:?}"),
            }
        }
        drop(stream);
    }
    // A call after the drops comes after anything they sent.
    let open = chat.agents().subscribe(&session, from).await.unwrap();
    assert_eq!(unsubscribes(), 0);

    // A stream still open is unsubscribed when dropped.
    drop(open);
    within(engine.wait_for_calls("sessions.unsubscribe", 1)).await;
    assert_eq!(unsubscribes(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ended_status_subscription_clears_the_system_view() {
    let engine = TestEngine::new();
    let client = engine.client();
    let mut live = client.live();
    within(live.wait_for(|view| view.system.is_some()))
        .await
        .unwrap();
    engine.models().set_remote_enabled(true);
    let mut remote = client.remote_state();
    within(remote.wait_for(|on| *on == Some(true)))
        .await
        .unwrap();
    engine.end_subscriptions(SubscriptionEndReason::EngineShutdown);
    within(live.wait_for(|view| view.system.is_none()))
        .await
        .unwrap();
    assert!(client.live().borrow().connected);
    // What the status subscription told is forgotten with it.
    within(remote.wait_for(|on| on.is_none())).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ended_settings_stream_says_why_and_is_not_unsubscribed() {
    let engine = TestEngine::new();
    let client = engine.client();
    let mut stream = client.settings().subscribe().await.unwrap();
    engine.end_subscriptions(SubscriptionEndReason::EngineShutdown);
    assert!(within(stream.next()).await.is_none());
    assert_eq!(stream.ended(), Some(SubscriptionEndReason::EngineShutdown));
    drop(stream);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let unsubscribes = engine
        .calls()
        .iter()
        .filter(|c| c.method == "settings.unsubscribe")
        .count();
    assert_eq!(unsubscribes, 0);
}
