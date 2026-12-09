// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A stream nobody reads holds a bounded amount: the client closes it once
//! it is full, and its reader then learns where to resume from.

use std::time::Duration;

use isonomic_client::{SessionStream, SessionUpdate, MAX_QUEUED, MAX_QUEUED_BYTES};
use isonomic_proto::agents::Seq;
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, Manifest};
use isonomic_testkit::TestEngine;

fn manifest() -> Manifest {
    Manifest {
        id: "com.isonomic.unread".into(),
        name: "Unread app".into(),
        version: "0.1.0".into(),
        icon: "bolt".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

/// About 50 KB a turn: well over `MAX_QUEUED_BYTES` in all.
const TURNS: usize = 150;

async fn turn_end(stream: &mut SessionStream) {
    loop {
        let update = tokio::time::timeout(Duration::from_secs(10), stream.next()).await;
        match update.expect("no event within 10 s").expect("ended") {
            SessionUpdate::Event(event) if event.event.type_name() == "turn.end" => return,
            SessionUpdate::Event(_) | SessionUpdate::Delta(_) => {}
            update => panic!("unexpected {update:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unread_session_stream_stays_bounded_and_resumes_without_loss() {
    let engine = TestEngine::new();
    let agents = engine.app_client(&manifest()).agents();
    let session = agents.create("test").await.unwrap();
    let mut unread = agents.subscribe(&session, 0).await.unwrap();
    // Read as it comes, this one never fills; it paces the turns.
    let mut read = agents.subscribe(&session, 0).await.unwrap();

    let reply = "word ".repeat(10_000);
    for _ in 0..TURNS {
        engine.agents().reply(&reply);
        agents.send_text(&session, "Go on.").await.unwrap();
        turn_end(&mut read).await;
    }
    // Full, the client closes the stream on the engine itself.
    let closed = engine.wait_for_calls("sessions.unsubscribe", 1);
    tokio::time::timeout(Duration::from_secs(30), closed)
        .await
        .expect("the unread stream was never closed");
    drop(read);
    assert!(unread.queued() <= MAX_QUEUED);
    assert!(unread.queued_bytes() <= MAX_QUEUED_BYTES);
    assert!(unread.queued() > 0);

    // Its reader gets what was kept, then a gap, then the end.
    let mut seqs: Vec<Seq> = Vec::new();
    let (after, next) = loop {
        match unread.next().await.expect("ended without a gap") {
            SessionUpdate::Event(event) => seqs.push(event.seq),
            SessionUpdate::Delta(_) => {}
            SessionUpdate::Gap { after, next } => break (after, next),
            SessionUpdate::Ended(reason) => panic!("ended: {reason:?}"),
        }
    };
    assert_eq!(after, unread.last_seq());
    assert_eq!(next, after + 1);
    assert!(unread.next().await.is_none());
    let resume = unread.last_seq();
    drop(unread);

    // Subscribing again from `last_seq` reads every durable event.
    let log: Vec<Seq> = engine
        .agents()
        .log(&session)
        .iter()
        .map(|e| e.seq)
        .collect();
    let last = *log.last().unwrap();
    let mut stream = agents.subscribe(&session, resume).await.unwrap();
    while seqs.last() != Some(&last) {
        let update = tokio::time::timeout(Duration::from_secs(10), stream.next()).await;
        match update.expect("no event within 10 s").expect("ended") {
            SessionUpdate::Event(event) => seqs.push(event.seq),
            SessionUpdate::Delta(_) => {}
            update => panic!("unexpected {update:?}"),
        }
    }
    assert_eq!(seqs, log);
    drop(stream);
    agents.open(&session).await.unwrap();
    let closes = engine.calls();
    let closes = closes
        .iter()
        .filter(|c| c.method == "sessions.unsubscribe")
        .count();
    // One each: the unread stream (by the client, on overflow, and not
    // again on drop), the paced one and the resumed one.
    assert_eq!(closes, 3);
}
