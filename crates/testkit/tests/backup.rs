// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Backups from the window: a folder and a schedule, a save with its
//! progress on the status subscription, the refusals a save meets (no
//! folder, one running, a disk not plugged in, another computer's
//! snapshot, a folder that lost one), and a restore on a new computer
//! from fetch to the engine's next start.

use isonomic_client::{Client, ClientError};
use isonomic_proto::backup::{Configure, Destination, Every, Snapshot, Work};
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest};
use isonomic_testkit::{
    TestEngine, BACKUP_NAME, COMPUTER, OTHER_COMPUTER, RESTORED_FILES, SNAPSHOT_BYTES,
};

const FOLDER: &str = "/Volumes/Backup/Isonomic";

fn here() -> Destination {
    Destination::folder(FOLDER)
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

async fn subscribed(shell: &Client) {
    let mut live = shell.live();
    live.wait_for(|l| l.system.is_some()).await.unwrap();
}

async fn with_folder() -> (TestEngine, Client) {
    let engine = TestEngine::new();
    let shell = engine.client();
    shell.backup().set_folder(FOLDER).await.unwrap();
    (engine, shell)
}

#[tokio::test]
async fn a_folder_and_a_schedule_are_kept() {
    let engine = TestEngine::new();
    let backup = engine.client().backup();
    let fresh = backup.get().await.unwrap();
    assert_eq!(fresh.destination, None);
    assert!(!fresh.automatic);
    assert_eq!(fresh.every, Every::Daily);
    // Automatic needs somewhere to go.
    let on = backup.set_automatic(true, Every::Daily).await;
    assert_eq!(code(on), ErrorCode::BackupNoDestination);
    let set = backup.set_folder(FOLDER).await.unwrap();
    let folder = Destination::Folder {
        path: FOLDER.into(),
    };
    assert_eq!(set.destination, Some(folder.clone()));
    let on = backup.set_automatic(true, Every::Weekly).await.unwrap();
    assert!(on.automatic);
    assert_eq!(on.every, Every::Weekly);
    assert!(on.next_at.is_some());
    // A field left out stays.
    let same = backup.configure(Configure::default()).await.unwrap();
    assert_eq!(same, on);
    let off = backup.set_automatic(false, Every::Weekly).await.unwrap();
    assert_eq!(off.next_at, None);
    assert_eq!(off.destination, Some(folder));
    assert_eq!(engine.backup().get(), off);
}

#[tokio::test]
async fn a_folder_must_be_a_full_path() {
    let engine = TestEngine::new();
    let backup = engine.client().backup();
    for bad in ["Backups", "/a/../b", ""] {
        assert_eq!(code(backup.set_folder(bad).await), ErrorCode::BadRequest);
        assert_eq!(
            code(backup.snapshots(Some(&Destination::folder(bad))).await),
            ErrorCode::BadRequest
        );
    }
    assert_eq!(backup.get().await.unwrap().destination, None);
}

#[tokio::test]
async fn a_save_shows_its_progress_and_ends_with_the_snapshot() {
    let (engine, shell) = with_folder().await;
    subscribed(&shell).await;
    let backup = shell.backup();
    let mut changes = backup.changes();
    engine.backup().hold();
    let saving = tokio::spawn({
        let backup = backup.clone();
        async move { backup.now(None).await }
    });
    let running = changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.running.is_some()))
        .await
        .unwrap()
        .clone()
        .unwrap();
    let progress = running.running.unwrap();
    assert_eq!(progress.what, Work::Saving);
    assert_eq!(progress.total, Some(SNAPSHOT_BYTES));
    engine.backup().progress(SNAPSHOT_BYTES / 2);
    let half = changes
        .wait_for(|b| {
            b.as_ref()
                .is_some_and(|b| b.running.as_ref().is_some_and(|r| r.done > 0))
        })
        .await
        .unwrap()
        .clone()
        .unwrap();
    assert_eq!(half.running.unwrap().done, SNAPSHOT_BYTES / 2);
    // One at a time.
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupRunning);
    assert_eq!(
        code(backup.restore_cancel().await),
        ErrorCode::BackupRunning
    );
    engine.backup().release();
    let snapshot = saving.await.unwrap().unwrap();
    assert_eq!(snapshot.backup, BACKUP_NAME);
    assert_eq!(snapshot.computer.as_deref(), Some(COMPUTER));
    let done = changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.running.is_none()))
        .await
        .unwrap()
        .clone()
        .unwrap();
    assert_eq!(done.last, Some(snapshot.clone()));
    assert_eq!(done.problem, None);
    let listed = backup.snapshots(None).await.unwrap();
    assert_eq!(listed.items.first(), Some(&snapshot));
    assert_eq!(listed.as_of, None, "a folder proves nothing");
}

#[tokio::test]
async fn snapshots_count_up_and_list_newest_first() {
    let (_engine, shell) = with_folder().await;
    let backup = shell.backup();
    let first = backup.now(None).await.unwrap();
    let second = backup.now(None).await.unwrap();
    assert_eq!((first.number, second.number), (1, 2));
    let listed = backup.snapshots(None).await.unwrap().items;
    assert_eq!(listed, vec![second.clone(), first]);
    assert_eq!(backup.get().await.unwrap().last, Some(second));
}

#[tokio::test]
async fn a_save_needs_a_folder_that_is_there() {
    let engine = TestEngine::new();
    let backup = engine.client().backup();
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupNoDestination);
    backup.set_folder(FOLDER).await.unwrap();
    engine.backup().unplug(&here());
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupUnreachable);
    let problem = backup.get().await.unwrap().problem.unwrap();
    assert_eq!(problem.code, ErrorCode::BackupUnreachable);
    assert!(problem.message.contains(FOLDER));
    assert_eq!(
        code(backup.snapshots(None).await),
        ErrorCode::BackupUnreachable
    );
    engine.backup().plug(&here());
    backup.now(None).await.unwrap();
    assert_eq!(
        backup.get().await.unwrap().problem,
        None,
        "cleared by a save"
    );
}

#[tokio::test]
async fn another_computers_snapshot_is_never_written_over() {
    let (engine, shell) = with_folder().await;
    let backup = shell.backup();
    backup.now(None).await.unwrap();
    let theirs = engine.backup().other_computer_saves(&here());
    assert_eq!(theirs.computer.as_deref(), Some(OTHER_COMPUTER));
    let refused = backup.now(None).await;
    let Err(ClientError::Engine(error)) = refused else {
        panic!("expected a conflict, got {refused:?}");
    };
    assert_eq!(error.code, ErrorCode::BackupConflict);
    assert_eq!(
        error.snapshot.as_deref(),
        Some(&theirs),
        "the one to choose over"
    );
    // Only the snapshot the person chose.
    let wrong = backup.now(Some(theirs.number + 7)).await;
    assert_eq!(code(wrong), ErrorCode::BackupConflict);
    let on_top = backup.now(Some(theirs.number)).await.unwrap();
    assert_eq!(on_top.number, theirs.number + 1);
    assert_eq!(engine.backup().snapshots_in(&here()).len(), 3);
}

#[tokio::test]
async fn a_folder_that_lost_a_snapshot_is_not_saved_to() {
    let (engine, shell) = with_folder().await;
    let backup = shell.backup();
    backup.now(None).await.unwrap();
    engine.backup().lose_newest(&here());
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupWentBack);
    assert!(engine.backup().snapshots_in(&here()).is_empty());
}

fn old_computer() -> Snapshot {
    Snapshot {
        backup: "oldcapsule0002".into(),
        number: 4,
        made_at: 1_794_000_000,
        bytes: 900 << 20,
        computer: Some("Old laptop".into()),
    }
}

#[tokio::test]
async fn a_restore_is_fetched_then_put_in_place_on_the_next_start() {
    let engine = TestEngine::new();
    let shell = engine.client();
    subscribed(&shell).await;
    engine.backup().seed(&here(), old_computer());
    let backup = shell.backup();
    let found = backup.snapshots(Some(&here())).await.unwrap();
    assert_eq!(found.items, vec![old_computer()]);
    let mut changes = backup.changes();
    engine.backup().hold();
    let fetching = tokio::spawn({
        let backup = backup.clone();
        async move { backup.restore(&here(), &old_computer()).await }
    });
    let running = changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.running.is_some()))
        .await
        .unwrap()
        .clone()
        .unwrap();
    assert_eq!(running.running.unwrap().what, Work::Fetching);
    engine.backup().release();
    let ready = fetching.await.unwrap().unwrap();
    assert_eq!(ready.snapshot, old_computer());
    assert_eq!(ready.files, RESTORED_FILES);
    assert_eq!(backup.get().await.unwrap().restore, Some(ready.clone()));
    assert_eq!(engine.backup().start_again(), Some(ready));
    assert_eq!(backup.get().await.unwrap().restore, None);
    // The computer now holds what the restore brought.
    let again = backup.restore(&here(), &old_computer()).await;
    assert_eq!(code(again), ErrorCode::BackupNotFresh);
}

#[tokio::test]
async fn a_restore_meets_its_refusals_and_can_be_thrown_away() {
    let engine = TestEngine::new();
    let backup = engine.client().backup();
    engine.backup().seed(&here(), old_computer());
    let mut missing = old_computer();
    missing.number = 9;
    assert_eq!(
        code(backup.restore(&here(), &missing).await),
        ErrorCode::NotFound
    );
    engine.backup().set_key(false);
    let no_key = backup.restore(&here(), &old_computer()).await;
    assert_eq!(code(no_key), ErrorCode::BackupKeyMissing);
    engine.backup().set_key(true);
    engine.backup().set_used(true);
    let used = backup.restore(&here(), &old_computer()).await;
    assert_eq!(code(used), ErrorCode::BackupNotFresh);
    engine.backup().set_used(false);
    let newer = isonomic_proto::WireError::new(ErrorCode::BackupRefused, "made by a newer version");
    engine.fail_next("backup.restore", newer);
    let refused = backup.restore(&here(), &old_computer()).await;
    assert_eq!(code(refused), ErrorCode::BackupRefused);
    backup.restore(&here(), &old_computer()).await.unwrap();
    backup.restore_cancel().await.unwrap();
    assert_eq!(backup.get().await.unwrap().restore, None);
    assert_eq!(
        engine.backup().start_again(),
        None,
        "nothing to put in place"
    );
}

#[tokio::test]
async fn no_app_reaches_the_backup() {
    let engine = TestEngine::new();
    let app = engine.app_client(&Manifest {
        id: "com.isonomic.notes".into(),
        name: "Notes".into(),
        version: "0.1.0".into(),
        icon: "note".into(),
        capabilities: Capabilities::default(),
        schemas: vec![],
    });
    let get = app.call(Call::BackupGet(Default::default())).await;
    assert_eq!(code(get), ErrorCode::CapabilityDenied);
    let now = app.call(Call::BackupNow(Default::default())).await;
    assert_eq!(code(now), ErrorCode::CapabilityDenied);
}

#[tokio::test]
async fn a_running_fetch_can_be_stopped() {
    let engine = TestEngine::new();
    let shell = engine.client();
    subscribed(&shell).await;
    engine.backup().seed(&here(), old_computer());
    let backup = shell.backup();
    let mut changes = backup.changes();
    engine.backup().hold();
    let fetching = tokio::spawn({
        let backup = backup.clone();
        async move { backup.restore(&here(), &old_computer()).await }
    });
    changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.running.is_some()))
        .await
        .unwrap();
    backup.restore_cancel().await.unwrap();
    let stopped = fetching.await.unwrap();
    assert_eq!(code(stopped), ErrorCode::BackupCancelled);
    let after = backup.get().await.unwrap();
    assert_eq!((after.running, after.restore), (None, None));
    // Nothing is left held: the next fetch runs once released.
    engine.backup().release();
    backup.restore(&here(), &old_computer()).await.unwrap();
}

#[tokio::test]
async fn a_cancel_stops_only_its_own_fetch() {
    let engine = TestEngine::new();
    let shell = engine.client();
    subscribed(&shell).await;
    engine.backup().seed(&here(), old_computer());
    let backup = shell.backup();
    let mut changes = backup.changes();
    engine.backup().hold();
    let first = tokio::spawn({
        let backup = backup.clone();
        async move { backup.restore(&here(), &old_computer()).await }
    });
    changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.running.is_some()))
        .await
        .unwrap();
    backup.restore_cancel().await.unwrap();
    // The window picks again before the stopped fetch has answered.
    let second = tokio::spawn({
        let backup = backup.clone();
        async move { backup.restore(&here(), &old_computer()).await }
    });
    assert_eq!(code(first.await.unwrap()), ErrorCode::BackupCancelled);
    // The second fetch still runs, held.
    let mut during = backup.get().await.unwrap();
    while during.running.is_none() {
        tokio::task::yield_now().await;
        during = backup.get().await.unwrap();
    }
    assert_eq!(during.running.map(|r| r.what), Some(Work::Fetching));
    assert!(!second.is_finished(), "a held fetch answered early");
    engine.backup().release();
    second.await.unwrap().unwrap();
    assert!(backup.get().await.unwrap().restore.is_some());
}

#[tokio::test]
async fn the_folder_stays_while_a_save_runs() {
    let (engine, shell) = with_folder().await;
    subscribed(&shell).await;
    let backup = shell.backup();
    let mut changes = backup.changes();
    engine.backup().hold();
    let saving = tokio::spawn({
        let backup = backup.clone();
        async move { backup.now(None).await }
    });
    changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.running.is_some()))
        .await
        .unwrap();
    let moved = backup.set_folder("/Volumes/Other/Isonomic").await;
    assert_eq!(code(moved), ErrorCode::BackupRunning);
    engine.backup().release();
    assert_eq!(saving.await.unwrap().unwrap().number, 1);
}

#[tokio::test]
async fn a_new_folder_starts_from_what_it_holds() {
    let (engine, shell) = with_folder().await;
    let backup = shell.backup();
    backup.now(None).await.unwrap();
    engine.backup().unplug(&here());
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupUnreachable);
    let moved = backup.set_folder("/Volumes/Other/Isonomic").await.unwrap();
    assert_eq!((moved.last, moved.problem), (None, None));
    assert_eq!(backup.now(None).await.unwrap().number, 1);
}

#[tokio::test]
async fn a_newer_schedule_and_an_unlisted_name_are_refused() {
    let engine = TestEngine::new();
    let backup = engine.client().backup();
    let newer = backup.set_automatic(false, Every::Unrecognized).await;
    assert_eq!(code(newer), ErrorCode::BadRequest);
    let mut odd = old_computer();
    odd.backup = "../heads".into();
    assert_eq!(
        code(backup.restore(&here(), &odd).await),
        ErrorCode::BadRequest
    );
}

#[tokio::test]
async fn a_cancel_after_release_still_stops_the_fetch() {
    // The fetch's task may already be past its wait when the cancel lands.
    for _ in 0..50 {
        let engine = TestEngine::new();
        engine.backup().seed(&here(), old_computer());
        let backup = engine.client().backup();
        engine.backup().hold();
        let fetching = tokio::spawn({
            let backup = backup.clone();
            async move { backup.restore(&here(), &old_computer()).await }
        });
        while engine.backup().get().running.is_none() {
            tokio::task::yield_now().await;
        }
        engine.backup().release();
        backup.restore_cancel().await.unwrap();
        let answer = fetching.await.unwrap();
        let kept = backup.get().await.unwrap().restore;
        // Either the fetch stopped, or it had ended and the cancel threw
        // its restore away: nothing is kept both ways.
        if let Err(error) = answer {
            assert_eq!(code::<()>(Err(error)), ErrorCode::BackupCancelled);
        }
        assert_eq!(kept, None);
    }
}
