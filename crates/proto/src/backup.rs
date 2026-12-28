// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `backup` interface: snapshots of the whole Capsule at a destination
//! the person picks, and a restore on another computer. Shell only.
//!
//! A snapshot holds the person's chats, memory, settings, automations,
//! files and the apps' data, encrypted. Models are not in it (they are
//! downloaded again), and nor are this computer's Isonomic ID, its app
//! tokens or its sign-ins: a computer a backup is restored on keeps its
//! own. The key never crosses the wire and no service holds it: another
//! computer of the account opens a backup once approved, or the owner
//! phone wallet does with its signature ([`open`]).
//!
//! - `backup.get` and `backup.configure` read and set the destination,
//!   whether backups run on their own, and how often.
//! - `backup.now` saves one snapshot and answers when it is saved.
//! - `backup.snapshots` lists this Capsule's snapshots, or every
//!   Capsule's in a folder or in the account's Cloud Vault, for a restore.
//! - `backup.restore` fetches one snapshot and answers when it is ready;
//!   the engine puts it in place on its next start, so the window then
//!   restarts it. `backup.restore_cancel` stops a fetch that runs, or
//!   throws a fetched one away.
//!
//! A destination is a folder or the account's Cloud Vault. Vault keeps the
//! engine's own snapshot format as it is, encrypted, and never opens it;
//! it is reached only while "Only this device" is off.
//!
//! Every change of [`Backup`] reaches the shell as a `backup_change`
//! event on its status subscription (`system.subscribe`), progress
//! included. Everything a client decodes here is tolerant: a kind from a
//! newer engine decodes as `unrecognized`.

use serde::{Deserialize, Serialize};

use crate::{Call, ErrorCode, WireError};

pub mod open;

pub use open::{check_approve, Approve, Opener, Openers, WalletLink, WalletOpener, WalletSigning};

/// Where snapshots go, and where a list or a restore looks.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Destination {
    /// A folder on this computer or a disk plugged into it. It cannot
    /// show that the newest snapshot it holds is the newest one made.
    Folder {
        /// Absolute, as the person picked it.
        path: String,
    },
    /// The Cloud Vault of the account this computer is in. It needs the
    /// network: while "Only this device" is on, a save, list or restore
    /// there is `remote_disabled`.
    Vault {},
    #[serde(other)]
    Unrecognized,
}

impl Destination {
    /// Cloud Vault.
    pub const VAULT: Self = Self::Vault {};

    /// A folder, at its full path.
    pub fn folder(path: impl Into<String>) -> Self {
        Self::Folder { path: path.into() }
    }
}

/// Which plan the account's Cloud Vault is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Plan {
    /// Free while Cloud Vault is tested; nothing is owed.
    Testing,
    /// A plan from a newer engine: show no plan name.
    #[serde(other)]
    Unrecognized,
}

/// The account's Cloud Vault, as the engine last heard from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    pub plan: Plan,
    /// Bytes this account's snapshots take in Vault, of every computer.
    pub used: u64,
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
    /// While the destination is Vault, once the engine has heard from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<Vault>,
    /// Who can open this Capsule's backup. An older engine leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openers: Option<Openers>,
    /// The phone wallet, while `backup.wallet_link` or a wallet restore
    /// waits on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing: Option<WalletSigning>,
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

/// Params of `backup.snapshots`. Build one with [`ListSnapshots::of`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSnapshots {
    /// A folder to look in for a restore: every Capsule's snapshots there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Look in the account's Cloud Vault instead: every Capsule's
    /// snapshots there. Not with `folder`. Both left out, this Capsule's
    /// at its own destination.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vault: bool,
}

impl ListSnapshots {
    /// Every Capsule's snapshots at `place`, or with none this Capsule's
    /// at its own destination. A place of a kind this build does not know
    /// is `bad_request`.
    pub fn of(place: Option<&Destination>) -> Result<Self, WireError> {
        let (folder, vault) = place.map_or(Ok((None, false)), split)?;
        Ok(Self { folder, vault })
    }

    /// Where to look: none for this Capsule's own destination.
    pub fn place(&self) -> Result<Option<Destination>, WireError> {
        join(self.folder.as_deref(), self.vault)
    }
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

/// Params of `backup.restore`: one snapshot from `backup.snapshots`, from
/// a folder or from Vault (exactly one). Answered when the snapshot is
/// fetched; the engine's next start puts it in place. Build one with
/// [`Restore::of`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restore {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vault: bool,
    pub backup: String,
    pub number: u64,
    /// Open it with the owner phone wallet's signature, after
    /// `backup_needs_wallet` or `backup_needs_approval` named one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wallet: bool,
}

impl Restore {
    /// Fetch `snapshot` from `place`, where it was listed. A place of a
    /// kind this build does not know is `bad_request`.
    pub fn of(place: &Destination, snapshot: &Snapshot) -> Result<Self, WireError> {
        let (folder, vault) = split(place)?;
        Ok(Self {
            folder,
            vault,
            backup: snapshot.backup.clone(),
            number: snapshot.number,
            wallet: false,
        })
    }

    /// The same restore, opened with the owner phone wallet.
    pub fn with_wallet(self) -> Self {
        Self {
            wallet: true,
            ..self
        }
    }

    /// Where the snapshot is.
    pub fn place(&self) -> Result<Destination, WireError> {
        join(self.folder.as_deref(), self.vault)?.ok_or_else(|| {
            WireError::new(
                ErrorCode::BadRequest,
                "name a folder or Vault to restore from",
            )
        })
    }
}

/// A place as the `folder` and `vault` fields of a list or a restore.
fn split(place: &Destination) -> Result<(Option<String>, bool), WireError> {
    match place {
        Destination::Folder { path } => Ok((Some(path.clone()), false)),
        Destination::Vault {} => Ok((None, true)),
        Destination::Unrecognized => Err(WireError::new(
            ErrorCode::BadRequest,
            "this build cannot list or restore there",
        )),
    }
}

fn join(folder: Option<&str>, vault: bool) -> Result<Option<Destination>, WireError> {
    match (folder, vault) {
        (Some(_), true) => Err(WireError::new(
            ErrorCode::BadRequest,
            "name a folder or Vault, not both",
        )),
        (Some(path), false) => Ok(Some(Destination::folder(path))),
        (None, true) => Ok(Some(Destination::VAULT)),
        (None, false) => Ok(None),
    }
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

/// What `backup.snapshots` sends: a full-path folder, Vault, or neither.
pub fn check_list(list: &ListSnapshots) -> Result<(), WireError> {
    list.place()?.as_ref().map_or(Ok(()), check_destination)
}

/// What `backup.restore` sends: a full-path folder or Vault, and a listed
/// name.
pub fn check_restore(restore: &Restore) -> Result<(), WireError> {
    check_destination(&restore.place()?)?;
    check_backup_name(&restore.backup)
}

/// Whether a call names Vault itself, so reaches the service: a list or a
/// restore there, or choosing it. A save to Vault, and a restore, wait
/// with no call timeout anyway.
pub fn names_vault(call: &Call) -> bool {
    match call {
        Call::BackupSnapshots(list) => list.vault,
        Call::BackupRestore(restore) => restore.vault,
        Call::BackupConfigure(change) => change.destination == Some(Destination::VAULT),
        _ => false,
    }
}

/// [`check_folder`] for a destination; one of a kind this build does not
/// know is refused.
pub fn check_destination(destination: &Destination) -> Result<(), WireError> {
    match destination {
        Destination::Folder { path } => check_folder(path),
        Destination::Vault {} => Ok(()),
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
        let d: Destination = serde_json::from_str(r#"{"kind":"drive","id":"d1"}"#).unwrap();
        assert_eq!(d, Destination::Unrecognized);
        let e: Every = serde_json::from_str(r#""monthly""#).unwrap();
        assert_eq!(e, Every::Unrecognized);
        let v: Destination = serde_json::from_str(r#"{"kind":"vault"}"#).unwrap();
        assert_eq!(v, Destination::VAULT);
        let p: Plan = serde_json::from_str(r#""family""#).unwrap();
        assert_eq!(p, Plan::Unrecognized);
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

    #[test]
    fn a_place_is_a_folder_or_vault() {
        let snapshot = Snapshot {
            backup: "c7f2a91d04b6e83f".into(),
            number: 3,
            made_at: 1,
            bytes: 1,
            computer: None,
        };
        for place in [Destination::folder("/Volumes/Backup"), Destination::VAULT] {
            let restore = Restore::of(&place, &snapshot).unwrap();
            assert_eq!(restore.place().unwrap(), place);
            assert!(check_restore(&restore).is_ok());
            let list = ListSnapshots::of(Some(&place)).unwrap();
            assert_eq!(list.place().unwrap(), Some(place));
        }
        assert_eq!(ListSnapshots::of(None).unwrap().place().unwrap(), None);
        let unknown = Destination::Unrecognized;
        assert!(ListSnapshots::of(Some(&unknown)).is_err());
        assert!(Restore::of(&unknown, &snapshot).is_err());
        let both = ListSnapshots {
            folder: Some("/a".into()),
            vault: true,
        };
        assert_eq!(check_list(&both).unwrap_err().code, ErrorCode::BadRequest);
        let from_vault = Restore::of(&Destination::VAULT, &snapshot).unwrap();
        let nowhere = Restore {
            vault: false,
            ..from_vault.clone()
        };
        assert!(check_restore(&nowhere).is_err());
        let twice = Restore {
            folder: Some("/a".into()),
            ..from_vault.clone()
        };
        assert_eq!(
            check_restore(&twice).unwrap_err().code,
            ErrorCode::BadRequest
        );
        assert!(names_vault(&Call::BackupRestore(from_vault)));
        let choose = Configure {
            destination: Some(Destination::VAULT),
            ..Default::default()
        };
        assert!(names_vault(&Call::BackupConfigure(choose)));
        let own = ListSnapshots::default();
        assert!(!names_vault(&Call::BackupSnapshots(own)));
    }
}
