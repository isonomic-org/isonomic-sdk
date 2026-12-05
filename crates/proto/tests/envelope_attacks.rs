// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Attacks on how a frame is told apart and answered: keys spelled with
//! escapes, a token of the wrong type, frames shaped like another kind,
//! fields that fill the frame, nesting at the parser's limit, and every
//! frozen fixture line cut short, widened with unknown fields, or with one
//! of its params replaced.

use std::path::PathBuf;

use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::{ClientMessage, ErrorCode, ServerMessage, MAX_FRAME_BYTES, PROTOCOL_VERSION};
use proptest::prelude::*;
use serde_json::{json, Value};

/// Every fixture line, as text.
fn fixture_lines() -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(format!("v{PROTOCOL_VERSION}"));
    let mut lines = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        lines.extend(
            text.lines()
                .filter(|l| !l.trim().is_empty())
                .map(String::from),
        );
    }
    assert!(lines.len() > 100, "only {} fixture lines", lines.len());
    lines.sort();
    lines
}

fn from_client(line: &str) -> bool {
    let value: Value = serde_json::from_str(line).unwrap();
    matches!(value["type"].as_str(), Some("hello" | "request"))
}

fn rejected(body: &[u8]) -> (u64, ErrorCode, String) {
    match decode_client(body) {
        FromClient::Rejected { id, error } => (id, error.code, error.message),
        other => panic!("expected a rejection, got {other:?}"),
    }
}

fn garbage(body: &[u8]) -> bool {
    matches!(decode_client(body), FromClient::Garbage(e) if e.code == ErrorCode::BadRequest)
}

#[test]
fn a_key_spelled_with_escapes_is_the_same_key() {
    // `id` is `id`: read as the id, and counted when it is repeated.
    let body = br#"{"ty\u0070e":"request","\u0069d":7,"m\u0065thod":"no.such"}"#;
    let (id, code, _) = rejected(body);
    assert_eq!((id, code), (7, ErrorCode::UnknownMethod));
    let twice: [&[u8]; 3] = [
        br#"{"type":"request","id":1,"\u0069d":2,"method":"system.status"}"#,
        br#"{"type":"request","typ\u0065":"hello","id":1,"method":"system.status"}"#,
        br#"{"type":"request","id":1,"method":"system.status","\u006dethod":"no.such"}"#,
    ];
    for body in twice {
        assert!(garbage(body), "{}", String::from_utf8_lossy(body));
    }
    // A key that only looks like `id` is an unknown field, not the id.
    let lookalike = r#"{"type":"request","id":3,"іd":9,"ID":8,"id ":7,"method":"no.such"}"#;
    assert_eq!(rejected(lookalike.as_bytes()).0, 3);
}

#[test]
fn a_token_that_is_not_text_is_refused_under_the_requests_id() {
    for token in [
        "5",
        "true",
        "[]",
        "{}",
        r#"["tok"]"#,
        "1.5",
        r#"{"token":"t"}"#,
    ] {
        let body =
            format!(r#"{{"type":"request","id":11,"token":{token},"method":"system.status"}}"#);
        let (id, code, message) = rejected(body.as_bytes());
        assert_eq!((id, code), (11, ErrorCode::BadRequest), "{token}");
        assert!(!message.contains("tok"), "{message}");
    }
}

#[test]
fn frames_shaped_like_another_kind_are_never_answered_under_an_id() {
    let bodies = [
        // A hello carrying a request's keys, and one with no versions.
        r#"{"type":"hello","id":5,"method":"system.status"}"#,
        r#"{"type":"hello","client":"x","id":5}"#,
        // What only an engine sends.
        r#"{"type":"response","id":5,"result":{"deleted":{}}}"#,
        r#"{"type":"welcome","version":0,"engine":"x","id":5}"#,
        r#"{"type":"event","subscription":1,"event":"app_event","data":{},"id":5}"#,
        // Not the kind's exact name.
        r#"{"type":"Request","id":5,"method":"system.status"}"#,
        r#"{"type":"request ","id":5,"method":"system.status"}"#,
        r#"{"type":["request"],"id":5,"method":"system.status"}"#,
        r#"{"type":null,"id":5,"method":"system.status"}"#,
        r#"{"id":5,"method":"system.status"}"#,
    ];
    for body in bodies {
        assert!(garbage(body.as_bytes()), "{body}");
    }
    // A request with no method, or one that is not text, is still a
    // request: its caller hears back.
    for method in [
        "",
        r#","method":5"#,
        r#","method":null"#,
        r#","method":["system.status"]"#,
    ] {
        let body = format!(r#"{{"type":"request","id":6{method}}}"#);
        let (id, code, _) = rejected(body.as_bytes());
        assert_eq!((id, code), (6, ErrorCode::BadRequest), "{body}");
    }
}

#[test]
fn a_field_that_fills_the_frame_gets_a_small_answer() {
    let filler = "w".repeat(MAX_FRAME_BYTES - 200);
    let bodies = [
        format!(r#"{{"type":"request","id":8,"method":"{filler}"}}"#),
        format!(
            r#"{{"type":"request","id":8,"method":"system.logs","params":{{"service":5,"x":"{filler}"}}}}"#
        ),
        format!(r#"{{"type":"request","id":8,"method":"system.logs","{filler}":1}}"#),
        format!(r#"{{"type":"{filler}","id":8}}"#),
        filler.clone(),
    ];
    for body in bodies {
        assert!(body.len() <= MAX_FRAME_BYTES);
        let message = match decode_client(body.as_bytes()) {
            FromClient::Rejected { id: 8, error } | FromClient::Garbage(error) => error.message,
            other => panic!("{other:?}"),
        };
        assert!(message.len() < 200, "{} bytes", message.len());
        assert!(!message.contains("www"));
    }
}

#[test]
fn params_at_the_parsers_depth_limit_are_a_message_or_a_rejection() {
    let mut outcomes = Vec::new();
    for depth in 100..160 {
        let body = format!(
            r#"{{"type":"request","id":9,"method":"events.publish","params":{{"topic":"t","data":{}{}}}}}"#,
            "[".repeat(depth),
            "]".repeat(depth)
        );
        outcomes.push(match decode_client(body.as_bytes()) {
            FromClient::Message(message) => {
                // What decodes also encodes again, for the engine to pass on.
                let again = serde_json::to_vec(&message).unwrap();
                assert!(matches!(decode_client(&again), FromClient::Message(m) if m == message));
                true
            }
            FromClient::Rejected { id: 9, error } => {
                assert_eq!(error.code, ErrorCode::BadRequest);
                false
            }
            other => panic!("depth {depth}: {other:?}"),
        });
    }
    // Accepted up to one depth and refused from the next: no depth that
    // decodes lies past one that does not.
    let refused_from = outcomes.iter().position(|ok| !ok).expect("never refused");
    assert!(refused_from > 0, "never accepted");
    assert!(outcomes[refused_from..].iter().all(|ok| !ok));
}

#[test]
fn every_fixture_line_cut_short_is_never_a_message() {
    for line in fixture_lines() {
        let bytes = line.as_bytes();
        for cut in 0..bytes.len() {
            let part = &bytes[..cut];
            // A cut frame has no id to trust: `"id":12` may be the start
            // of `"id":123`. It is garbage, never answered under an id.
            assert!(garbage(part), "{}", String::from_utf8_lossy(part));
            assert!(matches!(decode_server(part), FromServer::Skip));
        }
    }
}

const UNKNOWN: &str = "zz_from_a_newer_build";

/// The objects in `value`, as paths: keys joined by dots, `[]` for an
/// array's items.
fn objects(value: &Value, at: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            found.push(at.to_string());
            for (key, inner) in map {
                objects(inner, &format!("{at}.{key}"), found);
            }
        }
        Value::Array(items) => {
            for inner in items {
                objects(inner, &format!("{at}[]"), found);
            }
        }
        _ => {}
    }
}

/// `value` with an unknown key added to every object at `path`.
fn widened(value: &Value, at: &str, path: &str) -> Value {
    match value {
        Value::Object(map) => {
            let mut wide: serde_json::Map<String, Value> = map
                .iter()
                .map(|(k, v)| (k.clone(), widened(v, &format!("{at}.{k}"), path)))
                .collect();
            if at == path {
                wide.insert(UNKNOWN.into(), json!({"n": [1, "x"]}));
            }
            Value::Object(wide)
        }
        Value::Array(items) => {
            let inner = format!("{at}[]");
            Value::Array(items.iter().map(|v| widened(v, &inner, path)).collect())
        }
        other => other.clone(),
    }
}

/// The inverse of [`widened`], for payloads that carry the key through.
fn narrowed(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, _)| *k != UNKNOWN)
                .map(|(k, v)| (k.clone(), narrowed(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(narrowed).collect()),
        other => other.clone(),
    }
}

/// The objects that name one variant by their only key (`{"folder": …}`,
/// `{"logs": …}`): a second key there would make the choice ambiguous, so
/// it is refused, and a newer build can never add one. Everywhere else an
/// unknown field is ignored.
const TAG_OBJECTS: &[&str] = &[
    "approvals.decide.params.decision",
    "permissions.grant.params.grant",
    "permissions.request.params.ask",
    "permissions.revoke.params.permission",
    "response.result",
    "sessions.fork.params.at",
];

#[test]
fn an_unknown_field_is_ignored_in_every_object_but_a_variants_tag() {
    let mut refused = std::collections::BTreeSet::new();
    let mut changed = Vec::new();
    for line in fixture_lines() {
        let value: Value = serde_json::from_str(&line).unwrap();
        let name = value["method"].as_str().or(value["type"].as_str());
        let mut paths = Vec::new();
        objects(&value, name.unwrap(), &mut paths);
        for path in paths {
            let wide = serde_json::to_string(&widened(&value, name.unwrap(), &path)).unwrap();
            let back = if from_client(&line) {
                serde_json::from_str::<ClientMessage>(&wide).map(|m| json!(m))
            } else {
                serde_json::from_str::<ServerMessage>(&wide).map(|m| json!(m))
            };
            match back {
                Ok(back) if narrowed(&back) == value => {}
                Ok(back) => changed.push(format!("{path}: {line}\n   into: {back}")),
                Err(_) => {
                    refused.insert(path);
                }
            }
        }
    }
    assert!(changed.is_empty(), "{}", changed.join("\n"));
    let refused: Vec<&str> = refused.iter().map(String::as_str).collect();
    assert_eq!(refused, TAG_OBJECTS, "{refused:#?}");
}

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        (-1e300f64..1e300).prop_map(Value::from),
        ".{0,12}".prop_map(Value::from),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::btree_map(".{0,6}", inner, 0..4)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Real methods with one param of the wrong kind: the frame is still a
    /// request, so it runs or is refused under its own id, whatever the
    /// method's params look like.
    #[test]
    fn a_fixture_request_with_one_param_replaced_keeps_its_id(
        pick in any::<prop::sample::Index>(),
        key in any::<prop::sample::Index>(),
        id in any::<u64>(),
        replacement in json_value(),
    ) {
        let requests: Vec<Value> = fixture_lines()
            .iter()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|v| v["type"] == "request" && v["params"].as_object().is_some_and(|p| !p.is_empty()))
            .collect();
        let mut request = pick.get(&requests).clone();
        request["id"] = id.into();
        let params = request["params"].as_object_mut().unwrap();
        let name = key.get(&params.keys().cloned().collect::<Vec<_>>()).clone();
        params.insert(name, replacement);
        match decode_client(&serde_json::to_vec(&request).unwrap()) {
            FromClient::Message(ClientMessage::Request { id: got, .. }) => prop_assert_eq!(got, id),
            FromClient::Rejected { id: got, error } => {
                prop_assert_eq!(got, id);
                prop_assert_eq!(error.code, ErrorCode::BadRequest);
            }
            other => prop_assert!(false, "{other:?}"),
        }
    }
}
