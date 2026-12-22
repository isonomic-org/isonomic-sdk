// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

use isonomic_proto::agents::{LiveDelta, Seq, SessionEvent};
use isonomic_proto::models::{DownloadOutcome, DownloadProgress};
use isonomic_proto::{
    Event, ModelChunk, Rows, SqlValue, StopReason, SubscriptionEndReason, SubscriptionEnded,
};

use super::*;

fn session_event(seq: Seq) -> Event {
    let line = format!(
        r#"{{"session":"s-1","seq":{seq},"at":1700000000000,"turn":"t-1","type":"reaction","emoji":"thumbs_up","to_seq":1}}"#
    );
    let event: SessionEvent = serde_json::from_str(&line).unwrap();
    Event::SessionEvent(Box::new(event))
}

fn delta() -> Event {
    let line = r#"{"session":"s-1","turn":"t-1","step":"p-1","after_seq":1,"block":0,"kind":"text","text":"x"}"#;
    let delta: LiveDelta = serde_json::from_str(line).unwrap();
    Event::LiveDelta(delta)
}

fn rows(n: i64) -> Event {
    Event::RowsChanged(Rows {
        columns: vec![],
        rows: vec![vec![SqlValue::Int(n)]],
    })
}

#[test]
fn a_full_queue_drops_deltas_then_overflows_on_a_durable_event() {
    let (tx, rx) = queue();
    for seq in 1..=10 {
        assert_eq!(tx.push(session_event(seq), 10), Pushed::Kept);
    }
    for _ in 10..MAX_QUEUED {
        assert_eq!(tx.push(delta(), 10), Pushed::Kept);
    }
    assert_eq!(rx.queued().0, MAX_QUEUED);
    // Full: a new delta is dropped.
    assert_eq!(tx.push(delta(), 10), Pushed::Kept);
    assert_eq!(rx.queued().0, MAX_QUEUED);
    // A durable event drops the queued deltas instead.
    assert_eq!(tx.push(session_event(11), 10), Pushed::Kept);
    assert_eq!(rx.queued(), (11, 110));
    for seq in 12..=MAX_QUEUED as u64 {
        assert_eq!(tx.push(session_event(seq), 10), Pushed::Kept);
    }
    let lost = MAX_QUEUED as u64 + 1;
    assert_eq!(tx.push(session_event(lost), 10), Pushed::Overflowed);
    assert_eq!(rx.queued().0, MAX_QUEUED);
    assert!(rx.overflowed());
    assert_eq!(tx.push(session_event(lost + 1), 10), Pushed::Overflowed);
    // Closed on overflow: the stream must not close it again.
    assert!(!rx.release());
}

#[test]
fn the_byte_bound_holds_but_one_large_event_always_fits() {
    let (tx, rx) = queue();
    assert_eq!(
        tx.push(session_event(1), MAX_QUEUED_BYTES * 2),
        Pushed::Kept
    );
    assert_eq!(tx.push(session_event(2), 1), Pushed::Overflowed);
    assert_eq!(rx.queued(), (1, MAX_QUEUED_BYTES * 2));

    let (tx, rx) = queue();
    let size = MAX_QUEUED_BYTES / 4;
    for seq in 1..=4 {
        assert_eq!(tx.push(session_event(seq), size), Pushed::Kept);
    }
    assert_eq!(tx.push(session_event(5), size), Pushed::Overflowed);
    assert_eq!(rx.queued(), (4, MAX_QUEUED_BYTES));
}

#[tokio::test]
async fn newer_rows_replace_unread_ones() {
    let (tx, mut rx) = queue();
    for n in 0..(MAX_QUEUED as i64 * 5) {
        assert_eq!(tx.push(rows(n), 10), Pushed::Kept);
        assert!(rx.queued().0 <= MAX_QUEUED);
    }
    let last = MAX_QUEUED as i64 * 5 - 1;
    drop(tx);
    let mut seen = None;
    while let Some(event) = rx.recv().await {
        seen = Some(event);
    }
    assert_eq!(seen, Some(rows(last)));
    assert!(!rx.overflowed());
}

#[tokio::test]
async fn an_overflowed_queue_is_read_to_its_end() {
    let (tx, mut rx) = queue();
    for seq in 1..=(MAX_QUEUED as u64 + 5) {
        tx.push(session_event(seq), 10);
    }
    let mut read = 0;
    while rx.recv().await.is_some() {
        read += 1;
    }
    assert_eq!(read, MAX_QUEUED);
    assert_eq!(rx.queued(), (0, 0));
}

#[test]
fn a_released_queue_takes_nothing_and_its_stream_closes_it() {
    let (tx, rx) = queue();
    assert!(rx.release());
    assert_eq!(tx.push(session_event(1), 10), Pushed::Gone);
    drop(rx);
}

fn chunk(stop: Option<StopReason>) -> Event {
    Event::ModelChunk(ModelChunk {
        text: "x".into(),
        stop,
        ..Default::default()
    })
}

fn download(outcome: Option<DownloadOutcome>) -> Event {
    Event::DownloadProgress(DownloadProgress {
        model: "chat-small".into(),
        received_bytes: 0,
        total_bytes: None,
        outcome,
        error: None,
    })
}

#[tokio::test]
async fn a_downloads_outcome_is_kept_behind_unread_progress() {
    let (tx, mut rx) = queue();
    for _ in 0..MAX_QUEUED * 2 {
        assert_eq!(tx.push(download(None), 10), Pushed::Kept);
    }
    let done = download(Some(DownloadOutcome::Installed));
    assert_eq!(tx.push(done.clone(), 10), Pushed::Kept);
    drop(tx);
    let mut last = None;
    while let Some(event) = rx.recv().await {
        last = Some(event);
    }
    assert_eq!(last, Some(done));
    assert!(!rx.overflowed());
}

#[tokio::test]
async fn a_full_model_stream_still_gets_its_stop_chunk() {
    let (tx, mut rx) = queue();
    for _ in 0..MAX_QUEUED {
        assert_eq!(tx.push(chunk(None), 10), Pushed::Kept);
    }
    let stop = chunk(Some(StopReason::End));
    assert_eq!(tx.push(stop.clone(), 10), Pushed::Kept);
    assert_eq!(rx.queued().0, MAX_QUEUED + 1);
    drop(tx);
    let mut read = 0;
    let mut last = None;
    while let Some(event) = rx.recv().await {
        read += 1;
        last = Some(event);
    }
    assert_eq!((read, last), (MAX_QUEUED + 1, Some(stop)));
    assert!(!rx.overflowed());
}

#[tokio::test]
async fn a_full_stream_still_gets_its_subscription_ended() {
    let (tx, mut rx) = queue();
    for seq in 1..=MAX_QUEUED as u64 {
        assert_eq!(tx.push(session_event(seq), 10), Pushed::Kept);
    }
    let end = Event::SubscriptionEnded(SubscriptionEnded::new(SubscriptionEndReason::Revoked));
    assert_eq!(tx.push(end.clone(), 10), Pushed::Kept);
    drop(tx);
    let mut last = None;
    while let Some(event) = rx.recv().await {
        last = Some(event);
    }
    assert_eq!(last, Some(end));
    assert!(!rx.overflowed());
}

#[tokio::test]
async fn a_drained_queue_gives_back_its_room() {
    let (tx, mut rx) = queue();
    for seq in 1..=MAX_QUEUED as u64 {
        tx.push(session_event(seq), 10);
    }
    while rx.queued().0 > 0 {
        rx.recv().await.unwrap();
    }
    let capacity = rx.0.inner.lock().unwrap().items.capacity();
    assert!(capacity <= 256, "kept room for {capacity}");
}
