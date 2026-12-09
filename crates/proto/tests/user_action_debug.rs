// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The user-action token the engine hands out never appears in `Debug`
//! output, alone, in the reply, or in the frame that carries it, and the
//! wire shape stays a plain string.

use isonomic_proto::agents::UserActionToken;
use isonomic_proto::{Outcome, Reply, ServerMessage};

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
