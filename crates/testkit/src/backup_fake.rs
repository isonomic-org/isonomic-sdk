// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Scripting the test engine's backup: hold saves and fetches, unplug a
//! folder, let another computer save, lose a snapshot, and the engine's
//! next start that puts a fetched restore in place.

use std::sync::Arc;

use isonomic_proto::backup::{Backup, RestoreReady, Snapshot};

use crate::backup::{Backups, BACKUP_NAME, OTHER_COMPUTER, SNAPSHOT_BYTES};
use crate::{State, TestEngine};

/// The test engine's backup.
#[derive(Clone)]
pub struct FakeBackup {
    state: Arc<State>,
}

impl TestEngine {
    /// The backup: destination, snapshots, restores.
    pub fn backup(&self) -> FakeBackup {
        FakeBackup {
            state: Arc::clone(&self.state),
        }
    }
}

impl FakeBackup {
    fn backups(&self) -> &Backups {
        &self.state.backup
    }

    /// The backup as `backup.get` answers it.
    pub fn get(&self) -> Backup {
        self.backups().inner.lock().unwrap().backup.clone()
    }

    /// Every snapshot in `folder`, of every Capsule, oldest first.
    pub fn snapshots_in(&self, folder: &str) -> Vec<Snapshot> {
        let inner = self.backups().inner.lock().unwrap();
        inner.folders.get(folder).cloned().unwrap_or_default()
    }

    /// Saves and fetches show as running and wait for
    /// [`release`](Self::release): those started from now on, and any whose
    /// task has not run yet. One never released waits for the engine's
    /// life.
    pub fn hold(&self) {
        self.backups().held.send_replace(true);
    }

    /// Let held saves and fetches end.
    pub fn release(&self) {
        self.backups().held.send_replace(false);
    }

    /// A held save or fetch has moved `done` bytes on: the shell hears a
    /// `backup_change` with it. Does nothing when none runs.
    pub fn progress(&self, done: u64) {
        self.backups().change(|inner| {
            if let Some(running) = &mut inner.backup.running {
                running.done = done;
            }
        });
    }

    /// `folder` is gone, as a disk that is not plugged in: calls on it
    /// answer `backup_unreachable` until [`plug`](Self::plug).
    pub fn unplug(&self, folder: &str) {
        let mut inner = self.backups().inner.lock().unwrap();
        inner.unplugged.insert(folder.to_string());
    }

    pub fn plug(&self, folder: &str) {
        let mut inner = self.backups().inner.lock().unwrap();
        inner.unplugged.remove(folder);
    }

    /// Another computer saves a snapshot of this Capsule's backup in
    /// `folder`, on top of the newest there: the next `backup.now` here
    /// answers `backup_conflict`.
    pub fn other_computer_saves(&self, folder: &str) -> Snapshot {
        let mut inner = self.backups().inner.lock().unwrap();
        let number = inner.newest(folder).map_or(1, |s| s.number + 1);
        let snapshot = Snapshot {
            backup: BACKUP_NAME.into(),
            number,
            made_at: inner.now,
            bytes: SNAPSHOT_BYTES,
            computer: Some(OTHER_COMPUTER.into()),
        };
        inner.now += 60;
        let kept = inner.folders.entry(folder.to_string()).or_default();
        kept.push(snapshot.clone());
        snapshot
    }

    /// `folder` loses this Capsule's newest snapshot: the next
    /// `backup.now` answers `backup_went_back`.
    pub fn lose_newest(&self, folder: &str) {
        let mut inner = self.backups().inner.lock().unwrap();
        let Some(newest) = inner.newest(folder) else {
            return;
        };
        if let Some(kept) = inner.folders.get_mut(folder) {
            kept.retain(|s| *s != newest);
        }
    }

    /// Put a snapshot in `folder`, of any Capsule: one to restore.
    pub fn seed(&self, folder: &str, snapshot: Snapshot) {
        let mut inner = self.backups().inner.lock().unwrap();
        inner
            .folders
            .entry(folder.to_string())
            .or_default()
            .push(snapshot);
    }

    /// Whether this computer holds chats, memory, automations or files: a
    /// restore is refused with `backup_not_fresh` while it does. Off at
    /// the start.
    pub fn set_used(&self, used: bool) {
        self.backups().inner.lock().unwrap().used = used;
    }

    /// Whether this computer holds the key that opens backups: a restore
    /// answers `backup_key_missing` while it does not. On at the start.
    pub fn set_key(&self, held: bool) {
        self.backups().inner.lock().unwrap().key = held;
    }

    /// Set the clock, in Unix seconds.
    pub fn set_now(&self, now: u64) {
        self.backups().inner.lock().unwrap().now = now;
    }

    /// The engine's next start: a fetched restore is put in place, and the
    /// computer now holds what it brought. Answers what was put in place.
    pub fn start_again(&self) -> Option<RestoreReady> {
        self.backups().change(|inner| {
            let ready = inner.backup.restore.take()?;
            inner.used = true;
            Some(ready)
        })
    }
}
