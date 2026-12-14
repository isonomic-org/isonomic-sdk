// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The components rules: the text on `sessions.create`, the catalog, the
//! caps on what is always offered, and the per-turn limits.

use isonomic_proto::agents::components::{
    self, catalog, check, entry, lane, offered, rules, tools_rules, within_caps, Admit,
    CatalogError, Lane, Place, TurnLimits, ASK_IN_WORDS, ASK_LIMIT, ENTRIES, MAX_ASKS_PER_TURN,
    MAX_ASK_TOOLS, MAX_COMPONENTS_BYTES, MAX_SHOWS_PER_TURN, RULES, SHOW_LIMIT,
};
use isonomic_proto::agents::display::{Tier, DISPLAY_SPECS, SMALLEST_MODEL};
use isonomic_proto::agents::schema::Profile;
use isonomic_proto::agents::{ask::ASK_SPECS, CreateSession};
use isonomic_proto::{Call, ErrorCode};

#[test]
fn the_caps_are_five_shows_and_four_asks_and_the_limits_three_shows_and_two_asks_a_turn() {
    assert_eq!(MAX_ASK_TOOLS, 4);
    assert_eq!(components::MAX_SHOW_TOOLS, 5);
    assert_eq!(MAX_SHOWS_PER_TURN, 3);
    assert_eq!(MAX_ASKS_PER_TURN, 2);
    assert_eq!(MAX_COMPONENTS_BYTES, 4096);
    assert_eq!(SHOW_LIMIT, "display.limit");
}

#[test]
fn every_spec_has_an_entry_and_every_entry_a_tool() {
    for spec in DISPLAY_SPECS.iter().filter(|s| s.tier == Tier::Core) {
        assert_eq!(entry(spec.name).map(|e| e.lane), Some(Lane::Show));
    }
    for spec in ASK_SPECS.iter().filter(|s| s.tier == Tier::Core) {
        assert_eq!(entry(spec.name).map(|e| e.lane), Some(Lane::Ask));
    }
    // The found tier has no entry, but its lane is known.
    for name in ["show_cards", "show_recommendation", "ask_review"] {
        assert_eq!(entry(name), None);
        assert!(lane(name).is_some(), "{name}");
    }
    assert_eq!(entry("ask_user").map(|e| e.lane), Some(Lane::Ask));
    for e in ENTRIES {
        assert_eq!(lane(e.name), Some(e.lane), "{}", e.name);
        assert!(!e.use_when.is_empty() && !e.avoid_when.is_empty());
        if let Some(count) = e.count {
            assert!(count.max.is_none_or(|max| max >= count.min), "{}", e.name);
        }
    }
    let core = DISPLAY_SPECS
        .iter()
        .filter(|s| s.tier == Tier::Core)
        .count()
        + ASK_SPECS.iter().filter(|s| s.tier == Tier::Core).count();
    assert_eq!(ENTRIES.len(), core + 1);
    assert_eq!(lane("read_file"), None);
}

#[test]
fn the_countable_bounds_are_the_documented_ones() {
    let bound = |name: &str| {
        let c = entry(name).and_then(|e| e.count).unwrap();
        (c.min, c.max)
    };
    assert_eq!(bound("show_table"), (3, None));
    assert_eq!(bound("show_metrics"), (2, Some(6)));
    assert_eq!(bound("ask_user"), (2, Some(4)));
    assert_eq!(bound("ask_form"), (2, Some(6)));
    let table = entry("show_table").unwrap().count.unwrap();
    assert!(!table.holds(2) && table.holds(3) && table.holds(40));
}

#[test]
fn rules_one_to_three_and_seven_go_in_the_catalog_and_four_to_six_with_the_tools() {
    let numbers = |place| rules(place).map(|r| r.number).collect::<Vec<_>>();
    assert_eq!(numbers(Place::Catalog), [1, 2, 3, 7]);
    assert_eq!(numbers(Place::Tools), [4, 5, 6]);
    let numbered: Vec<u8> = RULES.iter().map(|r| r.number).collect();
    assert_eq!(numbered, [1, 2, 3, 4, 5, 6, 7]);
    assert!(tools_rules().contains("Never ask for permission"));
    assert!(!tools_rules().contains("Answer in words"));
}

#[test]
fn the_catalog_holds_the_rules_then_one_line_per_component_and_fits() {
    let every: Vec<&str> = ENTRIES.iter().map(|e| e.name).collect();
    let text = catalog(&every).unwrap();
    assert!(text.len() <= MAX_COMPONENTS_BYTES, "{} bytes", text.len());
    check(&text).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "Components");
    assert_eq!(lines.len(), 1 + 4 + ENTRIES.len());
    assert!(lines[1].contains("Answer in words"));
    assert!(lines[5].starts_with("- show_table: use for comparing 3 or more items"));
    // Rules 4 to 6 live in the tools section, never in the catalog.
    assert!(!text.contains("Never ask for permission"));

    let table = catalog(&["show_table"]).unwrap();
    assert_eq!(table.lines().count(), 6);
    assert_eq!(
        catalog(&["show_table", "show_map"]),
        Err(CatalogError::Unknown("show_map".into()))
    );
}

#[test]
fn the_fixture_text_is_what_the_catalog_builds() {
    let fixtures = include_str!("../fixtures/v0/agents-2.jsonl");
    let line = fixtures.lines().find(|l| l.contains(r#""id":232,"token""#));
    let message: serde_json::Value = serde_json::from_str(line.unwrap()).unwrap();
    let sent = message["params"]["components"].as_str().unwrap();
    let full = catalog(&["show_table"]).unwrap();
    // The fixture keeps rule 1 alone, to stay short.
    let built: Vec<&str> = full
        .lines()
        .enumerate()
        .filter(|(i, _)| !(2..5).contains(i))
        .map(|(_, line)| line)
        .collect();
    assert_eq!(sent, format!("{}\n", built.join("\n")));
}

#[test]
fn text_over_the_limit_is_refused_as_the_preset_is() {
    let most = "a".repeat(MAX_COMPONENTS_BYTES);
    assert!(check(&most).is_ok());
    let over = check(&format!("{most}a")).unwrap_err();
    assert_eq!(over.code, ErrorCode::InvalidPreset);
    assert_eq!(over.message, "components: too long");
    // Bytes, not characters.
    let wide = "é".repeat(MAX_COMPONENTS_BYTES / 2 + 1);
    assert!(check(&wide).is_err());
}

#[test]
fn the_text_is_offered_only_where_display_tools_are() {
    let text = Some("Components\n");
    assert_eq!(offered(text, Some(&Profile::Standard), "chat-small"), text);
    assert_eq!(offered(text, Some(&Profile::Low), "chat-small"), None);
    assert_eq!(offered(text, None, "chat-small"), None);
    assert_eq!(offered(text, Some(&Profile::High), SMALLEST_MODEL), None);
    assert_eq!(offered(None, Some(&Profile::High), "chat-small"), None);
}

#[test]
fn the_always_offered_set_keeps_within_the_caps() {
    let core = |tier: Tier| tier == Tier::Core;
    let shows: Vec<&str> = (DISPLAY_SPECS.iter().filter(|s| core(s.tier)))
        .map(|s| s.name)
        .collect();
    let asks: Vec<&str> = (ASK_SPECS.iter().filter(|s| core(s.tier)))
        .map(|s| s.name)
        .collect();
    // Every ask widget is known, but at most four are always offered.
    assert_eq!(asks.len(), MAX_ASK_TOOLS + 1);
    assert!(within_caps(&shows, &asks).is_err());
    assert_eq!(within_caps(&shows, &asks[..MAX_ASK_TOOLS]), Ok(()));
    assert!(within_caps(&["show_table", "show_table"], &[]).is_err());
    assert!(within_caps(&["ask_form"], &[]).is_err());
    // ask_user is an engine tool, never an always-offered ask widget.
    assert!(within_caps(&[], &["ask_user"]).is_err());
    let many = ["show_table"; 6];
    assert!(within_caps(&many, &[]).is_err());
    // A widget of the found tier is never always offered.
    let found = within_caps(&["show_cards"], &[]).unwrap_err();
    assert_eq!(
        found,
        "show_cards is found with find_widget, never always offered"
    );
    assert!(within_caps(&[], &["ask_review"]).is_err());
}

#[test]
fn a_preset_may_not_use_the_components_section_id() {
    assert_eq!(components::SECTION_ID, "components");
    assert_eq!(components::check_sections(["persona", "tools"]), Ok(()));
    assert_eq!(components::check_sections([]), Ok(()));
    let err = components::check_sections(["persona", "components"]).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidPreset);
    assert_eq!(err.message, "prompt[1].id: components is reserved");
    // Only the exact id is reserved.
    assert_eq!(components::check_sections(["components-extra"]), Ok(()));
}

#[test]
fn a_fourth_show_and_a_third_ask_in_one_turn_are_refused() {
    let mut turn = TurnLimits::default();
    for _ in 0..MAX_SHOWS_PER_TURN {
        assert_eq!(turn.admit("show_table"), Admit::Yes);
    }
    assert_eq!(turn.admit("show_chart"), Admit::Refused(SHOW_LIMIT));
    // Asks are counted apart from shows, ask_user with the ask widgets.
    assert_eq!(turn.admit("ask_user"), Admit::Yes);
    assert_eq!(turn.admit("ask_form"), Admit::Yes);
    assert_eq!(turn.admit("ask_period"), Admit::Refused(ASK_LIMIT));
    // A refused call still counts: the model stays refused.
    assert_eq!(turn.admit("ask_user"), Admit::Refused(ASK_LIMIT));
    // Other tools are never limited here.
    assert_eq!(turn.admit("read_file"), Admit::Yes);
    // A new turn starts again.
    let mut next = TurnLimits::default();
    assert_eq!(next.admit("show_chart"), Admit::Yes);
    assert_eq!(ASK_IN_WORDS, "Ask in words instead.");
}

#[test]
fn components_ride_on_sessions_create_and_are_left_out_when_absent() {
    let mut create = CreateSession::new("chat");
    let bare = serde_json::to_string(&Call::SessionsCreate(create.clone())).unwrap();
    assert!(!bare.contains("components"), "{bare}");
    create.components = Some("Components\n".into());
    let call = Call::SessionsCreate(create.clone());
    let json = serde_json::to_string(&call).unwrap();
    assert!(json.contains(r#""components":"Components\n""#), "{json}");
    assert_eq!(serde_json::from_str::<Call>(&json).unwrap(), call);
    // An older engine's request decodes with none.
    let old = r#"{"method":"sessions.create","params":{"preset":"chat"}}"#;
    let Call::SessionsCreate(old) = serde_json::from_str(old).unwrap() else {
        panic!("not a create");
    };
    assert_eq!(old.components, None);
}
