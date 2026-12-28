// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared documents at scale: every paged answer stays under the frame
//! limit however many entries there are, and an open that races a save
//! starts again from the new snapshot.

use std::time::Duration;

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::auth::Interface;
use isonomic_proto::documents::{DocumentsAccess, MAX_VERSION};
use isonomic_proto::manifest::BlobAccess;
use isonomic_proto::{Capabilities, ErrorCode, Manifest, WireError};
use isonomic_testkit::TestEngine;

fn docs(engine: &TestEngine) -> AppClient {
    engine.app_client(&Manifest {
        id: "com.isonomic.docs".into(),
        name: "Docs".into(),
        version: "0.1.0".into(),
        icon: "document".into(),
        capabilities: Capabilities {
            documents: Some(DocumentsAccess::default()),
            blobs: Some(BlobAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    })
}

#[tokio::test]
async fn a_log_of_many_small_updates_opens_a_page_at_a_time() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    let mut writer = app.documents().open(&id).await.unwrap();
    // Small enough that the old byte budget would pack them all into one
    // answer over the frame limit once encoded.
    for _ in 0..30_000 {
        writer.append(&[7; 20]).await.unwrap();
    }
    let mut reader = app.documents().open(&id).await.unwrap();
    assert_eq!(reader.take_start().updates.len(), 30_000);
    assert_eq!(reader.through(), 30_000);
}

#[tokio::test]
async fn many_large_checkpoints_list_a_page_at_a_time() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let documents = app.documents();
    let id = documents.create("page").await.unwrap().id;
    for n in 0..20 {
        let name = format!("Version {n}");
        documents
            .checkpoint(&id, &name, &vec![1; MAX_VERSION])
            .await
            .unwrap();
    }
    let kept = documents.checkpoints(&id).await.unwrap();
    let numbers: Vec<u64> = kept.iter().map(|c| c.number).collect();
    assert_eq!(numbers, (1..=20).collect::<Vec<_>>());
}

#[tokio::test]
async fn many_documents_list_a_page_at_a_time() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let kind = "k".repeat(64);
    for _ in 0..12_000 {
        app.documents().create(&kind).await.unwrap();
    }
    assert_eq!(app.documents().list(None).await.unwrap().len(), 12_000);
}

#[tokio::test]
async fn an_open_that_races_a_save_starts_again_from_the_new_snapshot() {
    let engine = TestEngine::new();
    let (app, saver) = (docs(&engine), docs(&engine));
    let id = app.documents().create("page").await.unwrap().id;
    let mut writer = saver.documents().open(&id).await.unwrap();
    for update in [b"a", b"b", b"c"] {
        writer.append(update).await.unwrap();
    }
    // Every documents call now waits, so the save lands after the open
    // answers and before the open reads the log.
    engine.slow(Interface::Documents, Duration::from_millis(300));
    let opening = tokio::spawn(async move { app.documents().open(&id).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    writer.save(b"abc").await.unwrap();
    engine.recover(Interface::Documents);
    let mut reader = opening.await.unwrap().unwrap();
    let start = reader.take_start();
    assert_eq!(
        (start.snapshot.as_slice(), start.updates.len()),
        (&b"abc"[..], 0)
    );
    assert_eq!(reader.through(), 3);
    assert_eq!(engine.blobs().count(), 0, "no snapshot blob is left over");
    assert_eq!(opens(&engine), 3, "the writer's open, and the reader's two");
}

fn opens(engine: &TestEngine) -> usize {
    let calls = engine.calls();
    calls
        .iter()
        .filter(|c| c.method == "documents.open")
        .count()
}

#[tokio::test]
async fn an_open_that_keeps_racing_saves_gives_up_compacted() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    let compacted = WireError::new(ErrorCode::DocumentCompacted, "open it again");
    engine.fail(Interface::Documents, compacted);
    match app.documents().open(&id).await {
        Err(ClientError::Engine(error)) => assert_eq!(error.code, ErrorCode::DocumentCompacted),
        other => panic!("expected document_compacted, got {other:?}"),
    }
    assert_eq!(opens(&engine), 3, "three attempts, then the error");
}

#[tokio::test]
async fn a_replica_nobody_reads_overflows_and_is_closed() {
    let engine = TestEngine::new();
    let app = docs(&engine);
    let id = app.documents().create("page").await.unwrap().id;
    let mut writer = app.documents().open(&id).await.unwrap();
    let mut idle = app.documents().open(&id).await.unwrap();
    // More than the client queues for a stream nobody reads.
    for _ in 0..12 {
        writer.append(&vec![3; 500_000]).await.unwrap();
    }
    while idle.next().await.is_some() {}
    assert!(idle.overflowed());
    drop(idle);
    let closed = async {
        while engine.documents().replicas(&id) != 1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), closed)
        .await
        .expect("the client closed the replica that overflowed");
}
