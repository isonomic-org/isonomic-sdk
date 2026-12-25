// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The catalogue's facts decode from an older engine, which sends none,
//! and from a newer one, whose words this build does not know.

use isonomic_proto::models::{CatalogueEntry, Commercial, LogoPermission, Maker};
use serde_json::Value;

/// The first catalogue entry of the frozen fixture response with this id.
fn entry(file: &str, id: u64) -> Value {
    file.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|value| value["type"] == "response" && value["id"] == id)
        .unwrap_or_else(|| panic!("no fixture response {id}"))["result"]["catalogue"][0]
        .clone()
}

#[test]
fn an_older_engines_entry_decodes_with_no_facts() {
    let older = entry(include_str!("../fixtures/v0/models.jsonl"), 160);
    let entry: CatalogueEntry = serde_json::from_value(older).unwrap();
    assert_eq!(entry.detail.info.id, "chat-small");
    assert!(entry.kind.is_none() && entry.jobs.is_empty() && entry.maker.is_none());
    assert!(entry.links.is_empty() && entry.licence_terms.is_none());
    assert!(entry.languages.is_empty() && entry.released.is_none());
}

#[test]
fn a_newer_engines_words_still_decode() {
    let mut newer = entry(include_str!("../fixtures/v0/models-2.jsonl"), 850);
    newer["kind"] = "smell".into();
    newer["jobs"] = serde_json::json!(["text-to-smell"]);
    newer["links"][0]["type"] = "hologram".into();
    newer["licence_terms"]["commercial"] = "on_tuesdays".into();
    newer["licence_terms"]["new_field"] = true.into();
    let entry: CatalogueEntry = serde_json::from_value(newer).unwrap();
    assert_eq!(entry.kind.as_deref(), Some("smell"));
    assert_eq!(entry.jobs, ["text-to-smell"]);
    assert_eq!(entry.links[0].link_type, "hologram");
    let terms = entry.licence_terms.unwrap();
    assert_eq!(terms.commercial, Commercial::Unrecognized);
}

#[test]
fn a_logo_shows_only_when_granted_or_open() {
    let mut maker: Maker = serde_json::from_value(serde_json::json!({
        "id": "lab", "name": "Lab", "logo": {"permission": "granted"}
    }))
    .unwrap();
    assert!(maker.shows_logo());
    for (word, shows) in [
        ("open_terms", true),
        ("not_asked", false),
        ("refused", false),
        ("asked_nicely", false),
    ] {
        let permission: LogoPermission = serde_json::from_value(word.into()).unwrap();
        maker.logo.as_mut().unwrap().permission = permission;
        assert_eq!(maker.shows_logo(), shows, "{word}");
    }
    maker.logo = None;
    assert!(!maker.shows_logo(), "no logo draws the letter");
}
