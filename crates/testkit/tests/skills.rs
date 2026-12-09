// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `skills` interface over the test engine: what an app and the window
//! each see, that a proposed skill is off until the person approves it,
//! and that only the window changes a kept skill.

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::manifest::{AgentsAccess, SkillsAccess};
use isonomic_proto::skills::{self, SkillRoot, SkillState};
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

fn names(skills: &[skills::Skill]) -> Vec<(&str, SkillRoot, SkillState)> {
    let each = skills.iter();
    each.map(|s| (s.name.as_str(), s.root, s.state)).collect()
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
async fn an_app_sees_what_is_enabled_for_it_and_the_window_everything() {
    let engine = stocked().await;
    let (chat, notes) = (
        app(&engine, CHAT, Some(false)),
        app(&engine, NOTES, Some(false)),
    );
    let (on, bundled, own) = (SkillState::On, SkillRoot::Bundled, SkillRoot::App);
    let listed = chat.skills().list(None).await.unwrap();
    let mine = [("plan-a-trip", bundled, on), ("cite-sources", own, on)];
    assert_eq!(names(&listed), mine);
    assert_eq!(listed[1].owner, Some(CHAT.into()));
    assert_eq!(listed[0].description, "What plan-a-trip does.");
    let theirs = notes.skills().list(None).await.unwrap();
    assert_eq!(
        names(&theirs),
        [("plan-a-trip", bundled, on), ("notes-only", own, on)]
    );
    // The same skill has the same hash for everyone who sees it.
    assert_eq!(listed[0].hash, theirs[0].hash);

    let shell = engine.client().skills();
    let all = shell.list(None).await.unwrap();
    let off = ("old-style", bundled, SkillState::Off);
    let every = [off, mine[0], mine[1], ("notes-only", own, on)];
    assert_eq!(names(&all), every);
    assert_eq!(all, engine.skills().kept());
    assert_eq!(shell.list(Some(CHAT)).await.unwrap(), listed);

    // Another app's skill, and a skill that is off, do not exist.
    for missing in ["notes-only", "old-style", "nothing"] {
        assert_eq!(
            code(chat.skills().get(missing, None).await),
            ErrorCode::NotFound
        );
    }
    let own_skills = chat.skills();
    let wrong_root = own_skills.get("plan-a-trip", Some(SkillRoot::Personal));
    assert_eq!(code(wrong_root.await), ErrorCode::NotFound);
    let named = chat.skills().list(Some(NOTES)).await;
    assert_eq!(code(named), ErrorCode::CapabilityDenied);

    // A script is never listed: only what a session may be shown.
    let trip = chat.skills().get("plan-a-trip", None).await.unwrap();
    assert_eq!(trip.files, ["assets/template.md", "references/cities.md"]);
    assert_eq!(trip.document, document("plan-a-trip"));
    assert_eq!(trip.skill, listed[0]);
    let old = shell.get("old-style", Some(bundled)).await.unwrap();
    assert_eq!(old.skill.state, SkillState::Off);
}

#[tokio::test]
async fn an_app_without_the_capability_reaches_no_skill() {
    let engine = stocked().await;
    let plain = app(&engine, CHAT, None);
    let denied = ErrorCode::CapabilityDenied;
    assert_eq!(code(plain.skills().list(None).await), denied);
    assert_eq!(code(plain.skills().get("plan-a-trip", None).await), denied);
    let token = engine.skills().user_action(Some(CHAT));
    let own = plain.skills();
    let put = own.put("mine", "What.", "Steps.", Some(&token));
    assert_eq!(code(put.await), denied);
    // The window still sees what would be enabled for it: nothing.
    let shell = engine.client().skills();
    assert!(shell.list(Some(CHAT)).await.unwrap().is_empty());
    // A manifest that asks for skills later is answered from then on.
    let asked = app(&engine, CHAT, Some(false));
    assert_eq!(asked.skills().list(None).await.unwrap().len(), 2);
    assert_eq!(plain.skills().list(None).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_put_skill_is_off_until_the_person_approves_it() {
    let engine = stocked().await;
    let chat = app(&engine, CHAT, Some(true));
    let shell = engine.client().skills();
    let text = "1. List the decisions.\n2. List the actions.";
    let put = shell.put("tidy-notes", "  Tidy meeting\nnotes. ", text, None);
    let kept = put.await.unwrap();
    assert_eq!(kept.skill.state, SkillState::Proposed);
    assert_eq!(kept.skill.root, SkillRoot::Personal);
    assert_eq!(kept.skill.description, "Tidy meeting notes.");
    let stored =
        format!("---\nname: tidy-notes\ndescription: 'Tidy meeting notes.'\n---\n{text}\n");
    assert_eq!(kept.document, stored);
    assert_eq!(kept.skill.proposed_by, None);

    // Proposed, it exists for no app.
    assert_eq!(chat.skills().list(None).await.unwrap().len(), 2);
    assert_eq!(
        code(chat.skills().get("tidy-notes", None).await),
        ErrorCode::NotFound
    );
    let read = shell.get("tidy-notes", None).await.unwrap();
    assert_eq!(read, kept);

    // It is approved, never switched on, and only with the person's token.
    let on = shell.enable("tidy-notes", None, true).await;
    assert_eq!(code(on), ErrorCode::BadRequest);
    let missing = ErrorCode::MissingUserAction;
    assert_eq!(code(shell.approve("tidy-notes", None).await), missing);
    assert_eq!(
        code(shell.approve("tidy-notes", Some("forged")).await),
        missing
    );
    let for_app = engine.skills().user_action(Some(CHAT));
    assert_eq!(
        code(shell.approve("tidy-notes", Some(&for_app)).await),
        missing
    );
    let state =
        |all: Vec<skills::Skill>| all.iter().find(|s| s.name == "tidy-notes").map(|s| s.state);
    assert_eq!(
        state(shell.list(None).await.unwrap()),
        Some(SkillState::Proposed)
    );

    let token = engine.skills().user_action(None);
    let approved = shell.approve("tidy-notes", Some(&token)).await.unwrap();
    assert_eq!(approved.skill.state, SkillState::On);
    assert_eq!(approved.skill.hash, kept.skill.hash);
    // The token is spent.
    assert_eq!(
        code(shell.approve("tidy-notes", Some(&token)).await),
        missing
    );
    let listed = chat.skills().list(None).await.unwrap();
    assert_eq!(listed.last().map(|s| s.name.as_str()), Some("tidy-notes"));
    assert_eq!(
        chat.skills()
            .get("tidy-notes", None)
            .await
            .unwrap()
            .document,
        stored
    );

    // Switched off it is gone for apps again; pinned it says so.
    shell.enable("tidy-notes", None, false).await.unwrap();
    assert_eq!(chat.skills().list(None).await.unwrap().len(), 2);
    // Approving it again changes nothing: it stays off.
    let token = engine.skills().user_action(None);
    let again = shell.approve("tidy-notes", Some(&token)).await.unwrap();
    assert_eq!(again.skill.state, SkillState::Off);
    shell
        .enable("tidy-notes", Some(SkillRoot::Personal), true)
        .await
        .unwrap();
    let pinned = shell.pin("tidy-notes", None, true).await.unwrap();
    assert!(pinned.skill.pinned);
    assert!(chat.skills().list(None).await.unwrap()[2].pinned);

    // Only a personal skill is removed.
    shell.remove("tidy-notes").await.unwrap();
    assert_eq!(code(shell.remove("tidy-notes").await), ErrorCode::NotFound);
    assert_eq!(code(shell.remove("plan-a-trip").await), ErrorCode::NotFound);
    assert_eq!(chat.skills().list(None).await.unwrap().len(), 2);
    assert_eq!(shell.list(None).await.unwrap().len(), 4);
    // The name is free again.
    shell
        .put("tidy-notes", "Again.", "Steps.", None)
        .await
        .unwrap();
}

#[tokio::test]
async fn only_the_window_changes_a_kept_skill() {
    let engine = stocked().await;
    let chat = app(&engine, CHAT, Some(true));
    let shell = engine.client().skills();
    shell
        .put("tidy-notes", "Tidy.", "Steps.", None)
        .await
        .unwrap();
    let before = shell.list(None).await.unwrap();
    let own = chat.skills();
    let denied = ErrorCode::CapabilityDenied;
    let token = engine.skills().user_action(None);
    assert_eq!(code(own.approve("tidy-notes", Some(&token)).await), denied);
    assert_eq!(code(own.enable("cite-sources", None, false).await), denied);
    assert_eq!(code(own.pin("cite-sources", None, true).await), denied);
    assert_eq!(code(own.remove("tidy-notes").await), denied);
    assert_eq!(shell.list(None).await.unwrap(), before);
    // The app's refused call did not spend the person's token.
    shell.approve("tidy-notes", Some(&token)).await.unwrap();
}

#[tokio::test]
async fn an_app_proposes_only_with_the_person_and_its_manifest() {
    let engine = stocked().await;
    let (chat, notes) = (
        app(&engine, CHAT, Some(true)),
        app(&engine, NOTES, Some(false)),
    );
    let shell = engine.client().skills();
    let put = |app: &AppClient, name: &str, token: Option<String>| {
        let skills = app.skills();
        let name = name.to_string();
        async move {
            skills
                .put(&name, "What it does.", "Steps.", token.as_deref())
                .await
        }
    };
    // The manifest must allow it, and the person must have acted, in
    // this app.
    let token = engine.skills().user_action(Some(NOTES));
    let refused = put(&notes, "weekly", Some(token.clone())).await;
    assert_eq!(code(refused), ErrorCode::CapabilityDenied);
    let missing = ErrorCode::MissingUserAction;
    assert_eq!(code(put(&chat, "weekly", None).await), missing);
    assert_eq!(code(put(&chat, "weekly", Some(token)).await), missing);
    let for_shell = engine.skills().user_action(None);
    assert_eq!(code(put(&chat, "weekly", Some(for_shell)).await), missing);
    assert_eq!(shell.list(None).await.unwrap().len(), 4);

    let mint = || Some(engine.skills().user_action(Some(CHAT)));
    let kept = put(&chat, "weekly", mint()).await.unwrap();
    assert_eq!(kept.skill.state, SkillState::Proposed);
    // The window is told who proposed it; the app is told nothing new.
    assert_eq!(kept.skill.proposed_by, None);
    let seen = shell.get("weekly", None).await.unwrap();
    assert_eq!(seen.skill.proposed_by, Some(CHAT.into()));
    assert_eq!(chat.skills().list(None).await.unwrap().len(), 2);

    // A name any kept skill has is taken: a proposal waiting, a skill
    // that is off, another app's own.
    for taken in ["weekly", "old-style", "notes-only", "plan-a-trip"] {
        let again = put(&chat, taken, mint()).await;
        assert_eq!(code(again), ErrorCode::SkillExists, "{taken}");
    }
    assert_eq!(
        code(shell.put("notes-only", "What.", "Steps.", None).await),
        ErrorCode::SkillExists
    );
    assert_eq!(notes.skills().list(None).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_put_is_held_to_the_format() {
    let engine = TestEngine::new();
    let shell = engine.client().skills();
    let long = "x".repeat(skills::MAX_TEXT_BYTES + 1);
    let wide = "d".repeat(skills::MAX_DESCRIPTION_CHARS + 1);
    let name = "n".repeat(skills::MAX_NAME_CHARS + 1);
    for (name, description, text) in [
        ("Tidy-Notes", "What.", "Steps."),
        ("tidy--notes", "What.", "Steps."),
        ("-tidy", "What.", "Steps."),
        (name.as_str(), "What.", "Steps."),
        ("personal", "What.", "Steps."),
        ("", "What.", "Steps."),
        ("tidy", "", "Steps."),
        ("tidy", " \n ", "Steps."),
        ("tidy", wide.as_str(), "Steps."),
        ("tidy", "What.", ""),
        ("tidy", "What.", long.as_str()),
        // Characters that do not show hide text from the person.
        ("tidy", "What\u{200b}.", "Steps."),
        ("tidy", "What.", "Steps.\u{202e}"),
    ] {
        let refused = shell.put(name, description, text, None).await;
        assert_eq!(
            code(refused),
            ErrorCode::InvalidSkill,
            "{name:?} {description:?}"
        );
    }
    assert!(shell.list(None).await.unwrap().is_empty());
    let Err(ClientError::Engine(error)) = shell.put("Tidy-Notes", "What.", "Steps.", None).await
    else {
        panic!("an upper-case name was kept");
    };
    let message = "the name must be lowercase. Use a to z, digits and hyphens.";
    assert_eq!(error.message, message);
    // The limits themselves pass.
    let (most, widest) = (&long[1..], &wide[1..]);
    shell.put(&name[1..], widest, most, None).await.unwrap();
}

/// A proposal whose name another skill took since is not approved: on,
/// it would win over that skill in every app.
#[tokio::test]
async fn a_proposal_whose_name_was_taken_since_is_not_approved() {
    let engine = TestEngine::new();
    let shell = engine.client().skills();
    shell.put("weekly", "What.", "Steps.", None).await.unwrap();
    engine
        .skills()
        .add(SkillRoot::Bundled, None, "weekly", &document("weekly"));
    let token = engine.skills().user_action(None);
    let refused = shell.approve("weekly", Some(&token)).await;
    assert_eq!(code(refused), ErrorCode::SkillExists);
    let token = engine.skills().user_action(None);
    let none = shell.approve("plan-a-trip", Some(&token)).await;
    assert_eq!(code(none), ErrorCode::NotFound);
    // With no root named, the personal skill is the one that answers.
    let kept = shell.get("weekly", None).await.unwrap();
    assert_eq!(kept.skill.state, SkillState::Proposed);
    shell.remove("weekly").await.unwrap();
    let left = shell.get("weekly", None).await.unwrap();
    assert_eq!(
        (left.skill.root, left.skill.state),
        (SkillRoot::Bundled, SkillState::On)
    );
}

/// The window's client hears every change, folded by root and name.
#[tokio::test]
async fn the_window_hears_each_change() {
    let engine = TestEngine::new();
    let client = engine.client();
    let shell = client.skills();
    let mut changes = shell.changes();
    client.status().await.unwrap();
    let key = (SkillRoot::Personal, "weekly".to_string());
    let mut next = async |want: SkillState| loop {
        let state = changes.borrow_and_update().get(&key).map(|s| s.state);
        if state == Some(want) {
            return;
        }
        changes.changed().await.unwrap();
    };
    shell.put("weekly", "What.", "Steps.", None).await.unwrap();
    next(SkillState::Proposed).await;
    let token = engine.skills().user_action(None);
    shell.approve("weekly", Some(&token)).await.unwrap();
    next(SkillState::On).await;
    shell.enable("weekly", None, false).await.unwrap();
    next(SkillState::Off).await;
    shell.remove("weekly").await.unwrap();
    next(SkillState::Removed).await;
}

#[test]
fn the_limits_are_the_harnesss() {
    use isonomic_proto::agents::schema::skills::MAX_NAME_CHARS;
    assert_eq!(skills::MAX_NAME_CHARS, MAX_NAME_CHARS);
}
