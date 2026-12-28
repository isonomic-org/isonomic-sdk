// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The undo's check against edits made since, where one turn changes the
//! same places several times over, and where two sessions change one file
//! at the same clock time. Whatever the person puts in between two undos,
//! and wherever, the next undo that would go over it stops.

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

/// Every change of `app`, newest first.
async fn listed(engine: &TestEngine) -> Vec<FileChange> {
    let list = ListChanges {
        app: Some(CHAT.into()),
        ..Default::default()
    };
    engine.client().files().changes(list).await.unwrap().items
}

const WRITE: &str = "write_file";
const READ: &str = "read_file";
/// A whole read of `n.md`, which a write over it needs first.
const READ_N: (&str, &str) = (READ, r#"{"path":"Design/n.md"}"#);
const MOVE: &str = "move_path";
const TRASH: &str = "trash_path";

/// A folder with a few files, and a session whose answers for every
/// changing tool are remembered: its turns run unasked. The folder as it
/// then is comes back too.
type Folder = Vec<(String, Option<String>)>;

async fn ready(engine: &TestEngine) -> (AppClient, String, SessionId, Folder) {
    let chat = app(engine, CHAT);
    let folder = link(engine, CHAT, "Design").await;
    engine.files().put(&folder, "icons/home.svg", "<svg/>");
    engine.files().put(&folder, "n.md", "zero");
    engine.files().put(&folder, "x.md", "x");
    chat.agents().put_preset(MANY_TURNS_PRESET).await.unwrap();
    let session = chat.agents().create(MANY_TURNS).await.unwrap();
    write(engine, &chat, &session, "Design/first.md", "x").await;
    let warm = r#"{"from":"Design/first.md","to":"Design/second.md"}"#;
    act(engine, &chat, &session, MOVE, warm).await;
    act(engine, &chat, &session, TRASH, r#"{"path":"Design/x.md"}"#).await;
    // The kit replaces only a file the session has read in full.
    act(engine, &chat, &session, READ_N.0, READ_N.1).await;
    let before = engine.files().snapshot(&folder);
    (chat, folder, session, before)
}

/// Run `calls` in one turn; the changes it made, newest first.
async fn turn(
    engine: &TestEngine,
    chat: &AppClient,
    session: &SessionId,
    calls: &[(&str, &str)],
) -> Vec<FileChange> {
    let had = listed(engine).await.len();
    engine.agents().with(|host| host.model.calls(calls));
    chat.agents().send_text(session, "Go on.").await.unwrap();
    let mut changes = listed(engine).await;
    changes.truncate(changes.len() - had);
    let changing = calls.iter().filter(|(tool, _)| *tool != READ).count();
    assert_eq!(changes.len(), changing, "{changes:?}");
    changes
}

/// The undo is refused over the person's file at `place`, by `code`.
async fn stops(engine: &TestEngine, change: &FileChange, wanted: ErrorCode, place: &str) {
    let refused = engine.client().files().undo(CHAT, &change.id).await;
    let Err(ClientError::Engine(e)) = refused else {
        panic!("undone over the person's file: {refused:?}")
    };
    assert_eq!(e.code, wanted, "{}", e.message);
    assert!(e.message.contains(place), "{}", e.message);
}

async fn undo(engine: &TestEngine, change: &FileChange) {
    let done = engine.client().files().undo(CHAT, &change.id).await;
    assert!(done.is_ok(), "{change:?}: {done:?}");
}

const TRASH_WRITE_TRASH: [(&str, &str); 3] = [
    (TRASH, r#"{"path":"Design/icons"}"#),
    (WRITE, r#"{"path":"Design/icons/a.svg","text":"a"}"#),
    (TRASH, r#"{"path":"Design/icons"}"#),
];

const MOVE_WRITE_TRASH: [(&str, &str); 3] = [
    (MOVE, r#"{"from":"Design/icons","to":"Design/old"}"#),
    (WRITE, r#"{"path":"Design/old/b.svg","text":"b"}"#),
    (TRASH, r#"{"path":"Design/old"}"#),
];

const WRITE_THRICE: [(&str, &str); 3] = [
    (WRITE, r#"{"path":"Design/n.md","text":"one"}"#),
    (WRITE, r#"{"path":"Design/n.md","text":"two"}"#),
    (WRITE, r#"{"path":"Design/n.md","text":"three"}"#),
];

/// One turn trashes a folder, writes into it anew and trashes it again.
/// A file the person puts there after the last trash is undone stops the
/// first trash's undo, though the write's undo in between goes through.
#[tokio::test]
async fn a_file_put_between_undos_stops_the_first_trash_of_a_folder_trashed_twice() {
    let engine = TestEngine::new();
    let (chat, folder, session, _) = ready(&engine).await;
    let changes = turn(&engine, &chat, &session, &TRASH_WRITE_TRASH).await;
    let [again, wrote, first] = changes.as_slice() else {
        panic!("three changes")
    };
    stops(&engine, first, ErrorCode::ChangedSince, "Design/icons").await;
    undo(&engine, again).await;
    engine.files().put(&folder, "icons/mine.svg", "mine");
    stops(&engine, first, ErrorCode::ChangedSince, "Design/icons").await;
    undo(&engine, wrote).await;
    stops(&engine, first, ErrorCode::UndoConflict, "Design/icons").await;
    let read = |path: &str| engine.files().read(&folder, path);
    assert_eq!(read("icons/mine.svg").as_deref(), Some("mine"));
    assert_eq!(read("icons/home.svg"), None);
    // Once the person confirms, the trash comes back over their file,
    // which goes to the Trash, not away.
    let files = engine.client().files();
    let forced = files.undo_overwriting(CHAT, &first.id).await;
    assert!(forced.is_ok(), "{forced:?}");
    assert_eq!(read("icons/mine.svg"), None);
    assert_eq!(read("icons/home.svg").as_deref(), Some("<svg/>"));
    let trashed = engine.files().trashed(&folder);
    assert_eq!(trashed, TRASHED_MINE, "{trashed:?}");
    let moved = vec!["icons".to_string()];
    assert_eq!(engine.files().overwritten(), [(first.id.clone(), moved)]);
}

/// The Trash after the overwrite: the file trashed while getting ready,
/// and the folder that held the person's icons/mine.svg, moved out of
/// the way whole.
const TRASHED_MINE: [&str; 2] = ["x.md", "icons"];

/// One turn moves a folder, writes into it where it went and trashes it
/// there: the same, at the place the move went to.
#[tokio::test]
async fn a_file_put_between_undos_stops_the_move_of_a_folder_then_trashed() {
    let engine = TestEngine::new();
    let (chat, folder, session, _) = ready(&engine).await;
    let changes = turn(&engine, &chat, &session, &MOVE_WRITE_TRASH).await;
    let [trashed, wrote, moved] = changes.as_slice() else {
        panic!("three changes")
    };
    undo(&engine, trashed).await;
    engine.files().put(&folder, "old/mine.svg", "mine");
    undo(&engine, wrote).await;
    stops(&engine, moved, ErrorCode::UndoConflict, "Design/old").await;
    let read = |path: &str| engine.files().read(&folder, path);
    assert_eq!(read("old/mine.svg").as_deref(), Some("mine"));
    assert_eq!(read("old/home.svg").as_deref(), Some("<svg/>"));
    assert_eq!(read("icons/home.svg"), None);
}

/// With nothing put in between, each of these turns undoes cleanly,
/// newest first, back to the folder as it began.
#[tokio::test]
async fn three_changes_of_one_turn_on_one_place_undo_cleanly() {
    for calls in [TRASH_WRITE_TRASH, MOVE_WRITE_TRASH, WRITE_THRICE] {
        let engine = TestEngine::new();
        let (chat, folder, session, before) = ready(&engine).await;
        for change in turn(&engine, &chat, &session, &calls).await {
            undo(&engine, &change).await;
        }
        assert_eq!(engine.files().snapshot(&folder), before, "{calls:?}");
    }
}

/// The person's file stops whichever undo comes next over it: put before
/// the first undo, between the first and the second, or between the
/// second and the third, at each place the turn touched.
#[tokio::test]
async fn a_file_put_before_any_of_three_undos_stops_the_next_one_over_it() {
    // (the turn, how many undos go first, the file put, the place named)
    let cases = [
        (TRASH_WRITE_TRASH, 0, "icons/mine.svg", "Design/icons"),
        (TRASH_WRITE_TRASH, 1, "icons/a.svg", "Design/icons/a.svg"),
        (TRASH_WRITE_TRASH, 1, "icons/mine.svg", "Design/icons"),
        (TRASH_WRITE_TRASH, 2, "icons/mine.svg", "Design/icons"),
        (TRASH_WRITE_TRASH, 2, "icons", "Design/icons"),
        (MOVE_WRITE_TRASH, 0, "old/mine.svg", "Design/old"),
        (MOVE_WRITE_TRASH, 1, "old/b.svg", "Design/old/b.svg"),
        (MOVE_WRITE_TRASH, 1, "old/home.svg", "Design/old"),
        (MOVE_WRITE_TRASH, 2, "icons/mine.svg", "Design/icons"),
        (MOVE_WRITE_TRASH, 2, "old/home.svg", "Design/old"),
        (WRITE_THRICE, 0, "n.md", "Design/n.md"),
        (WRITE_THRICE, 1, "n.md", "Design/n.md"),
        (WRITE_THRICE, 2, "n.md", "Design/n.md"),
    ];
    for (calls, first, mine, place) in cases {
        let engine = TestEngine::new();
        let (chat, folder, session, _) = ready(&engine).await;
        let changes = turn(&engine, &chat, &session, &calls).await;
        for change in &changes[..first] {
            undo(&engine, change).await;
        }
        engine.files().put(&folder, mine, "mine");
        // Undo on, newest first, until one stops; it must be an undo
        // whose places hold the person's file, and stop before writing.
        let mut stopped = false;
        for change in &changes[first..] {
            let done = engine.client().files().undo(CHAT, &change.id).await;
            if let Err(ClientError::Engine(e)) = done {
                assert_eq!(e.code, ErrorCode::UndoConflict, "{calls:?} {first} {mine}");
                assert!(e.message.contains(place), "{mine}: {}", e.message);
                stopped = true;
                break;
            }
        }
        assert!(stopped, "undone over {mine} after {first} undos: {calls:?}");
        let kept = engine.files().read(&folder, mine);
        assert_eq!(kept.as_deref(), Some("mine"), "{calls:?} {first} {mine}");
    }
}

/// Three writes to one file in one turn, the person editing between each
/// pair of undos: every undo stops, and goes on only when told to.
#[tokio::test]
async fn an_edit_between_each_pair_of_undos_stops_each_one() {
    let engine = TestEngine::new();
    let (chat, folder, session, before) = ready(&engine).await;
    let changes = turn(&engine, &chat, &session, &WRITE_THRICE).await;
    let files = engine.client().files();
    for (change, left) in changes.iter().zip(["two", "one", "zero"]) {
        engine.files().put(&folder, "n.md", "mine");
        stops(&engine, change, ErrorCode::UndoConflict, "Design/n.md").await;
        assert_eq!(
            engine.files().read(&folder, "n.md").as_deref(),
            Some("mine")
        );
        files.undo_overwriting(CHAT, &change.id).await.unwrap();
        assert_eq!(engine.files().read(&folder, "n.md").as_deref(), Some(left));
    }
    assert_eq!(engine.files().snapshot(&folder), before);
}

/// Two sessions write one file at the same clock time. The later write is
/// the later change whichever session made it, so its undo meets the
/// person's edit and stops, and the earlier write waits for it.
#[tokio::test]
async fn changes_at_one_clock_time_keep_the_order_they_were_made_in() {
    for later_first in [false, true] {
        let engine = TestEngine::new();
        let chat = app(&engine, CHAT);
        let folder = link(&engine, CHAT, "Design").await;
        engine.files().put(&folder, "notes.md", "one");
        let one = chat.agents().create("test").await.unwrap();
        let two = chat.agents().create("test").await.unwrap();
        let (early, late) = match later_first {
            true => (&two, &one),
            false => (&one, &two),
        };
        // Each session's first change asks, so each takes a turn of its
        // own and an answer; the clock never moves.
        for (session, text) in [(early, "two"), (late, "three")] {
            let input = format!("{{\"path\":\"Design/notes.md\",\"text\":\"{text}\"}}");
            let read = r#"{"path":"Design/notes.md"}"#;
            engine.agents().with(|host| {
                host.model.calls(&[(READ, read)]);
                host.model.calls(&[(WRITE, &input)]);
            });
            chat.agents().send_text(session, "Go on.").await.unwrap();
            for pending in chat.agents().approvals(None).await.unwrap() {
                let approval = pending.request.approval.clone();
                let person = engine.agents().user_action(Some(CHAT), session, &approval);
                let decide = DecideApproval {
                    session: session.clone(),
                    approval,
                    decision: DecisionInput::Allow,
                    user_action: Some(person),
                    remember: None,
                };
                chat.agents().decide_with(decide).await.unwrap();
            }
        }
        let changes = listed(&engine).await;
        assert_eq!(changes[0].at, changes[1].at, "the same clock time");
        assert_eq!((&changes[0].session, &changes[1].session), (late, early));
        engine.files().put(&folder, "notes.md", "mine");
        stops(
            &engine,
            &changes[0],
            ErrorCode::UndoConflict,
            "Design/notes.md",
        )
        .await;
        stops(
            &engine,
            &changes[1],
            ErrorCode::ChangedSince,
            "Design/notes.md",
        )
        .await;
        assert_eq!(
            engine.files().read(&folder, "notes.md").as_deref(),
            Some("mine")
        );
    }
}

/// The person edits a file between two turns that both change it. The
/// later change's undo puts the person's edit back; the earlier change's
/// undo then stops at it, since it is not what that change left.
#[tokio::test]
async fn an_edit_made_between_two_turns_stops_the_earlier_changes_undo() {
    let engine = TestEngine::new();
    let (chat, folder, session, _) = ready(&engine).await;
    let one = &turn(&engine, &chat, &session, &WRITE_THRICE[..1]).await[0];
    engine.files().put(&folder, "n.md", "mine");
    // The session reads the person's edit before it writes again.
    let again = [READ_N, WRITE_THRICE[1]];
    let two = &turn(&engine, &chat, &session, &again).await[0];
    stops(&engine, one, ErrorCode::ChangedSince, "Design/n.md").await;
    undo(&engine, two).await;
    assert_eq!(
        engine.files().read(&folder, "n.md").as_deref(),
        Some("mine")
    );
    stops(&engine, one, ErrorCode::UndoConflict, "Design/n.md").await;
    assert_eq!(
        engine.files().read(&folder, "n.md").as_deref(),
        Some("mine")
    );
}
