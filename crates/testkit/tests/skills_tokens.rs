// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's user-action tokens for skills over the test engine: who
//! mints them, what each is good for, and when it is void.

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::agents::UserActionToken;
use isonomic_proto::manifest::{AgentsAccess, SkillsAccess};
use isonomic_proto::skills::{SkillAction, SkillRoot, SkillState};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";
const NOTES: &str = "com.isonomic.notes";

fn manifest(id: &str, skills: Option<bool>) -> Manifest {
    Manifest {
        id: id.into(),
        name: "App".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess {
                skills: skills.map(|save| SkillsAccess { save }),
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

/// An app whose manifest has `agents.skills` with this `save`, or no
/// `agents.skills` at all.
fn app(engine: &TestEngine, id: &str, skills: Option<bool>) -> AppClient {
    engine.client().scoped(engine.grant(&manifest(id, skills)))
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn document(name: &str) -> String {
    format!("---\nname: {name}\ndescription: What {name} does.\n---\nSteps for {name}.\n")
}

/// Bundled `plan-a-trip` (with files) and `old-style` (off), and one app
/// skill each for chat and notes.
async fn stocked() -> TestEngine {
    let engine = TestEngine::new();
    let skills = engine.skills();
    for name in ["plan-a-trip", "old-style"] {
        skills.add(SkillRoot::Bundled, None, name, &document(name));
    }
    for path in [
        "references/cities.md",
        "assets/template.md",
        "scripts/run.sh",
    ] {
        skills.add_file(SkillRoot::Bundled, "plan-a-trip", path, "x");
    }
    skills.add(
        SkillRoot::App,
        Some(CHAT),
        "cite-sources",
        &document("cite-sources"),
    );
    skills.add(
        SkillRoot::App,
        Some(NOTES),
        "notes-only",
        &document("notes-only"),
    );
    let shell = engine.client().skills();
    let off = shell.enable("old-style", None, false).await.unwrap();
    assert_eq!(off.skill.state, SkillState::Off);
    engine
}

#[tokio::test]
async fn an_app_proposes_only_with_the_person_and_its_manifest() {
    let engine = stocked().await;
    let (chat, notes) = (
        app(&engine, CHAT, Some(true)),
        app(&engine, NOTES, Some(false)),
    );
    let shell = engine.client().skills();
    let put = |app: &AppClient, name: &str, token: Option<UserActionToken>| {
        let skills = app.skills();
        let name = name.to_string();
        async move {
            skills
                .put(&name, "What it does.", "Steps.", token.as_ref())
                .await
        }
    };
    // The manifest must allow it, and the person must have acted, in
    // this app.
    let token = engine.skills().user_action(Some(NOTES), "weekly");
    let refused = put(&notes, "weekly", Some(token.clone())).await;
    assert_eq!(code(refused), ErrorCode::CapabilityDenied);
    let missing = ErrorCode::MissingUserAction;
    assert_eq!(code(put(&chat, "weekly", None).await), missing);
    assert_eq!(code(put(&chat, "weekly", Some(token)).await), missing);
    // A token for another name, or for another app, proposes nothing.
    let other_name = engine.skills().user_action(Some(CHAT), "monthly");
    assert_eq!(code(put(&chat, "weekly", Some(other_name)).await), missing);
    let writer = app(&engine, "com.isonomic.writer", Some(true));
    let theirs = engine
        .skills()
        .user_action(Some("com.isonomic.writer"), "weekly");
    assert_eq!(
        code(put(&chat, "weekly", Some(theirs.clone())).await),
        missing
    );
    assert_eq!(shell.list(None).await.unwrap().len(), 4);

    let mint = |name: &str| Some(engine.skills().user_action(Some(CHAT), name));
    // A put the format refuses spends nothing: the person's act stands.
    let token = mint("weekly");
    let own = chat.skills();
    let empty = own.put("weekly", "What.", " ", token.as_ref()).await;
    assert_eq!(code(empty), ErrorCode::InvalidSkill);
    let kept = put(&chat, "weekly", token.clone()).await.unwrap();
    // Put, the name's tokens are void: this app's and the other's.
    shell.remove("weekly").await.unwrap();
    assert_eq!(code(put(&chat, "weekly", token).await), missing);
    assert_eq!(code(put(&writer, "weekly", Some(theirs)).await), missing);
    let kept_again = put(&chat, "weekly", mint("weekly")).await.unwrap();
    assert_eq!(kept_again.skill.hash, kept.skill.hash);
    assert_eq!(kept.skill.state, SkillState::Proposed);
    // The window is told who proposed it; the app is told nothing new.
    assert_eq!(kept.skill.proposed_by, None);
    let seen = shell.get("weekly", None).await.unwrap();
    assert_eq!(seen.skill.proposed_by, Some(CHAT.into()));
    assert_eq!(chat.skills().list(None).await.unwrap().len(), 2);

    // A name any kept skill has is taken: a proposal waiting, a skill
    // that is off, another app's own. No token is minted for one, and a
    // token minted before the name was taken is void.
    let early = mint("later");
    shell.put("later", "What.", "Steps.", None).await.unwrap();
    assert_eq!(code(put(&chat, "later", early).await), missing);
    for taken in ["weekly", "old-style", "notes-only", "plan-a-trip"] {
        let minted = shell.user_action(taken, SkillAction::Put, Some(CHAT));
        assert_eq!(code(minted.await), ErrorCode::SkillExists, "{taken}");
        assert_eq!(code(put(&chat, taken, mint(taken)).await), missing);
    }
    assert_eq!(
        code(shell.put("notes-only", "What.", "Steps.", None).await),
        ErrorCode::SkillExists
    );
    assert_eq!(notes.skills().list(None).await.unwrap().len(), 2);
}

/// `skills.user_action` is the shell's alone, and mints only for what the
/// decider can act on: a proposed skill to approve, or a free name for an
/// app that may propose. Each token is good for one call.
#[tokio::test]
async fn the_window_mints_a_token_only_for_what_can_be_acted_on() {
    let engine = stocked().await;
    let (chat, notes) = (
        app(&engine, CHAT, Some(true)),
        app(&engine, NOTES, Some(false)),
    );
    let shell = engine.client().skills();
    let (put, approve) = (SkillAction::Put, SkillAction::Approve);
    let denied = ErrorCode::CapabilityDenied;
    let own = chat.skills();
    assert_eq!(
        code(own.user_action("weekly", put, Some(CHAT)).await),
        denied
    );
    assert_eq!(code(own.user_action("weekly", approve, None).await), denied);

    let none = ErrorCode::NotFound;
    // No proposal of that name; an app that may not propose, or unknown.
    for name in ["weekly", "plan-a-trip", "old-style"] {
        assert_eq!(code(shell.user_action(name, approve, None).await), none);
    }
    for app in [NOTES, "com.isonomic.nobody"] {
        assert_eq!(
            code(shell.user_action("weekly", put, Some(app)).await),
            none
        );
    }
    let bad = ErrorCode::BadRequest;
    assert_eq!(code(shell.user_action("weekly", put, None).await), bad);
    assert_eq!(
        code(shell.user_action("weekly", approve, Some(CHAT)).await),
        bad
    );
    let odd = shell.user_action("Weekly", put, Some(CHAT)).await;
    assert_eq!(code(odd), ErrorCode::InvalidSkill);

    // The whole path over the wire: the app proposes, the person approves.
    let first = shell.user_action("weekly", put, Some(CHAT)).await.unwrap();
    let second = shell.user_action("weekly", put, Some(CHAT)).await.unwrap();
    assert_ne!(first, second);
    let shown = first.as_str();
    assert!(
        !shown.contains("weekly") && !shown.contains(CHAT),
        "{shown}"
    );
    own.put("weekly", "What.", "Steps.", Some(&first))
        .await
        .unwrap();
    let token = shell.user_action("weekly", approve, None).await.unwrap();
    // A put token approves nothing, even one never used.
    let missing = ErrorCode::MissingUserAction;
    assert_eq!(code(shell.approve("weekly", Some(&second)).await), missing);
    let approved = shell.approve("weekly", Some(&token)).await.unwrap();
    assert_eq!(approved.skill.state, SkillState::On);
    assert_eq!(code(shell.approve("weekly", Some(&token)).await), missing);
    assert_eq!(code(shell.user_action("weekly", approve, None).await), none);
    assert_eq!(notes.skills().list(None).await.unwrap().len(), 3);
    // A proposal removed takes its tokens with it.
    shell.put("monthly", "What.", "Steps.", None).await.unwrap();
    let token = shell.user_action("monthly", approve, None).await.unwrap();
    shell.remove("monthly").await.unwrap();
    shell
        .put("monthly", "Other.", "Steps.", None)
        .await
        .unwrap();
    assert_eq!(code(shell.approve("monthly", Some(&token)).await), missing);
}
