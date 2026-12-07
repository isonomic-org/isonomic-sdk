// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `null` where a peer in another language writes "nothing here". Many
//! JSON libraries write every field of a record, `null` for the unset
//! ones. Two places must not take that as the field being absent: a
//! request's `token` (absent means the shell) and a response's `result`
//! and `error` (exactly one is the answer).

use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::{ClientMessage, ErrorCode, ServerMessage};

/// The fixture requests and hellos, as text.
fn client_fixtures() -> Vec<String> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/v0");
    let mut lines = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        lines.extend(text.lines().map(str::to_string));
    }
    lines.retain(|line| line.contains("\"type\":\"request\""));
    assert!(lines.len() > 100, "only {} fixture requests", lines.len());
    lines
}

/// A call without a token comes from the shell, so a token must never
/// turn into no token on the way. An app whose token was lost (a field
/// never set, a failed lookup) and whose JSON library writes `null` for
/// it would otherwise make every call as the shell. Every fixture
/// request, with `"token":null` put first, last or in place of its own
/// token, is refused as `bad_request` under its own id, by the strict
/// decoder too, and the refusal quotes nothing. The same request with
/// no `token` key, or with a real one, still reads.
#[test]
fn a_null_token_is_refused_not_read_as_the_shell() {
    for line in client_fixtures() {
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        let id = value["id"].as_u64().unwrap();
        let mut bare = value.clone();
        bare.as_object_mut().unwrap().remove("token");
        let bare = serde_json::to_string(&bare).unwrap();
        // No token at all: the shell's call, read as before.
        match decode_client(bare.as_bytes()) {
            FromClient::Message(ClientMessage::Request { token: None, .. }) => {}
            other => panic!("{bare}: {other:?}"),
        }
        let inner = &bare[1..];
        let last = &bare[..bare.len() - 1];
        let nulled = [
            format!("{{\"token\":null,{inner}"),
            format!("{last},\"token\":null}}"),
            format!("{{\"token\" : null ,{inner}"),
            format!("{{\"\\u0074oken\":null,{inner}"),
        ];
        for frame in &nulled {
            assert!(
                serde_json::from_str::<ClientMessage>(frame).is_err(),
                "the strict decoder read {frame}"
            );
            match decode_client(frame.as_bytes()) {
                FromClient::Rejected {
                    id: answered,
                    error,
                } => {
                    assert_eq!(answered, id, "{frame}");
                    assert_eq!(error.code, ErrorCode::BadRequest, "{frame}");
                    assert!(error.message.len() < 200, "{}", error.message);
                    assert!(!error.message.contains("null"), "{}", error.message);
                }
                other => panic!("{frame} was read as {other:?}"),
            }
        }
        // A real token still reads, and is the token sent.
        let with_token = format!("{last},\"token\":\"tok-1\"}}");
        match decode_client(with_token.as_bytes()) {
            FromClient::Message(ClientMessage::Request { token: Some(t), .. }) => {
                assert_eq!(t.as_str(), "tok-1")
            }
            other => panic!("{with_token}: {other:?}"),
        }
    }
    // What this crate writes for a shell call has no `token` key, so it
    // never sends the null it refuses.
    let shell: ClientMessage =
        serde_json::from_str(r#"{"type":"request","id":1,"method":"system.status"}"#).unwrap();
    assert!(!serde_json::to_string(&shell).unwrap().contains("token"));
}

/// How a response frame is read.
#[derive(Debug, PartialEq)]
enum Read {
    Result,
    Error,
    Unreadable(u64),
    Skipped,
}

fn read(frame: &str) -> Read {
    match decode_server(frame.as_bytes()) {
        FromServer::Message(ServerMessage::Response { outcome, .. }) => match outcome {
            isonomic_proto::Outcome::Result(_) => Read::Result,
            isonomic_proto::Outcome::Error(_) => Read::Error,
        },
        FromServer::Message(other) => panic!("{frame} read as {other:?}"),
        FromServer::UnreadableResponse { id } => Read::Unreadable(id),
        FromServer::Skip => Read::Skipped,
    }
}

/// An object's keys have no order, so an answer must read the same
/// whichever key its writer put first. A response that names both
/// `result` and `error`, one of them `null`, was read as an answer when
/// the real one came first and failed its call when the `null` did.
/// Each such response now fails its call in every order of its four
/// keys, under its own id; a response naming only one of the two reads
/// in every order; and one whose only outcome is `null` fails its call.
#[test]
fn a_response_with_a_null_outcome_reads_the_same_in_any_key_order() {
    let result = r#""result":{"unsubscribed":{}}"#;
    let error = r#""error":{"code":"not_found","message":"no such session"}"#;
    let kind = r#""type":"response""#;
    let id = r#""id":41"#;
    // Every order of the keys given.
    fn orders(keys: &[&str]) -> Vec<String> {
        if keys.len() == 1 {
            return vec![keys[0].to_string()];
        }
        let mut all = Vec::new();
        for (n, first) in keys.iter().enumerate() {
            let mut rest = keys.to_vec();
            rest.remove(n);
            for tail in orders(&rest) {
                all.push(format!("{first},{tail}"));
            }
        }
        all
    }
    let cases: [(&[&str], Read); 9] = [
        (&[kind, id, result], Read::Result),
        (&[kind, id, error], Read::Error),
        (&[kind, id, result, r#""error":null"#], Read::Unreadable(41)),
        (&[kind, id, error, r#""result":null"#], Read::Unreadable(41)),
        (&[kind, id, result, error], Read::Unreadable(41)),
        (
            &[kind, id, r#""result":null"#, r#""error":null"#],
            Read::Unreadable(41),
        ),
        (&[kind, id, r#""result":null"#], Read::Unreadable(41)),
        (&[kind, id, r#""error":null"#], Read::Unreadable(41)),
        (&[kind, id], Read::Unreadable(41)),
    ];
    for (keys, expected) in cases {
        let frames = orders(keys);
        assert!(frames.len() >= 2);
        for body in frames {
            let frame = format!("{{{body}}}");
            assert_eq!(read(&frame), expected, "{frame}");
        }
    }
    // A null where the envelope must say something is no response at all.
    for frame in [
        r#"{"type":"response","id":null,"result":{"unsubscribed":{}}}"#,
        r#"{"type":null,"id":41,"result":{"unsubscribed":{}}}"#,
    ] {
        assert_eq!(read(frame), Read::Skipped, "{frame}");
    }
}
