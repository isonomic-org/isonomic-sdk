// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Memory streams against the test engine follow the app's grant as it is
//! now and end, saying so, when changes were dropped; an app's refused
//! write still spends its user-action token; one text is one memory in a
//! scope, on edit as on add.

use std::time::Duration;

use isonomic_client::{AppClient, ClientError, MemoryStream};
use isonomic_proto::manifest::MemoryAccess;
use isonomic_proto::memory::{MemoryChange, MemoryId, MemoryKind, MemoryOp, Scope};
use isonomic_proto::{Capabilities, ErrorCode, Manifest, SubscriptionEndReason};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";

fn manifest(memory: Option<MemoryAccess>) -> Manifest {
    Manifest {
        id: CHAT.into(),
        name: "Memory app".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            memory,
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn chat(engine: &TestEngine, user: bool) -> AppClient {
    engine.app_client(&manifest(Some(MemoryAccess { user })))
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

async fn next(stream: &mut MemoryStream) -> MemoryChange {
    let next = tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
    next.expect("a change in time").expect("an open stream")
}

async fn quiet(stream: &mut MemoryStream) {
    let waited = tokio::time::timeout(Duration::from_millis(150), stream.next()).await;
    assert!(waited.is_err(), "no change expected, got {waited:?}");
}

#[tokio::test]
async fn a_stream_follows_the_app_s_grant_as_it_is_now() {
    let engine = TestEngine::new();
    let chat = chat(&engine, true);
    let fake = engine.memory();
    let mut stream = chat.memory().subscribe(None).await.unwrap();
    fake.save(Scope::user(), MemoryKind::Fact, "Is vegetarian", None)
        .unwrap();
    assert_eq!(next(&mut stream).await.scope, Scope::user());

    // Granted again without the person's memory: the same token keeps
    // working, and the stream no longer carries the person's changes.
    engine.grant(&manifest(Some(MemoryAccess { user: false })));
    fake.save(Scope::user(), MemoryKind::Fact, "Lives in Buffalo", None)
        .unwrap();
    fake.save(Scope::app(CHAT), MemoryKind::Fact, "Uses Rust", None)
        .unwrap();
    let own = next(&mut stream).await;
    assert_eq!(own.scope, Scope::app(CHAT));
    assert_eq!(own.memory.unwrap().text, "Uses Rust");
    quiet(&mut stream).await;
    let listed = chat.memory().list(Default::default()).await.unwrap();
    assert_eq!(listed.items.len(), 1);

    // Granted again without memory at all: nothing more reaches it.
    engine.grant(&manifest(None));
    fake.save(Scope::app(CHAT), MemoryKind::Fact, "Uses Go", None)
        .unwrap();
    quiet(&mut stream).await;

    // Granted the person's memory back: it follows again.
    engine.grant(&manifest(Some(MemoryAccess { user: true })));
    fake.save(Scope::user(), MemoryKind::Fact, "Answer briefly", None)
        .unwrap();
    let back = next(&mut stream).await;
    assert_eq!(back.memory.unwrap().text, "Answer briefly");
}

#[tokio::test]
async fn a_stream_that_falls_behind_ends_and_says_so() {
    let engine = TestEngine::new();
    let fake = engine.memory();
    let mut stream = engine.client().memory().subscribe(None).await.unwrap();
    fake.save(Scope::user(), MemoryKind::Fact, "Is vegetarian", None)
        .unwrap();
    assert_eq!(next(&mut stream).await.op, MemoryOp::Created);
    assert!(!stream.overflowed());

    // More changes than the engine holds for a subscriber, with no chance
    // for the stream to take them meanwhile.
    for n in 0..1_000 {
        let text = format!("Memory number {n}");
        fake.save(Scope::user(), MemoryKind::Fact, &text, None)
            .unwrap();
    }
    let mut taken = 0;
    loop {
        let next = tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
        match next.expect("the stream moves on in time") {
            Some(_) => taken += 1,
            None => break,
        }
    }
    assert!(taken < 1_000, "took {taken}, so nothing was dropped");
    assert!(stream.overflowed());
    assert!(stream.next().await.is_none());

    // A new subscription follows on; a list catches up.
    let mut again = engine.client().memory().subscribe(None).await.unwrap();
    fake.save(Scope::user(), MemoryKind::Fact, "Lives in Buffalo", None)
        .unwrap();
    assert_eq!(next(&mut again).await.op, MemoryOp::Created);
    assert_eq!(engine.memory().all().len(), 1_002);
}

#[tokio::test]
async fn a_refused_write_spends_the_app_s_token() {
    let engine = TestEngine::new();
    let chat = chat(&engine, true);
    let memory = chat.memory();
    let fake = engine.memory();
    let saved = fake
        .save(Scope::app(CHAT), MemoryKind::Fact, "Uses Rust", None)
        .unwrap();

    // An edit the engine refuses for its text.
    let token = engine.memory().user_action(CHAT);
    let secret = "My card is 4111 1111 1111 1111";
    let refused = memory.edit(&saved.id, Some(secret), None, Some(&token));
    assert_eq!(code(refused.await), ErrorCode::MemoryRefused);
    let again = memory.edit(&saved.id, Some("Uses Go"), None, Some(&token));
    assert_eq!(code(again.await), ErrorCode::MissingUserAction);

    // A forget of a memory that is not there.
    let token = engine.memory().user_action(CHAT);
    let gone = MemoryId::new("m-404");
    assert_eq!(
        code(memory.forget(&gone, Some(&token)).await),
        ErrorCode::NotFound
    );
    assert_eq!(
        code(memory.forget(&saved.id, Some(&token)).await),
        ErrorCode::MissingUserAction
    );
    let kept = engine.memory().all();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].memory.text, "Uses Rust");
}

#[tokio::test]
async fn one_text_is_one_memory_on_edit_as_on_add() {
    let engine = TestEngine::new();
    let memory = engine.client().memory();
    let vegetarian = memory
        .add(Scope::user(), MemoryKind::Fact, "Is vegetarian", None)
        .await
        .unwrap();
    let buffalo = memory
        .add(Scope::user(), MemoryKind::Fact, "Lives in Buffalo", None)
        .await
        .unwrap();
    let mut stream = memory.subscribe(None).await.unwrap();

    // An edit to the words of another memory in that scope changes nothing.
    let taken = memory.edit(&buffalo.id, Some("is  VEGETARIAN"), None, None);
    assert_eq!(code(taken.await), ErrorCode::BadRequest);
    let detail = memory.get(&buffalo.id).await.unwrap();
    assert_eq!(detail.memory, buffalo);
    quiet(&mut stream).await;

    // In another scope the same words are another memory.
    engine.grant(&manifest(Some(MemoryAccess::default())));
    let rome = memory
        .add(Scope::app(CHAT), MemoryKind::Fact, "Lives in Rome", None)
        .await
        .unwrap();
    let moved = memory.edit(&rome.id, Some("Is vegetarian"), None, None);
    assert_eq!(moved.await.unwrap().revision, 2);
    assert_eq!(next(&mut stream).await.op, MemoryOp::Created);
    assert_eq!(next(&mut stream).await.op, MemoryOp::Revised);

    // The same words with another kind revise the kind of the one memory.
    let preference = memory
        .add(Scope::user(), MemoryKind::Preference, "Is vegetarian", None)
        .await
        .unwrap();
    assert_eq!(preference.id, vegetarian.id);
    assert_eq!(
        (preference.kind, preference.revision),
        (MemoryKind::Preference, 2)
    );
    let revised = next(&mut stream).await;
    assert_eq!((revised.op, revised.id), (MemoryOp::Revised, vegetarian.id));
    assert_eq!(engine.memory().all().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_token_ends_its_memory_streams() {
    let engine = TestEngine::new();
    let chat = chat(&engine, true);
    let mut stream = chat.memory().subscribe(None).await.unwrap();
    assert_eq!(stream.ended(), None);
    engine.revoke_all();
    let end = tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
    assert!(end.expect("the stream ends in time").is_none());
    assert_eq!(stream.ended(), Some(SubscriptionEndReason::Revoked));
}
