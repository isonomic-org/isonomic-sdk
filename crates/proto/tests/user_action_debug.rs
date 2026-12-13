// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A user-action token never appears in `Debug` output: alone, in the
//! reply that hands it out, in the requests that carry it back, or in the
//! frames around them. On the wire it stays a plain string.

use isonomic_proto::agents::UserActionToken;
use isonomic_proto::{Call, ClientMessage, Outcome, Reply, ServerMessage};

const SECRET: &str = "ua-secret-77";

const FRAME: &str =
    r#"{"type":"response","id":121,"result":{"user_action":{"token":"ua-secret-77"}}}"#;

#[test]
fn the_token_alone_debugs_without_its_value() {
    let token = UserActionToken::new(SECRET);
    let shown = format!("{token:?}");
    assert_eq!(shown, "UserActionToken(..)");
    assert_eq!(token.as_str(), SECRET);
}

#[test]
fn the_reply_and_its_frame_debug_without_the_token() {
    let message: ServerMessage = serde_json::from_str(FRAME).unwrap();
    let ServerMessage::Response {
        outcome: Outcome::Result(reply),
        ..
    } = &message
    else {
        panic!("not a response: {message:?}");
    };
    let Reply::UserAction { token } = reply else {
        panic!("not a user action: {reply:?}");
    };
    assert_eq!(token.as_str(), SECRET);

    for shown in [
        format!("{reply:?}"),
        format!("{reply:#?}"),
        format!("{message:?}"),
        format!("{message:#?}"),
    ] {
        assert!(!shown.contains(SECRET), "{shown}");
        assert!(shown.contains("UserActionToken(..)"), "{shown}");
    }
}

#[test]
fn the_wire_shape_is_a_plain_string() {
    let message: ServerMessage = serde_json::from_str(FRAME).unwrap();
    assert_eq!(serde_json::to_string(&message).unwrap(), FRAME);
}

const DECIDE: &str = r#"{"type":"request","id":93,"token":"tok-chat-1","method":"approvals.decide","params":{"session":"s-1","approval":"a-1","decision":"allow","user_action":"ua-secret-77"}}"#;

const REQUEST: &str = r#"{"type":"request","id":95,"token":"tok-chat-1","method":"permissions.request","params":{"ask":"folder","user_action":"ua-secret-77"}}"#;

#[test]
fn requests_that_carry_the_token_debug_without_it() {
    for frame in [DECIDE, REQUEST] {
        let message: ClientMessage = serde_json::from_str(frame).unwrap();
        assert_eq!(serde_json::to_string(&message).unwrap(), frame);
        let ClientMessage::Request { call, .. } = &message else {
            panic!("not a request: {message:?}");
        };
        let params = match call {
            Call::ApprovalsDecide(decide) => {
                assert_eq!(decide.user_action.as_ref().unwrap().as_str(), SECRET);
                format!("{decide:?}")
            }
            Call::PermissionsRequest(request) => {
                assert_eq!(request.user_action.as_ref().unwrap().as_str(), SECRET);
                format!("{request:?}")
            }
            other => panic!("unexpected call: {other:?}"),
        };
        for shown in [params, format!("{call:?}"), format!("{message:#?}")] {
            assert!(!shown.contains(SECRET), "{shown}");
            assert!(shown.contains("UserActionToken(..)"), "{shown}");
        }
    }
}

#[test]
fn tokens_compare_by_value() {
    let token = UserActionToken::new(SECRET);
    assert_eq!(token, UserActionToken::new(SECRET.to_string()));
    assert_ne!(token, UserActionToken::new("ua-secret-78"));
    assert_ne!(token, UserActionToken::new("ua-secret-7"));
    assert_ne!(token, UserActionToken::new(""));
    assert_eq!(UserActionToken::new(""), UserActionToken::new(""));
}
