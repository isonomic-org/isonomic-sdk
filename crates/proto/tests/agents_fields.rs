// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The fields this revision adds to the agents interface: a batch-drawing
//! session, the person's token on an answer and on a component action,
//! typed confirmation and batch approvals, streamed calls, and the two
//! window-only mints. Each round-trips, and each is left out when unset.

use isonomic_proto::agents::schema::{Confirm, DeltaKind};
use isonomic_proto::agents::{
    ApprovalRequest, Block, ClientToolResult, CreateSession, LiveDelta, MintCallAction, SendInput,
    UserActionToken,
};
use isonomic_proto::auth::{authorize, Caller};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Call, Capabilities, ClientMessage, ErrorCode, Manifest};
use serde::de::DeserializeOwned;
use serde::Serialize;

const CHAT: &str = "com.isonomic.chat";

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

fn request(method: &str, params: &str) -> Call {
    let line = format!(r#"{{"type":"request","id":1,"method":"{method}","params":{params}}}"#);
    match decode_client(line.as_bytes()) {
        FromClient::Message(ClientMessage::Request { call, .. }) => call,
        _ => panic!("not a request: {line}"),
    }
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

#[test]
fn the_persons_token_rides_on_an_answer_and_an_action_only_when_given() {
    let send: SendInput = from(r#"{"session":"s-1","content":[]}"#);
    assert_eq!(send.user_action, None);
    assert_eq!(json(&send), r#"{"session":"s-1","content":[]}"#);
    let with = same::<SendInput>(r#"{"session":"s-1","content":[],"user_action":"ua-91"}"#);
    assert_eq!(with.user_action.as_ref().map(|t| t.as_str()), Some("ua-91"));

    let result = ClientToolResult {
        session: "s-1".into(),
        call: "c-1".into(),
        content: vec![Block::text(r#"{"answered":false}"#)],
        error: None,
        user_action: None,
    };
    let line = json(&result);
    assert!(!line.contains("user_action"), "{line}");
    assert_eq!(from::<ClientToolResult>(&line), result);
    let answered = ClientToolResult {
        user_action: Some(UserActionToken::new("ua-90")),
        ..result
    };
    let line = json(&answered);
    assert!(line.ends_with(r#","user_action":"ua-90"}"#), "{line}");
    assert_eq!(from::<ClientToolResult>(&line), answered);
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

#[test]
fn a_mint_names_the_session_the_call_and_maybe_the_app() {
    let for_app = r#"{"session":"s-6","call":"c-26","app":"com.isonomic.chat"}"#;
    let read = same::<MintCallAction>(for_app);
    assert_eq!(read.session.as_str(), "s-6");
    assert_eq!(read.call.as_str(), "c-26");
    assert_eq!(read.app.as_ref().map(|a| a.as_str()), Some(CHAT));
    let for_shell = same::<MintCallAction>(r#"{"session":"s-6","call":"c-26"}"#);
    assert_eq!(for_shell.app, None);
    match request("tools.user_action", for_app) {
        Call::ToolsUserAction(mint) => assert_eq!(mint, read),
        other => panic!("not tools.user_action: {other:?}"),
    }
    match request("sessions.user_action", for_app) {
        Call::SessionsUserAction(mint) => assert_eq!(mint, read),
        other => panic!("not sessions.user_action: {other:?}"),
    }
}

#[test]
fn only_the_window_mints_a_token_for_a_call() {
    let manifest = Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    };
    let app = Caller::App {
        id: &manifest.id,
        capabilities: &manifest.capabilities,
    };
    let mint = MintCallAction {
        session: "s-6".into(),
        call: "c-24".into(),
        app: Some(CHAT.into()),
    };
    for (call, method) in [
        (Call::ToolsUserAction(mint.clone()), "tools.user_action"),
        (
            Call::SessionsUserAction(mint.clone()),
            "sessions.user_action",
        ),
    ] {
        assert_eq!(call.method(), method);
        assert!(call.window_only(), "{method}");
        let refused = authorize(app, &call).unwrap_err();
        assert_eq!(refused.code, ErrorCode::CapabilityDenied, "{method}");
        assert_eq!(refused.message, format!("app {CHAT} may not call {method}"));
        assert!(authorize(Caller::Shell, &call).is_ok(), "{method}");
    }
    // What an app answers or acts with is the app's to send.
    let send = request(
        "sessions.send",
        r#"{"session":"s-6","content":[],"user_action":"ua-1"}"#,
    );
    assert!(!send.window_only());
    assert!(authorize(app, &send).is_ok());
    let result = request(
        "tools.result",
        r#"{"session":"s-6","call":"c-26","content":[],"user_action":"ua-2"}"#,
    );
    assert!(!result.window_only());
    assert!(authorize(app, &result).is_ok());
}
