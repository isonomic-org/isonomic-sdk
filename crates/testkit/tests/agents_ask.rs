// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Ask widgets through the testkit's host: the app registers them as
//! client tools from the SDK's specs, the built-in `chat` preset keeps the
//! four it lists, a malformed call never reaches the app, and the app's
//! answer is the call's result.

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::agents::ask::{ask_spec, ask_tool_spec, validate_answer, ASK_SPECS};
use isonomic_proto::agents::schema::{Block, ErrorInfo, Event, ToolCall, ToolKind, ToolOutcome};
use isonomic_proto::agents::schema::{ToolResult, Value};
use isonomic_proto::agents::{ClientToolResult, SessionId};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

const FORM: &str =
    r#"{"title": "Book the table", "fields": [{"name": "name", "label": "Name", "kind": "text"}]}"#;
const BAD_FORM: &str = r#"{"title": "Book the table", "fields": []}"#;
const ANSWER: &str = r#"{"answered":true,"values":{"name":"Ana"}}"#;
const LISTED: [&str; 4] = ["ask_form", "ask_decisions", "ask_time_slot", "ask_period"];

const CHAT: &str = "com.isonomic.chat";

fn chat(engine: &TestEngine) -> AppClient {
    let manifest = Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    };
    let token = engine.grant(&manifest);
    engine.client().scoped(token)
}

/// A chat session whose app registered every ask spec the SDK carries.
async fn session(app: &AppClient) -> SessionId {
    let agents = app.agents();
    let session = agents.create("chat").await.unwrap();
    let specs = ASK_SPECS.iter().map(ask_tool_spec).collect();
    agents.register_client_tools(&session, specs).await.unwrap();
    session
}

fn script(engine: &TestEngine, input: &str) {
    engine
        .agents()
        .with(|host| host.model.calls(&[("ask_form", input)]));
}

/// The ask tools the latest step was offered, in order.
fn offered(engine: &TestEngine, session: &SessionId) -> Vec<String> {
    let log = engine.agents().log(session);
    let tools = log.iter().rev().find_map(|e| match &e.event {
        Event::StepStart(step) => step.tools.clone(),
        _ => None,
    });
    let asks = tools.unwrap_or_default().into_iter();
    let asks = asks.filter(|t| ask_spec(&t.name).is_some());
    asks.map(|t| t.name).collect()
}

fn calls(engine: &TestEngine, session: &SessionId) -> Vec<ToolCall> {
    let log = engine.agents().log(session).into_iter();
    let call = |e: isonomic_proto::agents::SessionEvent| match e.event {
        Event::ToolCall(call) => Some(call),
        _ => None,
    };
    log.filter_map(call).collect()
}

fn results(engine: &TestEngine, session: &SessionId) -> Vec<ToolResult> {
    let log = engine.agents().log(session).into_iter();
    let result = |e: isonomic_proto::agents::SessionEvent| match e.event {
        Event::ToolResult(result) => Some(result),
        _ => None,
    };
    log.filter_map(result).collect()
}

fn text_of(result: &ToolResult) -> String {
    let texts = result.content.iter().filter_map(|b| match b {
        Block::Text { text } => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

#[tokio::test]
async fn the_chat_preset_keeps_its_four_asks_and_the_answer_is_the_result() {
    let engine = TestEngine::new();
    let app = chat(&engine);
    let agents = app.agents();
    let session = session(&app).await;
    script(&engine, FORM);
    agents.send_text(&session, "Book a table.").await.unwrap();
    // `ask_amount` was registered too; the preset does not list it.
    assert_eq!(offered(&engine, &session), LISTED);
    let asked = calls(&engine, &session);
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (asked[0].tool.as_str(), &asked[0].kind),
        ("ask_form", &ToolKind::Client)
    );
    assert!(results(&engine, &session).is_empty(), "the ask is open");
    // The app shows the form and returns what the person filled in.
    let answer: Value = serde_json::from_str(ANSWER).unwrap();
    assert_eq!(validate_answer("ask_form", &answer), Ok(()));
    let mut result = ClientToolResult {
        session: session.clone(),
        call: asked[0].call.clone(),
        content: vec![Block::text(ANSWER)],
        error: None,
        user_action: None,
    };
    // An answer with values is the person's: without their token it is
    // refused, and the ask stays open.
    let refused = agents.tool_result(result.clone()).await.unwrap_err();
    let ClientError::Engine(refused) = refused else {
        panic!("not an engine error: {refused:?}");
    };
    assert_eq!(refused.code, ErrorCode::MissingUserAction);
    assert!(
        results(&engine, &session).is_empty(),
        "the ask is still open"
    );
    // The window mints the token when the person answers the card.
    let shell = engine.client().agents();
    let token = shell.result_action(&session, &asked[0].call, Some(CHAT));
    result.user_action = Some(token.await.unwrap());
    agents.tool_result(result).await.unwrap();
    let done = results(&engine, &session);
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].outcome, ToolOutcome::Ok);
    assert_eq!(text_of(&done[0]), ANSWER);
}

#[tokio::test]
async fn a_malformed_ask_never_reaches_the_app_and_an_unreadable_answer_is_an_error() {
    let engine = TestEngine::new();
    let app = chat(&engine);
    let agents = app.agents();
    let session = session(&app).await;
    script(&engine, BAD_FORM);
    script(&engine, BAD_FORM);
    engine.agents().reply("What name is the booking under?");
    agents.send_text(&session, "Book a table.").await.unwrap();
    let refused = results(&engine, &session);
    let said: Vec<String> = refused.iter().map(text_of).collect();
    assert_eq!(
        said,
        [
            "ask_form: fields needs at least 1 items",
            "Ask in words instead."
        ]
    );
    for result in &refused {
        assert_eq!(result.outcome, ToolOutcome::Error);
        let code = result.error.as_ref().map(|e| e.code.as_str());
        assert_eq!(code, Some("ask.invalid"));
    }
    // An answer the app cannot read comes back as its own error.
    script(&engine, FORM);
    engine.agents().reply("What name is the booking under?");
    let again = "Try the form again.";
    agents.send_text(&session, again).await.unwrap();
    let open = calls(&engine, &session).pop().unwrap();
    let said = "The answer could not be read; ask in words.";
    let result = ClientToolResult {
        session: session.clone(),
        call: open.call,
        content: vec![Block::text(said)],
        error: Some(ErrorInfo::new("ask.unreadable", said)),
        user_action: None,
    };
    agents.tool_result(result).await.unwrap();
    let last = results(&engine, &session).pop().unwrap();
    assert_eq!(last.outcome, ToolOutcome::Error);
    assert_eq!(last.error.map(|e| e.code), Some("ask.unreadable".into()));
}
