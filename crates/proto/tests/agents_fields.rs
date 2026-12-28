// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The fields this revision adds to the agents interface: a batch-drawing
//! session, typed confirmation and batch approvals, and streamed calls.
//! Each round-trips, and each is left out when unset.

use isonomic_proto::agents::schema::{Confirm, DeltaKind};
use isonomic_proto::agents::{ApprovalRequest, CreateSession, LiveDelta, SchemaVersion};
use serde::de::DeserializeOwned;
use serde::Serialize;

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

fn from<T: DeserializeOwned>(text: &str) -> T {
    serde_json::from_str(text).unwrap()
}

/// Decode `text`, write it again, and check the line is unchanged.
fn same<T: Serialize + DeserializeOwned>(text: &str) -> T {
    let value: T = from(text);
    assert_eq!(json(&value), text);
    value
}

#[test]
fn batch_is_written_only_when_set() {
    let plain = CreateSession::new("chat");
    assert!(!plain.batch);
    assert_eq!(json(&plain), r#"{"preset":"chat"}"#);
    let read: CreateSession = from(r#"{"preset":"chat"}"#);
    assert_eq!(read, plain, "absent reads as false");
    let batch = CreateSession {
        batch: true,
        ..CreateSession::new("chat")
    };
    let line = same::<CreateSession>(r#"{"preset":"chat","batch":true}"#);
    assert_eq!(line, batch);
    // `false` on the wire reads the same as absent, and is not written back.
    let explicit: CreateSession = from(r#"{"preset":"chat","batch":false}"#);
    assert_eq!(explicit, plain);
}

const ASKED: &str = r#"{"approval":"a-1","call":"c-1","summary":"Post","rule":"acts_outward"}"#;

#[test]
fn an_approval_carries_confirm_and_calls_only_when_set() {
    let plain = same::<ApprovalRequest>(ASKED);
    assert_eq!(plain.confirm, None, "absent is a click");
    assert!(plain.calls.is_empty());
    let mut gated = plain.clone();
    gated.confirm = Some(Confirm::Typed);
    gated.calls = vec!["c-1".into(), "c-2".into(), "c-3".into()];
    let line = json(&gated);
    let tail = r#","confirm":"typed","calls":["c-1","c-2","c-3"]}"#;
    assert!(line.ends_with(tail), "{line}");
    assert_eq!(from::<ApprovalRequest>(&line), gated);
    let click = ASKED.replace('}', r#","confirm":"click"}"#);
    assert_eq!(
        same::<ApprovalRequest>(&click).confirm,
        Some(Confirm::Click)
    );
    // A confirmation from a newer revision is kept, not refused.
    let newer = ASKED.replace('}', r#","confirm":"spoken"}"#);
    let read = same::<ApprovalRequest>(&newer);
    assert!(!matches!(
        read.confirm,
        Some(Confirm::Click | Confirm::Typed) | None
    ));
}

const DELTA: &str = r#"{"session":"s-1","turn":"t-1","step":"p-1","after_seq":4,"block":0,"kind":"text","text":"Hi"}"#;

#[test]
fn a_delta_names_its_call_and_tool_only_for_a_call() {
    let text = same::<LiveDelta>(DELTA);
    assert_eq!((text.call, text.tool), (None, None));
    assert_eq!(text.kind, DeltaKind::Text);
    let input = DELTA
        .replace(r#""kind":"text""#, r#""kind":"tool_input""#)
        .replace('}', r#","call":"c-4","tool":"show_cards"}"#);
    let read = same::<LiveDelta>(&input);
    assert_eq!(read.kind, DeltaKind::ToolInput);
    assert_eq!(read.call.as_ref().map(|c| c.as_str()), Some("c-4"));
    assert_eq!(read.tool.as_deref(), Some("show_cards"));
    let output = DELTA
        .replace(r#""kind":"text""#, r#""kind":"tool_output""#)
        .replace('}', r#","call":"c-5","tool":"run_command"}"#);
    let read = same::<LiveDelta>(&output);
    assert_eq!(read.kind, DeltaKind::ToolOutput);
    assert_eq!(read.tool.as_deref(), Some("run_command"));
}

/// The agents hello reports the session event schema revision of the
/// pinned harness: 7 at 73a470b.
#[test]
fn the_engine_reports_the_pinned_harness_revision() {
    assert_eq!(SchemaVersion::CURRENT.revision, 7);
}
