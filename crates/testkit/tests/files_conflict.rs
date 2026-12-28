// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An undo never goes over an edit made since its change: a place that
//! no longer holds what the change left answers `undo_conflict` and
//! nothing is written, until the window sends the undo again with
//! `overwrite` after the person confirmed.

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::agents::kits::Remember;
use isonomic_proto::agents::{DecideApproval, DecisionInput, SessionId};
use isonomic_proto::files::{FileChange, ListChanges};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::permissions::{FolderAccess, GrantPermission, Grantable, LinkFolder};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::{many_turns_models, TestEngine, MANY_TURNS, MANY_TURNS_PRESET};

const CHAT: &str = "com.isonomic.chat";

fn manifest(id: &str, kits: &[&str]) -> Manifest {
    Manifest {
        id: id.into(),
        name: "App".into(),
        version: "0.1.0".into(),
        icon: "app".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess {
                kits: kits.iter().map(|k| k.to_string()).collect(),
                ..Default::default()
            }),
            models: Some(many_turns_models()),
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

/// The kit replaces only a file the session read in full at the version
/// there now, so the model reads `path` first (a new file's read fails,
/// and changes nothing).
async fn write(engine: &TestEngine, app: &AppClient, session: &SessionId, path: &str, text: &str) {
    let read = format!("{{\"path\":\"{path}\"}}");
    let input = format!("{{\"path\":\"{path}\",\"text\":\"{text}\"}}");
    engine
        .agents()
        .with(|host| host.model.calls(&[("read_file", &read)]));
    act(engine, app, session, "write_file", &input).await;
}

/// A session on a preset that does not compact these tests' turns.
async fn session(app: &AppClient) -> SessionId {
    let agents = app.agents();
    agents.put_preset(MANY_TURNS_PRESET).await.unwrap();
    agents.create(MANY_TURNS).await.unwrap()
}

/// Every change of `app`, newest first.
async fn listed(engine: &TestEngine) -> Vec<FileChange> {
    let list = ListChanges {
        app: Some(CHAT.into()),
        ..Default::default()
    };
    engine.client().files().changes(list).await.unwrap().items
}

#[tokio::test]
async fn an_edit_made_outside_stops_the_undo_until_the_person_overwrites() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().put(&folder, "notes.md", "one");
    let before = engine.files().snapshot(&folder);
    let session = session(&chat).await;
    write(&engine, &chat, &session, "Design/notes.md", "two").await;
    let change = listed(&engine).await[0].clone();
    // The person edits the file themselves.
    engine.files().put(&folder, "notes.md", "mine");
    let files = engine.client().files();
    let refused = files.undo(CHAT, &change.id).await;
    let Err(ClientError::Engine(e)) = refused else {
        panic!("undone over the person's edit: {refused:?}")
    };
    assert_eq!(e.code, ErrorCode::UndoConflict);
    assert!(e.message.contains("Design/notes.md"), "{}", e.message);
    // Nothing was written, and the change can still be undone.
    assert_eq!(
        engine.files().read(&folder, "notes.md").as_deref(),
        Some("mine")
    );
    assert!(listed(&engine).await[0].can_undo());
    let undone = files.undo_overwriting(CHAT, &change.id).await.unwrap();
    assert!(undone.undone);
    assert_eq!(engine.files().snapshot(&folder), before);
}

/// A trashed file's place must still be empty, and a moved file must
/// still be where the move put it, as the move left it.
#[tokio::test]
async fn a_trash_and_a_move_check_what_is_at_their_places() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().put(&folder, "old.md", "old");
    engine.files().put(&folder, "notes.md", "one");
    let session = session(&chat).await;
    act(
        &engine,
        &chat,
        &session,
        "trash_path",
        r#"{"path":"Design/old.md"}"#,
    )
    .await;
    let moved = r#"{"from":"Design/notes.md","to":"Design/kept.md"}"#;
    act(&engine, &chat, &session, "move_path", moved).await;
    let changes = listed(&engine).await;
    let (moved, trashed) = (&changes[0], &changes[1]);
    // Something new where the trashed file was; the moved file edited.
    engine.files().put(&folder, "old.md", "new");
    engine.files().put(&folder, "kept.md", "edited");
    let files = engine.client().files();
    for change in [trashed, moved] {
        let refused = files.undo(CHAT, &change.id).await;
        assert_eq!(code(refused), ErrorCode::UndoConflict, "{change:?}");
    }
    assert_eq!(
        engine.files().read(&folder, "old.md").as_deref(),
        Some("new")
    );
    assert_eq!(
        engine.files().read(&folder, "kept.md").as_deref(),
        Some("edited")
    );
    assert_eq!(engine.files().read(&folder, "notes.md"), None);
    files.undo_overwriting(CHAT, &moved.id).await.unwrap();
    assert_eq!(
        engine.files().read(&folder, "notes.md").as_deref(),
        Some("one")
    );
    assert_eq!(engine.files().read(&folder, "kept.md"), None);
}

/// A later recorded change is `changed_since`, with or without
/// `overwrite`; an edit made outside is `undo_conflict`. Two changes one
/// turn made to one file undo cleanly, newest first.
#[tokio::test]
async fn a_recorded_later_change_is_not_a_conflict() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().put(&folder, "notes.md", "one");
    let before = engine.files().snapshot(&folder);
    let session = session(&chat).await;
    // The first change asks; the answer is remembered for the session.
    write(&engine, &chat, &session, "Design/notes.md", "two").await;
    let three = r#"{"path":"Design/notes.md","text":"three"}"#;
    let four = r#"{"path":"Design/notes.md","text":"four"}"#;
    engine.agents().advance(1);
    engine.agents().with(|host| {
        host.model
            .calls(&[("write_file", three), ("write_file", four)])
    });
    chat.agents().send_text(&session, "Go on.").await.unwrap();
    assert_eq!(
        engine.files().read(&folder, "notes.md").as_deref(),
        Some("four")
    );
    let changes = listed(&engine).await;
    assert_eq!(changes.len(), 3);
    let files = engine.client().files();
    for older in &changes[1..] {
        let plain = files.undo(CHAT, &older.id).await;
        assert_eq!(code(plain), ErrorCode::ChangedSince);
        let forced = files.undo_overwriting(CHAT, &older.id).await;
        assert_eq!(code(forced), ErrorCode::ChangedSince);
    }
    for change in &changes {
        files.undo(CHAT, &change.id).await.unwrap();
    }
    assert_eq!(engine.files().snapshot(&folder), before);
}

/// One turn moves a folder and then writes into it where it went. The
/// place the move left empty is watched from the start, so the person's
/// file there stops the move's undo even after the write is undone.
#[tokio::test]
async fn a_place_no_later_change_covers_is_watched_from_the_start() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().put(&folder, "icons/home.svg", "<svg/>");
    let session = session(&chat).await;
    // Each tool's first change asks; the answer is remembered for the
    // session.
    write(&engine, &chat, &session, "Design/first.md", "x").await;
    let first = r#"{"from":"Design/first.md","to":"Design/second.md"}"#;
    act(&engine, &chat, &session, "move_path", first).await;
    let moved = r#"{"from":"Design/icons","to":"Design/old"}"#;
    let wrote = r#"{"path":"Design/old/b.svg","text":"b"}"#;
    engine.agents().advance(1);
    engine.agents().with(|host| {
        host.model
            .calls(&[("move_path", moved), ("write_file", wrote)])
    });
    chat.agents().send_text(&session, "Go on.").await.unwrap();
    let changes = listed(&engine).await;
    let (write, moved) = (&changes[0], &changes[1]);
    assert_eq!(moved.to.as_deref(), Some("Design/old"));
    engine.files().put(&folder, "icons/mine.svg", "mine");
    let files = engine.client().files();
    assert_eq!(
        code(files.undo(CHAT, &moved.id).await),
        ErrorCode::ChangedSince
    );
    files.undo(CHAT, &write.id).await.unwrap();
    let refused = files.undo(CHAT, &moved.id).await;
    let Err(ClientError::Engine(e)) = refused else {
        panic!("undone over the person's file: {refused:?}")
    };
    assert_eq!(e.code, ErrorCode::UndoConflict);
    assert!(e.message.contains("Design/icons"), "{}", e.message);
    assert_eq!(
        engine.files().read(&folder, "icons/mine.svg").as_deref(),
        Some("mine")
    );
    assert_eq!(
        engine.files().read(&folder, "old/home.svg").as_deref(),
        Some("<svg/>")
    );
}

/// Run two files tools in one turn of a session whose answers for both
/// are remembered, then have the person put a file and undo the second
/// change: the first change's undo must stop at the person's file.
async fn one_turn(first: (&str, &str), second: (&str, &str), mine: &str, place: &str) {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().put(&folder, "icons/home.svg", "<svg/>");
    engine.files().put(&folder, "a/c/deep.md", "deep");
    engine.files().put(&folder, "x.md", "x");
    let session = session(&chat).await;
    // Each tool's first change asks; the answer is remembered.
    write(&engine, &chat, &session, "Design/first.md", "x").await;
    let warm = r#"{"from":"Design/first.md","to":"Design/second.md"}"#;
    act(&engine, &chat, &session, "move_path", warm).await;
    act(
        &engine,
        &chat,
        &session,
        "trash_path",
        r#"{"path":"Design/x.md"}"#,
    )
    .await;
    engine.agents().advance(1);
    engine
        .agents()
        .with(|host| host.model.calls(&[first, second]));
    chat.agents().send_text(&session, "Go on.").await.unwrap();
    let changes = listed(&engine).await;
    assert_eq!(changes.len(), 5, "{changes:?}");
    let (later, earlier) = (&changes[0], &changes[1]);
    engine.files().put(&folder, mine, "mine");
    let files = engine.client().files();
    files.undo(CHAT, &later.id).await.unwrap();
    let refused = files.undo(CHAT, &earlier.id).await;
    let Err(ClientError::Engine(e)) = refused else {
        panic!("undone over the person's file: {refused:?}")
    };
    assert_eq!(e.code, ErrorCode::UndoConflict);
    assert!(e.message.contains(place), "{}", e.message);
    assert_eq!(engine.files().read(&folder, mine).as_deref(), Some("mine"));
    // Once the person confirms, the undo goes over their file, which goes
    // to the Trash, not away.
    let forced = files.undo_overwriting(CHAT, &earlier.id).await;
    assert!(forced.is_ok(), "{forced:?}");
    assert_eq!(engine.files().read(&folder, mine), None);
    let trashed = engine.files().trashed(&folder);
    let holds = |t: &String| mine == t || mine.starts_with(&format!("{t}/"));
    assert!(trashed.iter().any(holds), "{trashed:?}");
    let overwritten = engine.files().overwritten();
    let [(id, moved)] = overwritten.as_slice() else {
        panic!("one overwrite: {overwritten:?}")
    };
    assert_eq!(*id, earlier.id);
    assert!(moved.iter().any(holds), "{moved:?}");
}

/// An overwrite is all or nothing: where a folder above one end of a move
/// is now a file, it is refused, and the other end, edited since, keeps
/// the person's text.
#[tokio::test]
async fn an_overwrite_refused_at_one_end_of_a_move_changes_neither() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT);
    let folder = link(&engine, CHAT, "Design").await;
    engine.files().put(&folder, "e/x.md", "one");
    let session = session(&chat).await;
    let moved = r#"{"from":"Design/e/x.md","to":"Design/y.md"}"#;
    act(&engine, &chat, &session, "move_path", moved).await;
    let change = listed(&engine).await[0].clone();
    // The person edits the moved file and puts a file where e was.
    engine.files().put(&folder, "y.md", "mine");
    engine.files().put(&folder, "e", "a file");
    let before = engine.files().snapshot(&folder);
    let files = engine.client().files();
    let forced = files.undo_overwriting(CHAT, &change.id).await;
    let Err(ClientError::Engine(e)) = forced else {
        panic!("undone under a file: {forced:?}")
    };
    assert_eq!(e.code, ErrorCode::UndoConflict, "{}", e.message);
    assert_eq!(engine.files().snapshot(&folder), before);
    assert_eq!(
        engine.files().read(&folder, "y.md").as_deref(),
        Some("mine")
    );
    assert!(engine.files().trashed(&folder).is_empty());
    assert!(engine.files().overwritten().is_empty());
    assert!(listed(&engine).await[0].can_undo());
}

#[tokio::test]
async fn a_file_put_where_a_folder_was_moved_to_stops_the_moves_undo() {
    let moved = r#"{"from":"Design/icons","to":"Design/old"}"#;
    let wrote = r#"{"path":"Design/old/b.svg","text":"b"}"#;
    let (first, second) = (("move_path", moved), ("write_file", wrote));
    one_turn(first, second, "old/mine.svg", "Design/old").await;
}

#[tokio::test]
async fn a_file_put_where_a_folder_was_trashed_stops_the_trashs_undo() {
    let trashed = r#"{"path":"Design/icons"}"#;
    let wrote = r#"{"path":"Design/icons/a.svg","text":"a"}"#;
    let (first, second) = (("trash_path", trashed), ("write_file", wrote));
    one_turn(first, second, "icons/mine.svg", "Design/icons").await;
}

#[tokio::test]
async fn a_file_put_in_a_moved_folder_stops_its_undo_after_a_move_out_of_it() {
    let moved = r#"{"from":"Design/a","to":"Design/b"}"#;
    let out = r#"{"from":"Design/b/c","to":"Design/d"}"#;
    let (first, second) = (("move_path", moved), ("move_path", out));
    one_turn(first, second, "b/mine.md", "Design/b").await;
}

/// The same turns with nothing put in between undo cleanly, newest first.
#[tokio::test]
async fn changes_of_one_turn_undo_cleanly_when_nothing_else_changed() {
    let turns = [
        [
            ("move_path", r#"{"from":"Design/icons","to":"Design/old"}"#),
            ("write_file", r#"{"path":"Design/old/b.svg","text":"b"}"#),
        ],
        [
            ("trash_path", r#"{"path":"Design/icons"}"#),
            ("write_file", r#"{"path":"Design/icons/a.svg","text":"a"}"#),
        ],
        [
            ("move_path", r#"{"from":"Design/a","to":"Design/b"}"#),
            ("move_path", r#"{"from":"Design/b/c","to":"Design/d"}"#),
        ],
    ];
    for turn in turns {
        let engine = TestEngine::new();
        let chat = app(&engine, CHAT);
        let folder = link(&engine, CHAT, "Design").await;
        engine.files().put(&folder, "icons/home.svg", "<svg/>");
        engine.files().put(&folder, "a/c/deep.md", "deep");
        engine.files().put(&folder, "x.md", "x");
        let before = engine.files().snapshot(&folder);
        let session = session(&chat).await;
        write(&engine, &chat, &session, "Design/first.md", "x").await;
        let warm = r#"{"from":"Design/first.md","to":"Design/second.md"}"#;
        act(&engine, &chat, &session, "move_path", warm).await;
        act(
            &engine,
            &chat,
            &session,
            "trash_path",
            r#"{"path":"Design/x.md"}"#,
        )
        .await;
        engine.agents().advance(1);
        engine.agents().with(|host| host.model.calls(&turn));
        chat.agents().send_text(&session, "Go on.").await.unwrap();
        let changes = listed(&engine).await;
        assert_eq!(changes.len(), 5, "{changes:?}");
        for change in &changes {
            let done = engine.client().files().undo(CHAT, &change.id).await;
            assert!(done.is_ok(), "{change:?}: {done:?}");
        }
        assert_eq!(engine.files().snapshot(&folder), before);
    }
}
