// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Components on `sessions.create` through the test engine: the text is
//! kept for a session whose model is offered display tools, left out where
//! it is not, refused over the limit, and inherited by a fork. What the
//! `chat` preset always offers keeps within the caps, and `presets.put`
//! refuses a preset that uses the components section id.

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::agents::components::{catalog, within_caps, MAX_COMPONENTS_BYTES, SECTION_ID};
use isonomic_proto::agents::display::SMALLEST_MODEL;
use isonomic_proto::agents::schema::{Event, Profile, ToolKind};
use isonomic_proto::agents::{CreateSession, ForkPoint, ListSessions, SessionId};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

fn chat(engine: &TestEngine) -> AppClient {
    let manifest = Manifest {
        id: "com.isonomic.chat".into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            models: Some(ModelAccess {
                any: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    };
    let token = engine.grant(&manifest);
    engine.client().scoped(token)
}

fn text() -> String {
    catalog(&["show_table", "show_metrics", "ask_user", "ask_form"]).unwrap()
}

fn with_components(text: String) -> CreateSession {
    let mut create = CreateSession::new("chat");
    create.components = Some(text);
    create
}

#[tokio::test]
async fn the_text_is_kept_for_a_session_offered_display_tools() {
    let engine = TestEngine::new();
    let agents = chat(&engine).agents();
    let session = agents.create_with(with_components(text())).await.unwrap();
    assert_eq!(engine.agents().components(&session), Some(text()));
    let bare = agents.create("chat").await.unwrap();
    assert_eq!(engine.agents().components(&bare), None);
}

#[tokio::test]
async fn the_text_is_left_out_where_display_tools_are_not_offered() {
    let engine = TestEngine::new();
    engine.agents().set_profile(Some(Profile::Low));
    let agents = chat(&engine).agents();
    let session = agents.create_with(with_components(text())).await.unwrap();
    assert_eq!(engine.agents().components(&session), None);
}

#[tokio::test]
async fn the_text_is_left_out_on_the_smallest_model() {
    let engine = TestEngine::new();
    engine.agents().set_profile(Some(Profile::High));
    let agents = chat(&engine).agents();
    engine.models().add(isonomic_proto::ModelInfo {
        id: SMALLEST_MODEL.into(),
        name: "Smallest".into(),
        context_length: Some(4096),
        capabilities: vec!["chat".into()],
        remote: false,
        recommended: false,
    });
    let mut create = with_components(text());
    create.model = Some(SMALLEST_MODEL.into());
    let session = agents.create_with(create).await.unwrap();
    assert_eq!(engine.agents().components(&session), None);
    let session = agents.create_with(with_components(text())).await.unwrap();
    assert_eq!(engine.agents().components(&session), Some(text()));
}

#[tokio::test]
async fn text_over_the_limit_is_refused_and_makes_no_session() {
    let engine = TestEngine::new();
    let agents = chat(&engine).agents();
    let over = "a".repeat(MAX_COMPONENTS_BYTES + 1);
    match agents.create_with(with_components(over)).await {
        Err(ClientError::Engine(error)) => {
            assert_eq!(error.code, ErrorCode::InvalidPreset);
            assert_eq!(error.message, "components: too long");
        }
        other => panic!("not refused: {other:?}"),
    }
    let (listed, _) = agents.list(ListSessions::default()).await.unwrap();
    assert!(listed.is_empty());
    let most = "a".repeat(MAX_COMPONENTS_BYTES);
    let session = agents.create_with(with_components(most)).await.unwrap();
    assert!(engine.agents().components(&session).is_some());
}

#[tokio::test]
async fn a_fork_inherits_the_text() {
    let engine = TestEngine::new();
    let agents = chat(&engine).agents();
    let session = agents.create_with(with_components(text())).await.unwrap();
    agents.send_text(&session, "Hi").await.unwrap();
    let turn = engine
        .agents()
        .log(&session)
        .iter()
        .find_map(|e| e.turn.clone())
        .unwrap();
    let forked = agents
        .fork(&session, ForkPoint::AfterTurn(turn), None)
        .await
        .unwrap();
    assert_eq!(engine.agents().components(&forked), Some(text()));
    let missing = SessionId::new("no-such-session");
    assert_eq!(engine.agents().components(&missing), None);
}

#[tokio::test]
async fn the_chat_preset_keeps_within_the_caps() {
    let engine = TestEngine::new();
    let agents = chat(&engine).agents();
    let session = agents.create("chat").await.unwrap();
    agents.send_text(&session, "Hi").await.unwrap();
    let log = engine.agents().log(&session);
    let tools = log
        .iter()
        .find_map(|e| match &e.event {
            Event::StepStart(s) => s.tools.clone(),
            _ => None,
        })
        .unwrap_or_default();
    let shows: Vec<&str> = tools
        .iter()
        .filter(|t| t.kind == ToolKind::Display)
        .map(|t| t.name.as_str())
        .collect();
    assert!(!shows.is_empty());
    // Ask widgets are offered once the app registers them; the preset
    // names those it allows.
    let (_, parsed) = harness_preset::builtin("chat").unwrap();
    let preset = parsed.preset.unwrap();
    let asks: Vec<&str> = preset.ask.tools.iter().map(String::as_str).collect();
    assert!(!asks.is_empty());
    assert_eq!(within_caps(&shows, &asks), Ok(()));
}

#[test]
fn every_built_in_preset_keeps_within_the_caps_and_off_the_section_id() {
    for (_, parsed) in harness_preset::builtins() {
        let preset = parsed.preset.unwrap();
        let shows: Vec<&str> = preset.display.tools.iter().map(String::as_str).collect();
        let asks: Vec<&str> = preset.ask.tools.iter().map(String::as_str).collect();
        let id = &preset.reference.id;
        assert_eq!(within_caps(&shows, &asks), Ok(()), "{id:?}");
        assert!(preset.prompt.iter().all(|s| s.id != SECTION_ID), "{id:?}");
    }
}

fn preset_with_section(id: &str) -> String {
    format!(
        "id = \"own\"\nversion = 1\nname = \"Own\"\nclass = \"interactive\"\n\n[persona]\nprompt = \"Be brief.\"\n\n[[prompt]]\nid = \"style\"\ntext = \"Plain words.\"\n\n[[prompt]]\nid = \"{id}\"\ntext = \"Use tables.\"\n\n[limits]\ntokens = 20000\nsteps = 8\nwall_ms = 60000\n"
    )
}

#[tokio::test]
async fn presets_put_refuses_the_components_section_id() {
    let engine = TestEngine::new();
    let agents = chat(&engine).agents();
    match agents.put_preset(&preset_with_section(SECTION_ID)).await {
        Err(ClientError::Engine(error)) => {
            assert_eq!(error.code, ErrorCode::InvalidPreset);
            assert_eq!(error.message, "prompt[1].id: components is reserved");
        }
        other => panic!("not refused: {other:?}"),
    }
    let presets = agents.presets().await.unwrap();
    assert!(presets.iter().all(|p| p.name != "Own"), "{presets:?}");
    // The fixture's exchange, as the test engine answers it.
    let fixtures = include_str!("../../proto/fixtures/v0/agents-2.jsonl");
    let line = |needle: &str| -> serde_json::Value {
        let found = fixtures.lines().find(|l| l.contains(needle)).unwrap();
        serde_json::from_str(found).unwrap()
    };
    let request = line(r#""id":234,"token""#);
    let response = line(r#""type":"response","id":234"#);
    let sent = request["params"]["text"].as_str().unwrap();
    match agents.put_preset(sent).await {
        Err(ClientError::Engine(error)) => {
            assert_eq!(error.code, ErrorCode::InvalidPreset);
            assert_eq!(error.message, response["error"]["message"]);
        }
        other => panic!("not refused: {other:?}"),
    }
    // Any other id is the preset's own.
    agents
        .put_preset(&preset_with_section("tables"))
        .await
        .unwrap();
}
