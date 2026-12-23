// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Gates and streamed calls through the test engine: a session created
//! with `batch` is asked once for consecutive calls to the same client
//! tool, a files change that cannot be undone asks for a typed
//! confirmation, and a show call's input and a client call's output reach
//! the app as live deltas that name the call and its tool.

use std::time::Duration;

use isonomic_client::{Agents, AppClient, SessionStream, SessionUpdate};
use isonomic_proto::agents::kits::Remember;
use isonomic_proto::agents::schema::{
    Concurrency, Confirm, DeltaKind, Effect, Event, Profile, ToolKind, Value,
};
use isonomic_proto::agents::{
    ApprovalRequest, Block, CallId, ClientToolResult, CreateSession, DecideApproval, DecisionInput,
    LiveDelta, SessionEvent, SessionId, ToolSpec,
};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::permissions::{FolderAccess, GrantPermission, Grantable, LinkFolder};
use isonomic_proto::{Capabilities, Manifest};
use isonomic_testkit::harness_host::{AppKind, Caller as HostCaller, ModelChunk};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";

fn app(engine: &TestEngine, kits: &[&str]) -> AppClient {
    let manifest = Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess {
                kits: kits.iter().map(|k| k.to_string()).collect(),
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    };
    engine.client().scoped(engine.grant(&manifest))
}

fn post(concurrency: Concurrency) -> ToolSpec {
    ToolSpec {
        name: "post".into(),
        description: "Post a message.".into(),
        input_schema: Value::object([("type", Value::from("object"))]),
        kind: ToolKind::Client,
        effects: vec![Effect::ActsOutward],
        concurrency,
        scope: None,
    }
}

fn of_type<'a>(log: &'a [SessionEvent], name: &str) -> Vec<&'a SessionEvent> {
    log.iter().filter(|e| e.event.type_name() == name).collect()
}

fn calls_to(log: &[SessionEvent], tool: &str) -> Vec<CallId> {
    let call = |e: &SessionEvent| match &e.event {
        Event::ToolCall(c) if c.tool == tool => Some(c.call.clone()),
        _ => None,
    };
    log.iter().filter_map(call).collect()
}

fn requests(log: &[SessionEvent]) -> Vec<ApprovalRequest> {
    let request = |e: &SessionEvent| match &e.event {
        Event::ApprovalRequest(r) => Some(r.clone()),
        _ => None,
    };
    log.iter().filter_map(request).collect()
}

/// A `test` session that may post, whose model posts twice in one step.
async fn posting(engine: &TestEngine, agents: &Agents, batch: bool) -> SessionId {
    let create = CreateSession {
        batch,
        ..CreateSession::new("test")
    };
    let session = agents.create_with(create).await.unwrap();
    let tools = vec![post(Concurrency::Serial)];
    agents.register_client_tools(&session, tools).await.unwrap();
    engine.agents().with(|host| {
        host.model
            .calls(&[("post", r#"{"text":"a"}"#), ("post", r#"{"text":"b"}"#)])
    });
    engine.agents().reply("Posted both.");
    agents.send_text(&session, "Post both.").await.unwrap();
    session
}

/// Allow the one pending approval as the person, through the window.
async fn allow(engine: &TestEngine, agents: &Agents, session: &SessionId) -> ApprovalRequest {
    let pending = agents.approvals(None).await.unwrap();
    assert_eq!(pending.len(), 1, "{pending:?}");
    let request = pending[0].request.clone();
    let window = engine.client().agents();
    let person = window.user_action(session, &request.approval, Some(CHAT));
    let decide = DecideApproval {
        session: session.clone(),
        approval: request.approval.clone(),
        decision: DecisionInput::Allow,
        user_action: Some(person.await.unwrap()),
        remember: None,
    };
    agents.decide_with(decide).await.unwrap();
    request
}

async fn posted(agents: &Agents, session: &SessionId, call: &CallId) {
    let result = ClientToolResult {
        session: session.clone(),
        call: call.clone(),
        content: vec![Block::text("Posted.")],
        error: None,
        user_action: None,
    };
    agents.tool_result(result).await.unwrap();
}

#[tokio::test]
async fn a_batch_session_is_asked_once_for_both_calls() {
    let engine = TestEngine::new();
    let agents = app(&engine, &[]).agents();
    let session = posting(&engine, &agents, true).await;
    let log = engine.agents().log(&session);
    let Event::SessionStart(start) = &log[0].event else {
        panic!("no session.start: {log:?}");
    };
    assert!(start.components.as_ref().is_some_and(|c| c.batch));
    let both = calls_to(&log, "post");
    assert_eq!(both.len(), 2);
    let request = allow(&engine, &agents, &session).await;
    assert_eq!(request.call.as_ref(), Some(&both[0]), "the first is named");
    assert_eq!(request.calls, both, "the batch lists both, first first");
    assert_eq!(request.summary, "2 calls to post");
    // One decision covers both: they run one at a time, unasked.
    posted(&agents, &session, &both[0]).await;
    assert!(agents.approvals(None).await.unwrap().is_empty());
    posted(&agents, &session, &both[1]).await;
    let log = engine.agents().log(&session);
    assert_eq!(of_type(&log, "approval.request").len(), 1);
    assert_eq!(of_type(&log, "approval.decision").len(), 1);
    assert_eq!(of_type(&log, "tool.result").len(), 2);
    assert_eq!(of_type(&log, "turn.end").len(), 1);
}

#[tokio::test]
async fn without_batch_each_call_is_asked_on_its_own() {
    let engine = TestEngine::new();
    let agents = app(&engine, &[]).agents();
    let session = posting(&engine, &agents, false).await;
    let log = engine.agents().log(&session);
    let Event::SessionStart(start) = &log[0].event else {
        panic!("no session.start: {log:?}");
    };
    assert_eq!(start.components, None, "nothing set, nothing recorded");
    let both = calls_to(&log, "post");
    let first = allow(&engine, &agents, &session).await;
    assert!(first.calls.is_empty());
    assert_eq!(first.call.as_ref(), Some(&both[0]));
    posted(&agents, &session, &both[0]).await;
    let second = allow(&engine, &agents, &session).await;
    assert!(second.calls.is_empty());
    assert_eq!(second.call.as_ref(), Some(&both[1]));
    posted(&agents, &session, &both[1]).await;
    let log = engine.agents().log(&session);
    assert_eq!(of_type(&log, "approval.request").len(), 2);
    // A client tool resolves nothing it touches: a click, never typed.
    assert!(requests(&log).iter().all(|r| r.confirm.is_none()));
}

async fn link(engine: &TestEngine, name: &str) -> String {
    let root = engine.permissions().scratch_root();
    let path = root.join(name).to_string_lossy().into_owned();
    let grant = GrantPermission {
        app: CHAT.into(),
        grant: Grantable::Folder(LinkFolder {
            path,
            access: FolderAccess::ReadWrite,
        }),
        session: None,
        expires_at: None,
    };
    let held = engine.client().permissions().grant(grant).await.unwrap();
    held.folders.last().unwrap().id.clone()
}

/// The approval a `write_file` into `path` asks for, allowed once seen.
async fn write(engine: &TestEngine, agents: &Agents, path: &str) -> ApprovalRequest {
    engine.agents().advance(1);
    let session = agents.create("test").await.unwrap();
    let input = format!(r#"{{"path":"{path}","text":"Hello."}}"#);
    engine
        .agents()
        .with(|host| host.model.calls(&[("write_file", &input)]));
    agents.send_text(&session, "Write it.").await.unwrap();
    let pending = agents.approvals(None).await.unwrap();
    assert_eq!(pending.len(), 1, "{:?}", engine.agents().log(&session));
    let request = pending[0].request.clone();
    let window = engine.client().agents();
    let person = window.user_action(&session, &request.approval, Some(CHAT));
    let person = person.await.unwrap();
    let decide = DecideApproval {
        session,
        approval: request.approval.clone(),
        decision: DecisionInput::Allow,
        user_action: Some(person),
        remember: Some(Remember::Once),
    };
    agents.decide_with(decide).await.unwrap();
    request
}

#[tokio::test]
async fn a_change_that_cannot_be_undone_asks_for_a_typed_confirmation() {
    let engine = TestEngine::new();
    let agents = app(&engine, &["files"]).agents();
    let kept = link(&engine, "Design").await;
    let lost = link(&engine, "Scratch").await;
    engine.files().keep_nothing(&lost);
    let undoable = write(&engine, &agents, "Design/notes.md").await;
    assert_eq!(undoable.reversible, Some(true));
    assert_eq!(undoable.confirm, None, "a click");
    let fixed = write(&engine, &agents, "Scratch/notes.md").await;
    assert_eq!(fixed.reversible, Some(false));
    assert_eq!(fixed.confirm, Some(Confirm::Typed));
    let line = serde_json::to_string(&fixed).unwrap();
    assert!(line.contains(r#""confirm":"typed""#), "{line}");
    assert_eq!(
        engine.files().read(&kept, "notes.md").as_deref(),
        Some("Hello.")
    );
}

/// Live deltas until `n` of `kind` have come.
async fn deltas(stream: &mut SessionStream, kind: DeltaKind, n: usize) -> Vec<LiveDelta> {
    let mut seen = Vec::new();
    while seen.len() < n {
        let next = tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
        match next
            .expect("no delta within 5 s")
            .expect("the stream ended")
        {
            SessionUpdate::Delta(d) if d.kind == kind => seen.push(d),
            SessionUpdate::Event(_) | SessionUpdate::Delta(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    seen
}

#[tokio::test]
async fn a_show_calls_input_streams_naming_its_call_and_tool() {
    let engine = TestEngine::new();
    engine.agents().set_profile(Some(Profile::Standard));
    let agents = app(&engine, &[]).agents();
    let session = agents.create("chat").await.unwrap();
    let mut stream = agents.subscribe(&session, 0).await.unwrap();
    let fragment = |index: u32, tool: &str, text: &str| {
        Ok(ModelChunk::ToolInput {
            index,
            tool: tool.into(),
            text: text.into(),
        })
    };
    // The model is still writing: two fragments of a show call, and one of
    // a tool that does not stream (`now` is neither a show nor an ask).
    engine.agents().with(|host| {
        host.model.hang(vec![
            fragment(0, "show_metrics", r#"{"metrics":[{"label":"#),
            fragment(1, "now", "{"),
            fragment(0, "show_metrics", r#""Total","value":"2,340"}]"#),
        ])
    });
    agents.send_text(&session, "Show the total").await.unwrap();
    let input = deltas(&mut stream, DeltaKind::ToolInput, 2).await;
    let tools: Vec<Option<&str>> = input.iter().map(|d| d.tool.as_deref()).collect();
    assert_eq!(tools, [Some("show_metrics"); 2]);
    let call = input[0].call.clone().expect("the delta names its call");
    assert_eq!(input[1].call.as_ref(), Some(&call), "one id for the call");
    assert!(input.iter().all(|d| d.block == 0), "its place in the step");
    let text: String = input.iter().map(|d| d.text.as_str()).collect();
    assert_eq!(text, r#"{"metrics":[{"label":"Total","value":"2,340"}]"#);
    // Nothing is recorded from a fragment.
    let log = engine.agents().log(&session);
    assert!(of_type(&log, "tool.call").is_empty(), "{log:?}");
    agents.cancel(&session).await.unwrap();
}

#[tokio::test]
async fn a_client_calls_output_streams_naming_its_call_and_tool() {
    let engine = TestEngine::new();
    let agents = app(&engine, &[]).agents();
    let session = agents.create("test").await.unwrap();
    let quiet = ToolSpec {
        effects: vec![],
        ..post(Concurrency::Serial)
    };
    agents
        .register_client_tools(&session, vec![quiet])
        .await
        .unwrap();
    let mut stream = agents.subscribe(&session, 0).await.unwrap();
    engine
        .agents()
        .with(|host| host.model.calls(&[("post", "{}")]));
    agents.send_text(&session, "Post.").await.unwrap();
    let log = engine.agents().log(&session);
    let call = calls_to(&log, "post").pop().expect("the call is running");
    // The SDK carries no call for it yet; the app's output reaches the
    // host the way an engine would take it.
    let said = engine.agents().with(|host| {
        let me = HostCaller::app(CHAT, AppKind::FirstParty);
        let out = host
            .host
            .tool_output(&me, &session, &call, "1 of 2\n".into());
        host.block_on(out)
    });
    said.unwrap();
    let output = deltas(&mut stream, DeltaKind::ToolOutput, 1).await;
    assert_eq!(output[0].call.as_ref(), Some(&call));
    assert_eq!(output[0].tool.as_deref(), Some("post"));
    assert_eq!(output[0].text, "1 of 2\n");
    posted(&agents, &session, &call).await;
}
