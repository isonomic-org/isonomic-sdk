// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's token on an ask call's answer and on a component action,
//! through the test engine: only the window mints it, for one session, one
//! call, one kind of act and one app, and the first call that carries it
//! spends it. An answer that is not the person's needs none.

use isonomic_client::{Agents, AppClient, ClientError};
use isonomic_proto::agents::ask::{ask_tool_spec, ASK_SPECS};
use isonomic_proto::agents::schema::{
    Block, Concurrency, DisplayOutcome, Effect, Event, Profile, ToolKind, ToolOutcome, Value,
};
use isonomic_proto::agents::{
    CallId, ClientToolResult, SendInput, SessionId, ToolSpec, UserActionToken,
};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";
const NOTES: &str = "com.isonomic.notes";
const FORM: &str =
    r#"{"title": "Book the table", "fields": [{"name": "name", "label": "Name", "kind": "text"}]}"#;
const ANSWER: &str = r#"{"answered":true,"values":{"name":"Ana"}}"#;
const CARDS: &str = r#"{"cards":[{"title":"Sintra"},{"title":"Cascais"},{"title":"Porto"}],"fallback_text":"Sintra, Cascais or Porto."}"#;

fn app(engine: &TestEngine, id: &str) -> AppClient {
    let manifest = Manifest {
        id: id.into(),
        name: "Agents app".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            // A preset of the app's own runs on a model it may use.
            models: Some(ModelAccess {
                any: true,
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
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn calls_to(engine: &TestEngine, session: &SessionId, tool: &str) -> Vec<CallId> {
    let log = engine.agents().log(session).into_iter();
    let call = |e: isonomic_proto::agents::SessionEvent| match e.event {
        Event::ToolCall(c) if c.tool == tool => Some(c.call),
        _ => None,
    };
    log.filter_map(call).collect()
}

/// The outcomes recorded for `call`.
fn results(engine: &TestEngine, session: &SessionId, call: &CallId) -> Vec<ToolOutcome> {
    let log = engine.agents().log(session).into_iter();
    let result = |e: isonomic_proto::agents::SessionEvent| match e.event {
        Event::ToolResult(r) if &r.call == call => Some(r.outcome),
        _ => None,
    };
    log.filter_map(result).collect()
}

/// A chat session of `agents` whose model opened one `ask_form` call.
async fn asking(engine: &TestEngine, agents: &Agents) -> (SessionId, CallId) {
    let session = agents.create("chat").await.unwrap();
    let specs = ASK_SPECS.iter().map(ask_tool_spec).collect();
    agents.register_client_tools(&session, specs).await.unwrap();
    engine
        .agents()
        .with(|host| host.model.calls(&[("ask_form", FORM)]));
    agents.send_text(&session, "Book a table.").await.unwrap();
    let asked = calls_to(engine, &session, "ask_form");
    assert_eq!(asked.len(), 1, "one ask is open");
    assert!(results(engine, &session, &asked[0]).is_empty());
    (session, asked[0].clone())
}

fn answer(session: &SessionId, call: &CallId, token: Option<UserActionToken>) -> ClientToolResult {
    ClientToolResult {
        session: session.clone(),
        call: call.clone(),
        content: vec![Block::text(ANSWER)],
        error: None,
        user_action: token,
    }
}

#[tokio::test]
async fn an_answer_with_values_goes_through_once_with_the_persons_token() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT).agents();
    let (session, call) = asking(&engine, &chat).await;
    let window = engine.client().agents();
    let token = window
        .result_action(&session, &call, Some(CHAT))
        .await
        .unwrap();
    chat.tool_result(answer(&session, &call, Some(token.clone())))
        .await
        .unwrap();
    assert_eq!(results(&engine, &session, &call), [ToolOutcome::Ok]);
    // Spent, and the call is closed: a second use is a late result, taken
    // and dropped, and changes nothing.
    let again = chat.tool_result(answer(&session, &call, Some(token))).await;
    assert!(again.is_ok(), "{again:?}");
    assert_eq!(results(&engine, &session, &call), [ToolOutcome::Ok]);
    // Answered: nothing is left to mint for.
    let after = window.result_action(&session, &call, Some(CHAT)).await;
    assert_eq!(code(after), ErrorCode::NotFound);
}

#[tokio::test]
async fn a_token_for_another_decider_or_another_call_is_refused() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT).agents();
    app(&engine, NOTES);
    let (first, call) = asking(&engine, &chat).await;
    let (second, other) = asking(&engine, &chat).await;
    let window = engine.client().agents();
    // The shell's token is not the app's.
    let for_shell = window.result_action(&first, &call, None).await.unwrap();
    let refused = chat
        .tool_result(answer(&first, &call, Some(for_shell)))
        .await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction, "the shell's");
    // An app that does not see the session gets nothing minted.
    let notes = window.result_action(&first, &call, Some(NOTES)).await;
    assert_eq!(code(notes), ErrorCode::NotFound, "another app's");
    // A token for the other session's call does not answer this one.
    let for_other = window
        .result_action(&second, &other, Some(CHAT))
        .await
        .unwrap();
    let refused = chat.tool_result(answer(&first, &call, Some(for_other.clone())));
    assert_eq!(
        code(refused.await),
        ErrorCode::MissingUserAction,
        "another call"
    );
    // A made-up token, or none, is refused just the same.
    let forged = Some(UserActionToken::new("ua-1-0000000000000000"));
    let refused = chat.tool_result(answer(&first, &call, forged)).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction, "made up");
    let refused = chat.tool_result(answer(&first, &call, None)).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction, "none");
    assert!(results(&engine, &first, &call).is_empty(), "still open");
    // Refused elsewhere, the token was not spent: it answers its own call.
    chat.tool_result(answer(&second, &other, Some(for_other)))
        .await
        .unwrap();
    assert_eq!(results(&engine, &second, &other), [ToolOutcome::Ok]);
}

#[tokio::test]
async fn an_answer_without_values_needs_no_token() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT).agents();
    let (session, call) = asking(&engine, &chat).await;
    let skipped = ClientToolResult {
        content: vec![Block::text(r#"{"answered":false,"reason":"dismissed"}"#)],
        ..answer(&session, &call, None)
    };
    chat.tool_result(skipped).await.unwrap();
    assert_eq!(results(&engine, &session, &call), [ToolOutcome::Ok]);
}

#[tokio::test]
async fn a_token_is_minted_only_by_the_window_for_an_open_ask_call() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT).agents();
    let (session, call) = asking(&engine, &chat).await;
    // An app never mints its own.
    let own = chat.result_action(&session, &call, Some(CHAT)).await;
    assert_eq!(code(own), ErrorCode::CapabilityDenied);
    let own = chat.component_action(&session, &call, Some(CHAT)).await;
    assert_eq!(code(own), ErrorCode::CapabilityDenied);
    let window = engine.client().agents();
    let unknown: CallId = "cal_9999".into();
    let none = window.result_action(&session, &unknown, Some(CHAT)).await;
    assert_eq!(code(none), ErrorCode::NotFound, "no such call");
    // An ask call is not a shown component.
    let action = window.component_action(&session, &call, Some(CHAT)).await;
    assert_eq!(code(action), ErrorCode::NotFound, "not a component");
    let elsewhere: SessionId = "s-404".into();
    let gone = window.result_action(&elsewhere, &call, Some(CHAT)).await;
    assert_eq!(code(gone), ErrorCode::NotFound, "no such session");
}

#[tokio::test]
async fn an_approvals_token_never_answers_an_ask() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT).agents();
    let session = chat.create("chat").await.unwrap();
    let post = ToolSpec {
        name: "post".into(),
        description: "The post tool.".into(),
        input_schema: Value::object([("type", Value::from("object"))]),
        kind: ToolKind::Client,
        effects: vec![Effect::ActsOutward],
        concurrency: Concurrency::Parallel,
        scope: None,
    };
    let mut specs: Vec<ToolSpec> = ASK_SPECS.iter().map(ask_tool_spec).collect();
    specs.push(post);
    chat.register_client_tools(&session, specs).await.unwrap();
    // One step opens an ask and asks to post: both wait on the person.
    engine
        .agents()
        .with(|host| host.model.calls(&[("post", "{}"), ("ask_form", FORM)]));
    chat.send_text(&session, "Book and post.").await.unwrap();
    let call = calls_to(&engine, &session, "ask_form").pop().unwrap();
    let pending = chat.approvals(None).await.unwrap();
    assert_eq!(pending.len(), 1, "{:?}", engine.agents().log(&session));
    let approval = pending[0].request.approval.clone();
    let window = engine.client().agents();
    let decision = window
        .user_action(&session, &approval, Some(CHAT))
        .await
        .unwrap();
    let refused = chat.tool_result(answer(&session, &call, Some(decision)));
    assert_eq!(code(refused.await), ErrorCode::MissingUserAction);
    assert!(results(&engine, &session, &call).is_empty(), "still open");
    // Nor does an answer's token decide the approval.
    let token = window
        .result_action(&session, &call, Some(CHAT))
        .await
        .unwrap();
    let allow = isonomic_proto::agents::DecisionInput::Allow;
    let refused = chat.decide(&session, &approval, allow, Some(&token)).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction);
}

/// A session on a preset that may find `show_cards`, whose model found
/// them and showed them `n` times in one step.
async fn shown(engine: &TestEngine, agents: &Agents, n: usize) -> (SessionId, Vec<CallId>) {
    engine.agents().set_profile(Some(Profile::Standard));
    let (text, _) = harness_preset::builtin("chat").unwrap();
    let tools = "tools = [\"show_table\", \"show_steps\", \"show_metrics\", \"show_chart\"]\n";
    let tiered = text
        .replace("id = \"chat\"", "id = \"chat-tier\"")
        .replace("\"local:default\"", "\"chat-small\"")
        .replace("\"local:smallest\"", "\"chat-small\"")
        .replace(tools, &format!("{tools}found = [\"show_cards\"]\n"));
    assert!(
        tiered.contains("found = [\"show_cards\"]"),
        "the preset changed"
    );
    assert!(tiered.contains("chat-small"), "the preset changed");
    agents.put_preset(&tiered).await.unwrap();
    let session = agents.create("chat-tier").await.unwrap();
    engine.agents().with(|host| {
        host.model
            .calls(&[("find_widget", r#"{"name":"show_cards"}"#)]);
        host.model.calls(&vec![("show_cards", CARDS); n]);
        host.model.text("Here are three.");
    });
    agents.send_text(&session, "Day trips?").await.unwrap();
    let cards = calls_to(engine, &session, "show_cards");
    assert_eq!(cards.len(), n, "{:?}", engine.agents().log(&session));
    let log = engine.agents().log(&session);
    let drawn = |call: &CallId| {
        log.iter().any(|e| {
            matches!(&e.event, Event::ToolResult(r)
                if &r.call == call && r.display == Some(DisplayOutcome::Shown))
        })
    };
    assert!(cards.iter().all(drawn), "the cards were shown");
    (session, cards)
}

fn pick(session: &SessionId, call: &CallId, token: Option<UserActionToken>) -> SendInput {
    let action = format!(
        r#"{{"component":"show_cards","call":"{call}","action":"pick","values":{{"index":1}}}}"#
    );
    SendInput {
        session: session.clone(),
        content: vec![
            Block::text("Cascais, please."),
            Block::Json {
                value: serde_json::from_str(&action).unwrap(),
            },
        ],
        client_ref: None,
        user_action: token,
    }
}

/// The user turns of `session` that hold a json block.
fn actions(engine: &TestEngine, session: &SessionId) -> usize {
    let log = engine.agents().log(session);
    let acted = |e: &&isonomic_proto::agents::SessionEvent| match &e.event {
        Event::User(u) => u.content.iter().any(|b| matches!(b, Block::Json { .. })),
        _ => false,
    };
    log.iter().filter(acted).count()
}

#[tokio::test]
async fn a_shown_component_takes_one_action_with_the_persons_token() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT).agents();
    let (session, mut cards) = shown(&engine, &chat, 1).await;
    let cards = cards.remove(0);
    let window = engine.client().agents();
    // Without a token, or with an answer's, the action is refused.
    let refused = chat.send_with(pick(&session, &cards, None)).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction, "no token");
    let answer = window.result_action(&session, &cards, Some(CHAT)).await;
    assert_eq!(
        code(answer),
        ErrorCode::NotFound,
        "a display call is no ask"
    );
    let for_shell = window.component_action(&session, &cards, None).await;
    let refused = chat.send_with(pick(&session, &cards, for_shell.ok())).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction, "the shell's");
    assert_eq!(actions(&engine, &session), 0);
    // With the person's token for the app, it is a new user turn.
    let token = window
        .component_action(&session, &cards, Some(CHAT))
        .await
        .unwrap();
    engine.agents().reply("Cascais it is.");
    chat.send_with(pick(&session, &cards, Some(token.clone())))
        .await
        .unwrap();
    assert_eq!(actions(&engine, &session), 1);
    // Spent, and the component is frozen: no second action, even with a
    // fresh token.
    let again = chat.send_with(pick(&session, &cards, Some(token))).await;
    assert_eq!(code(again), ErrorCode::MissingUserAction, "spent");
    // The window may still mint for the shown call; the host holds that
    // the component is frozen.
    let fresh = window
        .component_action(&session, &cards, Some(CHAT))
        .await
        .unwrap();
    let refused = chat.send_with(pick(&session, &cards, Some(fresh))).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction, "frozen");
    assert_eq!(actions(&engine, &session), 1);
}

#[tokio::test]
async fn a_token_acts_only_on_the_component_it_was_minted_for() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT).agents();
    let (session, cards) = shown(&engine, &chat, 2).await;
    let window = engine.client().agents();
    let for_first = window
        .component_action(&session, &cards[0], Some(CHAT))
        .await
        .unwrap();
    let refused = chat.send_with(pick(&session, &cards[1], Some(for_first.clone())));
    assert_eq!(code(refused.await), ErrorCode::MissingUserAction);
    assert_eq!(actions(&engine, &session), 0);
    let token = window
        .component_action(&session, &cards[1], Some(CHAT))
        .await
        .unwrap();
    engine.agents().reply("Cascais it is.");
    chat.send_with(pick(&session, &cards[1], Some(token)))
        .await
        .unwrap();
    assert_eq!(actions(&engine, &session), 1);
}

/// The engine keeps a token that was refused for another call: the host
/// spends one only when it verifies for the call it acts on. The testkit
/// redeems a `sessions.send` token without the call its action names, so
/// it spends it on the first send of that session.
#[tokio::test]
async fn a_token_refused_on_another_component_still_acts_on_its_own() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT).agents();
    let (session, cards) = shown(&engine, &chat, 2).await;
    let window = engine.client().agents();
    let for_first = window
        .component_action(&session, &cards[0], Some(CHAT))
        .await
        .unwrap();
    let refused = chat.send_with(pick(&session, &cards[1], Some(for_first.clone())));
    assert_eq!(code(refused.await), ErrorCode::MissingUserAction);
    engine.agents().reply("Cascais it is.");
    chat.send_with(pick(&session, &cards[0], Some(for_first)))
        .await
        .unwrap();
    assert_eq!(actions(&engine, &session), 1);
}
