// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Who opens a backup: this computer alone at first, a computer it
//! approves, and the owner phone wallet once linked; and a restore on a
//! computer no wrap names, which an approval, the wallet, or nothing
//! opens.

use isonomic_client::{Client, ClientError};
use isonomic_proto::account::PairingState;
use isonomic_proto::backup::{Approve, Destination, Snapshot, WalletOpener};
use isonomic_proto::{Call, ErrorCode, WireError};
use isonomic_testkit::{Phone, TestEngine, COMPUTER_ID, PHONE_WALLET, RESTORED_FILES};

const FOLDER: &str = "/Volumes/Backup/Isonomic";

fn here() -> Destination {
    Destination::folder(FOLDER)
}

fn error<T: std::fmt::Debug>(result: Result<T, ClientError>) -> WireError {
    match result {
        Err(ClientError::Engine(error)) => error,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn owner() -> WalletOpener {
    WalletOpener {
        address: PHONE_WALLET.into(),
        key: 1,
    }
}

/// An engine with the network on, as a phone wallet needs.
fn online() -> (TestEngine, Client) {
    let engine = TestEngine::new();
    engine.models().set_remote_enabled(true);
    let shell = engine.client();
    (engine, shell)
}

fn old_snapshot() -> Snapshot {
    Snapshot {
        backup: "c7f2a91d04b6e83f".into(),
        number: 4,
        made_at: 1_794_000_000,
        bytes: 1 << 20,
        computer: Some("Old Mac".into()),
    }
}

#[tokio::test]
async fn only_this_computer_opens_a_new_backup() {
    let (_engine, shell) = online();
    let openers = shell.backup().get().await.unwrap().openers.unwrap();
    assert!(openers.only_this_computer);
    assert_eq!(openers.wallet, None);
    assert_eq!(openers.computers.len(), 1);
    assert!(openers.computers[0].this);
    assert_eq!(openers.computers[0].id, COMPUTER_ID);
}

#[tokio::test]
async fn linking_the_wallet_shows_the_pairing_then_seals_the_backup() {
    let (engine, shell) = online();
    let backup = shell.backup();
    let mut changes = backup.changes();
    engine.backup().hold();
    let linking = tokio::spawn({
        let backup = backup.clone();
        async move { backup.wallet_link().await }
    });
    let waiting = changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.signing.is_some()))
        .await
        .unwrap()
        .clone()
        .unwrap()
        .signing
        .unwrap();
    assert_eq!(waiting.step.state, PairingState::Waiting);
    assert_eq!(waiting.signature, 0);
    // One phone at a time.
    let again = error(backup.wallet_link().await);
    assert_eq!(again.code, ErrorCode::BackupRunning);
    engine.backup().release();
    let linked = linking.await.unwrap().unwrap();
    assert_eq!(linked.signing, None);
    let openers = linked.openers.unwrap();
    assert_eq!(openers.wallet, Some(owner()));
    assert!(!openers.only_this_computer);
}

#[tokio::test]
async fn a_stopped_pairing_signs_nothing() {
    let (engine, shell) = online();
    let backup = shell.backup();
    let mut changes = backup.changes();
    engine.backup().hold();
    let linking = tokio::spawn({
        let backup = backup.clone();
        async move { backup.wallet_link().await }
    });
    let session = changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.signing.is_some()))
        .await
        .unwrap()
        .clone()
        .unwrap()
        .signing
        .unwrap()
        .pairing
        .session;
    shell.account().wallet_pair_cancel(&session).await.unwrap();
    let stopped = error(linking.await.unwrap());
    assert_eq!(stopped.code, ErrorCode::WalletDeclined);
    let now = backup.get().await.unwrap();
    assert_eq!(now.signing, None);
    assert_eq!(now.openers.unwrap().wallet, None);
}

#[tokio::test]
async fn a_wallet_that_cannot_open_backups_is_refused() {
    let (engine, shell) = online();
    let backup = shell.backup();
    let cases = [
        (Phone::Other, ErrorCode::BackupWalletMismatch),
        (Phone::Contract, ErrorCode::BackupWalletUnsupported),
        (Phone::Unsteady, ErrorCode::BackupWalletUnsupported),
        (Phone::Declines, ErrorCode::WalletDeclined),
    ];
    for (phone, expected) in cases {
        engine.backup().set_phone(phone);
        assert_eq!(
            error(backup.wallet_link().await).code,
            expected,
            "{phone:?}"
        );
    }
    assert_eq!(backup.get().await.unwrap().openers.unwrap().wallet, None);
    engine.backup().set_phone(Phone::Owner);
    engine.backup().set_probation(true);
    let newcomer = error(backup.wallet_link().await);
    assert_eq!(newcomer.code, ErrorCode::AccountRefused);
    engine.backup().set_probation(false);
    engine.models().set_remote_enabled(false);
    let offline = error(backup.wallet_link().await);
    assert_eq!(offline.code, ErrorCode::RemoteDisabled);
}

#[tokio::test]
async fn an_approved_computer_opens_the_backup() {
    let (engine, shell) = online();
    let backup = shell.backup();
    let studio = engine.account().device_joins("Studio Mac");
    let approved = backup.approve(&studio.id).await.unwrap();
    let openers = approved.openers.unwrap();
    assert!(!openers.only_this_computer);
    let names: Vec<_> = openers.computers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["This computer", "Studio Mac"]);
    // Approving again changes nothing.
    let twice = backup.approve(&studio.id).await.unwrap();
    assert_eq!(twice.openers.unwrap().computers.len(), 2);
    assert_eq!(
        error(backup.approve("dev-gone").await).code,
        ErrorCode::NotFound
    );
    let bad = Call::BackupApprove(Approve {
        device: "not an id".into(),
    });
    assert_eq!(error(shell.call(bad).await).code, ErrorCode::BadRequest);
    engine.backup().set_probation(true);
    let other = engine.account().device_joins("Laptop");
    let newcomer = error(backup.approve(&other.id).await);
    assert_eq!(newcomer.code, ErrorCode::AccountRefused);
}

#[tokio::test]
async fn a_restore_no_wrap_opens_says_who_can() {
    let (engine, shell) = online();
    let backup = shell.backup();
    engine.backup().seed(&here(), old_snapshot());
    engine.backup().set_key(false);
    let locked = error(backup.restore(&here(), &old_snapshot()).await);
    assert_eq!(locked.code, ErrorCode::BackupLocked);
    assert_eq!(locked.wallet, None);
    // Asking for the wallet changes nothing while the backup is not
    // sealed to one.
    let unsealed = error(backup.restore_with_wallet(&here(), &old_snapshot()).await);
    assert_eq!(unsealed.code, ErrorCode::BackupLocked);
    engine.backup().set_approver(Some("Old Mac"));
    let approval = error(backup.restore(&here(), &old_snapshot()).await);
    assert_eq!(approval.code, ErrorCode::BackupNeedsApproval);
    assert!(approval.message.contains("Old Mac"));
    engine.backup().seal_to_wallet(true);
    let either = error(backup.restore(&here(), &old_snapshot()).await);
    assert_eq!(either.code, ErrorCode::BackupNeedsApproval);
    assert_eq!(either.wallet.as_deref(), Some(PHONE_WALLET));
    engine.backup().set_approver(None);
    let wallet = error(backup.restore(&here(), &old_snapshot()).await);
    assert_eq!(wallet.code, ErrorCode::BackupNeedsWallet);
    assert_eq!(wallet.wallet.as_deref(), Some(PHONE_WALLET));
}

#[tokio::test]
async fn the_wallet_opens_a_backup_with_no_computer_left() {
    let (engine, shell) = online();
    let backup = shell.backup();
    engine.backup().seed(&here(), old_snapshot());
    engine.backup().set_key(false);
    engine.backup().seal_to_wallet(true);
    engine.backup().set_phone(Phone::Other);
    let other = error(backup.restore_with_wallet(&here(), &old_snapshot()).await);
    assert_eq!(other.code, ErrorCode::BackupWalletMismatch);
    assert_eq!(backup.get().await.unwrap().running, None);
    engine.backup().set_phone(Phone::Owner);
    let ready = backup
        .restore_with_wallet(&here(), &old_snapshot())
        .await
        .unwrap();
    assert_eq!(ready.snapshot, old_snapshot());
    assert_eq!(ready.files, RESTORED_FILES);
    // A restore that cannot run never asks the phone.
    engine.backup().set_used(true);
    let used = error(backup.restore_with_wallet(&here(), &old_snapshot()).await);
    assert_eq!(used.code, ErrorCode::BackupNotFresh);
}

#[tokio::test]
async fn one_phone_signing_at_a_time() {
    let (engine, shell) = online();
    let backup = shell.backup();
    engine.backup().hold();
    let link = || {
        let backup = backup.clone();
        tokio::spawn(async move { backup.wallet_link().await })
    };
    let (mut first, mut second) = (link(), link());
    // Whichever is asked second is refused at once; the other waits.
    let (refused, waiting) = tokio::select! {
        done = &mut first => (done, second),
        done = &mut second => (done, first),
    };
    assert_eq!(error(refused.unwrap()).code, ErrorCode::BackupRunning);
    engine.backup().release();
    let linked = waiting.await.unwrap().unwrap();
    assert_eq!(linked.openers.unwrap().wallet, Some(owner()));
}

#[tokio::test]
async fn a_cancel_stops_a_wallet_restore_while_the_phone_is_asked() {
    let (engine, shell) = online();
    let backup = shell.backup();
    engine.backup().seed(&here(), old_snapshot());
    engine.backup().set_key(false);
    engine.backup().seal_to_wallet(true);
    let mut changes = backup.changes();
    engine.backup().hold();
    let restoring = tokio::spawn({
        let backup = backup.clone();
        async move { backup.restore_with_wallet(&here(), &old_snapshot()).await }
    });
    changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.signing.is_some()))
        .await
        .unwrap();
    backup.restore_cancel().await.unwrap();
    let stopped = error(restoring.await.unwrap());
    assert_eq!(stopped.code, ErrorCode::BackupCancelled);
    engine.backup().release();
    let now = backup.get().await.unwrap();
    assert_eq!((now.signing, now.running, now.restore), (None, None, None));
}

#[tokio::test]
async fn a_wallet_restore_meets_the_phone_refusals() {
    let (engine, shell) = online();
    let backup = shell.backup();
    engine.backup().seed(&here(), old_snapshot());
    engine.backup().set_key(false);
    engine.backup().seal_to_wallet(true);
    let (place, snapshot) = (here(), old_snapshot());
    let restore = || backup.restore_with_wallet(&place, &snapshot);
    for (phone, expected) in [
        (Phone::Declines, ErrorCode::WalletDeclined),
        (Phone::Contract, ErrorCode::BackupWalletUnsupported),
    ] {
        engine.backup().set_phone(phone);
        assert_eq!(error(restore().await).code, expected, "{phone:?}");
    }
    engine.backup().set_phone(Phone::Owner);
    // Stopped from the pairing, as a sign-in pairing is.
    let mut changes = backup.changes();
    engine.backup().hold();
    let restoring = tokio::spawn({
        let backup = backup.clone();
        async move { backup.restore_with_wallet(&here(), &old_snapshot()).await }
    });
    let signing = changes
        .wait_for(|b| b.as_ref().is_some_and(|b| b.signing.is_some()))
        .await
        .unwrap()
        .clone()
        .unwrap()
        .signing
        .unwrap();
    let session = signing.pairing.session;
    shell.account().wallet_pair_cancel(&session).await.unwrap();
    assert_eq!(
        error(restoring.await.unwrap()).code,
        ErrorCode::WalletDeclined
    );
    engine.backup().release();
    engine.models().set_remote_enabled(false);
    assert_eq!(error(restore().await).code, ErrorCode::RemoteDisabled);
    let now = backup.get().await.unwrap();
    assert_eq!((now.signing, now.running, now.restore), (None, None, None));
}

/// Every stop of a held signing answers, however the threads run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stops_are_never_lost_across_threads() {
    for _ in 0..50 {
        let (engine, shell) = online();
        let backup = shell.backup();
        engine.backup().hold();
        let mut changes = backup.changes();
        let linking = tokio::spawn({
            let backup = backup.clone();
            async move { backup.wallet_link().await }
        });
        let session = changes
            .wait_for(|b| b.as_ref().is_some_and(|b| b.signing.is_some()))
            .await
            .unwrap()
            .clone()
            .unwrap()
            .signing
            .unwrap()
            .pairing
            .session;
        shell.account().wallet_pair_cancel(&session).await.unwrap();
        let answered = tokio::time::timeout(std::time::Duration::from_secs(5), linking).await;
        let stopped = error(answered.expect("the stop was lost").unwrap());
        assert_eq!(stopped.code, ErrorCode::WalletDeclined);
    }
}
