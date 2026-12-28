// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `backup` interface of the in-memory engine: a destination folder or
//! Cloud Vault, snapshots kept per place for the engine's life, and a
//! restore that is fetched and then waits for the engine's next start.
//!
//! A save or a fetch ends at once unless the test holds them
//! ([`FakeBackup::hold`]): then it shows as running until `release`, with
//! the progress a test sets (`progress`) on the status subscription, and a
//! held fetch stops on `backup.restore_cancel`. A folder, and Vault, is
//! there unless the test unplugs it. Vault also needs the remote switch on
//! (`FakeModels::set_remote_enabled`), as the account's network calls do:
//! off, a call on it answers `remote_disabled`. Its plan is
//! [`Plan::Testing`]. This Capsule's snapshots go under [`BACKUP_NAME`],
//! made by [`COMPUTER`]; another computer's are scripted with
//! `other_computer_saves`, which makes the next `backup.now` a conflict.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use isonomic_proto::backup::{
    Backup, Destination, Every, Plan, Problem, Restore, RestoreReady, Running, Snapshot, Snapshots,
    Vault, Work,
};
use isonomic_proto::{Call, ErrorCode, Reply, ServerMessage, WireError};
use tokio::sync::{broadcast, watch};

use crate::backup_open::{self, Opening};
use crate::conn::{failure, result, Conn};
use crate::State;

/// The name this Capsule's snapshots are kept under.
pub const BACKUP_NAME: &str = "testcapsule0001";

/// The computer this engine runs on, as its snapshots name it.
pub const COMPUTER: &str = "This computer";

/// The computer `other_computer_saves` stands for.
pub const OTHER_COMPUTER: &str = "Other computer";

/// The test engine's clock at the start, in Unix seconds. Each save moves
/// it on a minute.
pub const DEFAULT_NOW: u64 = 1_794_853_600;

/// The size of every snapshot the test engine saves.
pub const SNAPSHOT_BYTES: u64 = 64 << 20;

/// Files in every restore the test engine fetches.
pub const RESTORED_FILES: u64 = 1_200;

pub(crate) struct Backups {
    pub(crate) inner: Mutex<Inner>,
    /// Every change of the backup, for shell status subscriptions.
    pub(crate) changes: broadcast::Sender<Backup>,
    /// True while saves and fetches are held.
    pub(crate) held: watch::Sender<bool>,
    /// Moves on each `backup.restore_cancel` of a running fetch, and each
    /// stopped wallet signing.
    pub(crate) cancels: watch::Sender<u64>,
}

impl Default for Backups {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                backup: Backup {
                    openers: Some(Opening::default().openers()),
                    ..Backup::default()
                },
                places: HashMap::new(),
                unplugged: HashSet::new(),
                now: DEFAULT_NOW,
                used: false,
                key: true,
                fetches: 0,
                cancelled: HashSet::new(),
                open: Opening::default(),
            }),
            changes: broadcast::channel(64).0,
            held: watch::channel(false).0,
            cancels: watch::channel(0).0,
        }
    }
}

pub(crate) struct Inner {
    pub(crate) backup: Backup,
    /// Every snapshot at each folder and Vault, of every Capsule, oldest
    /// first.
    pub(crate) places: HashMap<Destination, Vec<Snapshot>>,
    pub(crate) unplugged: HashSet<Destination>,
    pub(crate) now: u64,
    /// This computer holds chats, memory, automations or files.
    pub(crate) used: bool,
    /// This computer holds the key that opens backups.
    pub(crate) key: bool,
    /// How many fetches have started; the newest is the running one.
    pub(crate) fetches: u64,
    /// Fetches that `backup.restore_cancel` stopped, by number, until
    /// their own task answers.
    pub(crate) cancelled: HashSet<u64>,
    /// Who opens the backups, and the scripted phone.
    pub(crate) open: Opening,
}

impl Inner {
    /// Check `place` can be reached: plugged in, and for Vault the remote
    /// switch `online`.
    fn reach(&self, place: &Destination, online: bool) -> Result<(), WireError> {
        let vault = *place == Destination::VAULT;
        if vault && !online {
            let message = "Only this device is on. Turn it off to use Cloud Vault.";
            return Err(WireError::new(ErrorCode::RemoteDisabled, message));
        }
        if self.unplugged.contains(place) {
            let message = match place {
                Destination::Folder { path } => {
                    format!("The folder {path} is not there. Plug in the disk and try again.")
                }
                _ => "Cloud Vault could not be reached. Check the connection and try again.".into(),
            };
            return Err(WireError::new(ErrorCode::BackupUnreachable, message));
        }
        Ok(())
    }

    /// The newest of this Capsule's snapshots at `place`.
    pub(crate) fn newest(&self, place: &Destination) -> Option<Snapshot> {
        let all = self.places.get(place)?.iter();
        all.filter(|s| s.backup == BACKUP_NAME)
            .max_by_key(|s| s.number)
            .cloned()
    }

    fn schedule(&mut self) {
        let period = match self.backup.every {
            Every::Hourly => 3_600,
            Every::Weekly => 7 * 86_400,
            _ => 86_400,
        };
        self.backup.next_at = self.backup.automatic.then_some(self.now + period);
    }

    /// Keep `snapshot` at `place`, and show what Vault now holds.
    pub(crate) fn keep(&mut self, place: &Destination, snapshot: Snapshot) {
        self.places.entry(place.clone()).or_default().push(snapshot);
        self.show_vault();
    }

    /// What `backup` shows of Vault: its plan and use while it is the
    /// destination.
    pub(crate) fn show_vault(&mut self) {
        let vault = Destination::VAULT;
        let used = self
            .places
            .get(&vault)
            .into_iter()
            .flatten()
            .map(|s| s.bytes);
        let shown = Vault {
            plan: Plan::Testing,
            used: used.sum(),
        };
        self.backup.vault = (self.backup.destination == Some(vault)).then_some(shown);
    }
}

impl Backups {
    /// Change the backup under the lock and tell the shell.
    pub(crate) fn change<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        let mut inner = self.inner.lock().unwrap();
        let out = f(&mut inner);
        let _ = self.changes.send(inner.backup.clone());
        out
    }

    /// Tell the shell what `inner`, still locked, now holds.
    fn tell(&self, inner: &Inner) {
        let _ = self.changes.send(inner.backup.clone());
    }
}

/// Note a failed save on the backup, under its lock, and answer it.
fn failed<T>(backups: &Backups, inner: &mut Inner, error: WireError) -> Result<T, WireError> {
    inner.backup.running = None;
    inner.backup.problem = Some(Problem {
        code: error.code,
        message: error.message.clone(),
        at: inner.now,
    });
    backups.tell(inner);
    Err(error)
}

fn running() -> WireError {
    WireError::new(
        ErrorCode::BackupRunning,
        "A backup is running. Wait for it to end.",
    )
}

fn no_destination() -> WireError {
    WireError::new(
        ErrorCode::BackupNoDestination,
        "Choose where to back up to first.",
    )
}

/// Answer a `backup.*` call. A save or a fetch answers from a task of its
/// own, once it ends.
pub(crate) async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    call: Call,
) -> Option<ServerMessage> {
    let backups = &state.backup;
    let online = crate::account::network_on(state);
    let cancels = backups.cancels.subscribe();
    let answered = move |outcome: Result<Reply, WireError>| match outcome {
        Ok(reply) => result(id, reply),
        Err(error) => failure(id, error),
    };
    let (state, out) = (Arc::clone(state), conn.out.clone());
    let started = match call {
        Call::BackupNow(now) => start_save(backups, now.after, online),
        Call::BackupRestore(restore) if signs(backups, &restore) => {
            // Checked first, so the phone is asked only for a restore
            // that can run; checked again once it signed.
            let checked = {
                let inner = backups.inner.lock().unwrap();
                check_fetch(&inner, &restore, online)
                    .and_then(|_| backup_open::check_phone(&inner, online))
            };
            if let Err(error) = checked {
                return Some(failure(id, error));
            }
            tokio::spawn(async move {
                let owner = state.backup.inner.lock().unwrap().open.closed().wallet;
                let signed = backup_open::sign(&state, &owner.unwrap_or_default(), 1).await;
                let cancels = state.backup.cancels.subscribe();
                let started =
                    signed.and_then(|_| start_fetch(&state.backup, restore, online, true));
                match started {
                    Ok((finish, fetch)) => run(state, out, id, (finish, fetch), cancels).await,
                    Err(error) => drop(out.send(failure(id, error)).await),
                }
            });
            return None;
        }
        Call::BackupRestore(restore) => start_fetch(backups, restore, online, false),
        Call::BackupWalletLink(_) => {
            if let Err(error) = backup_open::check_link(backups, online) {
                return Some(failure(id, error));
            }
            tokio::spawn(async move {
                let linked = backup_open::link(&state).await;
                let reply = linked.map(|backup| Reply::Backup(Box::new(backup)));
                let _ = out.send(answered(reply)).await;
            });
            return None;
        }
        Call::BackupApprove(approve) => {
            let approved = backup_open::approve(&state, approve);
            return Some(answered(approved.map(|b| Reply::Backup(Box::new(b)))));
        }
        call => return Some(answered(answer(backups, call, online))),
    };
    match started {
        Ok(started) => drop(tokio::spawn(run(state, out, id, started, cancels))),
        Err(error) => return Some(failure(id, error)),
    }
    None
}

/// Whether a restore opens with the phone wallet's signature.
fn signs(backups: &Backups, restore: &Restore) -> bool {
    let inner = backups.inner.lock().unwrap();
    !inner.key && inner.open.signs(restore)
}

/// Wait for a save or a fetch to be let go (or the fetch stopped), then
/// end it and answer.
/// `cancels` is taken before the fetch started, so no cancel is missed.
async fn run(
    state: Arc<State>,
    out: tokio::sync::mpsc::Sender<ServerMessage>,
    id: u64,
    (finish, fetch): Started,
    mut cancels: watch::Receiver<u64>,
) {
    let mut held = state.backup.held.subscribe();
    {
        // The engine goes on when the window goes away; only the answer
        // is lost. A cancel stops a fetch, never a save.
        // Whichever wakes it, the cancel is read under the lock in
        // `finish`, so one that lands after the wait is not lost.
        // A cancel of some other fetch wakes it too; it then waits on.
        loop {
            tokio::select! {
                biased;
                Ok(()) = cancels.changed(), if fetch.is_some() => {
                    let inner = state.backup.inner.lock().unwrap();
                    if fetch.is_some_and(|n| inner.cancelled.contains(&n)) {
                        break;
                    }
                }
                _ = held.wait_for(|held| !*held) => break,
            }
        }
        let reply = match state.backup.change(finish) {
            Ok(reply) => result(id, reply),
            Err(error) => failure(id, error),
        };
        let _ = out.send(reply).await;
    }
}

type Finish = Box<dyn FnOnce(&mut Inner) -> Result<Reply, WireError> + Send>;

/// How a save or fetch ends, and the fetch's number (a save cannot be
/// stopped).
type Started = (Finish, Option<u64>);

fn answer(backups: &Backups, call: Call, online: bool) -> Result<Reply, WireError> {
    let mut inner = backups.inner.lock().unwrap();
    match call {
        Call::BackupGet(_) => Ok(Reply::Backup(Box::new(inner.backup.clone()))),
        Call::BackupConfigure(change) => {
            let moved =
                change.destination.is_some() && change.destination != inner.backup.destination;
            let destination = change.destination.or(inner.backup.destination.clone());
            if change.automatic == Some(true) && destination.is_none() {
                return Err(no_destination());
            }
            if moved && destination == Some(Destination::VAULT) {
                inner.reach(&Destination::VAULT, online)?;
            }
            let saving = inner.backup.running.as_ref().map(|r| r.what) == Some(Work::Saving);
            if moved && saving {
                // The running save goes to the old folder.
                return Err(running());
            }
            if moved {
                // The new folder's own snapshots decide the next save.
                inner.backup.last = None;
                inner.backup.problem = None;
            }
            inner.backup.destination = destination;
            if let Some(on) = change.automatic {
                inner.backup.automatic = on;
            }
            if let Some(every) = change.every {
                inner.backup.every = every;
            }
            inner.schedule();
            inner.show_vault();
            backups.tell(&inner);
            Ok(Reply::Backup(Box::new(inner.backup.clone())))
        }
        Call::BackupSnapshots(list) => {
            let (place, ours) = match list.place()? {
                Some(place) => (Some(place), false),
                None => (inner.backup.destination.clone(), true),
            };
            let Some(place) = place else {
                return Ok(Reply::Snapshots(Snapshots::default()));
            };
            inner.reach(&place, online)?;
            // Neither a folder nor the test Vault proves the newest is the
            // newest, so `as_of` stays out.
            let mut items: Vec<Snapshot> = inner.places.get(&place).cloned().unwrap_or_default();
            items.retain(|s| !ours || s.backup == BACKUP_NAME);
            items.sort_by_key(|s| std::cmp::Reverse((s.made_at, s.number)));
            Ok(Reply::Snapshots(Snapshots { items, as_of: None }))
        }
        Call::BackupRestoreCancel(_) => {
            match inner.backup.running.as_ref().map(|r| r.what) {
                // Stopped here, under the lock; the fetch's own task then
                // answers `backup_cancelled`.
                Some(Work::Fetching) => {
                    inner.backup.running = None;
                    let fetch = inner.fetches;
                    inner.cancelled.insert(fetch);
                    backups.tell(&inner);
                    backups.cancels.send_modify(|n| *n += 1);
                }
                Some(_) => return Err(running()),
                None if inner.backup.restore.is_some() => {
                    inner.backup.restore = None;
                    backups.tell(&inner);
                }
                None => {}
            }
            Ok(Reply::Done {})
        }
        _ => Err(WireError::new(
            ErrorCode::UnknownMethod,
            "not a backup call",
        )),
    }
}

fn went_back() -> WireError {
    WireError::new(
        ErrorCode::BackupWentBack,
        "The destination no longer has the last snapshot saved from this computer.",
    )
}

fn conflict(theirs: &Snapshot) -> WireError {
    let mut error = WireError::new(
        ErrorCode::BackupConflict,
        format!(
            "Another computer saved snapshot {} here since the last one from this computer.",
            theirs.number
        ),
    );
    error.snapshot = Some(Box::new(theirs.clone()));
    error
}

/// Check a save can run and mark it running, under one lock, and hand
/// back how it ends.
fn start_save(backups: &Backups, after: Option<u64>, online: bool) -> Result<Started, WireError> {
    let mut inner = backups.inner.lock().unwrap();
    if inner.backup.running.is_some() {
        return Err(running());
    }
    let place = inner
        .backup
        .destination
        .clone()
        .ok_or_else(no_destination)?;
    let checked = inner.reach(&place, online).and_then(|()| {
        let theirs = inner.newest(&place);
        let mine = inner.backup.last.as_ref();
        match (&theirs, mine) {
            (None, Some(_)) => Err(went_back()),
            (Some(t), Some(m)) if t.number < m.number => Err(went_back()),
            (Some(t), m) if Some(t) != m && after != Some(t.number) => Err(conflict(t)),
            _ => Ok(theirs.map_or(1, |t| t.number + 1)),
        }
    });
    let number = match checked {
        Ok(number) => number,
        Err(error) => return failed(backups, &mut inner, error),
    };
    inner.backup.running = Some(Running {
        what: Work::Saving,
        done: 0,
        total: Some(SNAPSHOT_BYTES),
    });
    backups.tell(&inner);
    let finish = move |inner: &mut Inner| {
        let snapshot = Snapshot {
            backup: BACKUP_NAME.into(),
            number,
            made_at: inner.now,
            bytes: SNAPSHOT_BYTES,
            computer: Some(COMPUTER.into()),
        };
        inner.keep(&place, snapshot.clone());
        inner.now += 60;
        inner.backup.last = Some(snapshot.clone());
        inner.backup.running = None;
        inner.backup.problem = None;
        inner.schedule();
        Ok(Reply::Snapshot(snapshot))
    };
    Ok((Box::new(finish), None))
}

/// What a fetch needs before anything else: nothing running, the place
/// reached, an unused computer, and the snapshot there. Answers it.
fn check_fetch(inner: &Inner, restore: &Restore, online: bool) -> Result<Snapshot, WireError> {
    let place = restore.place()?;
    if inner.backup.running.is_some() {
        return Err(running());
    }
    inner.reach(&place, online)?;
    if inner.used {
        return Err(WireError::new(
            ErrorCode::BackupNotFresh,
            "This computer's Isonomic already holds chats, memory, automations or files. \
             A backup is restored only over an unused one.",
        ));
    }
    let mut all = inner.places.get(&place).into_iter().flatten();
    let found = all
        .find(|s| s.backup == restore.backup && s.number == restore.number)
        .cloned();
    found.ok_or_else(|| {
        let message = format!(
            "There is no snapshot {} of that backup there.",
            restore.number
        );
        WireError::new(ErrorCode::NotFound, message)
    })
}

/// Check a fetch can run and mark it running, under one lock, and hand
/// back how it ends. `signed`: the phone wallet opened the backup.
fn start_fetch(
    backups: &Backups,
    restore: Restore,
    online: bool,
    signed: bool,
) -> Result<Started, WireError> {
    let mut inner = backups.inner.lock().unwrap();
    let snapshot = check_fetch(&inner, &restore, online)?;
    if !inner.key && !signed {
        return Err(inner.open.closed());
    }
    inner.fetches += 1;
    let fetch = inner.fetches;
    inner.backup.running = Some(Running {
        what: Work::Fetching,
        done: 0,
        total: Some(snapshot.bytes),
    });
    backups.tell(&inner);
    let finish = move |inner: &mut Inner| {
        if inner.cancelled.remove(&fetch) {
            let message = "The restore was stopped. Nothing was kept.";
            return Err(WireError::new(ErrorCode::BackupCancelled, message));
        }
        let ready = RestoreReady {
            snapshot,
            files: RESTORED_FILES,
        };
        // Not stopped, so the running fetch is still this one.
        inner.backup.running = None;
        inner.backup.restore = Some(ready.clone());
        Ok(Reply::RestoreReady(ready))
    };
    Ok((Box::new(finish), Some(fetch)))
}
