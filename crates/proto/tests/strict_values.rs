// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Values that are nearly right: a refusal that would grow with the name
//! it refuses, base64 that no encoder writes, an integer too large for
//! its type, an answer that is both a result and an error, fixtures with
//! bytes changed at random, result sets of the wrong shape, and manifests
//! whose names the database or a file system would read differently.

use std::path::PathBuf;

use isonomic_proto::auth::{authorize, authorize_kit, authorize_schema, Caller};
use isonomic_proto::blobs::{decode, encode};
use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::manifest::{AgentsAccess, BlobAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::permissions::{Asked, ListPermissions, RequestPermission};
use isonomic_proto::sql::Column;
use isonomic_proto::{
    Call, Capabilities, ClientMessage, ErrorCode, Json, Manifest, Rows, ServerMessage, SqlValue,
    WireError, PROTOCOL_VERSION,
};
use proptest::prelude::*;

const APP: &str = "com.isonomic.subject";

/// The most characters a refusal's message may have, its cut mark included.
const MESSAGE_CHARS: usize = isonomic_proto::MAX_MESSAGE_CHARS + 1;

fn manifest() -> Manifest {
    Manifest {
        id: APP.into(),
        name: "Subject".into(),
        version: "1.2.3".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess {
                schemas: vec!["shared".into()],
            }),
            models: Some(ModelAccess::default()),
            blobs: Some(BlobAccess { max_bytes: Some(1) }),
            agents: Some(AgentsAccess::default()),
            ..Capabilities::default()
        },
        schemas: vec![Schema {
            name: "subject".into(),
        }],
    }
}

/// Every refusal `proto::auth` words around a name the caller chose.
fn refusals_naming(name: &str) -> Vec<WireError> {
    let manifest = manifest();
    let caller = Caller::App {
        id: APP,
        capabilities: &manifest.capabilities,
    };
    let name = name.to_string();
    let calls = [
        Call::ModelsInfo {
            model: name.clone(),
        },
        Call::ModelsEmbed {
            model: Some(name.clone()),
            input: vec![],
        },
        Call::EventsPublish {
            topic: "t".into(),
            data: Json::default(),
            sender: None,
            app: Some(name.clone()),
        },
        Call::EventsSubscribe {
            topics: vec![],
            app: Some(name.clone()),
        },
        Call::PermissionsList(ListPermissions {
            app: Some(name.as_str().into()),
        }),
        Call::PermissionsRequest(RequestPermission {
            ask: Asked::Kit(name.clone()),
            user_action: None,
        }),
    ];
    let mut refusals: Vec<WireError> = calls
        .iter()
        .map(|call| authorize(caller, call).expect_err(call.method()))
        .collect();
    refusals.push(authorize_kit(&manifest, &name).unwrap_err());
    refusals.push(authorize_schema(Some(&manifest), Some(&name), true).unwrap_err());
    let mut renamed = manifest.clone();
    renamed.id = name.clone();
    refusals.push(authorize_kit(&renamed, "files").unwrap_err());
    refusals
}

#[test]
fn a_refusal_stays_small_whatever_name_it_refuses() {
    for name in [
        "x".repeat(1 << 20),
        "\u{1F9ED}".repeat(100_000),
        "é".repeat(isonomic_proto::MAX_MESSAGE_CHARS + 1),
        "\u{0301}".repeat(5_000),
        "\n".repeat(70_000),
    ] {
        for refusal in refusals_naming(&name) {
            assert_eq!(refusal.code, ErrorCode::CapabilityDenied);
            let chars = refusal.message.chars().count();
            assert!(chars <= MESSAGE_CHARS, "{chars} characters");
            assert!(refusal.message.ends_with('…'));
            assert!(refusal.message.starts_with("app "));
        }
    }
    // A message within the limit is kept to the letter, at the limit too.
    let exact = "é".repeat(isonomic_proto::MAX_MESSAGE_CHARS);
    for kept in ["", "no blob blob-7", exact.as_str()] {
        assert_eq!(WireError::new(ErrorCode::NotFound, kept).message, kept);
    }
}

#[test]
fn a_response_that_is_both_a_result_and_an_error_is_neither() {
    let result = r#""result":{"deleted":{}}"#;
    let error = r#""error":{"code":"unknown_blob","message":"no"}"#;
    for (first, second) in [
        (result, error),
        (error, result),
        (result, result),
        (error, error),
    ] {
        let body = format!(r#"{{"type":"response","id":9,{first},{second}}}"#);
        let decoded = decode_server(body.as_bytes());
        assert!(
            matches!(decoded, FromServer::UnreadableResponse { id: 9 }),
            "{body}\n  read as {decoded:?}"
        );
    }
    // Neither is unreadable too; one of them is the answer.
    let neither = decode_server(br#"{"type":"response","id":9}"#);
    assert!(
        matches!(neither, FromServer::UnreadableResponse { id: 9 }),
        "{neither:?}"
    );
    for one in [result, error] {
        let body = format!(r#"{{"type":"response","id":9,{one}}}"#);
        let decoded = decode_server(body.as_bytes());
        assert!(matches!(decoded, FromServer::Message(_)), "{decoded:?}");
    }
}

fn sql_params(body: &str) -> FromClient {
    let frame = format!(
        r#"{{"type":"request","id":4,"method":"sql.execute","params":{{"sql":"x","params":[{body}]}}}}"#
    );
    decode_client(frame.as_bytes())
}

#[test]
#[ignore = "known bug, tests/catalog/test-failures.md, proto.sql.integer_outside_i64"]
fn an_integer_outside_i64_is_refused_not_read_as_a_float() {
    // In range, at both ends: integers.
    for (text, value) in [
        ("9223372036854775807", i64::MAX),
        ("-9223372036854775808", i64::MIN),
    ] {
        match sql_params(text) {
            FromClient::Message(ClientMessage::Request {
                call: Call::SqlExecute { params, .. },
                ..
            }) => assert_eq!(params, [SqlValue::Int(value)], "{text}"),
            other => panic!("{text}: {other:?}"),
        }
    }
    // One past either end is no integer the database holds. Read as a
    // float it would be stored as another number, with no error.
    for text in [
        "9223372036854775808",
        "18446744073709551615",
        "-9223372036854775809",
        "123456789012345678901234567890",
    ] {
        let decoded = sql_params(text);
        assert!(
            matches!(decoded, FromClient::Rejected { id: 4, .. }),
            "{text} was read as {decoded:?}"
        );
    }
}

#[test]
fn a_result_set_of_the_wrong_shape_is_read_without_panic() {
    let column = |name: &str| Column {
        name: name.into(),
        kind: "text".into(),
    };
    let rows = Rows {
        columns: vec![column("a"), column("b"), column("a"), column("")],
        rows: vec![vec![], vec![SqlValue::Int(1)], vec![SqlValue::Null; 9]],
    };
    assert_eq!(rows.get(0, "a"), None);
    assert_eq!(rows.get(1, "a"), Some(&SqlValue::Int(1)));
    assert_eq!(rows.get(1, "b"), None);
    assert_eq!(rows.get(2, ""), Some(&SqlValue::Null));
    assert_eq!(rows.get(3, "a"), None);
    assert_eq!(rows.get(usize::MAX, "a"), None);
    assert_eq!(rows.get(1, "A"), None);
    assert_eq!(Rows::default().get(0, ""), None);
}

fn with_schemas(names: &[&str]) -> Manifest {
    let mut manifest = manifest();
    manifest.schemas = names
        .iter()
        .map(|name| Schema {
            name: name.to_string(),
        })
        .collect();
    manifest
}

/// Names the manifest rules let through today, though the database, a
/// file system or a version comparison reads each as something else.
#[test]
#[ignore = "known bug, tests/catalog/test-failures.md, proto.manifest.names_read_differently"]
fn a_manifest_name_the_database_or_a_path_reads_differently_is_refused() {
    assert!(manifest().validate().is_ok());
    let long = "s".repeat(64);
    let schemas: [&[&str]; 8] = [
        // The database's own schemas, and every app's default one.
        &["pg_catalog"],
        &["information_schema"],
        &["pg_toast"],
        &["public"],
        // No unquoted identifier starts with a digit.
        &["1notes"],
        // An identifier is cut at 63 bytes: two apps' names can meet there.
        &[long.as_str()],
        // Owned twice.
        &["notes", "notes"],
        &["subject", "notes", "subject"],
    ];
    for names in schemas {
        assert!(with_schemas(names).validate().is_err(), "schemas {names:?}");
    }
    let ids = [
        "com.isonomic.-chat".to_string(),
        "com.isonomic.chat-".to_string(),
        "com.-.chat".to_string(),
        format!("com.isonomic.{}", "c".repeat(64)),
        format!("com.isonomic{}", ".chat".repeat(60)),
    ];
    for id in ids {
        let mut bad = manifest();
        bad.id = id.clone();
        assert!(bad.validate().is_err(), "id {id:?}");
    }
    for version in [
        "01.2.3",
        "1.02.3",
        "1.2.03",
        "1.2.18446744073709551616",
        "00.0.0",
    ] {
        let mut bad = manifest();
        bad.version = version.into();
        assert!(bad.validate().is_err(), "version {version:?}");
    }
    for kits in [["files", "files "], [" web", "web"], ["files", "Files"]] {
        let mut bad = manifest();
        let kits = kits.map(String::from).to_vec();
        bad.capabilities.agents = Some(AgentsAccess { kits });
        assert!(
            bad.validate().is_err(),
            "kits {:?}",
            bad.capabilities.agents
        );
    }
}

/// Every fixture line, as text.
fn fixture_lines() -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(format!("v{PROTOCOL_VERSION}"));
    let mut lines = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let kept = text.lines().filter(|l| !l.trim().is_empty());
        lines.extend(kept.map(String::from));
    }
    assert!(lines.len() > 100, "only {} fixture lines", lines.len());
    lines.sort();
    lines
}

/// One edit of a frame: a byte changed, removed, repeated or inserted.
fn edited(mut body: Vec<u8>, at: usize, kind: u8, byte: u8) -> Vec<u8> {
    let at = at % body.len();
    match kind % 4 {
        0 => body[at] = byte,
        1 => {
            body.remove(at);
        }
        2 => body.insert(at, body[at]),
        _ => body.insert(at, byte),
    }
    body
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// Whatever a few edits make of a fixture, decoding never panics, and
    /// what still reads as a message is one the encoder writes back to
    /// itself: nothing half-read is accepted.
    #[test]
    fn a_fixture_with_bytes_edited_is_refused_or_read_as_a_stable_message(
        line in any::<prop::sample::Index>(),
        edits in prop::collection::vec((any::<usize>(), any::<u8>(), any::<u8>()), 1..4),
    ) {
        let lines = fixture_lines_cached();
        let mut body = line.get(lines).clone().into_bytes();
        for (at, kind, byte) in edits {
            body = edited(body, at, kind, byte);
        }
        if let FromClient::Message(message) = decode_client(&body) {
            let written = serde_json::to_vec(&message).unwrap();
            match decode_client(&written) {
                FromClient::Message(again) => prop_assert_eq!(again, message),
                other => prop_assert!(false, "written back as {:?}", other),
            }
        }
        if let FromServer::Message(message) = decode_server(&body) {
            let written = serde_json::to_vec(&message).unwrap();
            match decode_server(&written) {
                FromServer::Message(again) => prop_assert_eq!(again, message),
                other => prop_assert!(false, "written back as {:?}", other),
            }
        }
    }

    /// One byte string, one text: what decodes is exactly what `encode`
    /// writes, so two frames never carry the same bytes as different text.
    #[test]
    fn base64_reads_only_what_the_encoder_writes(
        text in "[A-Za-z0-9+/]{0,12}[A-Za-z0-9+/=]{0,4}",
        bytes in prop::collection::vec(any::<u8>(), 0..24),
    ) {
        if let Some(decoded) = decode(&text) {
            prop_assert_eq!(encode(&decoded), text);
        }
        // Each text one character away from a real encoding's last quad.
        let real = encode(&bytes);
        if let Some(last) = real.len().checked_sub(4) {
            for swap in ["B", "/", "="] {
                for at in last..real.len() {
                    let mut near = real.clone();
                    near.replace_range(at..at + 1, swap);
                    if let Some(decoded) = decode(&near) {
                        prop_assert_eq!(encode(&decoded), near);
                    }
                }
            }
        }
    }

    /// A refusal's size is bounded for names of any length and script.
    #[test]
    fn a_refusal_is_bounded_for_any_name(name in "\\PC{0,900}") {
        for refusal in refusals_naming(&name) {
            prop_assert!(refusal.message.chars().count() <= MESSAGE_CHARS);
        }
    }
}

fn fixture_lines_cached() -> &'static Vec<String> {
    static LINES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    LINES.get_or_init(fixture_lines)
}

#[test]
fn a_frame_with_a_byte_order_mark_a_second_object_or_a_tail_is_no_message() {
    let request = r#"{"type":"request","id":3,"method":"system.status"}"#;
    let response = r#"{"type":"response","id":3,"result":{"deleted":{}}}"#;
    for frame in [request, response] {
        assert!(matches!(
            decode_client(request.as_bytes()),
            FromClient::Message(_)
        ));
        assert!(matches!(
            decode_server(response.as_bytes()),
            FromServer::Message(_)
        ));
        let wrapped = [
            format!("\u{feff}{frame}"),
            format!("{frame}{frame}"),
            format!("{frame}\n{frame}"),
            format!("{frame}\0"),
            format!("{frame},"),
            format!("{frame}]"),
            format!("[{frame}]"),
            format!("{frame}//"),
            format!("/**/{frame}"),
            format!("\u{2028}{frame}"),
            format!("{frame}\u{00a0}"),
        ];
        for body in wrapped {
            let client = decode_client(body.as_bytes());
            assert!(
                matches!(client, FromClient::Garbage(_)),
                "{body:?}: {client:?}"
            );
            let server = decode_server(body.as_bytes());
            assert!(matches!(server, FromServer::Skip), "{body:?}: {server:?}");
        }
    }
    // JSON's own whitespace around the object is the same frame.
    let spaced = format!(" \t\r\n{request}\n ");
    assert!(matches!(
        decode_client(spaced.as_bytes()),
        FromClient::Message(_)
    ));
    let _: ServerMessage = serde_json::from_str(&format!("\n{response} ")).unwrap();
}
