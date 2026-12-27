// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `shared` interface on the wire: who may call it, and how its stream
//! ends when it falls behind.

use isonomic_proto::auth::{authorize, Caller};
use isonomic_proto::manifest::Capabilities;
use isonomic_proto::shared_state::OpenState;
use isonomic_proto::{Call, ErrorCode, Event, ServerMessage, SubscriptionEndReason};

fn open(app: Option<&str>) -> Call {
    let open = serde_json::json!({"app": app, "artifact": "r-1"});
    Call::SharedOpen(serde_json::from_value::<OpenState>(open).unwrap())
}

#[test]
fn an_app_reaches_its_own_state_with_no_capability_and_no_other() {
    let none = Capabilities::default();
    let app = Caller::App {
        id: "com.isonomic.chat",
        capabilities: &none,
    };
    assert!(authorize(app, &open(None)).is_ok());
    assert!(authorize(app, &open(Some("com.isonomic.chat"))).is_ok());
    let error = authorize(app, &open(Some("com.isonomic.notes"))).unwrap_err();
    assert_eq!(error.code, ErrorCode::CapabilityDenied);
    assert!(authorize(Caller::Shell, &open(Some("com.isonomic.notes"))).is_ok());
}

#[test]
fn a_stream_that_fell_behind_ends_behind() {
    let line = r#"{"type":"event","subscription":62,"event":"subscription_ended","data":{"reason":"behind"}}"#;
    let ServerMessage::Event { event, .. } = serde_json::from_str(line).unwrap() else {
        panic!("not an event");
    };
    let Event::SubscriptionEnded(end) = &event else {
        panic!("not subscription_ended");
    };
    assert_eq!(end.reason, SubscriptionEndReason::Behind);
    assert!(event.is_final());
}
