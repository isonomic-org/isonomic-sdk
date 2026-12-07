// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The agents interface under attack by another app: a session that is
//! not the caller's must answer exactly as one that never existed, a
//! stored preset must not carry a model past the manifest, a person's
//! token is good for one approval once, and no argument, however odd,
//! takes the test engine down.

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::agents::schema::{Concurrency, Effect, Event, ToolKind, Value};
use isonomic_proto::agents::{
    AnswerQuestion, ApprovalId, ArchiveSession, Block, CallId, ClientToolResult, CreateSession,
    DecideApproval, DecisionInput, ForkPoint, ForkSession, GetArtifact, GetPreset, ListSessions,
    PutPreset, RegisterClientTools, RenameSession, SendInput, SessionId, SessionRef,
    SubscribeSession, ToolSpec,
};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest, WireError};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";
const NOTES: &str = "com.isonomic.notes";

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Agents app".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn app(engine: &TestEngine, id: &str) -> AppClient {
    engine.client().scoped(engine.grant(&manifest(id)))
}

fn tool(name: &str, effects: Vec<Effect>) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: format!("The {name} tool."),
        input_schema: Value::object([("type", Value::from("object"))]),
        kind: ToolKind::Client,
        effects,
        concurrency: Concurrency::Serial,
        scope: None,
    }
}

fn refusal<T: std::fmt::Debug>(result: Result<T, ClientError>) -> WireError {
    match result {
        Err(ClientError::Engine(error)) => error,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// The first call of `kind` in the session's log.
fn call_of(engine: &TestEngine, session: &SessionId, kind: ToolKind) -> CallId {
    let log = engine.agents().log(session);
    let found = log.iter().find_map(|e| match &e.event {
        Event::ToolCall(c) if c.kind == kind => Some(c.call.clone()),
        _ => None,
    });
    found.expect("a tool call of that kind")
}

/// A session of the chat app with an approval waiting, and that approval.
async fn waiting_approval(engine: &TestEngine, chat: &AppClient) -> (SessionId, ApprovalId) {
    let agents = chat.agents();
    let session = agents.create("test").await.unwrap();
    let specs = vec![tool("post", vec![Effect::ActsOutward])];
    agents.register_client_tools(&session, specs).await.unwrap();
    engine
        .agents()
        .with(|host| host.model.calls(&[("post", "{}")]));
    agents.send_text(&session, "Post.").await.unwrap();
    let pending = agents.approvals(None).await.unwrap();
    let mine = pending.iter().find(|p| p.session == session);
    let approval = mine.expect("an approval").request.approval.clone();
    (session, approval)
}

/// Every call that names a session, a call or an approval, made on
/// `session`. `token` is a user-action token to present where one goes.
fn session_calls(
    session: &SessionId,
    approval: &ApprovalId,
    calls: &[CallId],
    token: &str,
) -> Vec<Call> {
    let s = || session.clone();
    let one = || SessionRef { session: s() };
    let mut all = vec![
        Call::SessionsOpen(one()),
        Call::SessionsContinue(one()),
        Call::SessionsCancel(one()),
        Call::ArtifactsList(one()),
        Call::SessionsArchive(ArchiveSession {
            session: s(),
            archived: true,
        }),
        Call::SessionsRename(RenameSession {
            session: s(),
            title: "Taken".into(),
        }),
        Call::SessionsSend(SendInput {
            session: s(),
            content: vec![Block::text("Hello")],
            client_ref: None,
        }),
        Call::SessionsSubscribe(SubscribeSession {
            session: s(),
            from_seq: 0,
        }),
        Call::SessionsFork(ForkSession {
            session: s(),
            at: ForkPoint::AfterTurn("t-1".into()),
            reason: None,
        }),
        Call::ToolsRegisterClient(RegisterClientTools {
            session: s(),
            specs: vec![tool("insert_block", vec![])],
        }),
        Call::QuestionsAnswer(AnswerQuestion {
            session: s(),
            question: "q-1".into(),
            selected: vec![],
            text: Some("Yes".into()),
            skipped: false,
        }),
    ];
    for user_action in [None, Some(token.to_string())] {
        all.push(Call::ApprovalsDecide(DecideApproval {
            session: s(),
            approval: approval.clone(),
            decision: DecisionInput::Allow,
            user_action,
            remember: None,
        }));
    }
    for call in calls {
        all.push(Call::ToolsResult(ClientToolResult {
            session: s(),
            call: call.clone(),
            content: vec![],
            error: None,
        }));
    }
    all
}

/// Another app names a real session of the chat app in every call that
/// takes one: a session with a turn behind it, a display call, a client
/// tool call waiting for its result, and an approval waiting. Each answer
/// is the answer a session that never existed gets, code and words, so
/// nothing tells the other app the session, the call or the approval is
/// there. The owner's session is unchanged afterwards.
#[tokio::test]
async fn another_apps_session_answers_as_one_that_never_existed() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let notes = app(&engine, NOTES);
    // A display call the host answered itself.
    let input = r#"{"metrics": [{"label": "Total", "value": "2"}], "fallback_text": "Total 2."}"#;
    engine
        .agents()
        .with(|host| host.model.calls(&[("show_metrics", input)]));
    let shown = chat.agents().create("chat").await.unwrap();
    chat.agents().send_text(&shown, "Show it").await.unwrap();
    let display = call_of(&engine, &shown, ToolKind::Display);
    // A client tool call waiting for the app.
    let waiting = chat.agents().create("test").await.unwrap();
    let specs = vec![tool("insert_block", vec![])];
    let registered = chat.agents().register_client_tools(&waiting, specs).await;
    registered.unwrap();
    engine
        .agents()
        .with(|host| host.model.calls(&[("insert_block", "{}")]));
    chat.agents().send_text(&waiting, "Add one").await.unwrap();
    let client_call = call_of(&engine, &waiting, ToolKind::Client);
    let (asked, approval) = waiting_approval(&engine, &chat).await;

    let calls = [display, client_call];
    let missing = SessionId::from("s-never-made");
    for session in [&shown, &waiting, &asked] {
        let before = engine.agents().log(session).len();
        // The window can be led to mint for the wrong app; it must not help.
        let token = engine.agents().user_action(Some(NOTES), session, &approval);
        let ghost = engine
            .agents()
            .user_action(Some(NOTES), &missing, &approval);
        let real = session_calls(session, &approval, &calls, &token);
        let none = session_calls(&missing, &approval, &calls, &ghost);
        for (real, none) in real.into_iter().zip(none) {
            let method = real.method();
            let theirs = refusal(notes.call(real).await);
            let nothing = refusal(notes.call(none).await);
            assert_eq!(
                (theirs.code, &theirs.message),
                (nothing.code, &nothing.message),
                "{method} tells another app's session from a missing one"
            );
            assert_eq!(theirs.code, ErrorCode::NotFound, "{method}");
        }
        let after = engine.agents().log(session).len();
        assert_eq!(before, after, "another app's calls changed the session");
    }
    let title = chat.agents().open(&shown).await.unwrap().summary.title;
    assert_ne!(title.as_deref(), Some("Taken"));
    let (theirs, _) = notes.agents().list(ListSessions::default()).await.unwrap();
    assert!(theirs.is_empty(), "the other app lists a session");
    assert_eq!(chat.agents().approvals(None).await.unwrap().len(), 1);
}

/// A preset of the app's own, with a title model and the title step on.
fn titled_preset(id: &str, model: &str, title_model: &str) -> String {
    format!(
        "id = \"{id}\"\nversion = 1\nname = \"Own\"\nclass = \"interactive\"\n\n\
         [persona]\nprompt = \"Be brief.\"\n\n[model]\nid = \"{model}\"\n\
         max_output_tokens = 256\nreasoning = \"off\"\ntitle_model = \"{title_model}\"\n\n\
         [limits]\ntokens = 20000\nsteps = 8\nwall_ms = 60000\n\n\
         [post_turn]\ntitle = \"model\"\n"
    )
}

/// An app stores a preset whose title model its manifest does not allow,
/// then creates a session on it naming a model it may use. The named model
/// replaces only the reply model, so the title model would still run: the
/// session is refused, as it is without a named model, and no model the
/// manifest does not name is ever asked.
#[tokio::test]
async fn naming_a_model_does_not_carry_a_presets_title_model_past_the_manifest() {
    let engine = TestEngine::new();
    engine.models().add(isonomic_proto::ModelInfo {
        id: "chat-large".into(),
        name: "Chat Large".into(),
        context_length: Some(32768),
        capabilities: vec!["chat".into()],
        remote: false,
        recommended: false,
    });
    let mut chat = manifest(CHAT);
    chat.capabilities.models = Some(ModelAccess {
        ids: vec!["chat-small".into()],
        ..Default::default()
    });
    let agents = engine.client().scoped(engine.grant(&chat)).agents();
    let text = titled_preset("titled", "chat-small", "chat-large");
    let stored = agents.put_preset(&text).await.unwrap();
    let on = |model: Option<&str>| CreateSession {
        preset: stored.id.clone(),
        title: None,
        location_opt_in: false,
        model: model.map(str::to_string),
    };
    let plain = refusal(agents.create_with(on(None)).await);
    assert_eq!(plain.code, ErrorCode::CapabilityDenied);
    match agents.create_with(on(Some("chat-small"))).await {
        Err(ClientError::Engine(e)) => assert_eq!(e.code, ErrorCode::CapabilityDenied),
        Ok(session) => {
            agents.send_text(&session, "Hi").await.unwrap();
            let asked: Vec<String> = engine.agents().with(|host| {
                let requests = host.model.requests.lock().unwrap();
                requests.iter().map(|r| r.model.clone()).collect()
            });
            panic!("the session was created; models asked: {asked:?}");
        }
        other => panic!("expected capability_denied, got {other:?}"),
    }
    // The reply model of an own preset is replaced by the named one, so
    // only the named one has to be allowed.
    let large = titled_preset("large", "chat-large", "chat-small");
    let stored = agents.put_preset(&large).await.unwrap();
    let named = CreateSession {
        preset: stored.id.clone(),
        title: None,
        location_opt_in: false,
        model: Some("chat-small".into()),
    };
    let session = agents.create_with(named).await.unwrap();
    agents.send_text(&session, "Hi").await.unwrap();
    let asked: Vec<String> = engine.agents().with(|host| {
        let requests = host.model.requests.lock().unwrap();
        requests.iter().map(|r| r.model.clone()).collect()
    });
    assert!(asked.iter().all(|m| m == "chat-small"), "{asked:?}");
}

/// A person's token is minted for one app, one session and one approval.
/// Presented for another approval, in another session, by another app, by
/// the shell, cut short or padded, it decides nothing and the approvals
/// stay pending. Then sixteen callers present the right token at the same
/// moment: one decision is taken, the rest hear `already_decided`, and
/// the log holds one decision.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_persons_token_decides_its_own_approval_once() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let notes = app(&engine, NOTES);
    let (first, approval) = waiting_approval(&engine, &chat).await;
    let (second, other) = waiting_approval(&engine, &chat).await;
    let (theirs, their_approval) = waiting_approval(&engine, &notes).await;
    let token = engine.agents().user_action(Some(CHAT), &first, &approval);
    let decide = |session: &SessionId, approval: &ApprovalId, token: &str| {
        Call::ApprovalsDecide(DecideApproval {
            session: session.clone(),
            approval: approval.clone(),
            decision: DecisionInput::Allow,
            user_action: Some(token.to_string()),
            remember: None,
        })
    };
    let wrong = [
        (&chat, decide(&second, &other, &token), "another session"),
        (
            &notes,
            decide(&theirs, &their_approval, &token),
            "another app",
        ),
        (
            &notes,
            decide(&first, &approval, &token),
            "another app, same session",
        ),
        (
            &chat,
            decide(&first, &approval, &token[..token.len() - 1]),
            "cut short",
        ),
        (
            &chat,
            decide(&first, &approval, &format!("{token} ")),
            "padded",
        ),
        (
            &chat,
            decide(&first, &approval, &token.to_uppercase()),
            "upper case",
        ),
        (&chat, decide(&first, &approval, ""), "empty"),
    ];
    for (caller, call, what) in wrong {
        let refused = refusal(caller.call(call).await);
        let codes = [ErrorCode::MissingUserAction, ErrorCode::NotFound];
        assert!(codes.contains(&refused.code), "{what}: {refused:?}");
        assert!(!refused.message.contains(&token), "{what} quotes the token");
    }
    let shell = engine
        .client()
        .call(decide(&first, &approval, &token))
        .await;
    assert_ne!(
        shell.ok(),
        Some(isonomic_proto::Reply::Done {}),
        "the shell"
    );
    assert_eq!(chat.agents().approvals(None).await.unwrap().len(), 2);
    assert_eq!(notes.agents().approvals(None).await.unwrap().len(), 1);

    let connections: Vec<AppClient> = (0..4).map(|_| app(&engine, CHAT)).collect();
    let mut racing = Vec::new();
    for n in 0..16 {
        let caller = connections[n % 4].clone();
        let call = decide(&first, &approval, &token);
        racing.push(tokio::spawn(async move { caller.call(call).await }));
    }
    let (mut taken, mut late) = (0, 0);
    for task in racing {
        match task.await.unwrap() {
            Ok(_) => taken += 1,
            Err(ClientError::Engine(e)) if e.code == ErrorCode::AlreadyDecided => late += 1,
            other => panic!("neither taken nor already decided: {other:?}"),
        }
    }
    assert_eq!((taken, late), (1, 15));
    let log = engine.agents().log(&first);
    let decisions = log
        .iter()
        .filter(|e| matches!(e.event, Event::ApprovalDecision(_)));
    assert_eq!(decisions.count(), 1);
    assert_eq!(chat.agents().approvals(None).await.unwrap().len(), 1);
}

/// Arguments at their edges and of great size: the longest sequence
/// number, a page of zero and of the most, a cursor nobody gave, a fork at
/// a turn that never was, an offset at the end of the number line, a
/// megabyte of title and of preset text, names with controls in them.
/// Each is answered (a result or a typed refusal, never `internal`), the
/// engine goes on answering, and the session is as it was.
#[tokio::test]
async fn odd_and_enormous_arguments_are_answered_and_the_engine_goes_on() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let agents = chat.agents();
    let session = agents.create("test").await.unwrap();
    agents.send_text(&session, "Hi").await.unwrap();
    let before = engine.agents().log(&session).len();
    let s = || session.clone();
    let big = "é\u{202e}\u{0}x".repeat(100_000);
    let page = |limit: u32, cursor: Option<&str>| {
        Call::SessionsList(ListSessions {
            limit,
            cursor: cursor.map(str::to_string),
            text: Some("%_\\".into()),
            ..Default::default()
        })
    };
    let artifact = |offset: u64, length: Option<u64>, version: Option<u32>| {
        Call::ArtifactsGet(GetArtifact {
            artifact: "r-none".into(),
            version,
            offset,
            length,
        })
    };
    let odd = vec![
        Call::SessionsSubscribe(SubscribeSession {
            session: s(),
            from_seq: u64::MAX,
        }),
        page(0, None),
        page(u32::MAX, None),
        page(1, Some("not-a-cursor")),
        page(1, Some(&big)),
        Call::SessionsFork(ForkSession {
            session: s(),
            at: ForkPoint::BeforeTurn("".into()),
            reason: None,
        }),
        Call::SessionsFork(ForkSession {
            session: s(),
            at: ForkPoint::AfterTurn(big.as_str().into()),
            reason: None,
        }),
        Call::SessionsOpen(SessionRef {
            session: big.as_str().into(),
        }),
        Call::SessionsOpen(SessionRef { session: "".into() }),
        artifact(u64::MAX, Some(u64::MAX), Some(u32::MAX)),
        artifact(0, Some(0), Some(0)),
        Call::PresetsGet(GetPreset {
            preset: "../chat\u{0}".into(),
        }),
        Call::PresetsPut(PutPreset { text: big.clone() }),
        Call::PresetsPut(PutPreset {
            text: "[".repeat(500_000),
        }),
        Call::PresetsPut(PutPreset {
            text: String::new(),
        }),
        Call::SessionsCreate(CreateSession {
            preset: big.as_str().into(),
            title: Some(big.clone()),
            location_opt_in: true,
            model: None,
        }),
        Call::ToolsRegisterClient(RegisterClientTools {
            session: s(),
            specs: vec![tool("", vec![]), tool("post", vec![]), tool("post", vec![])],
        }),
    ];
    for call in odd {
        let method = call.method();
        match chat.call(call).await {
            Ok(_) => {}
            Err(ClientError::Engine(e)) => {
                assert_ne!(e.code, ErrorCode::Internal, "{method}: {e:?}");
                assert!(e.message.chars().count() <= 500, "{method}: long refusal");
            }
            Err(other) => panic!("{method}: {other:?}"),
        }
        agents.open(&session).await.expect("the engine went away");
    }
    assert_eq!(engine.agents().log(&session).len(), before);
    // A title of any size is the app's own business, and comes back whole
    // or is refused; it is never cut in the middle of a character.
    match agents.rename(&session, &big).await {
        Ok(()) => {
            let title = agents.open(&session).await.unwrap().summary.title;
            let title = title.unwrap_or_default();
            assert!(big.starts_with(&title), "the title is not what was sent");
        }
        Err(ClientError::Engine(e)) => assert_ne!(e.code, ErrorCode::Internal),
        Err(other) => panic!("rename: {other:?}"),
    }
    agents.send_text(&session, "Still here?").await.unwrap();
}
