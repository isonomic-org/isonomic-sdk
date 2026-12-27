// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Backups to the account's Cloud Vault: it needs "Only this device" off,
//! shows its plan and use while it is the destination, saves and lists as
//! a folder does, refuses a save it cannot reach, and restores on a new
//! computer.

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

/// An engine with the remote switch on, backing up to Vault.
async fn to_vault() -> (TestEngine, Client) {
    let engine = TestEngine::new();
    engine.models().set_remote_enabled(true);
    let shell = engine.client();
    shell.backup().set_destination(VAULT).await.unwrap();
    (engine, shell)
}

fn testing(used: u64) -> Option<Vault> {
    Some(Vault {
        plan: Plan::Testing,
        used,
    })
}

#[tokio::test]
async fn vault_needs_only_this_device_off() {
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
    assert_eq!(engine.backup().snapshots_in(VAULT).len(), 1);
    // Another computer of the account saves there too.
    let theirs = engine.backup().other_computer_saves(VAULT);
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupConflict);
    backup.now(Some(theirs.number)).await.unwrap();
    let used = backup.get().await.unwrap().vault;
    assert_eq!(used, testing(3 * SNAPSHOT_BYTES));
}

#[tokio::test]
async fn vault_out_of_reach_is_unreachable_and_a_folder_hides_it() {
    let (engine, shell) = to_vault().await;
    let backup = shell.backup();
    engine.backup().unplug(VAULT);
    assert_eq!(code(backup.now(None).await), ErrorCode::BackupUnreachable);
    let problem = backup.get().await.unwrap().problem.unwrap();
    assert!(
        problem.message.contains("Cloud Vault"),
        "{}",
        problem.message
    );
    engine.backup().plug(VAULT);
    backup.now(None).await.unwrap();
    let moved = backup.set_folder("/Volumes/Backup").await.unwrap();
    assert_eq!(moved.vault, None);
    assert_eq!(moved.last, None);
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
async fn a_new_computer_restores_from_vault() {
    let engine = TestEngine::new();
    engine.backup().seed(VAULT, old_computer());
    let backup = engine.client().backup();
    let off = backup.restore(&VAULT, &old_computer()).await;
    assert_eq!(code(off), ErrorCode::RemoteDisabled);
    engine.models().set_remote_enabled(true);
    let found = backup.snapshots(Some(&VAULT)).await.unwrap();
    assert_eq!(found.items, vec![old_computer()]);
    // A folder is a place of its own: the snapshot is not there.
    let folder = Destination::folder("/Volumes/Backup");
    let elsewhere = backup.restore(&folder, &old_computer()).await;
    assert_eq!(code(elsewhere), ErrorCode::NotFound);
    let ready = backup.restore(&VAULT, &old_computer()).await.unwrap();
    assert_eq!(ready.snapshot, old_computer());
    assert_eq!(engine.backup().start_again(), Some(ready));
}
