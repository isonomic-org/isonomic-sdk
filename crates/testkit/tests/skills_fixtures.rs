// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The skills fixtures against the writer the engine uses: every
//! `SKILL.md` a fixture shows as the answer to a `skills.put` is, byte
//! for byte, what the harness writes for that put, and an app is never
//! told who proposed a skill.

use std::collections::HashMap;

use harness_skills::save::Draft;
use isonomic_proto::agents::schema::Value;
use isonomic_proto::{Call, ClientMessage, Outcome, Reply, ServerMessage};

const FIXTURES: &str = include_str!("../../proto/fixtures/v0/skills.jsonl");

/// What the harness writes for a put's three fields.
fn written(name: &str, description: &str, text: &str) -> String {
    let input = Value::object([
        ("name", Value::from(name)),
        ("description", Value::from(description)),
        ("text", Value::from(text)),
    ]);
    let draft = Draft::read(&input).expect("a put the fixtures show as kept is valid");
    draft.document()
}

#[test]
fn the_fixtures_hold_what_the_engine_writes() {
    let mut asked = HashMap::new();
    let mut documents = HashMap::new();
    let (mut puts, mut shown) = (0, 0);
    for line in FIXTURES.lines() {
        if let Ok(ClientMessage::Request { id, token, call }) = serde_json::from_str(line) {
            asked.insert(id, (token.is_some(), call));
            continue;
        }
        let Ok(ServerMessage::Response { id, outcome }) = serde_json::from_str(line) else {
            continue;
        };
        let (from_app, call) = &asked[&id];
        let Outcome::Result(reply) = outcome else {
            continue;
        };
        match (&reply, call) {
            (Reply::Skill(kept), Call::SkillsPut(put)) => {
                let document = written(&put.name, &put.description, &put.text);
                assert_eq!(kept.document, document, "response {id}");
                documents.insert(put.name.clone(), document);
                puts += 1;
            }
            // A skill a put fixture kept reads back the same everywhere.
            (Reply::Skill(kept), _) => {
                if let Some(document) = documents.get(&kept.skill.name) {
                    assert_eq!(&kept.document, document, "response {id}");
                    shown += 1;
                }
            }
            _ => {}
        }
        let told = match &reply {
            Reply::Skill(kept) => vec![kept.skill.clone()],
            Reply::Skills(all) => all.clone(),
            _ => vec![],
        };
        if *from_app {
            let named = told.iter().any(|s| s.proposed_by.is_some());
            assert!(!named, "response {id} tells an app who proposed a skill");
        }
    }
    assert!(puts >= 2 && shown >= 2, "{puts} puts, {shown} shown");
}

/// A description with an apostrophe is the case the writer quotes.
#[test]
fn an_apostrophe_is_doubled_as_the_fixtures_show() {
    let document = written("weekly-summary", "The week's notes.", "Steps.");
    assert!(
        document.contains("description: 'The week''s notes.'"),
        "{document}"
    );
    assert!(FIXTURES.contains("week''s"));
}
