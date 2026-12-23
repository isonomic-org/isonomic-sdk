// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An ask from call to answer through the app's context: the window mints
//! the person's token for the ask card while they act, and the answer goes
//! with it.

use std::sync::{Arc, Mutex};

use isonomic_app::{AppContext, MemorySettings, ShellUserActions, UserActionError};
use isonomic_client::AppClient;
use isonomic_proto::agents::ask::{ask_tool_spec, ASK_SPECS};
use isonomic_proto::agents::schema::Event;
use isonomic_proto::agents::{Block, CallId, CallTarget, ClientToolResult, SessionId};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";
const FORM: &str =
    r#"{"title": "Book the table", "fields": [{"name": "name", "label": "Name", "kind": "text"}]}"#;
const ANSWER: &str = r#"{"answered":true,"values":{"name":"Ana"}}"#;

fn manifest() -> Manifest {
    Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

/// Chat's client and a session with an `ask_form` call open.
async fn asking(engine: &TestEngine) -> (AppClient, SessionId, CallId) {
    let client = engine.client().scoped(engine.grant(&manifest()));
    let agents = client.agents();
    let session = agents.create("chat").await.unwrap();
    let specs = ASK_SPECS.iter().map(ask_tool_spec).collect();
    agents.register_client_tools(&session, specs).await.unwrap();
    engine
        .agents()
        .with(|host| host.model.calls(&[("ask_form", FORM)]));
    agents.send_text(&session, "Book a table.").await.unwrap();
    let call = engine
        .agents()
        .log(&session)
        .into_iter()
        .find_map(|e| match e.event {
            Event::ToolCall(c) if c.tool == "ask_form" => Some(c.call),
            _ => None,
        });
    (client, session, call.expect("an open ask"))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_is_answered_with_the_token_minted_inside_the_persons_input() {
    let engine = TestEngine::new();
    let (client, session, call) = asking(&engine).await;
    let acting = Arc::new(Mutex::new(false));
    let now = acting.clone();
    let source = ShellUserActions::new(engine.client().agents(), move |_| *now.lock().unwrap());
    let store = Arc::new(MemorySettings::default());
    let (cx, _) = AppContext::new(CHAT, client.clone(), store.clone());
    let cx = cx.with_user_actions(Arc::new(source));
    let target = CallTarget::Result;
    let refused = cx.call_user_action(&session, &call, target).await;
    assert_eq!(refused, Err(UserActionError::NoUserInput));
    *acting.lock().unwrap() = true;
    let token = cx.call_user_action(&session, &call, target).await.unwrap();
    let result = ClientToolResult {
        session: session.clone(),
        call: call.clone(),
        content: vec![Block::text(ANSWER)],
        error: None,
        user_action: Some(token),
    };
    client.agents().tool_result(result).await.unwrap();
    // Without a source the window gives no token at all.
    let (bare, _) = AppContext::new(CHAT, client, store);
    let none = bare.call_user_action(&session, &call, target).await;
    assert_eq!(none, Err(UserActionError::Unavailable));
}
