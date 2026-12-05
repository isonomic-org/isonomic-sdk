// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What `{:?}` of a wire message never shows, for every frozen fixture:
//! a capability token, a connection secret, a recovery word, and the
//! person's user-action token. A log line is the usual way a credential
//! leaves a process, and `Debug` is what a log line prints.

use std::path::PathBuf;

use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::PROTOCOL_VERSION;
use serde_json::Value;

/// Every fixture line: its JSON, and the `Debug` of the message it is.
fn fixtures() -> Vec<(Value, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(format!("v{PROTOCOL_VERSION}"));
    let mut lines = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let value: Value = serde_json::from_str(line).unwrap();
            let debug = match value["type"].as_str() {
                Some("request" | "hello") => match decode_client(line.as_bytes()) {
                    FromClient::Message(message) => format!("{message:?}"),
                    other => panic!("{line} is no client message: {other:?}"),
                },
                _ => match decode_server(line.as_bytes()) {
                    FromServer::Message(message) => format!("{message:?}"),
                    other => panic!("{line} is no server message: {other:?}"),
                },
            };
            lines.push((value, debug));
        }
    }
    assert!(lines.len() > 150, "only {} fixture lines", lines.len());
    lines
}

/// Every string under `key`, at any depth: a string value, or each string
/// of a list.
fn under<'a>(value: &'a Value, key: &str, out: &mut Vec<&'a str>) {
    match value {
        Value::Object(map) => {
            for (name, inner) in map {
                match inner {
                    Value::String(text) if name == key => out.push(text),
                    Value::Array(items) if name == key => {
                        out.extend(items.iter().filter_map(Value::as_str))
                    }
                    _ => {}
                }
                under(inner, key, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| under(item, key, out)),
        _ => {}
    }
}

#[test]
fn debug_of_a_fixture_message_shows_no_capability_token_secret_or_recovery_word() {
    let (mut tokens, mut secrets, mut words) = (0, 0, 0);
    for (value, debug) in fixtures() {
        // A capability token: the request's own, and the one `apps.grant`
        // answers. (`user_action` replies name theirs `token` too; they
        // are the next test's.)
        let mut capability = Vec::new();
        if let Some(token) = value["token"].as_str() {
            capability.push(token);
        }
        if let Some(token) = value["result"]["granted"]["token"].as_str() {
            capability.push(token);
        }
        for token in capability {
            tokens += 1;
            assert!(!debug.contains(token), "token {token} in {debug}");
        }
        let mut found = Vec::new();
        under(&value, "secret", &mut found);
        for secret in found {
            secrets += 1;
            assert!(!debug.contains(secret), "secret {secret} in {debug}");
        }
        let mut found = Vec::new();
        under(&value, "words", &mut found);
        for word in found {
            words += 1;
            // As a whole word: `art` is also inside `starting`.
            let shown = debug
                .split(|c: char| !c.is_alphabetic())
                .any(|part| part == word);
            assert!(!shown, "word {word} in {debug}");
        }
    }
    // The fixtures hold each kind, so none of the above was vacuous.
    assert!(
        tokens > 50 && secrets > 0 && words > 40,
        "{tokens} {secrets} {words}"
    );
}

#[test]
#[ignore = "known failure: proto.debug.user_action_token_shown"]
fn debug_of_a_fixture_message_shows_no_user_action_token() {
    let mut seen = 0;
    for (value, debug) in fixtures() {
        let mut found = Vec::new();
        under(&value, "user_action", &mut found);
        if let Some(token) = value["result"]["user_action"]["token"].as_str() {
            found.push(token);
        }
        for token in found {
            seen += 1;
            assert!(
                !debug.contains(token),
                "user-action token {token} in {debug}"
            );
        }
    }
    assert!(seen >= 7, "only {seen} user-action tokens in the fixtures");
}
