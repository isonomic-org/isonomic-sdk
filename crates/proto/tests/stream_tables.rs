// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The two tables a client's stream handling rests on: which replies
//! open a subscription (`Reply::opened_subscription`) and which events
//! end one (`Event::is_final`). A reply kind added to the wire and left
//! out of the first opens a stream no client ever closes; an event kind
//! left out of the second leaves a stream that never ends. Both tables
//! are checked against the fixtures, which hold every kind.

use std::collections::BTreeSet;
use std::path::PathBuf;

use isonomic_proto::{Outcome, ServerMessage};
use serde_json::Value;

/// Every fixture line, with the name of its interface file.
fn fixtures() -> Vec<(String, Value)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/v0");
    let mut lines = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let file = path.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        for line in text.lines() {
            lines.push((file.clone(), serde_json::from_str(line).unwrap()));
        }
    }
    assert!(lines.len() > 300, "only {} fixture lines", lines.len());
    lines
}

fn opened(value: &Value) -> Option<u64> {
    match serde_json::from_value::<ServerMessage>(value.clone()).unwrap() {
        ServerMessage::Response {
            outcome: Outcome::Result(reply),
            ..
        } => reply.opened_subscription(),
        other => panic!("not a result: {other:?}"),
    }
}

/// Every fixture result that names a `subscription` says it opened that
/// one, also when the number is 0 or the largest there is; every other
/// result says it opened none. At least six kinds of reply open one,
/// and each has, in its own interface's fixtures, the call that closes
/// it. Every fixture event that ends its stream is of a kind that has a
/// last event, each of those kinds has an ending and a continuing
/// event among the fixtures, and no other event ends anything.
#[test]
fn every_reply_that_opens_a_stream_says_so_and_only_last_events_end_one() {
    let all = fixtures();
    let mut opening = BTreeSet::new();
    for (file, value) in &all {
        if value["type"] != "response" || value.get("result").is_none() {
            continue;
        }
        let result = value["result"].as_object().unwrap();
        assert_eq!(result.len(), 1, "{value}");
        let (kind, payload) = result.iter().next().unwrap();
        let Some(named) = payload.get("subscription") else {
            assert_eq!(opened(value), None, "{value}");
            continue;
        };
        assert_eq!(opened(value), named.as_u64(), "{value}");
        for other in [0, 1, u64::MAX] {
            let mut moved = value.clone();
            moved["result"][kind]["subscription"] = other.into();
            assert_eq!(opened(&moved), Some(other), "{moved}");
        }
        opening.insert((file.clone(), kind.clone()));
    }
    assert!(opening.len() >= 6, "{opening:?}");

    // Each opening reply's interface has a call that ends the stream:
    // one that names the subscription, or the download's own cancel.
    for (file, kind) in &opening {
        let closes = |value: &Value| {
            let by_number = value["params"]
                .as_object()
                .is_some_and(|params| params.len() == 1 && params.contains_key("subscription"));
            let download = kind == "downloading" && value["method"] == "models.download_cancel";
            value["type"] == "request" && (by_number || download)
        };
        let closed = all.iter().any(|(f, value)| f == file && closes(value));
        assert!(closed, "nothing in {file} closes what `{kind}` opens");
    }

    // Events: the kinds that have a last event, and no others.
    let mut ending = BTreeSet::new();
    let mut continuing = BTreeSet::new();
    for (_, value) in &all {
        if value["type"] != "event" {
            continue;
        }
        let kind = value["event"].as_str().unwrap().to_string();
        let ServerMessage::Event { event, .. } = serde_json::from_value(value.clone()).unwrap()
        else {
            panic!("not an event: {value}");
        };
        let says_last = match kind.as_str() {
            "model_chunk" => value["data"].get("stop").is_some(),
            "download_progress" => value["data"].get("outcome").is_some(),
            "session_ended" => true,
            _ => false,
        };
        assert_eq!(event.is_final(), says_last, "{value}");
        match says_last {
            true => ending.insert(kind),
            false => continuing.insert(kind),
        };
    }
    let kinds = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
    assert_eq!(
        ending,
        kinds(&["download_progress", "model_chunk", "session_ended"])
    );
    for kind in [
        "download_progress",
        "model_chunk",
        "rows_changed",
        "app_event",
    ] {
        assert!(continuing.contains(kind), "no continuing `{kind}` fixture");
    }
}
