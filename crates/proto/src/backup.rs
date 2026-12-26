// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `backup` interface: snapshots of the whole Capsule at a destination
//! the person picks, and a restore on another computer. Shell only.
//!
//! A snapshot holds the person's chats, memory, settings, automations,
//! files and the apps' data, encrypted. Models are not in it (they are
//! downloaded again), and nor are this computer's Isonomic ID, its app
//! tokens or its sign-ins: a computer a backup is restored on keeps its
//! own. The key never crosses the wire; the engine keeps it, and on a new
//! computer the person's recovery kit opens it (`backup_key_missing`
//! until the kit is restored).
//!
//! - `backup.get` and `backup.configure` read and set the destination,
//!   whether backups run on their own, and how often.
//! - `backup.now` saves one snapshot and answers when it is saved.
//! - `backup.snapshots` lists this Capsule's snapshots, or every
//!   Capsule's in a folder, for a restore.
//! - `backup.restore` fetches one snapshot and answers when it is ready;
//!   the engine puts it in place on its next start, so the window then
//!   restarts it. `backup.restore_cancel` stops a fetch that runs, or
//!   throws a fetched one away.
//!
//! Every change of [`Backup`] reaches the shell as a `backup_change`
//! event on its status subscription (`system.subscribe`), progress
//! included. Everything a client decodes here is tolerant: a kind from a
//! newer engine decodes as `unrecognized`.

use serde::{Deserialize, Serialize};

use crate::{ErrorCode, WireError};

/// Where snapshots go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Destination {
    /// A folder on this computer or a disk plugged into it. It cannot
    /// show that the newest snapshot it holds is the newest one made.
    Folder {
        /// Absolute, as the person picked it.
        path: String,
    },
    #[serde(other)]
    Unrecognized,
}

/// How often backups run on their own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Every {
    Hourly,
    #[default]
    Daily,
    Weekly,
    #[serde(other)]
    Unrecognized,
}

/// One snapshot at a destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The name the destination keeps this Capsule's snapshots under.
    /// Opaque: send it back as given.
    pub backup: String,
    /// 1 for a Capsule's first snapshot, and one more for each.
    pub number: u64,
    /// When it was made, in Unix seconds, by the clock of the computer
    /// that made it.
    pub made_at: u64,
    /// Bytes at the destination it needs.
    pub bytes: u64,
    /// The name of the computer that made it, if the engine knows one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
}

/// What is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Work {
    /// A snapshot is being saved.
    Saving,
    /// A snapshot is being fetched for a restore.
    Fetching,
    #[serde(other)]
    Unrecognized,
}

/// A save or a fetch that is running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub what: Work,
    /// Bytes sent or read so far. The engine sends a `backup_change` as
    /// it grows, at most a few times a second.
    pub done: u64,
    /// Bytes in all, once the engine knows: for a save, only what is new
    /// since the last snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

/// Why the last save failed: the error `backup.now` would have answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub code: ErrorCode,
    /// Plain words for the window to show.
    pub message: String,
    /// When, in Unix seconds.
    pub at: u64,
}

/// A fetched snapshot, waiting for the engine's next start to be put in
/// place. Answer to `backup.restore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreReady {
    pub snapshot: Snapshot,
    /// Files in it.
    pub files: u64,
}

/// The backup as it stands. Answer to `backup.get` and `backup.configure`,
/// and the body of every `backup_change` event. Changing the destination
/// clears `last` and `problem`: the next save there starts from what that
/// folder holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backup {
    /// None until the person picks one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<Destination>,
    /// Whether backups run on their own, every [`every`](Self::every).
    pub automatic: bool,
    pub every: Every,
    /// The last snapshot saved from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Snapshot>,
    /// When the next one runs on its own, in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<Running>,
    /// The last save failed; cleared when one succeeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    /// A restore is fetched and waits for the engine's restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore: Option<RestoreReady>,
}

/// Params of `backup.get`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetBackup {}

/// Params of `backup.configure`. A field left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Configure {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<Destination>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<Every>,
}

/// Params of `backup.now`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackUpNow {
    /// After `backup_conflict`: the number of the other computer's
    /// snapshot the person chose to save on top of. Only that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

/// Params of `backup.snapshots`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSnapshots {
    /// A folder to look in for a restore: every Capsule's snapshots there.
    /// Left out, this Capsule's at its own destination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// Answer to `backup.snapshots`: newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshots {
    pub items: Vec<Snapshot>,
    /// When the destination proved the newest was the newest, in Unix
    /// seconds. A folder cannot: tell the person how old a snapshot is
    /// before they restore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<u64>,
}

/// Params of `backup.restore`: one snapshot from `backup.snapshots`.
/// Answered when the snapshot is fetched; the engine's next start puts it
/// in place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restore {
    pub folder: String,
    pub backup: String,
    pub number: u64,
}

/// Params of `backup.restore_cancel`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelRestore {}

/// The check every engine makes of a folder before it keeps it or looks
/// in it: an absolute path with no `..`, at most 4,096 bytes. Refusals
/// are `bad_request`.
pub fn check_folder(path: &str) -> Result<(), WireError> {
    let bad = |why: &str| WireError::new(ErrorCode::BadRequest, format!("the folder {why}"));
    if path.len() > 4096 {
        return Err(bad("name is too long"));
    }
    let drive = path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    let absolute = path.starts_with('/') || (drive && path.get(1..3) == Some(":\\"));
    if !absolute {
        return Err(bad("must be a full path"));
    }
    if path.contains('\0') || path.split(['/', '\\']).any(|part| part == "..") {
        return Err(bad("must not step out with .."));
    }
    Ok(())
}

/// A backup's name, as `backup.snapshots` gives it: 1 to 128 ASCII
/// letters and digits. Refusals are `bad_request`.
pub fn check_backup_name(name: &str) -> Result<(), WireError> {
    if name.is_empty() || name.len() > 128 || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(WireError::new(
            ErrorCode::BadRequest,
            "a backup's name is letters and digits, as listed",
        ));
    }
    Ok(())
}

/// What `backup.configure` sends: a full-path folder, and a schedule this
/// build knows.
pub fn check_configure(change: &Configure) -> Result<(), WireError> {
    if change.every == Some(Every::Unrecognized) {
        return Err(WireError::new(
            ErrorCode::BadRequest,
            "this engine cannot back up that often",
        ));
    }
    change
        .destination
        .as_ref()
        .map_or(Ok(()), check_destination)
}

/// What `backup.restore` sends: a full-path folder and a listed name.
pub fn check_restore(restore: &Restore) -> Result<(), WireError> {
    check_folder(&restore.folder)?;
    check_backup_name(&restore.backup)
}

/// [`check_folder`] for a destination; one of a kind this build does not
/// know is refused.
pub fn check_destination(destination: &Destination) -> Result<(), WireError> {
    match destination {
        Destination::Folder { path } => check_folder(path),
        Destination::Unrecognized => Err(WireError::new(
            ErrorCode::BadRequest,
            "this engine cannot back up there",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_kinds_decode() {
        let d: Destination = serde_json::from_str(r#"{"kind":"vault","id":"v1"}"#).unwrap();
        assert_eq!(d, Destination::Unrecognized);
        let e: Every = serde_json::from_str(r#""monthly""#).unwrap();
        assert_eq!(e, Every::Unrecognized);
        let w: Work = serde_json::from_str(r#""pruning""#).unwrap();
        assert_eq!(w, Work::Unrecognized);
        let b: Backup = serde_json::from_str(r#"{"automatic":false,"every":"daily"}"#).unwrap();
        assert_eq!(b, Backup::default());
    }

    #[test]
    fn folders_are_full_paths() {
        assert!(check_folder("/Volumes/Backup/Isonomic").is_ok());
        assert!(check_folder("D:\\Backups").is_ok());
        for bad in ["", "Backups", "/a/../b", "/a/b/..", "/a\0b"] {
            assert_eq!(check_folder(bad).unwrap_err().code, ErrorCode::BadRequest);
        }
        assert!(check_folder(&format!("/{}", "a".repeat(4096))).is_err());
        assert!(check_destination(&Destination::Unrecognized).is_err());
        assert!(check_backup_name("c7f2a91d04b6e83f").is_ok());
        for bad in ["", "../x", "a/b", "a b", &"a".repeat(129)] {
            assert!(check_backup_name(bad).is_err(), "{bad}");
        }
        let unknown = Configure {
            every: Some(Every::Unrecognized),
            ..Default::default()
        };
        assert!(check_configure(&unknown).is_err());
    }
}
