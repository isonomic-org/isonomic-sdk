// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Who can open a backup, and how a computer that cannot comes to.
//!
//! Each backup key is sealed to every party that may open it, in a public
//! list kept beside the snapshots: a computer of the account, or the
//! account's owner phone wallet (from one fixed signature). Nothing else
//! opens it; no service holds the key. [`Openers`] is that list as the
//! window shows it.
//!
//! - `backup.wallet_link` asks the owner phone wallet to sign the fixed
//!   message twice, checks the two agree, and seals this Capsule's backup
//!   to it, so a new computer opens it with the wallet when no computer
//!   is left.
//! - `backup.approve` lets a computer that joined the account open this
//!   computer's backups, after the Mac's password or Touch ID.
//! - `backup.restore { wallet: true }` opens a backup with the wallet on a
//!   computer that no other computer can approve.
//!
//! While the phone wallet is asked, the backup's [`signing`] shows where
//! it stands, on every `backup_change`: the pairing to draw as a QR code,
//! then the account's pairing states (`waiting`, `connected`, `signing`).
//! The call's answer ends it. The window stops it with
//! `account.wallet_pair_cancel { session }`, as it stops a sign-in
//! pairing; the call then answers `wallet_declined`.
//!
//! [`signing`]: super::Backup::signing

use serde::{Deserialize, Serialize};

use crate::account::{PairingStep, WalletPairing};
use crate::{ErrorCode, WireError};

/// Who can open this Capsule's backup. Part of [`Backup`](super::Backup).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Openers {
    /// The computers of the account the backup key is sealed to: the
    /// established ones, and those one of them approved. A computer of
    /// the account not listed opens it only after `backup.approve`.
    #[serde(default)]
    pub computers: Vec<Opener>,
    /// The owner phone wallet, once `backup.wallet_link` sealed the key to
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallet: Option<WalletOpener>,
    /// Only this computer can open the backup, and no wallet: if it is
    /// lost, nobody can. Say so on the Backups page, and before turning
    /// backups on, with a way to connect a phone wallet or add a computer.
    #[serde(default)]
    pub only_this_computer: bool,
}

/// One computer that can open the backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opener {
    /// The account's id for it, as `account.devices` lists it.
    pub id: String,
    pub name: String,
    /// The computer answering.
    #[serde(default)]
    pub this: bool,
}

/// The owner phone wallet, as the backup is sealed to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalletOpener {
    /// Its address, to show.
    pub address: String,
    /// The number of the key it signed for: 1 until the wallet is
    /// replaced or the key turned.
    pub key: u32,
}

/// The phone wallet while `backup.wallet_link` or a wallet restore waits
/// on it. Part of [`Backup`](super::Backup) until the call answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalletSigning {
    /// The pairing to draw as a QR code, as for a sign-in. Its `session`
    /// stops it with `account.wallet_pair_cancel`.
    pub pairing: WalletPairing,
    /// Where the pairing stands: `waiting`, `connected` or `signing`.
    /// Its end is the call's answer, never a state here.
    #[serde(flatten)]
    pub step: PairingStep,
    /// Which signature the phone is asked for: 1, then 2 while
    /// `backup.wallet_link` asks again to compare. 0 before it is asked.
    pub signature: u8,
}

/// Params of `backup.wallet_link`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalletLink {}

/// Params of `backup.approve`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approve {
    /// The computer to let in, by its id in `account.devices`.
    pub device: String,
}

/// The longest computer id `backup.approve` takes, in bytes.
pub const MAX_DEVICE_ID_BYTES: usize = 256;

/// What `backup.approve` sends: a computer id of 1 to
/// [`MAX_DEVICE_ID_BYTES`] bytes of printable ASCII. Refusals are
/// `bad_request`, and never repeat the id.
pub fn check_approve(approve: &Approve) -> Result<(), WireError> {
    let id = &approve.device;
    let fine = !id.is_empty()
        && id.len() <= MAX_DEVICE_ID_BYTES
        && id.bytes().all(|b| b.is_ascii_graphic());
    match fine {
        true => Ok(()),
        false => Err(WireError::new(
            ErrorCode::BadRequest,
            "that is not a computer of the account",
        )),
    }
}

/// The error a restore answers when no wrap names this computer: who can
/// still open the backup decides it. `approver` is another computer of
/// the account that can open it; `wallet` is the owner wallet's address
/// when the backup is sealed to it. With neither, it is locked.
pub fn closed(approver: Option<&str>, wallet: Option<&str>) -> WireError {
    let (code, message) = match (approver, wallet) {
        (Some(name), _) => (
            ErrorCode::BackupNeedsApproval,
            format!("Let this computer open your backups on {name}, then try again."),
        ),
        (None, Some(_)) => (
            ErrorCode::BackupNeedsWallet,
            "Sign with your phone wallet to open this backup.".to_string(),
        ),
        (None, None) => (
            ErrorCode::BackupLocked,
            "This backup was locked to computers that are no longer in your account. \
             It can't be opened."
                .to_string(),
        ),
    };
    let mut error = WireError::new(code, message);
    error.wallet = wallet.map(str::to_string);
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::PairingState;

    #[test]
    fn signing_is_flat_beside_its_pairing() {
        let signing = WalletSigning {
            pairing: WalletPairing {
                session: "s1".into(),
                uri: "pair:1".into(),
                expires_at: 9,
                computer_name: "Mac".into(),
                fingerprint: "F".into(),
            },
            step: PairingStep {
                step: 1,
                state: PairingState::Waiting,
            },
            signature: 0,
        };
        let text = serde_json::to_string(&signing).unwrap();
        assert!(
            text.contains(r#""step":1,"state":"waiting","signature":0"#),
            "{text}"
        );
        assert_eq!(
            serde_json::from_str::<WalletSigning>(&text).unwrap(),
            signing
        );
        let none: Openers = serde_json::from_str("{}").unwrap();
        assert_eq!(none, Openers::default());
    }

    #[test]
    fn a_closed_backup_names_who_can_open_it() {
        let both = closed(Some("Studio Mac"), Some("0xab"));
        assert_eq!(both.code, ErrorCode::BackupNeedsApproval);
        assert_eq!(both.wallet.as_deref(), Some("0xab"));
        assert!(both.message.contains("Studio Mac"));
        let wallet = closed(None, Some("0xab"));
        assert_eq!(wallet.code, ErrorCode::BackupNeedsWallet);
        assert_eq!(closed(None, None).code, ErrorCode::BackupLocked);
        assert_eq!(closed(None, None).wallet, None);
        for bad in ["", "a b", &"d".repeat(257)] {
            let approve = Approve { device: bad.into() };
            assert_eq!(
                check_approve(&approve).unwrap_err().code,
                ErrorCode::BadRequest
            );
        }
        assert!(check_approve(&Approve {
            device: "dev1".into()
        })
        .is_ok());
    }
}
