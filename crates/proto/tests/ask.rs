// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Ask widgets as the SDK carries them: harness-core's specs, re-exported,
//! and the answers an app returns with `tools.result`.

use isonomic_proto::agents::ask::{ask_spec, ask_tool_spec, validate, validate_answer, ASK_SPECS};
use isonomic_proto::agents::schema::{Concurrency, ToolKind, Value};
use isonomic_proto::agents::{ClientToolResult, SchemaVersion};
use isonomic_proto::{Call, ClientMessage};

const ASKS: [&str; 6] = [
    "ask_form",
    "ask_decisions",
    "ask_time_slot",
    "ask_period",
    "ask_amount",
    "ask_review",
];

fn value(json: &str) -> Value {
    serde_json::from_str(json).unwrap()
}

#[test]
fn the_sdk_lists_exactly_the_asks_of_the_pinned_harness() {
    let names: Vec<&str> = ASK_SPECS.iter().map(|s| s.name).collect();
    assert_eq!(names, ASKS);
    for spec in ASK_SPECS {
        assert_eq!(ask_spec(spec.name), Some(spec));
        // Every ask came in at revision 1; later revisions only add.
        assert!(spec.since_revision <= SchemaVersion::CURRENT.revision);
        // What an app registers: a client tool, serial, with no effects.
        let tool = ask_tool_spec(spec);
        assert_eq!(tool.kind, ToolKind::Client);
        assert_eq!(tool.concurrency, Concurrency::Serial);
        assert!(tool.effects.is_empty() && tool.scope.is_none());
        assert_eq!(tool.input_schema, spec.schema_value());
    }
    // `ask_user` is an engine tool, not an ask widget.
    assert!(ask_spec("ask_user").is_none());
}

#[test]
fn a_call_is_checked_with_the_engines_rules() {
    let slot = r#"{"label":"Start","first_hour":9,"last_hour":17,"step_minutes":30,
        "length_minutes":60,"booked_minutes":[570]}"#;
    assert_eq!(validate("ask_time_slot", &value(slot)), Ok(()));
    let empty = value(r#"{"title":"Book the table","fields":[]}"#);
    let refused = validate("ask_form", &empty).unwrap_err();
    assert_eq!(refused.reason, "ask_form: fields needs at least 1 items");
    assert!(validate("ask_map", &empty).is_err());
}

/// The three typed asks take the typed answer or `text`, the plain card's
/// answer: never neither and never both.
#[test]
fn a_typed_ask_is_answered_typed_or_in_text() {
    let typed = [
        ("ask_time_slot", r#"{"start_minutes":570}"#),
        ("ask_period", r#"{"start":"2026-12-01","end":"2026-12-05"}"#),
        ("ask_amount", r#"{"value":12.5}"#),
    ];
    for (name, values) in typed {
        let answered = |values: &str| {
            let json = format!(r#"{{"answered":true,"values":{values}}}"#);
            validate_answer(name, &value(&json))
        };
        assert_eq!(answered(values), Ok(()), "{name}");
        assert_eq!(answered(r#"{"text":"Any time"}"#), Ok(()), "{name}");
        assert!(answered("{}").is_err(), "{name} with neither");
        let both = values.replacen('{', r#"{"text":"Any time","#, 1);
        assert!(answered(&both).is_err(), "{name} with both");
    }
    for reason in ["skipped", "moved_on"] {
        let json = format!(r#"{{"answered":false,"reason":"{reason}"}}"#);
        assert_eq!(validate_answer("ask_form", &value(&json)), Ok(()));
    }
    let unsaid = value(r#"{"answered":false}"#);
    assert!(validate_answer("ask_form", &unsaid).is_err());
}

/// Every ask answer in the fixtures is one the specs accept.
#[test]
fn the_fixture_answers_are_valid() {
    // Every agents fixture file: `agents.jsonl`, `agents-2.jsonl` and on.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/v0");
    let fixtures: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name == "agents.jsonl" || name.starts_with("agents-") && name.ends_with(".jsonl")
        })
        .map(|path| std::fs::read_to_string(path).unwrap())
        .collect();
    assert!(fixtures.len() >= 2, "the agents fixture files");
    let mut seen = 0;
    let lines = fixtures.iter().flat_map(|f| f.lines());
    for line in lines.filter(|l| l.contains("answered")) {
        let Ok(ClientMessage::Request { call, .. }) = serde_json::from_str(line) else {
            continue;
        };
        let Call::ToolsResult(ClientToolResult { content, .. }) = call else {
            panic!("an answer outside tools.result: {line}");
        };
        let text = serde_json::to_value(&content[0]).unwrap();
        let answer = value(text["text"].as_str().unwrap());
        assert_eq!(validate_answer("ask_period", &answer), Ok(()), "{line}");
        seen += 1;
    }
    assert_eq!(seen, 5);
}
