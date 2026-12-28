// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared documents: replicas meet on a document, updates are logged and
//! relayed, frames are relayed and not kept, snapshots fold the log, and a
//! replica too slow to read, or a deleted document, ends the stream.

use std::time::Duration;

use isonomic_client::{AppClient, ClientError, Incoming, OpenDocument};
use isonomic_proto::documents::{DocumentsAccess, MAX_PART};
use isonomic_proto::manifest::BlobAccess;
use isonomic_proto::{Capabilities, ErrorCode, Manifest, SubscriptionEndReason};
use isonomic_testkit::TestEngine;

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn manifest(id: &str, documents: bool) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Docs".into(),
        version: "0.1.0".into(),
        icon: "document".into(),
        capabilities: Capabilities {
            documents: documents.then(DocumentsAccess::default),
            blobs: Some(BlobAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn docs(engine: &TestEngine) -> AppClient {
    engine.app_client(&manifest("com.isonomic.docs", true))
}

async fn next(replica: &mut OpenDocument) -> Option<Incoming> {
    tokio::time::timeout(Duration::from_secs(5), replica.next())
        .await
        .expect("something arrived")
}

#[tokio::test]
async fn replicas_hear_each_others_updates_and_frames_and_never_their_own() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let page = app.documents().create("page").await.unwrap();
    assert_eq!((page.id.as_str(), page.seq, page.through), ("doc-1", 0, 0));

    let mut left = app.documents().open(&page.id).await.unwrap();
    let mut right = app.documents().open(&page.id).await.unwrap();
    assert_eq!(left.take_start(), Default::default());
    assert_eq!(engine.documents().replicas(&page.id), 2);

    assert_eq!(left.append(b"one").await.unwrap(), 1);
    left.send(b"caret").await.unwrap();
    let Some(Incoming::Update(update)) = next(&mut right).await else {
        panic!("the update came first");
    };
    assert_eq!((update.seq, update.data.0.as_slice()), (1, &b"one"[..]));
    assert_eq!(
        next(&mut right).await,
        Some(Incoming::Frame(b"caret".to_vec()))
    );

    assert_eq!(right.append(b"two").await.unwrap(), 2);
    let Some(Incoming::Update(update)) = next(&mut left).await else {
        panic!("an update");
    };
    assert_eq!(update.seq, 2);
    // Nothing of its own came back to `left`: the next thing it hears is
    // `right`'s next frame.
    right.send(b"hello").await.unwrap();
    assert_eq!(
        next(&mut left).await,
        Some(Incoming::Frame(b"hello".to_vec()))
    );
    assert_eq!((left.through(), right.through()), (2, 2));
}

#[tokio::test]
async fn a_save_folds_the_log_and_a_new_replica_starts_from_it() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    let mut writer = app.documents().open(&id).await.unwrap();
    for update in [&b"a"[..], b"b", b"c"] {
        writer.append(update).await.unwrap();
    }
    // A snapshot larger than one blob chunk travels in several.
    let snapshot = vec![7u8; MAX_PART as usize * 2 + 5];
    let saved = writer.save(&snapshot).await.unwrap();
    assert_eq!((saved.through, saved.seq), (3, 3));
    assert_eq!(saved.size, snapshot.len() as u64);
    assert!(engine.documents().logged(&id).is_empty());
    writer.append(b"d").await.unwrap();

    let mut reader = app.documents().open(&id).await.unwrap();
    let start = reader.take_start();
    assert_eq!(start.snapshot, snapshot);
    let seqs: Vec<u64> = start.updates.iter().map(|u| u.seq).collect();
    assert_eq!(seqs, [4]);
    assert_eq!(reader.through(), 4);
    // The snapshot blobs went: the one saved and the one opened.
    assert_eq!(engine.blobs().count(), 0);
    assert_eq!(engine.documents().snapshot(&id), Some(snapshot));
}

#[tokio::test]
async fn an_open_reads_a_long_log_a_page_at_a_time() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    let mut writer = app.documents().open(&id).await.unwrap();
    let big = vec![1u8; MAX_PART as usize / 2 + 1];
    for _ in 0..5 {
        writer.append(&big).await.unwrap();
    }
    let mut reader = app.documents().open(&id).await.unwrap();
    assert_eq!(reader.take_start().updates.len(), 5);
    assert_eq!(reader.through(), 5);
}

#[tokio::test]
async fn a_save_older_than_the_snapshot_or_past_the_log_is_refused() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let documents = app.documents();
    let id = documents.create("page").await.unwrap().id;
    let mut replica = documents.open(&id).await.unwrap();
    replica.append(b"a").await.unwrap();
    replica.append(b"b").await.unwrap();
    documents.save(&id, b"ab", 2).await.unwrap();
    assert_eq!(
        code(documents.save(&id, b"a", 1).await),
        ErrorCode::DocumentStale
    );
    assert_eq!(
        code(documents.save(&id, b"abc", 3).await),
        ErrorCode::BadRequest
    );
    // A refused save leaves no blob behind.
    assert_eq!(engine.blobs().count(), 0);
    assert_eq!(engine.documents().snapshot(&id), Some(b"ab".to_vec()));
}

#[tokio::test]
async fn a_replica_counts_through_only_what_it_was_handed() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    let mut slow = app.documents().open(&id).await.unwrap();
    let mut fast = app.documents().open(&id).await.unwrap();
    fast.append(b"theirs").await.unwrap();
    // `slow` has not read update 1 yet, so its own update 2 leaves a gap.
    assert_eq!(slow.append(b"mine").await.unwrap(), 2);
    assert_eq!(slow.through(), 0);
    let Some(Incoming::Update(update)) = next(&mut slow).await else {
        panic!("an update");
    };
    assert_eq!(update.seq, 1);
    assert_eq!(slow.through(), 2);
}

#[tokio::test]
async fn a_replica_that_reads_too_slowly_ends_behind() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    engine.documents().set_feed(2);
    let writer = app.documents().open(&id).await.unwrap();
    let mut reader = app.documents().open(&id).await.unwrap();
    engine.documents().hold(true);
    // The engine may hand one frame on before the hold bites; past that the
    // reader's feed fills and it is let go.
    let mut sent = 0u8;
    while engine.documents().replicas(&id) > 1 {
        assert!(sent < 8, "the reader never fell behind");
        writer.send(&[sent]).await.unwrap();
        sent += 1;
    }
    engine.documents().hold(false);
    let mut heard = Vec::new();
    while let Some(incoming) = next(&mut reader).await {
        heard.push(incoming);
    }
    // What it heard is what was sent, in order, short of what overflowed.
    let expected: Vec<Incoming> = (0..sent).map(|n| Incoming::Frame(vec![n])).collect();
    assert!(heard.len() < expected.len() && expected.starts_with(&heard));
    assert_eq!(reader.ended(), Some(SubscriptionEndReason::Behind));
}

#[tokio::test]
async fn deleting_a_document_ends_its_replicas() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    let mut replica = app.documents().open(&id).await.unwrap();
    app.documents()
        .checkpoint(&id, "First", b"v1")
        .await
        .unwrap();
    app.documents().delete(&id).await.unwrap();
    assert_eq!(next(&mut replica).await, None);
    assert_eq!(replica.ended(), Some(SubscriptionEndReason::AccessLost));
    let open = app.documents().open(&id).await;
    assert_eq!(code(open), ErrorCode::UnknownDocument);
    assert_eq!(
        code(app.documents().checkpoints(&id).await),
        ErrorCode::UnknownDocument
    );
}

#[tokio::test]
async fn dropping_a_replica_closes_it() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    let replica = app.documents().open(&id).await.unwrap();
    drop(replica);
    let closed = async {
        while engine.documents().replicas(&id) > 0 {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), closed)
        .await
        .expect("the replica closed");
}

#[tokio::test]
async fn checkpoints_are_kept_with_the_sequence_they_were_written_at() {
    let engine = TestEngine::new();
    engine.documents().set_now(1_800_000_000);
    let app = docs(&engine);
    let documents = app.documents();
    let id = documents.create("page").await.unwrap().id;
    let mut replica = documents.open(&id).await.unwrap();
    replica.append(b"a").await.unwrap();
    let kept = documents
        .checkpoint(&id, "Draft", b"\x00\x01")
        .await
        .unwrap();
    assert_eq!((kept.seq, kept.at), (1, 1_800_000_000));
    assert_eq!(documents.checkpoints(&id).await.unwrap(), vec![kept]);
    let empty = documents.checkpoint(&id, " ", b"v").await;
    assert_eq!(code(empty), ErrorCode::BadRequest);
}

#[tokio::test]
async fn documents_are_their_apps_own_and_the_shell_reaches_them_all() {
    let engine = TestEngine::new();
    let docs = docs(&engine);
    let notes = engine.app_client(&manifest("com.isonomic.notes", true));
    let page = docs.documents().create("page").await.unwrap();
    docs.documents().create("sheet").await.unwrap();
    notes.documents().create("page").await.unwrap();

    let pages = docs.documents().list(Some("page")).await.unwrap();
    assert_eq!(pages, vec![page.clone()]);
    assert_eq!(docs.documents().list(None).await.unwrap().len(), 2);
    let theirs = notes.documents().open(&page.id).await;
    assert_eq!(code(theirs), ErrorCode::UnknownDocument);
    assert_eq!(
        engine.client().documents().list(None).await.unwrap().len(),
        3
    );

    let bad = docs.documents().create("Page").await;
    assert_eq!(code(bad), ErrorCode::BadRequest);
    let without = engine.app_client(&manifest("com.isonomic.plain", false));
    let denied = without.documents().create("page").await;
    assert_eq!(code(denied), ErrorCode::CapabilityDenied);
}

#[tokio::test]
async fn an_update_or_frame_over_one_part_is_refused() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    let mut replica = app.documents().open(&id).await.unwrap();
    let over = vec![0u8; OpenDocument::FRAME_BUDGET + 1];
    assert_eq!(code(replica.append(&over).await), ErrorCode::TooLarge);
    assert_eq!(code(replica.send(&over).await), ErrorCode::TooLarge);
    assert_eq!(code(replica.append(b"").await), ErrorCode::BadRequest);
}
