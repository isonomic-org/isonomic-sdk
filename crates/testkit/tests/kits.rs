// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Kits through the test engine, turn by turn against its scripted model:
//! what a narrowed manifest keeps, what `remember` on a decision covers,
//! and what a revoke stops.

use harness_toolkit::Grants;
use isonomic_client::{AppClient, ClientError};
use isonomic_proto::agents::kits::{files_errors, kit_spec, Remember};
use isonomic_proto::agents::schema::{Event, ToolOutcome, ToolResult};
use isonomic_proto::agents::{AppId, DecideApproval, DecisionInput, SessionId};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::permissions::{
    FolderAccess, GrantPermission, Grantable, KitState, LinkFolder, Revocable,
};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::{many_turns_models, TestEngine, MANY_TURNS, MANY_TURNS_PRESET};

const CHAT: &str = "com.isonomic.chat";

fn manifest(kits: &[&str]) -> Manifest {
    Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess {
                kits: kits.iter().map(|k| k.to_string()).collect(),
                ..Default::default()
            }),
            models: Some(many_turns_models()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn app(engine: &TestEngine, kits: &[&str]) -> AppClient {
    engine.client().scoped(engine.grant(&manifest(kits)))
}

fn grant(grant: Grantable) -> GrantPermission {
    GrantPermission {
        app: CHAT.into(),
        grant,
        session: None,
        expires_at: None,
    }
}

/// Link `Design` under the scratch root for reading and changes.
async fn link_design(engine: &TestEngine) -> String {
    let root = engine.permissions().scratch_root();
    let path = root.join("Design").to_string_lossy().into_owned();
    let access = FolderAccess::ReadWrite;
    let link = grant(Grantable::Folder(LinkFolder { path, access }));
    let held = engine.client().permissions().grant(link).await.unwrap();
    held.folders[0].id.clone()
}

fn held(engine: &TestEngine) -> usize {
    let (app, session) = (AppId::from(CHAT), SessionId::from("s-any"));
    engine
        .agents()
        .with(|host| host.grants.held(&app, &session).len())
}

fn requests(engine: &TestEngine) -> usize {
    engine
        .agents()
        .with(|host| host.model.requests.lock().unwrap().len())
}

/// Every tool the model was offered since request `from`, by name.
fn offered(engine: &TestEngine, from: usize) -> Vec<String> {
    engine.agents().with(|host| {
        let requests = host.model.requests.lock().unwrap();
        let tools = requests[from..].iter().flat_map(|r| r.tools.iter());
        tools.map(|t| t.name.clone()).collect()
    })
}

/// Have the model call one tool on its next turn.
fn script(engine: &TestEngine, tool: &str, input: &str) {
    engine
        .agents()
        .with(|host| host.model.calls(&[(tool, input)]));
}

fn write(engine: &TestEngine, name: &str) {
    let input = format!("{{\"path\":\"Design/{name}\",\"text\":\"hi\"}}");
    script(engine, "write_file", &input);
}

/// What the session's first decision recorded as remembered.
fn remembered(engine: &TestEngine, session: &SessionId) -> Option<Remember> {
    let log = engine.agents().log(session);
    log.iter().find_map(|e| match &e.event {
        Event::ApprovalDecision(decision) => decision.remember.clone(),
        _ => None,
    })
}

fn results(engine: &TestEngine, session: &SessionId) -> Vec<ToolResult> {
    let log = engine.agents().log(session);
    let result = |e: isonomic_proto::agents::SessionEvent| match e.event {
        Event::ToolResult(result) => Some(result),
        _ => None,
    };
    log.into_iter().filter_map(result).collect()
}

/// The shell approves the app again with fewer kits: what the dropped kits
/// held is gone, from the list, from the host's grants and from the tools
/// the next session is offered. Naming the kit again brings nothing back.
#[tokio::test]
async fn a_narrowed_manifest_drops_what_its_kits_held() {
    let engine = TestEngine::new();
    let wide = app(&engine, &["files", "web"]);
    let shell = engine.client().permissions();
    link_design(&engine).await;
    let web = grant(Grantable::Kit("web".into()));
    shell.grant(web).await.unwrap();
    assert_eq!(held(&engine), 4);
    // Web alone goes: the folder and its two grants stay.
    let files_only = app(&engine, &["files"]);
    let listed = files_only.permissions().list(None).await.unwrap();
    assert_eq!((listed.folders.len(), listed.kits.len()), (1, 0));
    assert_eq!(held(&engine), 2);
    // No kit at all.
    let narrow = app(&engine, &[]);
    assert_eq!(held(&engine), 0);
    for client in [&narrow, &wide] {
        let listed = client.permissions().list(None).await.unwrap();
        assert!(listed.folders.is_empty() && listed.kits.is_empty());
        assert!(listed.approvals.is_empty());
    }
    let before = requests(&engine);
    let session = narrow.agents().create("chat").await.unwrap();
    let agents = narrow.agents();
    agents.send_text(&session, "Hello.").await.unwrap();
    let tools = offered(&engine, before);
    assert!(tools.contains(&"ask_user".to_string()));
    assert_eq!(tools.iter().find(|name| kit_spec(name).is_some()), None);
    // Widening again starts from nothing: the person is asked anew.
    let again = app(&engine, &["files", "web"]);
    let listed = again.permissions().list(None).await.unwrap();
    assert!(listed.folders.is_empty());
    let states: Vec<_> = listed.kits.iter().map(|k| k.state).collect();
    assert_eq!(states, [KitState::NotAsked]);
    assert_eq!(held(&engine), 0);
}

/// `remember: session` on a decision reaches the host: the next change in
/// that folder runs unasked in the same session, another session of the
/// same app still asks, and a revoke ends it and refuses the next read.
#[tokio::test]
async fn remember_for_the_session_covers_the_next_call_there_only() {
    let engine = TestEngine::new();
    let chat = app(&engine, &["files"]);
    let agents = chat.agents();
    let folder = link_design(&engine).await;
    // Four turns in one session: on a preset that does not compact them.
    agents.put_preset(MANY_TURNS_PRESET).await.unwrap();
    let session = agents.create(MANY_TURNS).await.unwrap();
    write(&engine, "a.md");
    agents.send_text(&session, "Write a.").await.unwrap();
    let pending = agents.approvals(None).await.unwrap();
    assert_eq!(pending.len(), 1);
    let request = &pending[0].request;
    // A change that can be undone may be remembered for the session.
    assert_eq!(request.remember, Some(Remember::Session));
    let scope = request.scope.clone().expect("a kit call names its scope");
    assert_eq!(
        (scope.id.as_str(), scope.label.as_str()),
        (folder.as_str(), "Design")
    );
    let decide = |session: &SessionId, approval, user_action, remember| DecideApproval {
        session: session.clone(),
        approval,
        decision: DecisionInput::Allow,
        user_action,
        remember: Some(remember),
    };
    let approval = request.approval.clone();
    // Without the person's token nothing is decided and nothing kept.
    let unsigned = decide(&session, approval.clone(), None, Remember::Session);
    match agents.decide_with(unsigned).await {
        Err(ClientError::Engine(e)) => assert_eq!(e.code, ErrorCode::MissingUserAction),
        other => panic!("decided without the person: {other:?}"),
    }
    let person = engine.agents().user_action(Some(CHAT), &session, &approval);
    let signed = decide(&session, approval, Some(person), Remember::Session);
    agents.decide_with(signed).await.unwrap();
    assert_eq!(remembered(&engine, &session), Some(Remember::Session));
    // The same session: the next change is not asked.
    write(&engine, "b.md");
    agents.send_text(&session, "Write b.").await.unwrap();
    assert!(agents.approvals(None).await.unwrap().is_empty());
    let done = results(&engine, &session);
    assert_eq!(done.len(), 2);
    assert!(done.iter().all(|r| r.outcome == ToolOutcome::Ok));
    // Another session of the same app asks.
    let other = agents.create(MANY_TURNS).await.unwrap();
    write(&engine, "c.md");
    agents.send_text(&other, "Write c.").await.unwrap();
    let pending = agents.approvals(None).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].session, other);
    // "Always" is more than this request offers: it is cut to the session,
    // and no standing grant is made of it.
    let approval = pending[0].request.approval.clone();
    let person = engine.agents().user_action(Some(CHAT), &other, &approval);
    let longer = decide(&other, approval, Some(person), Remember::Always);
    agents.decide_with(longer).await.unwrap();
    assert_eq!(remembered(&engine, &other), Some(Remember::Session));
    assert_eq!(held(&engine), 2);
    // Revoked: the session's remembered answer allows nothing, and a read
    // is refused.
    let shell = engine.client().permissions();
    shell.revoke(CHAT, Revocable::Folder(folder)).await.unwrap();
    assert_eq!(held(&engine), 0);
    script(&engine, "read_file", "{\"path\":\"Design/a.md\"}");
    agents.send_text(&session, "Read a.").await.unwrap();
    let done = results(&engine, &session);
    let refused = done.last().and_then(|r| r.error.as_ref());
    let code = refused.map(|e| e.code.as_str());
    assert_eq!(code, Some(files_errors::NOT_LINKED));
    assert!(agents.approvals(None).await.unwrap().is_empty());
}

/// A session's remembered answer rests on the grant it was given under:
/// granted again, even with the same access as before, the folder starts
/// over and the next change in it is asked.
#[tokio::test]
async fn a_remembered_answer_does_not_outlive_its_grant() {
    let engine = TestEngine::new();
    let chat = app(&engine, &["files"]);
    let agents = chat.agents();
    link_design(&engine).await;
    let session = agents.create("test").await.unwrap();
    write(&engine, "a.md");
    agents.send_text(&session, "Write a.").await.unwrap();
    let approval = agents.approvals(None).await.unwrap()[0]
        .request
        .approval
        .clone();
    let person = engine.agents().user_action(Some(CHAT), &session, &approval);
    let decide = DecideApproval {
        session: session.clone(),
        approval,
        decision: DecisionInput::Allow,
        user_action: Some(person),
        remember: Some(Remember::Session),
    };
    agents.decide_with(decide).await.unwrap();
    assert_eq!(remembered(&engine, &session), Some(Remember::Session));
    // Read only, then read and write again: the same folder, the same id.
    let shell = engine.client().permissions();
    let path = engine.permissions().scratch_root().join("Design");
    for access in [FolderAccess::Read, FolderAccess::ReadWrite] {
        let path = path.to_string_lossy().into_owned();
        let link = grant(Grantable::Folder(LinkFolder { path, access }));
        shell.grant(link).await.unwrap();
    }
    write(&engine, "b.md");
    agents.send_text(&session, "Write b.").await.unwrap();
    let pending = agents.approvals(None).await.unwrap();
    assert_eq!(pending.len(), 1, "the change is asked again");
    assert_eq!(pending[0].session, session);
}
