// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `subscription_ended` and the `revoked` session end: what this build
//! reads, and what a build from before them reads.

use isonomic_proto::agents::{EndReason, SessionEnded};
use isonomic_proto::lenient::{decode_server, FromServer};
use isonomic_proto::{Event, ServerMessage, SubscriptionEndReason};
use serde::Deserialize;

const ENDED: &str = r#"{"type":"event","subscription":41,"event":"subscription_ended","data":{"reason":"access_lost"}}"#;

fn event(line: &str) -> Event {
    match serde_json::from_str(line).unwrap() {
        ServerMessage::Event { event, .. } => event,
        other => panic!("not an event: {other:?}"),
    }
}

#[test]
fn subscription_ended_is_the_last_event_and_says_why() {
    let Event::SubscriptionEnded(end) = event(ENDED) else {
        panic!("not subscription_ended");
    };
    assert_eq!(end.reason, SubscriptionEndReason::AccessLost);
    assert!(Event::SubscriptionEnded(end).is_final());
}

#[test]
fn a_reason_from_a_newer_engine_is_other() {
    let line = r#"{"type":"event","subscription":41,"event":"subscription_ended","data":{"reason":"moved_away","detail":1}}"#;
    let Event::SubscriptionEnded(end) = event(line) else {
        panic!("not subscription_ended");
    };
    assert_eq!(end.reason, SubscriptionEndReason::Other);
}

/// The events of a build from before `subscription_ended`, as it decoded
/// them: the same tagging, without the new kind.
#[allow(dead_code)]
#[derive(Debug, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
enum OldEvent {
    RowsChanged(isonomic_proto::Rows),
    SessionEnded(OldSessionEnded),
}

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct OldSessionEnded {
    session: String,
    reason: OldEndReason,
}

/// `EndReason` before `revoked`.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OldEndReason {
    Purged,
    #[serde(other)]
    Unrecognized,
}

#[test]
fn an_older_client_skips_subscription_ended_as_an_unknown_event() {
    let body: serde_json::Value = serde_json::from_str(ENDED).unwrap();
    let old = OldEvent::deserialize(&body);
    assert!(old.is_err(), "an older build has no such event");
    // A kind this build does not know is skipped the same way: the
    // connection goes on, and the stream then ends with the connection or
    // the unsubscribe, as before.
    let unknown = ENDED.replace("subscription_ended", "subscription_paused");
    assert!(matches!(
        decode_server(unknown.as_bytes()),
        FromServer::Skip
    ));
    assert!(matches!(
        decode_server(ENDED.as_bytes()),
        FromServer::Message(_)
    ));
}

#[test]
fn a_revoked_session_end_reads_as_unrecognized_on_an_older_client() {
    let line = r#"{"type":"event","subscription":45,"event":"session_ended","data":{"session":"s-1","reason":"revoked"}}"#;
    let Event::SessionEnded(end) = event(line) else {
        panic!("not session_ended");
    };
    assert_eq!(end.reason, EndReason::Revoked);
    let body: serde_json::Value = serde_json::from_str(line).unwrap();
    let OldEvent::SessionEnded(old) = OldEvent::deserialize(&body).unwrap() else {
        panic!("not session_ended");
    };
    assert_eq!(old.reason, OldEndReason::Unrecognized);
    // And this build reads a reason newer than it as `Unrecognized`.
    let newer = line.replace("revoked", "archived");
    let Event::SessionEnded(SessionEnded { reason, .. }) = event(&newer) else {
        panic!("not session_ended");
    };
    assert_eq!(reason, EndReason::Unrecognized);
}
