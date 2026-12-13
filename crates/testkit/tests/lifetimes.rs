// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a call, an app and a stream end on the test engine as on an
//! engine: a slowed interface holds only its own calls, an app whose
//! connection drops is gone for the agent host until it calls again, and
//! a stream ends with the token it was opened under.

use std::future::Future;
use std::pin::pin;
use std::time::Duration;

use isonomic_client::{AppClient, ClientError, Live};
use isonomic_proto::agents::ask::{ask_tool_spec, ASK_SPECS};
use isonomic_proto::agents::schema::{Block, Event, Status, ToolOutcome};
use isonomic_proto::agents::{ClientToolResult, SessionId};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::{
    Capabilities, ErrorCode, Json, Manifest, Message, ModelChunk, ServiceState, StopReason,
    StreamRequest,
};
use isonomic_testkit::{Gate, Interface, Step, TestEngine};
use serde_json::json;
use tokio::sync::watch;

const FORM: &str =
    r#"{"title": "Book the table", "fields": [{"name": "name", "label": "Name", "kind": "text"}]}"#;

fn app(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "App".into(),
        version: "0.1.0".into(),
        icon: "app".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            models: Some(ModelAccess {
                any: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("timed out")
}

async fn connected(live: &mut watch::Receiver<Live>, up: bool) {
    let wait = live.wait_for(|l| l.connected == up && (!up || l.system.is_some()));
    within(wait).await.expect("the client stopped");
}

/// The same for an app's own connection, where the system status is the
/// shell's and never comes.
async fn app_connected(live: &mut watch::Receiver<Live>, up: bool) {
    let wait = live.wait_for(|l| l.connected == up);
    within(wait).await.expect("the client stopped");
}

/// Poll a call once, so its request is on its way ahead of the next one.
async fn started<F: Future>(call: &mut std::pin::Pin<&mut F>) {
    tokio::select! {
        biased;
        _ = call.as_mut() => panic!("answered at once"),
        _ = std::future::ready(()) => {}
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slowed_interface_holds_only_its_own_calls() {
    let engine = TestEngine::new();
    let shell = engine.client();
    connected(&mut shell.live(), true).await;
    engine.slow(Interface::System, Duration::from_secs(3600));
    let mut status = pin!(shell.status());
    started(&mut status).await;
    // Sent after the slowed call, on the same connection, and answered.
    within(shell.identity()).await.unwrap();
    let methods: Vec<String> = engine.calls().into_iter().map(|c| c.method).collect();
    let at = |m: &str| methods.iter().position(|x| x == m).unwrap();
    assert!(at("system.status") < at("identity.get"), "{methods:?}");
    assert!(
        tokio::time::timeout(Duration::from_millis(20), status.as_mut())
            .await
            .is_err(),
        "the slowed call waits out its delay"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_on_a_slowed_interface_stay_in_order() {
    let engine = TestEngine::new();
    let shell = engine.client();
    connected(&mut shell.live(), true).await;
    engine.set_state("postgres", ServiceState::Degraded);
    engine.slow(Interface::System, Duration::from_millis(50));
    let mut retry = pin!(shell.retry("postgres"));
    started(&mut retry).await;
    // Not slowed itself, but sent behind a slowed call on the same
    // interface: answered after it, so it sees the restart.
    engine.recover(Interface::System);
    let status = within(shell.status()).await.unwrap();
    within(retry).await.unwrap();
    let postgres = status.services.iter().find(|s| s.name == "postgres");
    assert_eq!(postgres.unwrap().state, ServiceState::Starting);
}

/// A chat session whose model called the `ask_form` client tool, open.
async fn open_ask(engine: &TestEngine, app: &AppClient) -> (SessionId, String) {
    let agents = app.agents();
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
            Event::ToolCall(call) => Some(call.call),
            _ => None,
        });
    (
        session,
        call.expect("the model called the tool").to_string(),
    )
}

fn last_status(engine: &TestEngine, session: &SessionId) -> Option<Status> {
    let log = engine.agents().log(session).into_iter().rev();
    log.into_iter().find_map(|e| match e.event {
        Event::SessionStatus(status) => Some(status.status),
        _ => None,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_connection_leaves_a_client_call_awaiting_the_app() {
    let engine = TestEngine::new();
    let chat = engine.app_client(&app("com.isonomic.chat"));
    let mut live = chat.live();
    app_connected(&mut live, true).await;
    let (session, call) = open_ask(&engine, &chat).await;
    assert_ne!(last_status(&engine, &session), Some(Status::AwaitingClient));

    engine.go_offline();
    // The host is told before the client sees the connection end.
    app_connected(&mut live, false).await;
    assert_eq!(last_status(&engine, &session), Some(Status::AwaitingClient));

    // Back on a new connection, the app's first call brings it back, and
    // its answer is the call's result.
    engine.go_online();
    app_connected(&mut live, true).await;
    let agents = chat.agents();
    let result = ClientToolResult {
        session: session.clone(),
        call: call.as_str().into(),
        content: vec![Block::text(r#"{"answered":false}"#)],
        error: None,
    };
    agents.tool_result(result).await.unwrap();
    let outcome = engine
        .agents()
        .log(&session)
        .into_iter()
        .find_map(|e| match e.event {
            Event::ToolResult(r) if r.call.to_string() == call => Some(r.outcome),
            _ => None,
        });
    assert_eq!(outcome, Some(ToolOutcome::Ok));
    assert_ne!(last_status(&engine, &session), Some(Status::AwaitingClient));
}

fn ask(text: &str) -> StreamRequest {
    StreamRequest {
        messages: vec![Message::user(text)],
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_a_token_ends_the_streams_it_opened() {
    let engine = TestEngine::new();
    engine.models().script(
        "chat-small",
        vec![
            Step::Chunk(ModelChunk::text("Hel")),
            Step::Hold(Gate::new()),
        ],
    );
    let old = engine.app_client(&app("com.isonomic.chat"));
    let mut generation = old.models().stream(ask("hi")).await.unwrap();
    assert_eq!(
        within(generation.next()).await.unwrap().unwrap().text,
        "Hel"
    );
    let mut events = old.events().subscribe(&["a"]).await.unwrap();
    let session = old.agents().create("chat").await.unwrap();
    let from = engine.agents().log(&session).last().map(|e| e.seq).unwrap();
    let mut session_stream = old.agents().subscribe(&session, from).await.unwrap();

    engine.revoke_all();
    // A generation sends its end.
    let last = within(generation.next()).await.unwrap().unwrap();
    assert_eq!(last.stop, Some(StopReason::Cancelled));
    assert!(within(generation.next()).await.is_none());

    // Another stream sends nothing more: a new app's stream on the same
    // topic gets what is published, the old one does not.
    let new = engine.app_client(&app("com.isonomic.docs"));
    let mut fresh = new.events().subscribe(&["a"]).await.unwrap();
    let data = Json::new(&json!({ "n": 1 })).unwrap();
    new.events().publish("a", data, None).await.unwrap();
    assert!(within(fresh.next()).await.is_some());
    assert!(
        tokio::time::timeout(Duration::from_millis(50), events.next())
            .await
            .map_or(true, |event| event.is_none()),
        "a revoked token's stream goes on delivering"
    );
    // Purging the session would end its stream with `session_ended`; the
    // revoked token's stream gets nothing.
    let shell = engine.client().agents();
    within(shell.purge(Some("com.isonomic.chat")))
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(50), session_stream.next())
            .await
            .is_err(),
        "a revoked token's session stream goes on delivering"
    );
    // And the old token's calls are refused.
    assert_eq!(code(old.models().list().await), ErrorCode::UnknownToken);
}
