// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `files` interface through the test engine: sessions change files
//! in a linked folder with the files tools, the window lists the changes
//! and undoes them. The undo is the files kit's own, so its rules are the
//! kit's: only the places a change touched go back, and an undo waits for
//! a later change on the same places.

use std::time::Duration;

use isonomic_client::{AppClient, Client, ClientError};
use isonomic_proto::agents::kits::Remember;
use isonomic_proto::agents::{DecideApproval, DecisionInput, ForkPoint, SessionId};
use isonomic_proto::files::{ChangeKind, FileChange, ListChanges};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::permissions::{
    FolderAccess, GrantPermission, Grantable, LinkFolder, Revocable,
};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";
const NOTES: &str = "com.isonomic.notes";

fn manifest(id: &str, kits: &[&str]) -> Manifest {
    Manifest {
        id: id.into(),
        name: "App".into(),
        version: "0.1.0".into(),
        icon: "app".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess {
                kits: kits.iter().map(|k| k.to_string()).collect(),
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn app(engine: &TestEngine, id: &str) -> AppClient {
    engine
        .client()
        .scoped(engine.grant(&manifest(id, &["files"])))
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(e)) => e.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

/// Link `<scratch>/<name>` to `app` for reading and changes; its id.
async fn link(engine: &TestEngine, app: &str, name: &str) -> String {
    link_as(engine, app, name, FolderAccess::ReadWrite).await
}

async fn link_as(engine: &TestEngine, app: &str, name: &str, access: FolderAccess) -> String {
    let root = engine.permissions().scratch_root();
    let path = root.join(name).to_string_lossy().into_owned();
    let grant = GrantPermission {
        app: app.into(),
        grant: Grantable::Folder(LinkFolder { path, access }),
        session: None,
        expires_at: None,
    };
    let held = engine.client().permissions().grant(grant).await.unwrap();
    held.folders.last().unwrap().id.clone()
}

/// Have the model call one files tool in `session`, and allow it as the
/// person when it asks. Each call is made a millisecond after the last.
async fn act(engine: &TestEngine, app: &AppClient, session: &SessionId, tool: &str, input: &str) {
    engine.agents().advance(1);
    engine
        .agents()
        .with(|host| host.model.calls(&[(tool, input)]));
    let agents = app.agents();
    agents.send_text(session, "Go on.").await.unwrap();
    for pending in agents.approvals(None).await.unwrap() {
        let approval = pending.request.approval.clone();
        let owner = pending.app.as_str().to_string();
        let person = engine
            .agents()
            .user_action(Some(&owner), &pending.session, &approval);
        let decide = DecideApproval {
            session: pending.session.clone(),
            approval,
            decision: DecisionInput::Allow,
            user_action: Some(person),
            remember: Some(Remember::Session),
        };
        agents.decide_with(decide).await.unwrap();
    }
}

async fn write(engine: &TestEngine, app: &AppClient, session: &SessionId, path: &str, text: &str) {
    let input = format!("{{\"path\":\"{path}\",\"text\":\"{text}\"}}");
    act(engine, app, session, "write_file", &input).await;
}

fn of(app: &str) -> ListChanges {
    ListChanges {
        app: Some(app.into()),
        ..Default::default()
    }
}

/// Every change of `app`, newest first, as the shell lists them.
async fn listed(engine: &TestEngine, app: &str) -> Vec<FileChange> {
    let page = engine.client().files().changes(of(app)).await.unwrap();
    assert_eq!(page.next, None);
    page.items
}

/// A shell client whose status subscription is open, so no event is
/// missed.
async fn shell(engine: &TestEngine) -> Client {
    let client = engine.client();
    let mut live = client.live();
    let open = live.wait_for(|l| l.system.is_some());
    tokio::time::timeout(Duration::from_secs(5), open)
        .await
        .expect("the status subscription opens")
        .unwrap();
    client
}

/// The newest state announced for a change, once `wanted` holds for it.
async fn announced(client: &Client, id: &str, wanted: impl Fn(&FileChange) -> bool) -> FileChange {
    let mut changes = client.files().announced();
    let reached = changes.wait_for(|s| s.get(id).is_some_and(&wanted));
    let states = tokio::time::timeout(Duration::from_secs(5), reached)
        .await
        .expect("the change is announced")
        .unwrap();
    states[id].clone()
}

#[tokio::test]
async fn a_change_is_listed_and_its_undo_puts_the_file_back() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().put(&folder, "notes.md", "one");
    let before = engine.files().snapshot(&folder);
    let session = chat.agents().create("test").await.unwrap();
    write(&engine, &chat, &session, "Design/notes.md", "two").await;
    assert_eq!(
        engine.files().read(&folder, "notes.md").as_deref(),
        Some("two")
    );

    let changes = listed(&engine, CHAT).await;
    assert_eq!(changes.len(), 1);
    let change = changes[0].clone();
    assert_eq!(change.app.as_str(), CHAT);
    assert_eq!(
        (&change.session, change.folder.as_str()),
        (&session, folder.as_str())
    );
    assert_eq!(
        (change.path.as_str(), &change.to),
        ("Design/notes.md", &None)
    );
    assert_eq!(change.kind, ChangeKind::Write);
    assert!(change.reversible && !change.undone && change.can_undo());
    // The app sees the same, as its own.
    let own = chat.files().changes(ListChanges::default()).await.unwrap();
    assert_eq!(own.items, changes);

    let files = engine.client().files();
    let undone = files.undo(CHAT, &change.id).await.unwrap();
    assert!(undone.undone && !undone.can_undo());
    assert_eq!(undone.id, change.id);
    assert_eq!(engine.files().snapshot(&folder), before);
    assert_eq!(listed(&engine, CHAT).await, [undone]);
    // Once only.
    let again = files.undo(CHAT, &change.id).await;
    assert_eq!(code(again), ErrorCode::AlreadyUndone);
    assert_eq!(engine.files().snapshot(&folder), before);
}

/// Undoing an older change after newer ones never loses a file: on the
/// same place it waits for the newer change's undo, and on other places it
/// puts back only its own.
#[tokio::test]
async fn an_undo_out_of_order_never_replaces_a_later_change() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().put(&folder, "notes.md", "one");
    let before = engine.files().snapshot(&folder);
    let first = chat.agents().create("test").await.unwrap();
    let second = chat.agents().create("test").await.unwrap();
    write(&engine, &chat, &first, "Design/notes.md", "two").await;
    write(&engine, &chat, &second, "Design/notes.md", "three").await;
    write(&engine, &chat, &first, "Design/new/a.md", "a").await;
    write(&engine, &chat, &second, "Design/new/b.md", "b").await;
    let changes = listed(&engine, CHAT).await;
    let [b, a, three, two] = changes.as_slice() else {
        panic!("four changes, newest first: {changes:?}")
    };
    assert_eq!(
        [&b.path, &a.path, &three.path, &two.path],
        [
            "Design/new/b.md",
            "Design/new/a.md",
            "Design/notes.md",
            "Design/notes.md"
        ]
    );
    assert!(changes.iter().all(FileChange::can_undo));

    let files = engine.client().files();
    // The older change on the same file waits, and nothing moves.
    let held = engine.files().snapshot(&folder);
    let refused = files.undo(CHAT, &two.id).await;
    assert_eq!(code(refused), ErrorCode::ChangedSince);
    assert_eq!(engine.files().snapshot(&folder), held);
    assert!(!listed(&engine, CHAT).await.iter().any(|c| c.undone));
    // Other places, oldest first: the newer file stays.
    files.undo(CHAT, &a.id).await.unwrap();
    assert_eq!(engine.files().read(&folder, "new/a.md"), None);
    assert_eq!(
        engine.files().read(&folder, "new/b.md").as_deref(),
        Some("b")
    );
    assert_eq!(
        engine.files().read(&folder, "notes.md").as_deref(),
        Some("three")
    );
    files.undo(CHAT, &b.id).await.unwrap();
    // The newer change first, then the older one goes through.
    files.undo(CHAT, &three.id).await.unwrap();
    assert_eq!(
        engine.files().read(&folder, "notes.md").as_deref(),
        Some("two")
    );
    files.undo(CHAT, &two.id).await.unwrap();
    // As it began: the folder the changes made is gone too.
    assert_eq!(engine.files().snapshot(&folder), before);
    assert!(listed(&engine, CHAT).await.iter().all(|c| c.undone));
}

#[tokio::test]
async fn a_move_and_a_trash_are_listed_and_come_back() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().put(&folder, "notes.md", "one");
    engine.files().put(&folder, "icons/home.svg", "<svg/>");
    let before = engine.files().snapshot(&folder);
    let session = chat.agents().create("test").await.unwrap();
    let moved = r#"{"from":"Design/notes.md","to":"Design/archive/notes.md"}"#;
    act(&engine, &chat, &session, "move_path", moved).await;
    act(
        &engine,
        &chat,
        &session,
        "trash_path",
        r#"{"path":"Design/icons"}"#,
    )
    .await;
    let same = r#"{"path":"Design/archive/notes.md","find":"one","replace":"one"}"#;
    act(&engine, &chat, &session, "edit_file", same).await;
    let missing = r#"{"path":"Design/none.md","find":"x","replace":"y"}"#;
    act(&engine, &chat, &session, "edit_file", missing).await;
    let edit = r#"{"path":"Design/archive/notes.md","find":"one","replace":"1"}"#;
    act(&engine, &chat, &session, "edit_file", edit).await;
    // An edit that changed nothing, and one that failed, are no change.
    let changes = listed(&engine, CHAT).await;
    let kinds: Vec<ChangeKind> = changes.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        [ChangeKind::Edit, ChangeKind::Trash, ChangeKind::Move]
    );
    let moved = &changes[2];
    assert_eq!(moved.path, "Design/notes.md");
    assert_eq!(moved.to.as_deref(), Some("Design/archive/notes.md"));
    assert_eq!(engine.files().read(&folder, "icons/home.svg"), None);
    // Narrowed to reading, the folder takes no undo until it is widened.
    let narrowed = link_as(&engine, CHAT, "Design", FolderAccess::Read).await;
    assert_eq!(narrowed, folder);
    assert!(listed(&engine, CHAT).await.iter().all(FileChange::can_undo));
    let files = engine.client().files();
    let refused = files.undo(CHAT, &changes[0].id).await.unwrap_err();
    let ClientError::Engine(refused) = refused else {
        panic!("not an engine error: {refused:?}");
    };
    assert_eq!(refused.code, ErrorCode::CapabilityDenied);
    assert_eq!(refused.message, "Design is linked for reading only.");
    link_as(&engine, CHAT, "Design", FolderAccess::ReadWrite).await;
    for change in &changes {
        files.undo(CHAT, &change.id).await.unwrap();
    }
    assert_eq!(engine.files().snapshot(&folder), before);
}

#[tokio::test]
async fn a_change_nothing_was_kept_for_is_listed_and_not_undone() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().keep_nothing(&folder);
    let session = chat.agents().create("test").await.unwrap();
    write(&engine, &chat, &session, "Design/big.bin", "large").await;
    let changes = listed(&engine, CHAT).await;
    assert_eq!(changes.len(), 1);
    assert!(!changes[0].reversible && !changes[0].undone && !changes[0].can_undo());
    let refused = engine.client().files().undo(CHAT, &changes[0].id).await;
    assert_eq!(code(refused), ErrorCode::NotUndoable);
    assert_eq!(
        engine.files().read(&folder, "big.bin").as_deref(),
        Some("large")
    );
    assert_eq!(listed(&engine, CHAT).await, changes);
}

#[tokio::test]
async fn an_unlinked_folders_changes_stay_listed_and_cannot_be_undone() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    let session = chat.agents().create("test").await.unwrap();
    write(&engine, &chat, &session, "Design/a.md", "a").await;
    let id = listed(&engine, CHAT).await[0].id.clone();
    let revoke = Revocable::Folder(folder.clone());
    let shell = engine.client();
    shell.permissions().revoke(CHAT, revoke).await.unwrap();
    let changes = listed(&engine, CHAT).await;
    assert_eq!(changes.len(), 1);
    assert!(!changes[0].reversible && !changes[0].undone);
    let refused = shell.files().undo(CHAT, &id).await;
    assert_eq!(code(refused), ErrorCode::FolderNotLinked);
    assert_eq!(engine.files().read(&folder, "a.md").as_deref(), Some("a"));
    // The unlinked folder still lists its changes, as its session does.
    let by_folder = ListChanges {
        folder: Some(folder),
        ..of(CHAT)
    };
    let page = shell.files().changes(by_folder).await.unwrap();
    assert_eq!(page.items, changes);
    let never = ListChanges {
        folder: Some("folder-99".into()),
        ..of(CHAT)
    };
    assert_eq!(
        code(shell.files().changes(never).await),
        ErrorCode::NotFound
    );
    let by_session = ListChanges {
        session: Some(session),
        ..of(CHAT)
    };
    let page = shell.files().changes(by_session).await.unwrap();
    assert_eq!(page.items, changes);
}

#[tokio::test]
async fn only_the_window_undoes_and_an_app_sees_only_its_own() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let notes = app(&engine, NOTES);
    link(&engine, CHAT, "Design").await;
    let theirs = link(&engine, NOTES, "Journal").await;
    let session = chat.agents().create("test").await.unwrap();
    write(&engine, &chat, &session, "Design/a.md", "a").await;
    let id = listed(&engine, CHAT).await[0].id.clone();
    let files = chat.files();
    // No app undoes, not even its own change.
    let own = files.undo(CHAT, &id).await;
    assert_eq!(code(own), ErrorCode::CapabilityDenied);
    assert!(!listed(&engine, CHAT).await[0].undone);
    // An app names no other app, and reaches no other app's ids.
    let other = files.changes(of(NOTES)).await;
    assert_eq!(code(other), ErrorCode::CapabilityDenied);
    assert!(notes
        .files()
        .changes(ListChanges::default())
        .await
        .unwrap()
        .items
        .is_empty());
    let their_session = ListChanges {
        session: Some(session.clone()),
        ..Default::default()
    };
    let reached = notes.files().changes(their_session).await;
    assert_eq!(code(reached), ErrorCode::NotFound);
    let their_folder = ListChanges {
        folder: Some(theirs),
        ..Default::default()
    };
    assert_eq!(code(files.changes(their_folder).await), ErrorCode::NotFound);
    // A manifest without the files kit lists nothing.
    let plain = engine.grant(&manifest("com.isonomic.plain", &[]));
    let plain = engine.client().scoped(plain);
    let denied = plain.files().changes(ListChanges::default()).await;
    assert_eq!(code(denied), ErrorCode::CapabilityDenied);
    // The shell names the app, and a change is nothing under another's.
    let shell = engine.client().files();
    let unnamed = shell.changes(ListChanges::default()).await;
    assert_eq!(code(unnamed), ErrorCode::BadRequest);
    assert_eq!(code(shell.undo(NOTES, &id).await), ErrorCode::NotFound);
    assert_eq!(code(shell.undo(CHAT, "no-such").await), ErrorCode::NotFound);
    let unknown = shell.undo("com.isonomic.never", &id).await;
    assert_eq!(code(unknown), ErrorCode::NotFound);
    assert_eq!(
        code(shell.changes(of("com.isonomic.never")).await),
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn changes_come_in_pages_newest_first() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    link(&engine, CHAT, "Design").await;
    let one = chat.agents().create("test").await.unwrap();
    let two = chat.agents().create("test").await.unwrap();
    for (session, name) in [(&one, "a"), (&two, "b"), (&one, "c")] {
        let path = format!("Design/{name}.md");
        write(&engine, &chat, session, &path, name).await;
    }
    let files = engine.client().files();
    let page = |cursor: Option<String>| ListChanges {
        cursor,
        limit: 2,
        ..of(CHAT)
    };
    let first = files.changes(page(None)).await.unwrap();
    let paths: Vec<&str> = first.items.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["Design/c.md", "Design/b.md"]);
    let next = first.next.clone().expect("a page after the first");
    let last = files.changes(page(Some(next))).await.unwrap();
    assert_eq!(last.items.len(), 1);
    assert_eq!(
        (last.items[0].path.as_str(), &last.next),
        ("Design/a.md", &None)
    );
    let stray = files.changes(page(Some("no-such".into()))).await;
    assert_eq!(code(stray), ErrorCode::BadRequest);
    // One session's alone.
    let by_session = ListChanges {
        session: Some(one.clone()),
        ..of(CHAT)
    };
    let own = files.changes(by_session).await.unwrap();
    let paths: Vec<&str> = own.items.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["Design/c.md", "Design/a.md"]);
    // A fork takes its parent's turns, not their changes.
    let log = engine.agents().log(&one);
    let turn = log.iter().rev().find_map(|e| e.turn.clone()).unwrap();
    let at = ForkPoint::AfterTurn(turn);
    chat.agents().fork(&one, at, None).await.unwrap();
    assert_eq!(listed(&engine, CHAT).await.len(), 3);
}

/// The window hears of every change and of what becomes of it, on its
/// status subscription; a purged app's changes are gone.
#[tokio::test]
async fn the_window_is_told_of_a_change_its_undo_and_an_unlinked_folder() {
    let engine = TestEngine::new();
    let client = shell(&engine).await;
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    let session = chat.agents().create("test").await.unwrap();
    write(&engine, &chat, &session, "Design/a.md", "a").await;
    write(&engine, &chat, &session, "Design/b.md", "b").await;
    let changes = listed(&engine, CHAT).await;
    let (b, a) = (&changes[0], &changes[1]);
    assert_eq!(&announced(&client, &a.id, |_| true).await, a);
    assert_eq!(&announced(&client, &b.id, |_| true).await, b);
    client.files().undo(CHAT, &b.id).await.unwrap();
    let undone = announced(&client, &b.id, |c| c.undone).await;
    assert!(undone.reversible);
    let revoke = Revocable::Folder(folder);
    client.permissions().revoke(CHAT, revoke).await.unwrap();
    announced(&client, &a.id, |c| !c.reversible).await;
    // A purge takes the app's changes with its sessions.
    client.agents().purge(Some(CHAT)).await.unwrap();
    assert!(listed(&engine, CHAT).await.is_empty());
    assert!(client.files().announced().borrow().is_empty());
}
