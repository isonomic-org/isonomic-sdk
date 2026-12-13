// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory interface against the test engine: the window reaches every
//! memory, an app its own scope and the person's when its manifest asks,
//! an app's writes need the person, and every change reaches the streams
//! that may see it.

use std::time::Duration;

use isonomic_client::{AppClient, ClientError, MemoryStream};
use isonomic_proto::agents::{SessionId, UserActionToken};
use isonomic_proto::manifest::MemoryAccess;
use isonomic_proto::memory::{
    ListMemories, MemoryChange, MemoryId, MemoryKind, MemoryOp, MemoryOrigin, MemoryRef,
    MemorySource, Scope, MAX_TEXT_BYTES,
};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";
const NOTES: &str = "com.isonomic.notes";

fn manifest(id: &str, memory: Option<MemoryAccess>) -> Manifest {
    Manifest {
        id: id.into(),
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

fn app(engine: &TestEngine, id: &str, user: bool) -> AppClient {
    let access = MemoryAccess { user };
    engine.app_client(&manifest(id, Some(access)))
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn all() -> ListMemories {
    ListMemories::default()
}

fn in_scope(scope: Scope) -> ListMemories {
    ListMemories {
        scope: Some(scope),
        ..Default::default()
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
async fn the_window_adds_edits_and_forgets_the_person_s_memories() {
    let engine = TestEngine::new();
    let memory = engine.client().memory();
    let saved = memory
        .add(Scope::user(), MemoryKind::Fact, "Is vegetarian", None)
        .await
        .unwrap();
    assert_eq!((saved.revision, saved.origin), (1, MemoryOrigin::Person));
    assert_eq!(saved.scope, Scope::user());
    assert_eq!(saved.hash.len(), 64);
    let first = saved.reference();

    let edited = memory
        .edit(
            &saved.id,
            Some("Is vegan"),
            Some(MemoryKind::Preference),
            None,
        )
        .await
        .unwrap();
    assert_eq!((edited.revision, edited.kind), (2, MemoryKind::Preference));
    assert_ne!(edited.hash, saved.hash);
    assert!(edited.updated_at > saved.updated_at);
    assert_eq!(edited.created_at, saved.created_at);
    // Nothing changed: no new revision.
    let same = memory.edit(&saved.id, Some("Is vegan"), None, None).await;
    assert_eq!(same.unwrap().revision, 2);

    let detail = memory.get(&saved.id).await.unwrap();
    let texts: Vec<&str> = detail.revisions.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, ["Is vegetarian", "Is vegan"]);
    assert_eq!(detail.memory, edited);

    let old = memory.resolve(&first).await.unwrap();
    assert_eq!((old.text.as_str(), old.current), ("Is vegetarian", false));
    let now = memory.resolve(&edited.reference()).await.unwrap();
    assert!(now.current);
    let wrong = MemoryRef {
        hash: "0".repeat(64),
        ..first.clone()
    };
    assert_eq!(code(memory.resolve(&wrong).await), ErrorCode::NotFound);

    memory.forget(&saved.id, None).await.unwrap();
    assert_eq!(code(memory.get(&saved.id).await), ErrorCode::NotFound);
    assert_eq!(code(memory.resolve(&first).await), ErrorCode::NotFound);
    assert_eq!(
        code(memory.forget(&saved.id, None).await),
        ErrorCode::NotFound
    );
    assert!(memory.list(all()).await.unwrap().items.is_empty());
}

#[tokio::test]
async fn the_same_words_in_the_same_scope_are_one_memory() {
    let engine = TestEngine::new();
    let memory = engine.client().memory();
    let one = memory
        .add(Scope::user(), MemoryKind::Fact, "Lives in Buffalo", None)
        .await
        .unwrap();
    let again = memory
        .add(
            Scope::user(),
            MemoryKind::Fact,
            "  lives in   BUFFALO ",
            None,
        )
        .await
        .unwrap();
    assert_eq!(again.id, one.id);
    let chat = Scope::app(CHAT);
    engine.grant(&manifest(CHAT, Some(MemoryAccess::default())));
    let other = memory
        .add(chat, MemoryKind::Fact, "Lives in Buffalo", None)
        .await
        .unwrap();
    assert_ne!(other.id, one.id);
    assert_eq!(engine.memory().all().len(), 2);
}

#[tokio::test]
async fn text_is_checked_and_secrets_are_never_kept() {
    let engine = TestEngine::new();
    let memory = engine.client().memory();
    let add = |text: String| {
        let memory = memory.clone();
        async move {
            memory
                .add(Scope::user(), MemoryKind::Fact, &text, None)
                .await
        }
    };
    assert_eq!(code(add("  ".into()).await), ErrorCode::BadRequest);
    let long = "x".repeat(MAX_TEXT_BYTES + 1);
    assert_eq!(code(add(long).await), ErrorCode::TooLarge);
    let card = "My card is 4111 1111 1111 1111".to_string();
    match add(card).await {
        Err(ClientError::Engine(error)) => {
            assert_eq!(error.code, ErrorCode::MemoryRefused);
            assert!(!error.message.contains("4111"), "{}", error.message);
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let kept = add("Has 2 cats and 1 dog".into()).await.unwrap();
    let edit = memory.edit(&kept.id, Some("PIN 1234-5678-9012"), None, None);
    assert_eq!(code(edit.await), ErrorCode::MemoryRefused);
    assert_eq!(engine.memory().all().len(), 1);
}

#[tokio::test]
async fn an_app_reaches_only_its_own_scope_and_the_person_s_when_asked() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT, false);
    let notes = app(&engine, NOTES, true);
    let fake = engine.memory();
    let person = fake
        .save(Scope::user(), MemoryKind::Fact, "Is vegetarian", None)
        .unwrap();
    let chats = fake
        .save(
            Scope::app(CHAT).container("p-1"),
            MemoryKind::Fact,
            "Uses Rust",
            None,
        )
        .unwrap();

    let seen = chat.memory().list(all()).await.unwrap().items;
    assert_eq!(seen, vec![chats.clone()]);
    let own = chat.memory().list(in_scope(Scope::own())).await.unwrap();
    assert_eq!(own.items, vec![chats.clone()]);
    let other_container = in_scope(Scope::own().container("p-2"));
    assert!(chat
        .memory()
        .list(other_container)
        .await
        .unwrap()
        .items
        .is_empty());
    let user = chat.memory().list(in_scope(Scope::user())).await;
    assert_eq!(code(user), ErrorCode::CapabilityDenied);
    assert_eq!(
        code(chat.memory().get(&person.id).await),
        ErrorCode::NotFound
    );
    let resolved = chat.memory().resolve(&person.reference()).await;
    assert_eq!(code(resolved), ErrorCode::NotFound);

    let seen = notes.memory().list(all()).await.unwrap().items;
    assert_eq!(seen, vec![person.clone()]);
    assert_eq!(
        code(notes.memory().get(&chats.id).await),
        ErrorCode::NotFound
    );
    let named = notes.memory().list(in_scope(Scope::app(CHAT))).await;
    assert_eq!(code(named), ErrorCode::CapabilityDenied);

    let none = engine.app_client(&manifest("com.isonomic.plain", None));
    assert_eq!(
        code(none.memory().list(all()).await),
        ErrorCode::CapabilityDenied
    );

    let shell = engine.client().memory();
    assert_eq!(shell.list(all()).await.unwrap().items.len(), 2);
    let every_app = shell.list(in_scope(Scope::own())).await.unwrap();
    assert_eq!(every_app.items, vec![chats]);
}

#[tokio::test]
async fn an_app_s_writes_need_the_person() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT, true);
    let memory = chat.memory();
    let add = memory.add(Scope::own(), MemoryKind::Fact, "Uses Rust", None);
    assert_eq!(code(add.await), ErrorCode::MissingUserAction);
    let ua = UserActionToken::new("ua-1");
    let forged = memory.add(Scope::own(), MemoryKind::Fact, "Uses Rust", Some(&ua));
    assert_eq!(code(forged.await), ErrorCode::MissingUserAction);
    assert!(engine.memory().all().is_empty());

    // The window mints a token for one write by this app.
    let token = engine.client().memory().user_action(CHAT).await.unwrap();
    let saved = memory
        .add(Scope::own(), MemoryKind::Fact, "Uses Rust", Some(&token))
        .await
        .unwrap();
    assert_eq!(saved.scope, Scope::app(CHAT));
    let spent = memory.edit(&saved.id, Some("Uses Go"), None, Some(&token));
    assert_eq!(code(spent.await), ErrorCode::MissingUserAction);

    // Another app's token is not this app's.
    let notes_token = engine.memory().user_action(NOTES);
    let edit = memory.edit(&saved.id, Some("Uses Go"), None, Some(&notes_token));
    assert_eq!(code(edit.await), ErrorCode::MissingUserAction);

    let token = engine.memory().user_action(CHAT);
    let edited = memory
        .edit(&saved.id, Some("Uses Go"), None, Some(&token))
        .await;
    assert_eq!(edited.unwrap().revision, 2);
    assert_eq!(
        code(memory.forget(&saved.id, None).await),
        ErrorCode::MissingUserAction
    );
    let token = engine.memory().user_action(CHAT);
    memory.forget(&saved.id, Some(&token)).await.unwrap();

    let refused = engine
        .client()
        .memory()
        .user_action("com.isonomic.never")
        .await;
    assert_eq!(code(refused), ErrorCode::NotFound);
    let by_app = memory.user_action(CHAT).await;
    assert_eq!(code(by_app), ErrorCode::CapabilityDenied);
}

#[tokio::test]
async fn reset_forgets_one_scope() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT, true);
    engine.grant(&manifest(NOTES, Some(MemoryAccess::default())));
    let fake = engine.memory();
    let kinds = MemoryKind::Fact;
    fake.save(Scope::user(), kinds, "Is vegetarian", None)
        .unwrap();
    fake.save(Scope::app(CHAT), kinds, "Uses Rust", None)
        .unwrap();
    fake.save(
        Scope::app(CHAT).container("p-1"),
        kinds,
        "Ships Friday",
        None,
    )
    .unwrap();
    fake.save(Scope::app(NOTES), kinds, "Writes in Markdown", None)
        .unwrap();

    let token = fake.user_action(CHAT);
    let user = chat.memory().reset(Scope::user(), Some(&token)).await;
    assert_eq!(code(user), ErrorCode::CapabilityDenied);
    let project = Scope::own().container("p-1");
    let count = chat.memory().reset(project, Some(&token)).await.unwrap();
    assert_eq!(count, 1);
    let token = fake.user_action(CHAT);
    assert_eq!(
        chat.memory()
            .reset(Scope::own(), Some(&token))
            .await
            .unwrap(),
        1
    );
    let left: Vec<String> = fake.all().into_iter().map(|d| d.memory.text).collect();
    assert_eq!(left.len(), 2, "{left:?}");

    let shell = engine.client().memory();
    let unnamed = shell.reset(Scope::own(), None).await;
    assert_eq!(code(unnamed), ErrorCode::BadRequest);
    assert_eq!(shell.reset(Scope::user(), None).await.unwrap(), 1);
    assert_eq!(fake.all()[0].memory.text, "Writes in Markdown");
}

#[tokio::test]
async fn lists_page_newest_first_and_search_by_words() {
    let engine = TestEngine::new();
    let fake = engine.memory();
    for n in 0..5 {
        let text = format!("Note {n} about dinner");
        fake.save(Scope::user(), MemoryKind::Fact, &text, None)
            .unwrap();
    }
    fake.save(
        Scope::user(),
        MemoryKind::Preference,
        "Answer briefly",
        None,
    )
    .unwrap();
    let memory = engine.client().memory();
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let list = ListMemories {
            limit: Some(2),
            after: after.clone(),
            ..Default::default()
        };
        let page = memory.list(list).await.unwrap();
        assert!(page.items.len() <= 2);
        seen.extend(page.items.into_iter().map(|m| m.text));
        match page.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(seen.len(), 6);
    assert_eq!(seen[0], "Answer briefly");
    assert_eq!(seen[5], "Note 0 about dinner");

    let search = ListMemories {
        query: Some("DINNER 3".into()),
        ..Default::default()
    };
    let found = memory.list(search).await.unwrap().items;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].text, "Note 3 about dinner");
    let preferences = ListMemories {
        kind: Some(MemoryKind::Preference),
        ..Default::default()
    };
    assert_eq!(memory.list(preferences).await.unwrap().items.len(), 1);
    let bad = ListMemories {
        after: Some("nonsense".into()),
        ..Default::default()
    };
    assert_eq!(code(memory.list(bad).await), ErrorCode::BadRequest);
}

#[tokio::test]
async fn a_chat_s_save_reaches_the_editor_as_it_happens() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT, false);
    let mut editor = engine.client().memory().subscribe(None).await.unwrap();
    let mut own = chat.memory().subscribe(Some(Scope::own())).await.unwrap();
    let source = MemorySource {
        session: SessionId::new("s-1"),
        seq: 4,
    };
    let saved = engine
        .memory()
        .save(
            Scope::user(),
            MemoryKind::Fact,
            "Is vegetarian",
            Some(source.clone()),
        )
        .unwrap();
    assert_eq!(saved.origin, MemoryOrigin::Model);
    assert_eq!(saved.source, Some(source));
    let change = next(&mut editor).await;
    assert_eq!((change.op, &change.id), (MemoryOp::Created, &saved.id));
    assert_eq!(change.memory.as_ref(), Some(&saved));
    // The app does not reach the person's scope, so it is told nothing.
    quiet(&mut own).await;

    let shell = engine.client().memory();
    let edited = shell
        .edit(&saved.id, Some("Is vegan"), None, None)
        .await
        .unwrap();
    let change = next(&mut editor).await;
    assert_eq!(change.op, MemoryOp::Revised);
    assert_eq!(change.memory, Some(edited));

    let token = engine.memory().user_action(CHAT);
    let mine = chat
        .memory()
        .add(Scope::own(), MemoryKind::Fact, "Uses Rust", Some(&token))
        .await
        .unwrap();
    assert_eq!(next(&mut own).await.id, mine.id);
    assert_eq!(next(&mut editor).await.id, mine.id);

    shell.forget(&saved.id, None).await.unwrap();
    let gone = next(&mut editor).await;
    assert_eq!((gone.op, gone.memory), (MemoryOp::Deleted, None));
    assert_eq!(gone.scope, Scope::user());
    quiet(&mut own).await;
}

#[tokio::test]
async fn the_window_exports_and_switches_memory() {
    let engine = TestEngine::new();
    let fake = engine.memory();
    for n in 0..60 {
        let text = format!("Fact number {n}");
        fake.save(Scope::user(), MemoryKind::Fact, &text, None)
            .unwrap();
    }
    let memory = engine.client().memory();
    let first = memory.export(None, None).await.unwrap();
    assert_eq!(first.items.len(), 50);
    assert_eq!(first.items[0].revisions.len(), 1);
    let rest = memory.export(None, first.next.as_deref()).await.unwrap();
    assert_eq!((rest.items.len(), rest.next), (10, None));

    assert!(memory.settings().await.unwrap().enabled);
    assert!(!memory.configure(Some(false)).await.unwrap().enabled);
    assert!(!memory.configure(None).await.unwrap().enabled);
    assert!(!fake.enabled());
    // Off keeps what is saved, and the editor still reaches it.
    assert_eq!(memory.list(all()).await.unwrap().items.len(), 50);

    let chat = app(&engine, CHAT, true);
    let export = chat.memory().export(None, None).await;
    assert_eq!(code(export), ErrorCode::CapabilityDenied);
    assert_eq!(
        code(chat.memory().settings().await),
        ErrorCode::CapabilityDenied
    );
    let configure = chat.memory().configure(Some(true)).await;
    assert_eq!(code(configure), ErrorCode::CapabilityDenied);
}

#[tokio::test]
async fn scopes_the_engine_does_not_keep_are_refused() {
    let engine = TestEngine::new();
    let memory = engine.client().memory();
    let container = Scope::user().container("p-1");
    let add = memory.add(container, MemoryKind::Fact, "x", None).await;
    assert_eq!(code(add), ErrorCode::BadRequest);
    let unknown = memory
        .add(Scope::app(CHAT), MemoryKind::Fact, "x", None)
        .await;
    assert_eq!(code(unknown), ErrorCode::NotFound);
    let agent: Scope = serde_json::from_str(r#"{"kind":"agent"}"#).unwrap();
    assert_eq!(
        code(memory.list(in_scope(agent)).await),
        ErrorCode::Unsupported
    );
    let id = MemoryId::new("m-404");
    assert_eq!(code(memory.get(&id).await), ErrorCode::NotFound);
}
