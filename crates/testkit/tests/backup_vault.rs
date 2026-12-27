// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Backups to the account's Cloud Vault: it needs "Only this device" off,
//! shows its plan and use while it is the destination (on the status
//! subscription too), saves and lists as a folder does, refuses a save it
//! cannot reach or that would go back, and restores on a new computer.

use isonomic_client::{Client, ClientError};
use isonomic_proto::backup::{Destination, Plan, Snapshot, Vault};
use isonomic_proto::ErrorCode;
use isonomic_testkit::{TestEngine, BACKUP_NAME, SNAPSHOT_BYTES};

const VAULT: Destination = Destination::VAULT;

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

/// The shell's status subscription is up, so it hears `backup_change`.
async fn subscribed(shell: &Client) {
    let mut live = shell.live();
    live.wait_for(|l| l.system.is_some()).await.unwrap();
}

/// An engine with the remote switch on, backing up to Vault.
async fn to_vault() -> (TestEngine, Client) {
    let engine = TestEngine::new();
    engine.models().set_remote_enabled(true);
    let shell = engine.client();
    subscribed(&shell).await;
    shell.backup().set_destination(VAULT).await.unwrap();
    (engine, shell)
}

fn testing(used: u64) -> Option<Vault> {
    Some(Vault {
        plan: Plan::Testing,
        used,
    })
}

/// A snapshot another computer of the account left in Vault.
fn laptop_in_vault() -> Snapshot {
    Snapshot {
        backup: "laptopcapsule07".into(),
        number: 2,
        made_at: 1_794_100_000,
        bytes: 700 << 20,
        computer: Some("Laptop".into()),
    }
}

#[tokio::test]
async fn vault_needs_only_this_device_off_and_to_be_reached() {
    let engine = TestEngine::new();
    let backup = engine.client().backup();
    let off = backup.set_destination(VAULT).await;
    assert_eq!(code(off), ErrorCode::RemoteDisabled);
    assert_eq!(backup.get().await.unwrap().destination, None);
    assert_eq!(
        code(backup.snapshots(Some(&VAULT)).await),
        ErrorCode::RemoteDisabled
    );
    engine.models().set_remote_enabled(true);
    engine.backup().unplug(&VAULT);
    let away = backup.set_destination(VAULT).await;
    assert_eq!(code(away), ErrorCode::BackupUnreachable);
    engine.backup().plug(&VAULT);
    let set = backup.set_destination(VAULT).await.unwrap();
    assert_eq!(set.destination, Some(VAULT));
    assert_eq!(set.vault, testing(0));
    // Turned on again later, a save there is refused, and kept as the
    // problem.
    engine.models().set_remote_enabled(false);
    assert_eq!(code(backup.now(None).await), ErrorCode::RemoteDisabled);
    let problem = backup.get().await.unwrap().problem.unwrap();
    assert_eq!(problem.code, ErrorCode::RemoteDisabled);
}

#[tokio::test]
async fn a_save_to_vault_is_listed_and_counted() {
    let (engine, shell) = to_vault().await;
    let backup = shell.backup();
    let saved = backup.now(None).await.unwrap();
    assert_eq!((saved.backup.as_str(), saved.number), (BACKUP_NAME, 1));
    let now = backup.get().await.unwrap();
    assert_eq!(now.last, Some(saved.clone()));
    assert_eq!(now.vault, testing(SNAPSHOT_BYTES));
    let ours = backup.snapshots(None).await.unwrap();
    assert_eq!(ours.items, vec![saved.clone()]);
    // The test Vault makes no statement that the newest is the newest.
    assert_eq!(ours.as_of, None);
    let all = backup.snapshots(Some(&VAULT)).await.unwrap();
    assert_eq!(all.items, vec![saved]);
    assert_eq!(engine.backup().snapshots_in(&VAULT).len(), 1);
    // Another computer of the account saves there too; the shell hears
    // the new use.
    let mut changes = backup.changes();
    let theirs = engine.backup().other_computer_saves(&VAULT);
    // The borrow `wait_for` answers is dropped at once: the client could
    // not hand on the next change while it is held.
    let heard = changes
        .wait_for(|b| {
            b.as_ref()
                .is_some_and(|b| b.vault == testing(2 * SNAPSHOT_BYTES))
        })
        .await
        .is_ok();
    assert!(heard);
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupConflict);
    backup.now(Some(theirs.number)).await.unwrap();
    let used = backup.get().await.unwrap().vault;
    assert_eq!(used, testing(3 * SNAPSHOT_BYTES));
}

#[tokio::test]
async fn vault_out_of_reach_or_gone_back_is_not_saved_to() {
    let (engine, shell) = to_vault().await;
    let backup = shell.backup();
    engine.backup().unplug(&VAULT);
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupUnreachable);
    let problem = backup.get().await.unwrap().problem.unwrap();
    assert!(
        problem.message.contains("Cloud Vault"),
        "{}",
        problem.message
    );
    engine.backup().plug(&VAULT);
    backup.now(None).await.unwrap();
    engine.backup().lose_newest(&VAULT);
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupWentBack);
    assert_eq!(backup.get().await.unwrap().vault, testing(0));
    let moved = backup.set_folder("/Volumes/Backup").await.unwrap();
    assert_eq!(moved.vault, None);
    assert_eq!(moved.last, None);
}

#[tokio::test]
async fn a_new_computer_restores_from_vault() {
    let engine = TestEngine::new();
    engine.backup().seed(&VAULT, laptop_in_vault());
    let shell = engine.client();
    subscribed(&shell).await;
    let backup = shell.backup();
    let off = backup.restore(&VAULT, &laptop_in_vault()).await;
    assert_eq!(code(off), ErrorCode::RemoteDisabled);
    engine.models().set_remote_enabled(true);
    let found = backup.snapshots(Some(&VAULT)).await.unwrap();
    assert_eq!(found.items, vec![laptop_in_vault()]);
    // A folder is a place of its own: the snapshot is not there.
    let folder = Destination::folder("/Volumes/Backup");
    let elsewhere = backup.restore(&folder, &laptop_in_vault()).await;
    assert_eq!(code(elsewhere), ErrorCode::NotFound);
    // A held fetch from Vault stops on a cancel.
    engine.backup().hold();
    let fetching = tokio::spawn({
        let backup = backup.clone();
        async move { backup.restore(&VAULT, &laptop_in_vault()).await }
    });
    let mut changes = backup.changes();
    let started = changes.wait_for(|b| b.as_ref().is_some_and(|b| b.running.is_some()));
    started.await.unwrap();
    backup.restore_cancel().await.unwrap();
    assert_eq!(code(fetching.await.unwrap()), ErrorCode::BackupCancelled);
    engine.backup().release();
    let ready = backup.restore(&VAULT, &laptop_in_vault()).await.unwrap();
    assert_eq!(ready.snapshot, laptop_in_vault());
    assert_eq!(engine.backup().start_again(), Some(ready));
}

#[tokio::test]
async fn a_place_this_build_does_not_know_is_refused_before_it_is_sent() {
    let backup = TestEngine::new().client().backup();
    let unknown = Destination::Unrecognized;
    let listed = backup.snapshots(Some(&unknown)).await;
    assert_eq!(code(listed), ErrorCode::BadRequest);
    let fetched = backup.restore(&unknown, &laptop_in_vault()).await;
    assert_eq!(code(fetched), ErrorCode::BadRequest);
}
