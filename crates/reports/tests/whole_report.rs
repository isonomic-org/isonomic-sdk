// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The written document as a whole: what the person typed must not come
//! out through any text field, the document stays small whatever it is
//! given, and scrubbing a very long hostile line takes time in proportion
//! to its length.

use std::time::{Duration, Instant};

use isonomic_reports::backtrace::FRAMES;
use isonomic_reports::filter::LINE_LIMIT;
use isonomic_reports::scrub::{self, MESSAGE_LIMIT};
use isonomic_reports::{Build, Component, Kind, Report, System, LOG_LINES};
use proptest::prelude::*;
use serde_json::Value;

const HOME: &str = "/Users/ines";
const ID: &str = "isonomic:7Q4K-M2XD-9PLV";
const KEY: &str = "iso_tok_7f3a9c21b04e5d6f8a1b2c3d4e5f6a7b";

/// A text that holds a home path, a quoted value, the person's ID and a
/// key, as a file name or an error text might.
fn planted() -> String {
    format!("{HOME}/Models/mine.gguf said \"Lisbon in May\" for {ID} with {KEY}")
}

fn assert_clean(doc: &Value, field: &str) {
    let text = doc.to_string();
    for secret in ["ines", "Lisbon", "7Q4K", "7f3a9c21"] {
        assert!(
            !text.contains(secret),
            "{secret:?} came out of {field}: {text}"
        );
    }
}

fn write(report: &Report) -> Value {
    report.to_json(&Build::default(), &System::default(), Some(HOME), 1)
}

#[test]
fn nothing_planted_comes_out_of_any_text_field_of_the_document() {
    let plain = || Report::new(Kind::AppFailed, Component::Window, "it failed");
    let secret = planted();
    // One field at a time, so a clean field cannot hide a leaking one.
    let mut cases: Vec<(&str, Report)> = Vec::new();
    let mut report = plain();
    report.message = secret.clone();
    cases.push(("message", report));
    let mut report = plain();
    report.backtrace = vec![secret.clone()];
    cases.push(("backtrace", report));
    let mut report = plain();
    report.log_tail = vec![secret.clone()];
    cases.push(("log_tail", report));
    let mut report = plain();
    report.tab = Some(secret.clone());
    cases.push(("tab", report));
    let components = [
        (
            "app id",
            Component::App {
                id: secret.clone(),
                version: "1".into(),
            },
        ),
        (
            "app version",
            Component::App {
                id: "com.isonomic.chat".into(),
                version: secret.clone(),
            },
        ),
        (
            "service name",
            Component::Service {
                name: secret.clone(),
                version: "1".into(),
                restarts: 0,
                last_exit: None,
            },
        ),
        (
            "service version",
            Component::Service {
                name: "postgres".into(),
                version: secret.clone(),
                restarts: 0,
                last_exit: None,
            },
        ),
        (
            "service last exit",
            Component::Service {
                name: "postgres".into(),
                version: "1".into(),
                restarts: 0,
                last_exit: Some(secret.clone()),
            },
        ),
        (
            "model id",
            Component::ModelServer {
                model: secret.clone(),
                runtime: "runner".into(),
                version: "1".into(),
                restarts: 0,
                last_exit: None,
            },
        ),
        (
            "model runtime",
            Component::ModelServer {
                model: "chat-small".into(),
                runtime: secret.clone(),
                version: "1".into(),
                restarts: 0,
                last_exit: None,
            },
        ),
        (
            "model version",
            Component::ModelServer {
                model: "chat-small".into(),
                runtime: "runner".into(),
                version: secret.clone(),
                restarts: 0,
                last_exit: Some(secret.clone()),
            },
        ),
    ];
    for (field, component) in components {
        cases.push((field, Report::new(Kind::AppFailed, component, "it failed")));
    }
    assert_eq!(cases.len(), 12);
    for (field, report) in &cases {
        assert_clean(&write(report), field);
    }
    // What a report is made of in the ordinary case still reads as it did.
    let ordinary = Report::new(
        Kind::AppFailed,
        Component::ModelServer {
            model: "chat-large-7b-instruct-v0-3-q4_k_m".into(),
            runtime: "runner".into(),
            version: "0.4.1".into(),
            restarts: 2,
            last_exit: None,
        },
        "it failed",
    );
    let doc = write(&ordinary);
    assert_eq!(doc["model"]["id"], "chat-large-7b-instruct-v0-3-q4_k_m");
    assert_eq!(doc["component"]["id"], "engine/runner");
    assert_eq!(doc["component"]["version"], "0.4.1");
}

#[test]
fn a_report_given_far_too_much_is_written_within_its_limits() {
    let mut report = Report::new(Kind::AppFailed, Component::Window, "m".repeat(1 << 20));
    report.backtrace = (0..5_000).map(|n| format!("frame_{n}")).collect();
    report.log_tail = (0..5_000)
        .map(|n| format!("line {n} {}", "x".repeat(4_000)))
        .collect();
    let doc = write(&report);
    let message = doc["message"].as_str().unwrap();
    assert!(message.chars().count() <= MESSAGE_LIMIT + 1);
    let backtrace = doc["backtrace"].as_array().unwrap();
    assert_eq!(backtrace.len(), FRAMES);
    // The top of the stack is what says where it failed.
    assert_eq!(backtrace[0], "frame_0");
    let log = doc["log_tail"].as_array().unwrap();
    assert_eq!(log.len(), LOG_LINES);
    // The newest lines are the ones that say why.
    assert!(log[LOG_LINES - 1]
        .as_str()
        .unwrap()
        .starts_with("line 4999 "));
    for line in log {
        assert!(line.as_str().unwrap().chars().count() <= LINE_LIMIT + 1);
    }
    let size = doc.to_string().len();
    assert!(size < 64 * 1024, "the document is {size} bytes");
    // A report within the limits is written whole.
    let mut small = Report::new(Kind::AppFailed, Component::Window, "it failed");
    small.backtrace = vec!["main".into(); FRAMES];
    small.log_tail = vec!["ready".into(); LOG_LINES];
    let doc = write(&small);
    assert_eq!(doc["backtrace"].as_array().unwrap().len(), FRAMES);
    assert_eq!(doc["log_tail"].as_array().unwrap().len(), LOG_LINES);
}

/// Lines built to make a scrubber look back over what it has read: marks
/// that never pair, home paths end to end, ID prefixes with nothing
/// after, key characters without end, and all of them in turn.
fn hostile_lines(length: usize) -> Vec<(&'static str, String)> {
    let repeat = |unit: &str| unit.repeat(length / unit.len() + 1);
    vec![
        ("one kind of mark", repeat("\"a")),
        (
            "every kind of mark",
            repeat("\"a'b`c“d”e„f‘g’h«i»j‹k›l「m」"),
        ),
        ("home paths", repeat("/Users/ines/")),
        ("home path prefixes", repeat("/Users/ine")),
        ("id prefixes", repeat("isonomic:")),
        ("ids", repeat("did:iso:abc isonomic:x.y: ")),
        ("key characters", repeat("a1")),
        ("near keys", repeat("abcdefghijklmnopqrstuvw1 ")),
        ("percent escapes", repeat("%20%2F")),
        ("backslashes", repeat("\\\"")),
        (
            "mixed",
            repeat("\"/Users/ines/x' isonomic:a1b2 `key-a1b2c3d4e5f6a7b8c9d0e1f2 "),
        ),
    ]
}

#[test]
fn scrubbing_a_hostile_line_takes_time_in_proportion_to_its_length() {
    let time = |text: &str| {
        let start = Instant::now();
        let out = scrub::line(text, Some(HOME));
        (start.elapsed(), out)
    };
    let lines = hostile_lines(25_000)
        .into_iter()
        .zip(hostile_lines(400_000));
    for ((what, short), (_, long)) in lines {
        let (base, _) = time(&short);
        let (taken, out) = time(&long);
        // Sixteen times the text: linear work is sixteen times the time,
        // quadratic 256 times. The floor keeps a fast machine's timer
        // noise out of it.
        let allowed = (base * 80).max(Duration::from_millis(400));
        assert!(
            taken <= allowed,
            "{what}: {taken:?} for 400 kB against {base:?} for 25 kB"
        );
        assert!(!out.contains("ines"), "{what}: the home folder came out");
    }
    // A message is cut after it is scrubbed, and is small however long.
    let (_, long) = hostile_lines(400_000).swap_remove(4);
    let start = Instant::now();
    let message = scrub::message(&long, Some(HOME));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(message.chars().count() <= MESSAGE_LIMIT + 1);
}

proptest! {
    /// Whatever is in the fields, the document holds none of the secrets
    /// planted between any other text.
    #[test]
    fn no_field_lets_a_planted_secret_through_whatever_surrounds_it(
        before in "[ a-zA-Z0-9:/=.,_-]{0,30}",
        after in "[ a-zA-Z0-9:/=.,_-]{0,30}",
        field in 0usize..6,
    ) {
        let text = format!("{before} {} {after}", planted());
        let mut report = Report::new(Kind::AppFailed, Component::Window, "it failed");
        match field {
            0 => report.message = text,
            1 => report.backtrace = vec![text],
            2 => report.log_tail = vec![text],
            3 => report.tab = Some(text),
            4 => report.component = Component::App { id: text, version: "1".into() },
            _ => report.component = Component::ModelServer {
                model: text.clone(),
                runtime: "runner".into(),
                version: "1".into(),
                restarts: 1,
                last_exit: Some(text),
            },
        }
        assert_clean(&write(&report), "a field");
    }
}
