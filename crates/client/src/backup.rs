// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `backup` interface: snapshots of the whole Capsule at a folder the
//! person picks or in the account's Cloud Vault, and a restore on another
//! computer, opened by an approval or the owner phone wallet. Shell only;
//! an app's client has no way to reach it.

use isonomic_proto::backup::{
    Approve, BackUpNow, Backup, Configure, Destination, Every, ListSnapshots, Restore,
    RestoreReady, Snapshot, Snapshots,
};
use isonomic_proto::{Call, Reply};
use tokio::sync::watch;

use crate::{Client, ClientError};

/// Backup calls, made as the shell.
#[derive(Clone)]
pub struct BackupCalls {
    client: Client,
}

impl BackupCalls {
    /// Where backups go, how often, the last snapshot, and what runs now.
    pub async fn get(&self) -> Result<Backup, ClientError> {
        expect!(self.client.call(Call::BackupGet(Default::default())), Reply::Backup(b) => *b)
    }

    /// Change what `change` names; the rest stays. Answers the backup now.
    pub async fn configure(&self, change: Configure) -> Result<Backup, ClientError> {
        expect!(self.client.call(Call::BackupConfigure(change)), Reply::Backup(b) => *b)
    }

    /// Back up to `destination`: a folder, or the account's Cloud Vault.
    pub async fn set_destination(&self, destination: Destination) -> Result<Backup, ClientError> {
        self.configure(Configure {
            destination: Some(destination),
            ..Default::default()
        })
        .await
    }

    /// Back up to `path`, a full path the person picked.
    pub async fn set_folder(&self, path: impl Into<String>) -> Result<Backup, ClientError> {
        self.set_destination(Destination::folder(path)).await
    }

    /// Turn backups on their own on or off, and how often they run.
    pub async fn set_automatic(&self, on: bool, every: Every) -> Result<Backup, ClientError> {
        self.configure(Configure {
            automatic: Some(on),
            every: Some(every),
            ..Default::default()
        })
        .await
    }

    /// Save one snapshot now, and wait until it is saved. After
    /// `backup_conflict`, `after` is the other computer's snapshot the
    /// person chose to save on top of.
    pub async fn now(&self, after: Option<u64>) -> Result<Snapshot, ClientError> {
        expect!(self.client.call(Call::BackupNow(BackUpNow { after })), Reply::Snapshot(s) => s)
    }

    /// This Capsule's snapshots at its destination, or with `place` (a
    /// folder, or Vault) every Capsule's there. Newest first.
    pub async fn snapshots(&self, place: Option<&Destination>) -> Result<Snapshots, ClientError> {
        let list = ListSnapshots::of(place).map_err(ClientError::Engine)?;
        let call = Call::BackupSnapshots(list);
        expect!(self.client.call(call), Reply::Snapshots(s) => s)
    }

    /// Fetch one snapshot, and wait until it is ready. The engine puts it
    /// in place on its next start: restart it then. A backup no wrap
    /// opens for this computer answers `backup_needs_approval`,
    /// `backup_needs_wallet` or `backup_locked`.
    pub async fn restore(
        &self,
        place: &Destination,
        snapshot: &Snapshot,
    ) -> Result<RestoreReady, ClientError> {
        let restore = Restore::of(place, snapshot).map_err(ClientError::Engine)?;
        self.fetch(restore).await
    }

    /// [`restore`](Self::restore), opened with the owner phone wallet:
    /// the pairing shows on [`changes`](Self::changes) as `signing`.
    pub async fn restore_with_wallet(
        &self,
        place: &Destination,
        snapshot: &Snapshot,
    ) -> Result<RestoreReady, ClientError> {
        let restore = Restore::of(place, snapshot).map_err(ClientError::Engine)?;
        self.fetch(restore.with_wallet()).await
    }

    async fn fetch(&self, restore: Restore) -> Result<RestoreReady, ClientError> {
        let call = Call::BackupRestore(restore);
        expect!(self.client.call(call), Reply::RestoreReady(r) => r)
    }

    /// Seal this Capsule's backup to the owner phone wallet, so a new
    /// computer opens it with the wallet when no computer is left. Waits
    /// while the phone pairs and signs twice (`signing` on
    /// [`changes`](Self::changes)); answers the backup with
    /// `openers.wallet` set.
    pub async fn wallet_link(&self) -> Result<Backup, ClientError> {
        let call = Call::BackupWalletLink(Default::default());
        expect!(self.client.call(call), Reply::Backup(b) => *b)
    }

    /// Let `device`, a computer that joined the account, open this
    /// computer's backups. The engine asks for the Mac's password or
    /// Touch ID first. Answers the backup with its openers.
    pub async fn approve(&self, device: impl Into<String>) -> Result<Backup, ClientError> {
        let call = Call::BackupApprove(Approve {
            device: device.into(),
        });
        expect!(self.client.call(call), Reply::Backup(b) => *b)
    }

    /// Stop a running fetch (its `restore` answers `backup_cancelled`), or
    /// throw away a fetched restore that is not in place yet.
    pub async fn restore_cancel(&self) -> Result<(), ClientError> {
        expect!(self.client.call(Call::BackupRestoreCancel(Default::default())), Reply::Done {} => ())
    }

    /// The latest `backup_change` event since this client connected:
    /// await `changed()` on it. Progress comes this way while a save or a
    /// fetch runs. `None` after a reconnect until the next change.
    pub fn changes(&self) -> watch::Receiver<Option<Backup>> {
        self.client.shell.backup.subscribe()
    }
}

impl Client {
    /// The `backup` interface. Shell only.
    pub fn backup(&self) -> BackupCalls {
        BackupCalls {
            client: self.clone(),
        }
    }
}
