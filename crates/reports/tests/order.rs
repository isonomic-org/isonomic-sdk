// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What scrubbing keeps of a report's shape: field order, counts, and
//! every field when two names scrub to the same one. Header lists and
//! name-value pairs lose their secret values.

use isonomic_reports::{Build, Component, Kind, Report, System};
use serde_json::{json, Value};

fn write(report: &Report) -> Value {
    report
        .document(
            &Build::default(),
            &System::default(),
            Some("/Users/omar"),
            1,
        )
        .to_value()
}

fn with_extra(extra: Value) -> Report {
    let mut report = Report::new(Kind::Panic, Component::Window, "x");
    if let Value::Object(map) = extra {
        report.extra = map;
    }
    report
}

/// The names of an object's fields in `text` (compact JSON), in the order
/// written, where `text` holds no other `"name":`.
fn names_in(text: &str, names: &[&str]) -> Vec<String> {
    let mut found: Vec<(usize, String)> = names
        .iter()
        .filter_map(|n| {
            text.find(&format!("\"{n}\":"))
                .map(|at| (at, n.to_string()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, n)| n).collect()
}

/// In every build, whatever map type `serde_json` uses: `format` first,
/// `id` after `tab`, then the service or model, then `extra` in its own
/// order; the objects the report builds in their documented order.
#[test]
fn fields_keep_their_order() {
    let service = Component::Service {
        name: "database".into(),
        version: "18.4".into(),
        restarts: 1,
        last_exit: None,
    };
    let mut report = Report::new(Kind::ServiceFailed, service, "x");
    report.extra.insert("zeta".into(), json!(1));
    report.extra.insert("format".into(), json!(9));
    report.extra.insert("alpha".into(), json!(2));
    let doc = report.document(
        &Build::default(),
        &System::default(),
        Some("/Users/omar"),
        1,
    );
    let text = doc.to_string();
    assert!(text.starts_with("{\"format\":1,\"kind\":"), "{text}");
    let names: Vec<&str> = doc.fields().map(|(name, _)| name).collect();
    let extra: Vec<&str> = report
        .extra
        .keys()
        .map(String::as_str)
        .filter(|n| *n != "format")
        .collect();
    let mut want = vec![
        "format",
        "kind",
        "component",
        "product",
        "system",
        "when",
        "message",
        "backtrace",
        "log_tail",
        "tab",
        "id",
        "service",
    ];
    want.extend(extra);
    assert_eq!(names, want);
    // Top-level names follow a comma; nested `id`s follow a brace.
    let mut from = 0;
    for name in &want[1..] {
        let at = text[from..].find(&format!(",\"{name}\":"));
        from += at.unwrap_or_else(|| panic!("{name} after {from} in {text}")) + 1;
    }
    let at = |name: &str| text.find(&format!("\"{name}\":")).unwrap();
    let product = &text[at("product")..at("system")];
    let inner = ["version", "build", "arch", "pins", "sdk", "chat", "engine"];
    assert_eq!(names_in(product, &inner), inner, "{product}");
    let system = &text[at("system")..at("when")];
    let inner = ["macos", "profile", "memory_gb", "capsule_format"];
    assert_eq!(names_in(system, &inner), inner, "{system}");
    let service = &text[at("service")..];
    let inner = ["name", "version", "restarts", "last_exit"];
    assert_eq!(names_in(service, &inner), inner, "{service}");
    assert!(text[at("when")..].starts_with("\"when\":{\"unix_secs\":1,\"uptime_secs\":0}"));
    assert!(text[at("component")..].starts_with("\"component\":{\"id\":"));
    // The indented text and any serializer write the same order.
    assert_eq!(serde_json::to_string(&doc).unwrap(), text);
    let pretty = doc.to_pretty();
    assert!(
        pretty.starts_with("{\n  \"format\": 1,\n  \"kind\": "),
        "{pretty}"
    );
    let value: Value = serde_json::from_str(&pretty).unwrap();
    assert_eq!(value, doc.to_value());
}

/// A field `extra` sets again keeps the report's place for it.
#[test]
fn extra_replaces_a_field_in_its_place() {
    let mut report = with_extra(json!({ "kind": "custom", "tab": "x" }));
    report.extra.insert("later".into(), json!(1));
    let doc = report.document(&Build::default(), &System::default(), None, 1);
    let names: Vec<&str> = doc.fields().map(|(name, _)| name).collect();
    assert_eq!(&names[..3], ["format", "kind", "component"]);
    assert_eq!(names.last(), Some(&"later"));
    assert_eq!(doc.get("kind"), Some(&json!("custom")));
    assert_eq!(doc.get("tab"), Some(&json!("x")));
}

#[test]
fn token_counts_stay() {
    let doc = write(&with_extra(json!({
        "usage": { "prompt_tokens": 12, "max_tokens": 4096, "completion_tokens": "40" },
        "n_tokens": 512,
        "tokens": 7,
        "access_token": 123456,
        "max_tokens_secret": "abc",
    })));
    assert_eq!(doc["usage"]["prompt_tokens"], 12);
    assert_eq!(doc["usage"]["max_tokens"], 4096);
    assert_eq!(doc["usage"]["completion_tokens"], "40");
    assert_eq!(doc["n_tokens"], 512);
    assert_eq!(doc["tokens"], 7);
    assert_eq!(doc["access_token"], "[key removed]");
    assert_eq!(doc["max_tokens_secret"], "[key removed]");
}

#[test]
fn header_lists_and_name_value_pairs_lose_secret_values() {
    let doc = write(&with_extra(json!({
        "headers": [["Cookie", "sid=1"], ["Accept", "text/plain"], ["Authorization", "Basic abc"]],
        "fields": [
            { "name": "password", "value": "hunter2" },
            { "key": "api_key", "value": "k-1" },
            { "name": "colour", "value": "blue" },
        ],
    })));
    let want = json!([
        ["Cookie", "[key removed]"],
        ["Accept", "text/plain"],
        ["Authorization", "[key removed]"]
    ]);
    assert_eq!(doc["headers"], want);
    assert_eq!(doc["fields"][0]["value"], "[key removed]");
    assert_eq!(doc["fields"][1]["value"], "[key removed]");
    assert_eq!(doc["fields"][2]["value"], "blue");
    assert!(!doc.to_string().contains("hunter2"));
}

#[test]
fn names_that_scrub_alike_are_all_kept() {
    let doc = write(&with_extra(json!({
        "user": { "tok-a1": 1, "tok-b2": 2, "tok-c3": 3 },
    })));
    let user = doc["user"].as_object().unwrap();
    assert_eq!(user.len(), 3, "{user:?}");
    let mut values: Vec<i64> = user.values().map(|v| v.as_i64().unwrap()).collect();
    values.sort_unstable();
    assert_eq!(values, [1, 2, 3]);
    assert!(user.contains_key("[key removed]") && user.contains_key("[key removed] 2"));
}

#[test]
fn object_names_are_judged_as_written_and_scrub_the_same_again() {
    let doc = write(&with_extra(json!({
        "a@b.co": 1,
        "x session=1": 2,
        "[email removed]": 3,
        "headers": [["a@b.co", "kept"]],
        "pair": { "name": "a@b.co", "value": "kept" },
    })));
    // Which of the two comes first depends on the map's order.
    let mut both = [&doc["[email removed]"], &doc["[email removed] 2"]].map(|v| v.as_i64());
    both.sort_unstable();
    assert_eq!(both, [Some(1), Some(3)], "{doc}");
    assert_eq!(doc["x session=[key removed]"], 2, "{doc}");
    assert_eq!(doc["headers"][0][1], "kept");
    assert_eq!(doc["pair"]["value"], "kept");
    // Again, keeping the report's own id and format as `document` does.
    let mut again = doc.as_object().unwrap().clone();
    isonomic_reports::scrub::object(&mut again, Some("/Users/omar"), &["format", "id"]);
    assert_eq!(Value::Object(again), doc);
}
