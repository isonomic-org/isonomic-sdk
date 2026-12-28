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
//! `account.wallet_pair_cancel` with its session stops it, as
//! `backup.restore_cancel` stops one that opens a restore. A restore
//! that no wrap opens here meets `backup_needs_approval` while
//! `set_approver` names another computer, then `backup_needs_wallet`
//! once the backup is sealed to the wallet, then `backup_locked`. The
//! test engine does not check that the account has a phone wallet.

use std::collections::HashMap;
use std::sync::Arc;

use isonomic_proto::account::{PairingState, PairingStep, WalletPairing};
use isonomic_proto::backup::{
    open, Approve, Backup, Opener, Openers, Restore, WalletOpener, WalletSigning,
};
use isonomic_proto::{ErrorCode, Reply, ServerMessage, WireError};
use tokio::sync::mpsc::Sender;

use crate::account::refused;
use crate::account_wallet::{PAIRING_URI, PHONE_WALLET, PHONE_WALLET_NAME};
use crate::backup::{cancelled, check_fetch, run, start_fetch, Backups, Inner, COMPUTER};
use crate::backup_fake::FakeBackup;
use crate::conn::{failure, result};
use crate::State;

/// This computer's id, in the account's computers and among the
/// backup's openers.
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
    /// The running signing's session, when it opens a restore.
    restoring: Option<String>,
    /// Signings stopped before they ended, by session, with what their
    /// call answers. Taken when the signing ends.
    stopped: HashMap<String, WireError>,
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

    /// A wallet restore signed as `session` starts its fetch: the phone
    /// is let go, and a stop that landed since the signing ended answers.
    pub(crate) fn fetch_starts(&mut self, session: &str) -> Result<(), WireError> {
        self.restoring = None;
        self.stopped.remove(session).map_or(Ok(()), Err)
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

fn on_probation() -> WireError {
    refused("A computer that joined in the last 30 days can't change who opens your backups.")
}

/// Claim the phone, in the same lock as the checks before it: the
/// network on and no other signing. Shows the pairing at `waiting` and
/// answers its session.
fn begin(inner: &mut Inner, online: bool, restoring: bool) -> Result<String, WireError> {
    if !online {
        let message = "Only this device is on. Turn it off to use a phone wallet.";
        return Err(WireError::new(ErrorCode::RemoteDisabled, message));
    }
    if inner.backup.signing.is_some() {
        let message = "A phone wallet is already being asked. Finish that first.";
        return Err(WireError::new(ErrorCode::BackupRunning, message));
    }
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
    inner.open.restoring = restoring.then(|| session.clone());
    Ok(session)
}

/// Run `claim` under the backup's lock, and tell the shell only when it
/// changed something.
fn claim<T>(
    backups: &Backups,
    claim: impl FnOnce(&mut Inner) -> Result<T, WireError>,
) -> Result<T, WireError> {
    let mut inner = backups.inner.lock().unwrap();
    let claimed = claim(&mut inner)?;
    backups.tell(&inner);
    Ok(claimed)
}

/// Show `step` of the signing, unless it was stopped.
fn show(inner: &mut Inner, session: &str, step: u32, state: PairingState, signature: u8) {
    let open = !inner.open.stopped.contains_key(session);
    if let Some(signing) = inner.backup.signing.as_mut().filter(|_| open) {
        signing.step = PairingStep { step, state };
        signing.signature = signature;
    }
}

/// Ask the phone, as `begin` claimed it, for `signatures` signatures (2
/// to link, 1 to restore) as the owner wallet `owner`, showing each state
/// on the backup. Answers the wallet it opens with; the signing is gone
/// either way.
async fn sign(
    state: &Arc<State>,
    session: String,
    owner: &str,
    signatures: u8,
) -> Result<WalletOpener, WireError> {
    let backups = &state.backup;
    let (mut held, mut cancels) = (backups.held.subscribe(), backups.cancels.subscribe());
    loop {
        // Read after subscribing: a stop from before is seen here, one
        // from after wakes the wait.
        if backups
            .inner
            .lock()
            .unwrap()
            .open
            .stopped
            .contains_key(&session)
        {
            break;
        }
        tokio::select! {
            biased;
            Ok(()) = cancels.changed() => {
                if backups.inner.lock().unwrap().open.stopped.contains_key(&session) {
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
    for (at, step) in steps.into_iter().enumerate() {
        backups.change(|inner| show(inner, &session, at as u32 + 2, step, at as u8));
    }
    // A stop that lands up to here is read with the end, in one lock. A
    // restore's stays claimed until its fetch starts (`start_fetch`).
    let stopped = backups.change(|inner| {
        inner.backup.signing = None;
        inner.open.stopped.remove(&session)
    });
    match phone {
        _ if stopped.is_some() => Err(stopped.unwrap_or_else(declined)),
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

/// `backup.wallet_link`: on an established computer, the phone signs
/// twice and the backup is sealed to the wallet. Answered from a task of
/// its own.
pub(crate) fn link(
    state: Arc<State>,
    out: Sender<ServerMessage>,
    id: u64,
    online: bool,
) -> Option<ServerMessage> {
    let begun = claim(&state.backup, |inner| match inner.open.probation {
        true => Err(on_probation()),
        false => begin(inner, online, false),
    });
    let session = match begun {
        Ok(session) => session,
        Err(error) => return Some(failure(id, error)),
    };
    tokio::spawn(async move {
        let linked = sign(&state, session, PHONE_WALLET, 2).await.map(|wallet| {
            state.backup.change(|inner| {
                inner.open.wallet = Some(wallet);
                inner.backup.openers = Some(inner.open.openers());
                Reply::Backup(Box::new(inner.backup.clone()))
            })
        });
        let _ = out.send(answer(id, linked)).await;
    });
    None
}

/// `backup.restore { wallet: true }` of a backup sealed to the wallet:
/// checked first, so the phone is asked only for a restore that can run,
/// then fetched once it signed, with every check made again.
pub(crate) fn restore(
    state: Arc<State>,
    out: Sender<ServerMessage>,
    id: u64,
    restore: Restore,
    online: bool,
) -> Option<ServerMessage> {
    let begun = claim(&state.backup, |inner| {
        check_fetch(inner, &restore, online)?;
        let owner = inner.open.wallet.as_ref().map(|w| w.address.clone());
        let owner = owner.ok_or_else(|| inner.open.closed())?;
        Ok((begin(inner, online, true)?, owner))
    });
    let (session, owner) = match begun {
        Ok(begun) => begun,
        Err(error) => return Some(failure(id, error)),
    };
    tokio::spawn(async move {
        let signed = sign(&state, session.clone(), &owner, 1).await;
        // The switch may have turned while the phone was asked.
        let online = crate::account::network_on(&state);
        let cancels = state.backup.cancels.subscribe();
        let started = match signed {
            Ok(_) => start_fetch(&state.backup, restore, online, Some(&session)),
            Err(error) => {
                state.backup.inner.lock().unwrap().open.restoring = None;
                Err(error)
            }
        };
        match started {
            Ok(started) => run(state, out, id, started, cancels).await,
            Err(error) => drop(out.send(failure(id, error)).await),
        }
    });
    None
}

fn answer(id: u64, outcome: Result<Reply, WireError>) -> ServerMessage {
    match outcome {
        Ok(reply) => result(id, reply),
        Err(error) => failure(id, error),
    }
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

/// Stop `session`, unless it is already stopped: its call answers
/// `error`.
fn stop_as(backups: &Backups, inner: &mut Inner, session: &str, error: WireError) {
    if !inner.open.stopped.contains_key(session) {
        inner.open.stopped.insert(session.to_string(), error);
        backups.cancels.send_modify(|n| *n += 1);
    }
}

/// `account.wallet_pair_cancel` of the running backup signing: it stops,
/// and its call answers `wallet_declined`. Any other session is left
/// alone.
pub(crate) fn stop(state: &State, session: &str) {
    let backups = &state.backup;
    let mut inner = backups.inner.lock().unwrap();
    let signing = inner.backup.signing.as_ref();
    if signing.is_some_and(|s| s.pairing.session == session) {
        stop_as(backups, &mut inner, session, declined());
    }
}

/// `backup.restore_cancel` while a wallet restore asks the phone, or has
/// it signed and not yet started its fetch: it stops, and answers
/// `backup_cancelled`. Whether there was one.
pub(crate) fn stop_restore(backups: &Backups, inner: &mut Inner) -> bool {
    let Some(session) = inner.open.restoring.clone() else {
        return false;
    };
    stop_as(backups, inner, &session, cancelled());
    true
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
