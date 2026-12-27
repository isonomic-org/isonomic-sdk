// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A view's shared state through the test engine: copies of one artifact
//! hear each other live, crossing writes settle the same everywhere, a
//! copy that joins late gets what still counts, and each app's artifacts
//! are its own.

use std::time::Duration;

use isonomic_client::{ClientError, SharedCopy};
use isonomic_proto::agents::ArtifactId;
use isonomic_proto::shared_state::{
    CloseState, Stamp, StateWrite, WriteKind, WriteState, MAX_STATE_BYTES, MAX_WRITE_BYTES,
};
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;
use serde_json::{json, Value};

const CHAT: &str = "com.isonomic.chat";

fn app(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Views host".into(),
        version: "0.1.0".into(),
        icon: "grid".into(),
        capabilities: Capabilities::default(),
        schemas: vec![],
    }
}

fn artifact() -> ArtifactId {
    "r-1".into()
}

fn write(kind: WriteKind, path: &[&str], value: Value, clock: u64, replica: u64) -> StateWrite {
    let write = json!({
        "path": path, "value": value, "kind": kind,
        "stamp": Stamp { clock, replica },
    });
    serde_json::from_value(write).unwrap()
}

fn set(copy: &SharedCopy, path: &[&str], value: Value, clock: u64) -> StateWrite {
    write(WriteKind::Set, path, value, clock, copy.replica())
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

async fn heard(copy: &mut SharedCopy) -> Vec<StateWrite> {
    tokio::time::timeout(Duration::from_secs(5), copy.next())
        .await
        .expect("writes within 5 s")
        .expect("the stream is open")
}

async fn quiet(copy: &mut SharedCopy) {
    let next = tokio::time::timeout(Duration::from_millis(100), copy.next()).await;
    assert!(next.is_err(), "nothing more: {next:?}");
}

#[tokio::test]
async fn copies_hear_each_other_and_a_late_copy_gets_what_counts() {
    let engine = TestEngine::new();
    let shared = engine.app_client(&app(CHAT)).shared();
    let mut one = shared.open(&artifact()).await.unwrap();
    let mut two = shared.open(&artifact()).await.unwrap();
    assert_ne!(one.replica(), two.replica(), "a number of its own");
    assert!(one.writes().is_empty() && two.writes().is_empty());

    let start = write(WriteKind::Fill, &[], json!({"seats": 4}), 1, one.replica());
    let seats = set(&one, &["seats"], json!(3), 2);
    one.write(vec![start.clone(), seats.clone()]).await.unwrap();
    assert_eq!(heard(&mut two).await, [start.clone(), seats.clone()]);
    quiet(&mut one).await;

    let names = set(&two, &["names"], json!(["Ana"]), 3);
    two.write(vec![names.clone()]).await.unwrap();
    assert_eq!(heard(&mut one).await, std::slice::from_ref(&names));

    let late = shared.open(&artifact()).await.unwrap();
    assert_eq!(late.writes(), [start, seats, names]);
    assert!(late.replica() > two.replica());
}

#[tokio::test]
async fn crossing_writes_keep_the_greater_stamp_everywhere() {
    let engine = TestEngine::new();
    let shared = engine.app_client(&app(CHAT)).shared();
    let mut one = shared.open(&artifact()).await.unwrap();
    let mut two = shared.open(&artifact()).await.unwrap();
    // Both made at clock 5 before hearing the other: the greater replica
    // wins, whichever arrives last.
    let from_two = set(&two, &["seats"], json!(2), 5);
    let from_one = set(&one, &["seats"], json!(1), 5);
    two.write(vec![from_two.clone()]).await.unwrap();
    one.write(vec![from_one.clone()]).await.unwrap();
    assert_eq!(heard(&mut one).await, std::slice::from_ref(&from_two));
    // The engine kept the winner only, and did not pass the loser on.
    quiet(&mut two).await;
    let kept = engine.shared_writes(Some(CHAT), &artifact());
    assert_eq!(kept, [from_two]);
}

#[tokio::test]
async fn a_refused_write_keeps_nothing() {
    let engine = TestEngine::new();
    let shared = engine.app_client(&app(CHAT)).shared();
    let one = shared.open(&artifact()).await.unwrap();
    let mut two = shared.open(&artifact()).await.unwrap();
    let good = set(&one, &["a"], json!(1), 1);
    let forged = write(WriteKind::Set, &["b"], json!(2), 2, two.replica());
    assert_eq!(
        code(one.write(vec![good, forged]).await),
        ErrorCode::BadRequest
    );
    let big = set(&one, &["c"], json!("x".repeat(MAX_WRITE_BYTES)), 3);
    assert_eq!(code(one.write(vec![big]).await), ErrorCode::TooLarge);
    assert!(engine.shared_writes(Some(CHAT), &artifact()).is_empty());
    quiet(&mut two).await;
    let blank = shared.open(&"".into()).await;
    assert_eq!(code(blank), ErrorCode::BadRequest);
}

#[tokio::test]
async fn each_app_has_its_own_artifacts_and_the_shell_reaches_any() {
    let engine = TestEngine::new();
    let chat = engine.app_client(&app(CHAT)).shared();
    let notes = engine.app_client(&app("com.isonomic.notes")).shared();
    let mine = chat.open(&artifact()).await.unwrap();
    mine.write(vec![set(&mine, &["x"], json!(1), 1)])
        .await
        .unwrap();
    let theirs = notes.open(&artifact()).await.unwrap();
    assert!(
        theirs.writes().is_empty(),
        "the same id is another artifact"
    );
    let refused = notes.of(CHAT).open(&artifact()).await;
    assert_eq!(code(refused), ErrorCode::CapabilityDenied);
    let window = engine.client().shared().of(CHAT);
    let seen = window.open(&artifact()).await.unwrap();
    assert_eq!(seen.writes().len(), 1);
    let own = engine.client().shared().open(&artifact()).await.unwrap();
    assert!(own.writes().is_empty(), "the window's own artifacts");
}

#[tokio::test]
async fn a_closed_copy_gives_way_to_a_new_number_and_a_revoke_ends_the_stream() {
    let engine = TestEngine::new();
    let shared = engine.app_client(&app(CHAT)).shared();
    let one = shared.open(&artifact()).await.unwrap();
    let mut two = shared.open(&artifact()).await.unwrap();
    let subscription = one.subscription();
    let replica = one.replica();
    one.close().await.unwrap();
    let again = shared.open(&artifact()).await.unwrap();
    assert!(again.replica() > replica, "numbers are never given twice");
    assert_ne!(again.subscription(), subscription);
    engine.revoke_all();
    let next = tokio::time::timeout(Duration::from_secs(5), two.next()).await;
    assert!(matches!(next, Ok(None)), "the stream ended: {next:?}");
    assert!(two.ended().is_some());
}

#[tokio::test]
async fn dropping_a_copy_closes_it_on_the_engine() {
    let engine = TestEngine::new();
    let shared = engine.app_client(&app(CHAT)).shared();
    let copy = shared.open(&artifact()).await.unwrap();
    assert_eq!(engine.shared_copies(Some(CHAT), &artifact()), 1);
    drop(copy);
    let closed = async {
        while engine.shared_copies(Some(CHAT), &artifact()) > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), closed)
        .await
        .expect("closed within 5 s");
}

#[tokio::test]
async fn only_the_opening_token_writes_or_closes_a_copy() {
    let engine = TestEngine::new();
    let window = engine.client();
    let chat = window.scoped(engine.grant(&app(CHAT)));
    let notes = window.scoped(engine.grant(&app("com.isonomic.notes")));
    let copy = chat.shared().open(&artifact()).await.unwrap();
    let subscription = copy.subscription();
    let writes = vec![set(&copy, &["x"], json!(1), 1)];
    let forged = Call::SharedWrite(WriteState {
        subscription,
        writes,
    });
    assert_eq!(
        code(notes.call(forged).await),
        ErrorCode::UnknownSubscription
    );
    let close = Call::SharedClose(CloseState { subscription });
    assert_eq!(
        code(notes.call(close).await),
        ErrorCode::UnknownSubscription
    );
    assert_eq!(engine.shared_copies(Some(CHAT), &artifact()), 1);
    // Another kind of subscription is no copy.
    let live = window.memory().subscribe(None).await.unwrap();
    let other = Call::SharedClose(CloseState {
        subscription: live.subscription(),
    });
    assert_eq!(
        code(window.call(other).await),
        ErrorCode::UnknownSubscription
    );
}

#[tokio::test]
async fn the_state_stays_within_its_limit_and_overwrites_take_no_room() {
    let engine = TestEngine::new();
    let shared = engine.app_client(&app(CHAT)).shared();
    let copy = shared.open(&artifact()).await.unwrap();
    let chunk = "y".repeat(MAX_WRITE_BYTES - 200);
    let mut clock = 0;
    let mut refused = None;
    for field in 0..(MAX_STATE_BYTES / MAX_WRITE_BYTES + 2) {
        clock += 1;
        let w = set(&copy, &[&format!("f{field}")], json!(chunk), clock);
        if let Err(error) = copy.write(vec![w]).await {
            refused = Some(error);
            break;
        }
    }
    assert!(matches!(refused, Some(ClientError::Engine(e)) if e.code == ErrorCode::TooLarge));
    let kept = engine.shared_writes(Some(CHAT), &artifact()).len();
    clock += 1;
    let again = set(&copy, &["f0"], json!(chunk), clock);
    copy.write(vec![again]).await.unwrap();
    assert_eq!(engine.shared_writes(Some(CHAT), &artifact()).len(), kept);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_nobody_reads_is_closed_by_the_client_when_full() {
    let engine = TestEngine::new();
    let shared = engine.app_client(&app(CHAT)).shared();
    let writer = shared.open(&artifact()).await.unwrap();
    let unread = shared.open(&artifact()).await.unwrap();
    let mut clock = 0;
    for _ in 0..(isonomic_client::MAX_QUEUED + 10) {
        clock += 1;
        let w = set(&writer, &["n"], json!(clock), clock);
        writer.write(vec![w]).await.unwrap();
    }
    let closed = engine.wait_for_calls("shared.close", 1);
    tokio::time::timeout(Duration::from_secs(30), closed)
        .await
        .expect("closed within 30 s");
    assert!(unread.overflowed());
    assert_eq!(engine.shared_copies(Some(CHAT), &artifact()), 1);
}
