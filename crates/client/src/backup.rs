// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `backup` interface: snapshots of the whole Capsule at a folder the
//! person picks, and a restore on another computer. Shell only; an app's
//! client has no way to reach it.

use isonomic_proto::backup::{
    BackUpNow, Backup, Configure, Destination, Every, ListSnapshots, Restore, RestoreReady,
    Snapshot, Snapshots,
};
use isonomic_proto::{Call, Reply};
use tokio::sync::watch;

use crate::{Client, ClientError};

/// Backup calls, made as the shell.
#[derive(Clone)]
pub struct BackupCalls {
    client: Client,
}

macro_rules! expect {
    ($self:ident, $call:expr, $pattern:pat => $out:expr) => {
        match $self.client.call($call).await? {
            $pattern => Ok($out),
            _ => Err(ClientError::UnexpectedReply),
        }
    };
}

impl BackupCalls {
    /// Where backups go, how often, the last snapshot, and what runs now.
    pub async fn get(&self) -> Result<Backup, ClientError> {
        expect!(self, Call::BackupGet(Default::default()), Reply::Backup(b) => *b)
    }

    /// Change what `change` names; the rest stays. Answers the backup now.
    pub async fn configure(&self, change: Configure) -> Result<Backup, ClientError> {
        expect!(self, Call::BackupConfigure(change), Reply::Backup(b) => *b)
    }

    /// Back up to `path`, a full path the person picked.
    pub async fn set_folder(&self, path: impl Into<String>) -> Result<Backup, ClientError> {
        let destination = Destination::Folder { path: path.into() };
        self.configure(Configure {
            destination: Some(destination),
            ..Default::default()
        })
        .await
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
        expect!(self, Call::BackupNow(BackUpNow { after }), Reply::Snapshot(s) => s)
    }

    /// This Capsule's snapshots at its destination, or with `folder` every
    /// Capsule's in that folder. Newest first.
    pub async fn snapshots(&self, folder: Option<&str>) -> Result<Snapshots, ClientError> {
        let call = Call::BackupSnapshots(ListSnapshots {
            folder: folder.map(str::to_string),
        });
        expect!(self, call, Reply::Snapshots(s) => s)
    }

    /// Fetch one snapshot, and wait until it is ready. The engine puts it
    /// in place on its next start: restart it then.
    pub async fn restore(
        &self,
        folder: &str,
        snapshot: &Snapshot,
    ) -> Result<RestoreReady, ClientError> {
        let call = Call::BackupRestore(Restore {
            folder: folder.into(),
            backup: snapshot.backup.clone(),
            number: snapshot.number,
        });
        expect!(self, call, Reply::RestoreReady(r) => r)
    }

    /// Stop a running fetch (its `restore` answers `backup_cancelled`), or
    /// throw away a fetched restore that is not in place yet.
    pub async fn restore_cancel(&self) -> Result<(), ClientError> {
        expect!(self, Call::BackupRestoreCancel(Default::default()), Reply::Done {} => ())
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
