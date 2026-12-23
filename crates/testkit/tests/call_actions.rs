// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's tokens on calls of the model's, end to end through the
//! wire: the window mints one with `calls.user_action` for an ask card's
//! answer (`tools.result`) or an action on a shown component
//! (`sessions.send`), and the engine takes either only with it.

use isonomic_client::{AppClient, Client, ClientError};
use isonomic_proto::agents::ask::{ask_tool_spec, ASK_SPECS};
use isonomic_proto::agents::schema::{Event, ToolCall, ToolOutcome};
use isonomic_proto::agents::{Block, CallId, CallTarget, ClientToolResult, SessionId};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;
use serde_json::json;

const CHAT: &str = "com.isonomic.chat";
const FORM: &str =
    r#"{"title": "Book the table", "fields": [{"name": "name", "label": "Name", "kind": "text"}]}"#;
const ANSWER: &str = r#"{"answered":true,"values":{"name":"Ana"}}"#;
const SKIPPED: &str = r#"{"answered":false,"reason":"skipped"}"#;
const CARDS: &str =
    r#"{"cards":[{"title":"A"},{"title":"B"},{"title":"C"}],"fallback_text":"A, B or C."}"#;

fn chat(engine: &TestEngine) -> AppClient {
    let manifest = Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            models: Some(ModelAccess {
                ids: vec!["chat-small".into()],
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    };
    engine.client().scoped(engine.grant(&manifest))
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(e)) => e.code,
        other => panic!("not an engine error: {other:?}"),
    }
}

fn calls(engine: &TestEngine, session: &SessionId, tool: &str) -> Vec<ToolCall> {
    let log = engine.agents().log(session).into_iter();
    let call = |e: isonomic_proto::agents::SessionEvent| match e.event {
        Event::ToolCall(call) if call.tool == tool => Some(call),
        _ => None,
    };
    log.filter_map(call).collect()
}

fn outcomes(engine: &TestEngine, session: &SessionId) -> Vec<ToolOutcome> {
    let log = engine.agents().log(session).into_iter();
    let result = |e: isonomic_proto::agents::SessionEvent| match e.event {
        Event::ToolResult(r) => Some(r.outcome),
        _ => None,
    };
    log.filter_map(result).collect()
}

/// A chat session with an open `ask_form` call.
async fn asking(engine: &TestEngine, app: &AppClient) -> (SessionId, CallId) {
    let agents = app.agents();
    let session = agents.create("chat").await.unwrap();
    let specs = ASK_SPECS.iter().map(ask_tool_spec).collect();
    agents.register_client_tools(&session, specs).await.unwrap();
    engine
        .agents()
        .with(|host| host.model.calls(&[("ask_form", FORM)]));
    agents.send_text(&session, "Book a table.").await.unwrap();
    let call = calls(engine, &session, "ask_form").pop().unwrap().call;
    (session, call)
}

fn answer(session: &SessionId, call: &CallId, text: &str) -> ClientToolResult {
    ClientToolResult {
        session: session.clone(),
        call: call.clone(),
        content: vec![Block::text(text)],
        error: None,
        user_action: None,
    }
}

async fn mint(
    shell: &Client,
    session: &SessionId,
    call: &CallId,
    target: CallTarget,
) -> Result<isonomic_proto::agents::UserActionToken, ClientError> {
    let agents = shell.agents();
    agents
        .call_user_action(session, call, target, Some(CHAT))
        .await
}

#[tokio::test]
async fn an_answer_with_values_goes_only_with_the_token_the_window_minted_for_it() {
    let engine = TestEngine::new();
    let app = chat(&engine);
    let (session, call) = asking(&engine, &app).await;
    let agents = app.agents();
    let shell = engine.client();
    // No token, or one the shell minted for itself: refused, still open.
    let none = agents.tool_result(answer(&session, &call, ANSWER)).await;
    assert_eq!(code(none), ErrorCode::MissingUserAction);
    let own = shell.agents();
    let own = own.call_user_action(&session, &call, CallTarget::Result, None);
    let mut with_shells = answer(&session, &call, ANSWER);
    with_shells.user_action = Some(own.await.unwrap());
    let refused = agents.tool_result(with_shells).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction);
    // A token for an action is not one for an answer.
    let wrong = mint(&shell, &session, &call, CallTarget::Action).await;
    assert_eq!(code(wrong), ErrorCode::NotFound);
    assert!(outcomes(&engine, &session).is_empty(), "the ask is open");
    // The window's token for this app and this call: taken.
    let mut result = answer(&session, &call, ANSWER);
    result.user_action = Some(
        mint(&shell, &session, &call, CallTarget::Result)
            .await
            .unwrap(),
    );
    agents.tool_result(result).await.unwrap();
    assert_eq!(outcomes(&engine, &session), [ToolOutcome::Ok]);
    // Answered: nothing more is minted for it.
    let after = mint(&shell, &session, &call, CallTarget::Result).await;
    assert_eq!(code(after), ErrorCode::NotFound);
}

#[tokio::test]
async fn a_skip_needs_no_token_and_apps_never_mint() {
    let engine = TestEngine::new();
    let app = chat(&engine);
    let (session, call) = asking(&engine, &app).await;
    let agents = app.agents();
    let minted = agents.call_user_action(&session, &call, CallTarget::Result, Some(CHAT));
    assert_eq!(code(minted.await), ErrorCode::CapabilityDenied);
    let skip = answer(&session, &call, SKIPPED);
    agents.tool_result(skip).await.unwrap();
    assert_eq!(outcomes(&engine, &session), [ToolOutcome::Ok]);
}

/// A session of a preset that finds `show_cards`, with the cards shown.
async fn shown(engine: &TestEngine, app: &AppClient) -> (SessionId, CallId) {
    let agents = app.agents();
    let text = agents.preset("chat").await.unwrap().text;
    let tools = "tools = [\"show_table\", \"show_steps\", \"show_metrics\", \"show_chart\"]\n";
    let tiered = text
        .replace("id = \"chat\"", "id = \"chat-tier\"")
        .replace(tools, &format!("{tools}found = [\"show_cards\"]\n"));
    assert!(tiered.contains("found = [\"show_cards\"]"));
    // An app's own preset names a model its manifest allows.
    let tiered = tiered.replace("local:default", "chat-small");
    let tiered = tiered.replace("local:smallest", "chat-small");
    agents.put_preset(&tiered).await.unwrap();
    let session = agents.create("chat-tier").await.unwrap();
    engine.agents().with(|host| {
        host.model
            .calls(&[("find_widget", r#"{"name":"show_cards"}"#)]);
        host.model.calls(&[("show_cards", CARDS)]);
        host.model.text("Here are three.");
    });
    agents
        .send_text(&session, "Options, please.")
        .await
        .unwrap();
    let call = calls(engine, &session, "show_cards").pop().unwrap().call;
    (session, call)
}

fn pick(call: &CallId, index: u32) -> Vec<Block> {
    let value = json!({"component": "show_cards", "call": call.as_str(), "action": "pick", "values": {"index": index}});
    let value = serde_json::from_value(value).unwrap();
    vec![Block::text("This one."), Block::Json { value }]
}

#[tokio::test]
async fn a_component_takes_one_action_and_only_with_the_persons_token() {
    let engine = TestEngine::new();
    let app = chat(&engine);
    let (session, call) = shown(&engine, &app).await;
    let agents = app.agents();
    let shell = engine.client();
    let refused = agents.send(&session, pick(&call, 0)).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction);
    let token = mint(&shell, &session, &call, CallTarget::Action)
        .await
        .unwrap();
    engine.agents().reply("Booked A.");
    agents
        .send_action(&session, pick(&call, 0), token)
        .await
        .unwrap();
    // Frozen once it took one: nothing more is minted for it.
    let again = mint(&shell, &session, &call, CallTarget::Action).await;
    assert_eq!(code(again), ErrorCode::NotFound);
    let void = engine
        .agents()
        .call_action(Some(CHAT), &session, &call, CallTarget::Action);
    let second = agents.send_action(&session, pick(&call, 2), void).await;
    assert_eq!(code(second), ErrorCode::MissingUserAction);
}
