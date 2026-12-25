// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's wallet sign-in, with no browser: `wallet_create` for
//! the built-in wallet, and a scripted phone wallet for
//! `wallet_pair_begin`, a `wallet_pair_status` that waits for the next
//! state, and `wallet_pair_cancel`.
//!
//! A pairing runs through on its own as it opens: the phone wallet
//! [`PHONE_WALLET`] connects, signs, and the pairing is `done` (or
//! `refused`, by the purpose's rules below) before the first status.
//! When a test holds pairings, each waits at `waiting` for
//! `scan_pairing`, then at `signing` for `sign_pairing`,
//! `decline_pairing`, `expire_pairing` or `refuse_pairing`. The clock
//! past `expires_at` ends a pairing that has not ended as `expired`.
//!
//! `sign_up` makes the account at the wallet's address with this computer
//! in it, and is refused for a wallet the service has an account for;
//! `join` brings this computer into that account, and is refused for one
//! it has not; `link` adds a wallet with no account of its own to the
//! signed-in account.

use std::collections::HashMap;

use isonomic_proto::account::{
    AccountKind, ChangeKind, EmailOutcome, PairingBegin, PairingPurpose, PairingState,
    PairingStatus, PairingStep, SignInMethods, WalletCreate, WalletPairing,
};
use isonomic_proto::{Call, ErrorCode, Reply, ServerMessage, WireError};
use tokio::sync::{mpsc, watch};

use crate::account::{
    refused, tell, unreachable_service, AccountState, FakeAccount, SignInAt, ALREADY_IN, NOT_IN,
    UNREACHABLE,
};
use crate::account_email::{take_verified, Remote};
use crate::conn::failure;
use crate::waiting::reply_when;
use crate::State;

/// The phone wallet's address, unless a test sets another.
pub const PHONE_WALLET: &str = "0x3b7e9d1c5a2f48e06d9c1b7a4e3f2d8c6a5b0e19";

/// The name the phone wallet gives for itself.
pub const PHONE_WALLET_NAME: &str = "Phone wallet";

/// Every pairing's URI. Opaque, as a real one is.
pub const PAIRING_URI: &str = "pair:7f3a9c1e?key=5d2b8e";

/// How long a pairing lasts, in seconds.
const PAIRING_SECS: u64 = 300;

/// A wallet's `(address, name)`.
type Phone = (String, String);

pub(crate) struct Pairing {
    purpose: PairingPurpose,
    expires_at: u64,
    /// The wallet that connected, which is the one that signs.
    phone: Option<Phone>,
    /// Every state so far, step n at `n - 1`: the one record a waiting
    /// status watches.
    states: watch::Sender<Vec<PairingState>>,
}

fn ended(states: &[PairingState]) -> bool {
    states.last().is_some_and(PairingState::ended)
}

/// The state a status asks for, if it is there yet: the latest for no
/// `after`, otherwise step `after + 1`, or the last once the pairing has
/// ended without reaching it.
fn step(states: &[PairingState], after: Option<u32>) -> Option<PairingStep> {
    let at = match after.map(|a| a as usize) {
        None => states.len() - 1,
        Some(after) if after < states.len() => after,
        Some(_) if ended(states) => states.len() - 1,
        Some(_) => return None,
    };
    Some(PairingStep {
        step: at as u32 + 1,
        state: states[at].clone(),
    })
}

impl Pairing {
    fn ended(&self) -> bool {
        ended(&self.states.borrow())
    }

    /// Add a state, unless the pairing has ended.
    fn push(&self, state: PairingState) {
        self.states.send_if_modified(|states| {
            let open = !ended(states);
            if open {
                states.push(state);
            }
            open
        });
    }

    /// End it as `expired` once the clock reaches `expires_at`.
    fn expire(&self, now: u64) {
        if now >= self.expires_at {
            self.push(PairingState::Expired);
        }
    }
}

#[derive(Default)]
pub(crate) struct Pairings {
    open: HashMap<String, Pairing>,
    held: bool,
    /// The phone wallet that scans later codes, when a test set one.
    phone: Option<Phone>,
}

impl Pairings {
    fn phone(&self) -> Phone {
        let fixed = || (PHONE_WALLET.to_string(), PHONE_WALLET_NAME.to_string());
        self.phone.clone().unwrap_or_else(fixed)
    }

    pub(crate) fn expire(&self, now: u64) {
        self.open.values().for_each(|pairing| pairing.expire(now));
    }
}

fn gone() -> WireError {
    WireError::new(ErrorCode::CodeExpired, "That pairing expired. Start again.")
}

/// `wallet_create`: the built-in wallet, with an email or the kit.
pub(crate) fn create(
    state: &State,
    account: &mut AccountState,
    create: WalletCreate,
    kit_saved: bool,
    online: bool,
) -> Result<Reply, WireError> {
    if account.account.signed_in() {
        return Err(refused(ALREADY_IN));
    }
    if create.kit_confirmed && !kit_saved {
        return Err(refused("Save your recovery kit first, then confirm it."));
    }
    let email = match &create.email_challenge {
        Some(_) if !account.service.reachable => return Err(unreachable_service()),
        Some(challenge) => Some(take_verified(account, challenge, EmailOutcome::New)?),
        None => None,
    };
    if let Some(email) = &email {
        let remote = Remote {
            address: account.account.address.clone(),
            created: account.account.created,
            strict: false,
            devices: account.devices.clone(),
        };
        account.service.accounts.insert(email.clone(), remote);
    }
    account.account.kind = AccountKind::IsonomicWallet;
    account.methods = SignInMethods {
        managed: email.is_some(),
        email,
        wallet: None,
        strict: false,
    };
    tell(state, ChangeKind::SignedIn, None, &account.account);
    Ok(Reply::Account(account.view(online)))
}

/// `wallet_pair_begin`: a pairing to show, which runs through at once
/// unless pairings are held.
pub(crate) fn begin(
    state: &State,
    account: &mut AccountState,
    begin: PairingBegin,
    in_use: bool,
) -> Result<Reply, WireError> {
    if !account.service.reachable {
        return Err(unreachable_service());
    }
    match begin.purpose {
        PairingPurpose::Link => account.signed_in()?,
        _ if account.account.signed_in() => return Err(refused(ALREADY_IN)),
        _ => {}
    }
    let session = account.mint("pair");
    let expires_at = account.now + PAIRING_SECS;
    let this = account.devices.iter().find(|d| d.this).cloned();
    let this = this.expect("this computer is always listed");
    let mut pairing = Pairing {
        purpose: begin.purpose,
        expires_at,
        phone: None,
        states: watch::channel(vec![PairingState::Waiting]).0,
    };
    if !account.wallets.held {
        scan(account, &mut pairing);
        let signed = signed(state, account, &pairing, in_use);
        pairing.push(signed);
    }
    account.wallets.open.insert(session.clone(), pairing);
    Ok(Reply::WalletPairing(WalletPairing {
        session,
        uri: PAIRING_URI.into(),
        expires_at,
        computer_name: this.name,
        fingerprint: this.fingerprint,
    }))
}

/// `wallet_pair_cancel`: a waiting status answers `declined`.
pub(crate) fn cancel(account: &mut AccountState, session: &str) -> Reply {
    if let Some(pairing) = account.wallets.open.get(session) {
        pairing.push(PairingState::Declined);
    }
    Reply::Done {}
}

/// `wallet_pair_status`: answered from a task of its own once the state
/// it asks for is there. A dropped connection only stops the waiting:
/// the pairing goes on, for a window that reconnects.
pub(crate) fn status(
    state: &State,
    out: mpsc::Sender<ServerMessage>,
    id: u64,
    call: &Call,
    status: PairingStatus,
) -> Option<ServerMessage> {
    let states = match watch(state, call, &status.session) {
        Ok(states) => states,
        Err(error) => return Some(failure(id, error)),
    };
    let after = status.after;
    reply_when(
        out,
        id,
        states,
        move |states| step(states, after).is_some(),
        move |states| {
            let step = states.and_then(|states| step(&states, after));
            step.map(Reply::PairingStep).ok_or_else(gone)
        },
        || {},
    );
    None
}

fn watch(
    state: &State,
    call: &Call,
    session: &str,
) -> Result<watch::Receiver<Vec<PairingState>>, WireError> {
    crate::account::gate(state, call)?;
    let account = state.account.lock().unwrap();
    if !account.service.reachable {
        return Err(unreachable_service());
    }
    let pairing = account.wallets.open.get(session).ok_or_else(gone)?;
    pairing.expire(account.now);
    Ok(pairing.states.subscribe())
}

/// The phone scans the QR code and connects; the engine asks it to sign.
fn scan(account: &AccountState, pairing: &mut Pairing) {
    let (wallet, wallet_name) = account.wallets.phone();
    pairing.phone = Some((wallet.clone(), wallet_name.clone()));
    pairing.push(PairingState::Connected {
        wallet,
        wallet_name,
    });
    pairing.push(PairingState::Signing);
}

/// The connected phone signed: the state that ends the pairing, after
/// signing in by the purpose's rules.
fn signed(
    state: &State,
    account: &mut AccountState,
    pairing: &Pairing,
    in_use: bool,
) -> PairingState {
    let refuse = |why: &str| PairingState::Refused { why: why.into() };
    if !account.service.reachable {
        return refuse(UNREACHABLE);
    }
    let Some((wallet, _)) = pairing.phone.clone() else {
        return refuse("No wallet connected.");
    };
    let known = account
        .service
        .accounts
        .get(&wallet)
        .is_some_and(|r| !r.devices.is_empty());
    match pairing.purpose {
        PairingPurpose::SignUp | PairingPurpose::Link if known => {
            refuse("This wallet already has an Isonomic account.")
        }
        PairingPurpose::Join if !known => {
            refuse("This wallet has no Isonomic account yet. Sign up with it instead.")
        }
        PairingPurpose::Link if !account.account.signed_in() => refuse(NOT_IN),
        PairingPurpose::Link => {
            link(account, &wallet);
            tell(state, ChangeKind::MethodChanged, None, &account.account);
            done(account, wallet)
        }
        _ => {
            let at = SignInAt {
                key: wallet.clone(),
                wallet: wallet.clone(),
                kind: AccountKind::Wallet,
                email: None,
            };
            match account.sign_in_at(at, in_use) {
                Ok(()) => {
                    tell(state, ChangeKind::SignedIn, None, &account.account);
                    done(account, wallet)
                }
                Err(why) => refuse(why),
            }
        }
    }
}

/// The service lets the wallet bring computers into this account.
fn link(account: &mut AccountState, wallet: &str) {
    let remote = Remote {
        address: account.account.address.clone(),
        created: account.account.created,
        strict: account.methods.strict,
        devices: account.devices.clone(),
    };
    account.service.accounts.insert(wallet.into(), remote);
    account.methods.wallet = Some(wallet.into());
}

fn done(account: &AccountState, wallet: String) -> PairingState {
    PairingState::Done {
        account: account.account.clone(),
        wallet,
    }
}

impl FakeAccount {
    /// Run `f` on an open pairing, once the clock has had its say. False
    /// if it is unknown or has ended.
    fn pairing(
        &self,
        session: &str,
        f: impl FnOnce(&State, &mut AccountState, &mut Pairing, bool),
    ) -> bool {
        let in_use = self.state.identity.lock().unwrap().kit.in_use;
        let mut account = self.state.account.lock().unwrap();
        let account = &mut *account;
        // Out of the map while `f` runs, so it may change the account too.
        let Some(mut pairing) = account.wallets.open.remove(session) else {
            return false;
        };
        pairing.expire(account.now);
        let open = !pairing.ended();
        if open {
            f(&self.state, account, &mut pairing, in_use);
        }
        account.wallets.open.insert(session.into(), pairing);
        open
    }

    /// Later pairings wait for the test at `waiting` and at `signing`,
    /// instead of running through as they open.
    pub fn hold_pairings(&self, held: bool) {
        self.state.account.lock().unwrap().wallets.held = held;
    }

    /// The pairings not yet ended: their sessions.
    pub fn open_pairings(&self) -> Vec<String> {
        let account = self.state.account.lock().unwrap();
        let open = account.wallets.open.iter();
        let waiting = open.filter(|(_, pairing)| !pairing.ended());
        waiting.map(|(session, _)| session.clone()).collect()
    }

    /// The phone wallet that scans every later QR code.
    pub fn set_phone_wallet(&self, address: &str, name: &str) {
        let mut account = self.state.account.lock().unwrap();
        account.wallets.phone = Some((address.into(), name.into()));
    }

    /// The phone scans a held pairing's QR code: `connected`, then
    /// `signing`. False if it is not open or was scanned already.
    pub fn scan_pairing(&self, session: &str) -> bool {
        let mut scanned = false;
        let open = self.pairing(session, |_, account, pairing, _| {
            if pairing.phone.is_none() {
                scan(account, pairing);
                scanned = true;
            }
        });
        open && scanned
    }

    /// The person signs on the phone: `done`, or `refused` by the
    /// purpose's rules. False if the pairing is not open.
    pub fn sign_pairing(&self, session: &str) -> bool {
        self.pairing(session, |state, account, pairing, in_use| {
            let signed = signed(state, account, pairing, in_use);
            pairing.push(signed);
        })
    }

    /// The person refuses on the phone: `declined`.
    pub fn decline_pairing(&self, session: &str) -> bool {
        self.pairing(session, |_, _, p, _| p.push(PairingState::Declined))
    }

    /// The pairing or its signature request runs out: `expired`.
    pub fn expire_pairing(&self, session: &str) -> bool {
        self.pairing(session, |_, _, p, _| p.push(PairingState::Expired))
    }

    /// The engine cannot take the wallet, as for a contract wallet:
    /// `refused` with `why`.
    pub fn refuse_pairing(&self, session: &str, why: &str) -> bool {
        let refused = PairingState::Refused { why: why.into() };
        self.pairing(session, |_, _, p, _| p.push(refused))
    }
}
