// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Who opens the test engine's backups: this computer, the computers it
//! approved, and the owner phone wallet once `backup.wallet_link` sealed
//! the backup to it.
//!
//! The phone is scripted ([`Phone`], `FakeBackup::set_phone`): the owner
//! wallet [`PHONE_WALLET`] signs unless a test makes it another wallet, a
//! contract wallet, one whose signatures differ, or one that declines. A
//! signing runs through at once; while saves and fetches are held
//! (`FakeBackup::hold`) it waits at `waiting` for `release`, and
//! `account.wallet_pair_cancel` with its session stops it. A restore
//! that no wrap opens here meets `backup_needs_approval` while
//! `set_approver` names another computer, then `backup_needs_wallet`
//! once the backup is sealed to the wallet, then `backup_locked`. The
//! test engine does not check that the account has a phone wallet.

use std::collections::HashSet;
use std::sync::Arc;

use isonomic_proto::account::{PairingState, PairingStep, WalletPairing};
use isonomic_proto::backup::{
    open, Approve, Backup, Opener, Openers, Restore, WalletOpener, WalletSigning,
};
use isonomic_proto::{ErrorCode, WireError};

use crate::account::refused;
use crate::account_wallet::{PAIRING_URI, PHONE_WALLET, PHONE_WALLET_NAME};
use crate::backup::{Backups, Inner, COMPUTER};
use crate::backup_fake::FakeBackup;
use crate::State;

/// This computer's id among the backup's openers.
pub const COMPUTER_ID: &str = "dev-this";

/// The wallet a [`Phone::Other`] signs with.
pub const OTHER_WALLET: &str = "0x9e1c7f3a5b2d8e4c6a0f1b3d5e7c9a2b4d6f8e0a";

/// The key fingerprint every signing's pairing shows.
const FINGERPRINT: &str = "Q7HD 3KPX 9VNC 2TWB";

/// How long a signing's pairing lasts, in seconds.
const PAIRING_SECS: u64 = 300;

/// What the phone does when it is asked to sign for a backup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Phone {
    /// The owner wallet signs, the same way each time.
    #[default]
    Owner,
    /// Another wallet ([`OTHER_WALLET`]) connects and signs.
    Other,
    /// A contract wallet, whose signature opens nothing.
    Contract,
    /// The owner wallet, whose two signatures differ.
    Unsteady,
    /// The person refuses on the phone.
    Declines,
}

#[derive(Default)]
pub(crate) struct Opening {
    /// Computers this one approved, besides itself.
    approved: Vec<Opener>,
    /// The account's backups are sealed to the owner wallet.
    wallet: Option<WalletOpener>,
    /// Another computer of the account that opens the backups restored
    /// here, and can approve this one.
    approver: Option<String>,
    phone: Phone,
    /// This computer joined in the last 30 days.
    probation: bool,
    /// Signings started, for each one's session.
    signings: u64,
    /// Sessions `account.wallet_pair_cancel` stopped.
    stopped: HashSet<String>,
}

impl Opening {
    /// The openers `backup` shows.
    pub(crate) fn openers(&self) -> Openers {
        let this = Opener {
            id: COMPUTER_ID.into(),
            name: COMPUTER.into(),
            this: true,
        };
        Openers {
            computers: std::iter::once(this).chain(self.approved.clone()).collect(),
            wallet: self.wallet.clone(),
            only_this_computer: self.approved.is_empty() && self.wallet.is_none(),
        }
    }

    /// Whether a restore here opens with the wallet's signature: it asks
    /// to, and the backup is sealed to the wallet.
    pub(crate) fn signs(&self, restore: &Restore) -> bool {
        restore.wallet && self.wallet.is_some()
    }

    /// Why a restore that no wrap opens here stops.
    pub(crate) fn closed(&self) -> WireError {
        let wallet = self.wallet.as_ref().map(|w| w.address.as_str());
        open::closed(self.approver.as_deref(), wallet)
    }
}

fn declined() -> WireError {
    WireError::new(ErrorCode::WalletDeclined, "Nothing was signed.")
}

fn unsupported() -> WireError {
    WireError::new(
        ErrorCode::BackupWalletUnsupported,
        "This wallet can't open your backups. Add a second computer instead.",
    )
}

/// Show `step` of the signing, unless it was stopped.
fn show(inner: &mut Inner, session: &str, step: u32, state: PairingState, signature: u8) -> bool {
    let open = !inner.open.stopped.contains(session);
    if let Some(signing) = inner.backup.signing.as_mut().filter(|_| open) {
        signing.step = PairingStep { step, state };
        signing.signature = signature;
    }
    open
}

/// Ask the phone for `signatures` signatures (2 to link, 1 to restore)
/// as the owner wallet `owner`, showing each state on the backup.
/// Answers the wallet it opens with; the signing is gone either way.
pub(crate) async fn sign(
    state: &Arc<State>,
    owner: &str,
    signatures: u8,
) -> Result<WalletOpener, WireError> {
    let backups = &state.backup;
    let (mut held, mut cancels) = (backups.held.subscribe(), backups.cancels.subscribe());
    let session = backups.change(|inner| {
        inner.open.signings += 1;
        let session = format!("backup-signing-{}", inner.open.signings);
        let pairing = WalletPairing {
            session: session.clone(),
            uri: PAIRING_URI.into(),
            expires_at: inner.now + PAIRING_SECS,
            computer_name: COMPUTER.into(),
            fingerprint: FINGERPRINT.into(),
        };
        let step = PairingStep {
            step: 1,
            state: PairingState::Waiting,
        };
        inner.backup.signing = Some(WalletSigning {
            pairing,
            step,
            signature: 0,
        });
        session
    });
    loop {
        tokio::select! {
            biased;
            Ok(()) = cancels.changed() => {
                if backups.inner.lock().unwrap().open.stopped.contains(&session) {
                    break;
                }
            }
            _ = held.wait_for(|held| !*held) => break,
        }
    }
    let phone = backups.inner.lock().unwrap().open.phone;
    let address = if phone == Phone::Other {
        OTHER_WALLET
    } else {
        owner
    };
    let connected = PairingState::Connected {
        wallet: address.into(),
        wallet_name: PHONE_WALLET_NAME.into(),
    };
    let mut steps = vec![connected];
    steps.extend((1..=signatures).map(|_| PairingState::Signing));
    let mut shown = true;
    for (at, step) in steps.into_iter().enumerate() {
        let signature = at as u8;
        shown =
            shown && backups.change(|inner| show(inner, &session, at as u32 + 2, step, signature));
    }
    backups.change(|inner| inner.backup.signing = None);
    match phone {
        _ if !shown => Err(declined()),
        Phone::Declines => Err(declined()),
        Phone::Other => Err(WireError::new(
            ErrorCode::BackupWalletMismatch,
            format!("That is not your account's wallet. Sign with {owner}."),
        )),
        Phone::Contract => Err(unsupported()),
        Phone::Unsteady if signatures > 1 => Err(unsupported()),
        _ => Ok(WalletOpener {
            address: owner.into(),
            key: 1,
        }),
    }
}

fn on_probation() -> WireError {
    refused("A computer that joined in the last 30 days can't change who opens your backups.")
}

/// Check the phone can be asked: the network on, and nothing else
/// waiting on it.
pub(crate) fn check_phone(inner: &Inner, online: bool) -> Result<(), WireError> {
    if !online {
        let message = "Only this device is on. Turn it off to use a phone wallet.";
        return Err(WireError::new(ErrorCode::RemoteDisabled, message));
    }
    match inner.backup.signing {
        Some(_) => Err(WireError::new(
            ErrorCode::BackupRunning,
            "A phone wallet is already being asked. Finish that first.",
        )),
        None => Ok(()),
    }
}

/// Check `backup.wallet_link` may start: the phone can be asked, and this
/// is an established computer.
pub(crate) fn check_link(backups: &Backups, online: bool) -> Result<(), WireError> {
    let inner = backups.inner.lock().unwrap();
    check_phone(&inner, online)?;
    match inner.open.probation {
        true => Err(on_probation()),
        false => Ok(()),
    }
}

/// `backup.wallet_link`, once the phone signed twice: the backup is
/// sealed to the wallet.
pub(crate) async fn link(state: &Arc<State>) -> Result<Backup, WireError> {
    let wallet = sign(state, PHONE_WALLET, 2).await?;
    Ok(state.backup.change(|inner| {
        inner.open.wallet = Some(wallet);
        inner.backup.openers = Some(inner.open.openers());
        inner.backup.clone()
    }))
}

/// `backup.approve`: let a computer of the account open this one's
/// backups.
pub(crate) fn approve(state: &State, approve: Approve) -> Result<Backup, WireError> {
    // The account first, then the backup: never both locks the other way.
    let device = {
        let account = state.account.lock().unwrap();
        account
            .devices
            .iter()
            .find(|d| d.id == approve.device)
            .cloned()
    };
    let device = device.ok_or_else(|| {
        WireError::new(ErrorCode::NotFound, "That computer is not in your account.")
    })?;
    if device.this || device.id == COMPUTER_ID {
        let message = "This computer already opens its own backups.";
        return Err(WireError::new(ErrorCode::BadRequest, message));
    }
    state.backup.change(|inner| {
        if inner.open.probation {
            return Err(on_probation());
        }
        if !inner.open.approved.iter().any(|o| o.id == device.id) {
            inner.open.approved.push(Opener {
                id: device.id,
                name: device.name,
                this: false,
            });
        }
        inner.backup.openers = Some(inner.open.openers());
        Ok(inner.backup.clone())
    })
}

/// `account.wallet_pair_cancel` of a backup's signing: it stops, and its
/// call answers `wallet_declined`. Any other session is left alone.
pub(crate) fn stop(state: &State, session: &str) {
    let backups = &state.backup;
    let mut inner = backups.inner.lock().unwrap();
    let ours = inner
        .backup
        .signing
        .as_ref()
        .map(|s| s.pairing.session.as_str());
    if ours == Some(session) {
        inner.open.stopped.insert(session.to_string());
        drop(inner);
        backups.cancels.send_modify(|n| *n += 1);
    }
}

impl FakeBackup {
    fn opening<T>(&self, f: impl FnOnce(&mut Opening) -> T) -> T {
        self.backups().change(|inner| {
            let out = f(&mut inner.open);
            inner.backup.openers = Some(inner.open.openers());
            out
        })
    }

    /// What the phone does at the next signing. [`Phone::Owner`] at the
    /// start.
    pub fn set_phone(&self, phone: Phone) {
        self.opening(|open| open.phone = phone);
    }

    /// This computer joined the account in the last 30 days: it may not
    /// link a wallet or approve a computer (`account_refused`).
    pub fn set_probation(&self, on: bool) {
        self.opening(|open| open.probation = on);
    }

    /// Another computer of the account, by name, opens the backups
    /// restored here and can approve this one; `None` for none left.
    pub fn set_approver(&self, name: Option<&str>) {
        self.opening(|open| open.approver = name.map(str::to_string));
    }

    /// The account's backups are sealed to the owner wallet, as after a
    /// `backup.wallet_link` on another computer, or are not.
    pub fn seal_to_wallet(&self, sealed: bool) {
        let wallet = sealed.then(|| WalletOpener {
            address: PHONE_WALLET.into(),
            key: 1,
        });
        self.opening(|open| open.wallet = wallet);
    }
}
