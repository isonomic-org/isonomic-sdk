// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Skills and agent sessions over the test engine: the store the window
//! lists is the one sessions are offered from, a skill a session saves is
//! proposed in the window's list, and an app whose manifest does not ask
//! for skills is offered none.

use isonomic_client::AppClient;
use isonomic_proto::agents::schema::{Event, Profile, ToolOutcome, ToolResult};
use isonomic_proto::agents::{DecideApproval, DecisionInput, SessionId};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess, SkillsAccess};
use isonomic_proto::skills::{SkillRoot, SkillState};
use isonomic_proto::{Capabilities, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";

fn app(engine: &TestEngine, skills: Option<SkillsAccess>) -> AppClient {
    let manifest = Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess {
                skills,
                ..Default::default()
            }),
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

/// A session on a preset of the app's own that offers every root and
/// allows saving. The preset is stored the first time.
async fn session(app: &AppClient) -> SessionId {
    let preset = "id = \"skilled\"\nversion = 1\nname = \"Skilled\"\nclass = \"interactive\"\n\n[persona]\nprompt = \"Be brief.\"\n\n[model]\nid = \"chat-small\"\n\n[skills]\nuse = [\"bundled\", \"app\", \"personal\"]\nsave = true\n\n[limits]\ntokens = 20000\nsteps = 8\nwall_ms = 60000\n";
    let agents = app.agents();
    let known = agents.presets().await.unwrap();
    let id = match known.iter().find(|p| p.name == "Skilled") {
        Some(found) => found.reference.id.to_string(),
        None => agents.put_preset(preset).await.unwrap().id.to_string(),
    };
    agents.create(&id).await.unwrap()
}

/// Every tool the model was offered since request `from`, by name.
fn offered(engine: &TestEngine, from: usize) -> Vec<String> {
    engine.agents().with(|host| {
        let requests = host.model.requests.lock().unwrap();
        let tools = requests[from..].iter().flat_map(|r| r.tools.iter());
        tools.map(|t| t.name.clone()).collect()
    })
}

fn requests(engine: &TestEngine) -> usize {
    engine
        .agents()
        .with(|host| host.model.requests.lock().unwrap().len())
}

fn script(engine: &TestEngine, tool: &str, input: &str) {
    engine
        .agents()
        .with(|host| host.model.calls(&[(tool, input)]));
}

fn results(engine: &TestEngine, session: &SessionId) -> Vec<ToolResult> {
    let log = engine.agents().log(session);
    let result = |e: isonomic_proto::agents::SessionEvent| match e.event {
        Event::ToolResult(result) => Some(result),
        _ => None,
    };
    log.into_iter().filter_map(result).collect()
}

/// Have the model call `skill_save`.
async fn ask_to_save(engine: &TestEngine, app: &AppClient, session: &SessionId, name: &str) {
    let input = format!(
        "{{\"name\":\"{name}\",\"description\":\"Fix failing tests.\",\"text\":\"Run them first.\"}}"
    );
    script(engine, "skill_save", &input);
    let agents = app.agents();
    agents.send_text(session, "Remember this.").await.unwrap();
}

/// Have the model save a skill, and the person allow that save.
async fn save(engine: &TestEngine, app: &AppClient, session: &SessionId, name: &str) -> ToolResult {
    ask_to_save(engine, app, session, name).await;
    let agents = app.agents();
    let pending = agents.approvals(None).await.unwrap();
    assert_eq!(pending.len(), 1, "a save always asks");
    let approval = pending[0].request.approval.clone();
    let token = engine.agents().user_action(Some(CHAT), session, &approval);
    let allow = DecideApproval {
        session: session.clone(),
        approval,
        decision: DecisionInput::Allow,
        user_action: Some(token),
        remember: None,
    };
    agents.decide_with(allow).await.unwrap();
    results(engine, session).pop().expect("the save's result")
}

fn document(name: &str) -> String {
    format!("---\nname: {name}\ndescription: What {name} does.\n---\nSteps for {name}.\n")
}

/// A session's `skill_save` lands in the window's list as a proposal of
/// that app. Approved there, the next session is offered it, and loading
/// it shows in the list as its last use.
#[tokio::test]
async fn a_saved_skill_is_proposed_in_the_window_and_offered_once_approved() {
    let engine = TestEngine::new();
    let chat = app(&engine, Some(SkillsAccess { save: true }));
    let client = engine.client();
    let shell = client.skills();
    let mut changes = shell.changes().expect("the shell's watch");
    client.status().await.unwrap();
    let first = session(&chat).await;
    let before = requests(&engine);
    let saved = save(&engine, &chat, &first, "fix-tests").await;
    assert_eq!(saved.outcome, ToolOutcome::Ok, "{saved:?}");
    // With no skill enabled, the session was offered the save alone.
    let tools = offered(&engine, before);
    assert!(tools.contains(&"skill_save".to_string()), "{tools:?}");
    assert!(!tools.contains(&"skill_view".to_string()), "{tools:?}");

    let all = shell.list(None).await.unwrap();
    assert_eq!(all.len(), 1);
    let kept = &all[0];
    let state = (kept.name.as_str(), kept.state);
    assert_eq!(state, ("fix-tests", SkillState::Proposed));
    assert_eq!(kept.proposed_by, Some(CHAT.into()));
    assert_eq!(kept.description, "Fix failing tests.");
    // The hash the session recorded is the one the window lists.
    let meta = saved.meta.as_ref().expect("a save records what it kept");
    let hash = meta
        .get("hash")
        .and_then(|h| h.as_str().map(str::to_string));
    assert_eq!(hash.as_deref(), Some(kept.hash.as_str()));
    // The window heard, without asking.
    let key = (SkillRoot::Personal, "fix-tests".to_string());
    while !changes.borrow_and_update().contains_key(&key) {
        changes.changed().await.unwrap();
    }
    assert!(chat.skills().list(None).await.unwrap().is_empty());

    let token = engine.skills().user_action(None, "fix-tests");
    shell.approve("fix-tests", Some(&token)).await.unwrap();
    let second = session(&chat).await;
    let before = requests(&engine);
    script(&engine, "skill_view", "{\"name\":\"fix-tests\"}");
    chat.agents().send_text(&second, "Fix them.").await.unwrap();
    assert!(offered(&engine, before).contains(&"skill_view".to_string()));
    let shown = results(&engine, &second).pop().expect("the view's result");
    assert_eq!(shown.outcome, ToolOutcome::Ok, "{shown:?}");
    let listed = chat.skills().list(None).await.unwrap();
    assert!(listed[0].last_used.is_some(), "{listed:?}");

    // Switched off in the window, the next session is offered nothing.
    shell.enable("fix-tests", None, false).await.unwrap();
    let third = session(&chat).await;
    let before = requests(&engine);
    chat.agents().send_text(&third, "Hello.").await.unwrap();
    assert!(!offered(&engine, before).contains(&"skill_view".to_string()));
}

/// An app whose manifest does not allow saving is offered no `skill_save`,
/// whatever its preset says: a call to it anyway is refused, the person is
/// never asked and nothing is kept. Without `agents.skills` at all it is
/// offered no skill either.
#[tokio::test]
async fn a_session_saves_only_when_the_manifest_allows_it() {
    let engine = TestEngine::new();
    let trip = document("plan-a-trip");
    (engine.skills()).add(SkillRoot::Bundled, None, "plan-a-trip", &trip);
    for (skills, views) in [(None, false), (Some(SkillsAccess::default()), true)] {
        let app = app(&engine, skills);
        let session = session(&app).await;
        let before = requests(&engine);
        ask_to_save(&engine, &app, &session, "fix-tests").await;
        let tools = offered(&engine, before);
        assert_eq!(tools.contains(&"skill_view".to_string()), views);
        assert!(!tools.contains(&"skill_save".to_string()), "{tools:?}");
        let pending = app.agents().approvals(None).await.unwrap();
        assert!(pending.is_empty(), "the person was asked: {pending:?}");
        let refused = results(&engine, &session).pop().expect("a result");
        assert_ne!(refused.outcome, ToolOutcome::Ok, "{refused:?}");
        assert_eq!(engine.skills().kept().len(), 1, "nothing was kept");
    }
    // The same preset, once the manifest allows saving.
    let saver = app(&engine, Some(SkillsAccess { save: true }));
    let session = session(&saver).await;
    let before = requests(&engine);
    let saved = save(&engine, &saver, &session, "fix-tests").await;
    assert!(offered(&engine, before).contains(&"skill_save".to_string()));
    assert_eq!(saved.outcome, ToolOutcome::Ok, "{saved:?}");
    assert_eq!(engine.skills().kept().len(), 2);
}

/// Whether sessions are offered `skill_save` follows the app's newest
/// manifest, and holds across a fresh host.
#[tokio::test]
async fn a_regrant_and_a_restart_keep_the_save_switch() {
    let engine = TestEngine::new();
    let saver = app(&engine, Some(SkillsAccess { save: true }));
    assert!(offers_save(&engine, &saver).await);
    let reader = app(&engine, Some(SkillsAccess { save: false }));
    assert!(!offers_save(&engine, &reader).await, "a re-grant drops it");
    assert!(!offers_save(&engine, &saver).await, "for every token");
    engine.agents().set_profile(Some(Profile::Standard));
    assert!(!offers_save(&engine, &reader).await, "off after a restart");
    let saver = app(&engine, Some(SkillsAccess { save: true }));
    assert!(offers_save(&engine, &saver).await, "a re-grant brings it");
    engine.agents().set_profile(Some(Profile::Standard));
    assert!(offers_save(&engine, &saver).await, "on after a restart");
}

/// Whether a new session of `app` is offered `skill_save`.
async fn offers_save(engine: &TestEngine, app: &AppClient) -> bool {
    let session = session(app).await;
    let before = requests(engine);
    app.agents().send_text(&session, "Hello.").await.unwrap();
    offered(engine, before).contains(&"skill_save".to_string())
}
