// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An app's budget across its sessions: once spent, every turn of the app
//! stops on it, the app cannot purge itself to get it back, and the
//! shell's purge restarts the meter.

use isonomic_client::{Agents, ClientError};
use isonomic_proto::agents::schema::{Event, TurnStop};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";

fn manifest() -> Manifest {
    Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(Default::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

/// A new session of the app, one turn in it, and how that turn stopped.
async fn turn(engine: &TestEngine, agents: &Agents, text: &str) -> Option<TurnStop> {
    let session = agents.create("test").await.unwrap();
    // Two model steps of 110 tokens each: a tool call, then a reply. The
    // meter is read as a step ends, so a turn can stop between them.
    engine.agents().with(|m| m.model.calls(&[("now", "{}")]));
    agents.send_text(&session, text).await.unwrap();
    let log = engine.agents().log(&session);
    log.into_iter().rev().find_map(|e| match e.event {
        Event::TurnEnd(t) => Some(t.stop),
        _ => None,
    })
}

#[tokio::test]
async fn the_shells_purge_restarts_the_apps_meter() {
    let engine = TestEngine::new();
    engine.agents().set_app_token_limit(Some(150));
    let chat = engine.app_client(&manifest()).agents();
    // The first turn passes the limit as it ends; from then on every
    // session of the app stops on the budget.
    turn(&engine, &chat, "What time is it?").await;
    let spent = turn(&engine, &chat, "And now?").await;
    assert_eq!(spent, Some(TurnStop::Budget));
    // The app's own purge is refused and gives nothing back.
    match chat.purge(Some(CHAT)).await {
        Err(ClientError::Engine(e)) => assert_eq!(e.code, ErrorCode::CapabilityDenied),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(turn(&engine, &chat, "Still?").await, Some(TurnStop::Budget));
    // The shell's purge clears the meter with the sessions.
    engine.client().agents().purge(Some(CHAT)).await.unwrap();
    assert_eq!(turn(&engine, &chat, "Hello").await, Some(TurnStop::Done));
    assert_eq!(turn(&engine, &chat, "Again?").await, Some(TurnStop::Budget));
}
