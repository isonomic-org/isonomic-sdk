// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's wallet sign-in, with no browser: `wallet_create` for
//! the built-in wallet, and a scripted phone wallet for
//! `wallet_connect_begin`, a `wallet_connect_status` that waits for the
//! next state, and `wallet_connect_cancel`.
//!
//! A pairing runs through on its own as it opens: the phone wallet
//! [`PHONE_WALLET`] connects, signs, and the pairing is `done` (or
//! `refused`, by the purpose's rules below) before the first status.
//! When a test holds pairings, each waits at `waiting` for
//! `scan_pairing`, then at `signing` for `sign_pairing`,
//! `decline_pairing`, `expire_pairing` or `refuse_pairing`.
//!
//! `sign_up` makes the account at the wallet's address with this computer
//! in it, and is refused for a wallet the service has an account for;
//! `join` brings this computer into that account, and is refused for one
//! it has not; `link` adds the wallet to the signed-in account.

use std::collections::HashMap;
use std::sync::Arc;

use isonomic_proto::account::{
    AccountKind, ChangeKind, EmailOutcome, PairingPurpose, PairingState, PairingStep,
    SignInMethods, WalletCreate, WalletPairing,
};
use isonomic_proto::{Call, ErrorCode, Reply, ServerMessage, WireError};
use tokio::sync::watch;

use crate::account::{
    refused, tell, unreachable_service, AccountState, AtWallet, FakeAccount, ALREADY_IN,
    UNREACHABLE,
};
use crate::account_email::Remote;
use crate::conn::{failure, result, Conn};
use crate::State;

/// The phone wallet's address, unless a test sets another.
pub const PHONE_WALLET: &str = "0x3b7e9d1c5a2f48e06d9c1b7a4e3f2d8c6a5b0e19";

/// The name the phone wallet gives for itself.
pub const PHONE_WALLET_NAME: &str = "Phone wallet";

/// Every pairing's URI. Opaque, as a real one is.
pub const PAIRING_URI: &str = "wc:7f3a9c1e@2?relay-protocol=irn&symKey=5d2b8e";

/// How long a pairing lasts, in seconds.
const PAIRING_SECS: u64 = 300;

pub(crate) struct Pairing {
    purpose: PairingPurpose,
    expires_at: u64,
    /// Every state so far; step n is `states[n - 1]`.
    states: Vec<PairingState>,
    /// The number of states, for a waiting status.
    count: watch::Sender<usize>,
}

impl Pairing {
    fn ended(&self) -> bool {
        self.states.last().is_some_and(PairingState::ended)
    }

    fn push(&mut self, state: PairingState) {
        if !self.ended() {
            self.states.push(state);
            self.count.send_replace(self.states.len());
        }
    }
}

#[derive(Default)]
pub(crate) struct Pairings {
    open: HashMap<String, Pairing>,
    held: bool,
    /// The phone wallet's `(address, name)`, when a test set one.
    wallet: Option<(String, String)>,
}

impl Pairings {
    fn phone(&self) -> (String, String) {
        let fixed = || (PHONE_WALLET.to_string(), PHONE_WALLET_NAME.to_string());
        self.wallet.clone().unwrap_or_else(fixed)
    }
}

fn gone() -> WireError {
    WireError::new(ErrorCode::CodeExpired, "That pairing expired. Start again.")
}

/// Answer `wallet_create`, `wallet_connect_begin` and
/// `wallet_connect_cancel`.
pub(crate) fn answer(
    state: &State,
    account: &mut AccountState,
    call: Call,
    kit_saved: bool,
    in_use: bool,
) -> Result<Reply, WireError> {
    match call {
        Call::AccountWalletCreate(create) => create_wallet(state, account, create, kit_saved),
        Call::AccountWalletConnectBegin(begin) => {
            if !account.service.reachable {
                return Err(unreachable_service());
            }
            match begin.purpose {
                PairingPurpose::Link => account.signed_in()?,
                _ if account.account.signed_in() => return Err(refused(ALREADY_IN)),
                _ => {}
            }
            let session = account.mint("wc");
            let expires_at = account.now + PAIRING_SECS;
            let this = account.devices.iter().find(|d| d.this).cloned();
            let this = this.expect("this computer is always listed");
            let mut pairing = Pairing {
                purpose: begin.purpose,
                expires_at,
                states: vec![PairingState::Waiting],
                count: watch::channel(1).0,
            };
            if !account.pairings_held() {
                scan(account, &mut pairing);
                sign(state, account, &mut pairing, in_use);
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
        Call::AccountWalletConnectCancel(cancel) => {
            if let Some(pairing) = account.wallets.open.get_mut(&cancel.session) {
                pairing.push(PairingState::Declined);
            }
            Ok(Reply::Done {})
        }
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("{} is not an account method", other.method()),
        )),
    }
}

impl AccountState {
    fn pairings_held(&self) -> bool {
        self.wallets.held
    }
}

fn create_wallet(
    state: &State,
    account: &mut AccountState,
    create: WalletCreate,
    kit_saved: bool,
) -> Result<Reply, WireError> {
    if account.account.signed_in() {
        return Err(refused(ALREADY_IN));
    }
    if create.kit_confirmed && !kit_saved {
        return Err(refused("Save your recovery kit first, then confirm it."));
    }
    let email = match &create.email_challenge {
        Some(challenge) => {
            if !account.service.reachable {
                return Err(unreachable_service());
            }
            let outcome = EmailOutcome::New;
            Some(crate::account_email::take_verified(
                account, challenge, outcome,
            )?)
        }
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
    Ok(Reply::Account(account.account.clone()))
}

/// The phone scans the QR code and connects; the engine asks it to sign.
fn scan(account: &AccountState, pairing: &mut Pairing) {
    let (wallet, wallet_name) = account.wallets.phone();
    pairing.push(PairingState::Connected {
        wallet,
        wallet_name,
    });
    pairing.push(PairingState::Signing);
}

fn refuse(pairing: &mut Pairing, why: &str) {
    pairing.push(PairingState::Refused { why: why.into() });
}

/// The phone signed: sign in by the purpose's rules, or refuse.
fn sign(state: &State, account: &mut AccountState, pairing: &mut Pairing, in_use: bool) {
    if pairing.ended() {
        return;
    }
    if !account.service.reachable {
        return refuse(pairing, UNREACHABLE);
    }
    let (wallet, _) = account.wallets.phone();
    let known = account
        .service
        .accounts
        .get(&wallet)
        .is_some_and(|r| !r.devices.is_empty());
    match pairing.purpose {
        PairingPurpose::Link => {
            if !account.account.signed_in() {
                return refuse(pairing, "This computer is not signed in.");
            }
            account.methods.wallet = Some(wallet.clone());
            tell(state, ChangeKind::MethodChanged, None, &account.account);
        }
        PairingPurpose::SignUp if known => {
            let why = "This wallet already has an Isonomic account. Join it instead.";
            return refuse(pairing, why);
        }
        PairingPurpose::Join if !known => {
            let why = "This wallet has no Isonomic account yet. Sign up with it instead.";
            return refuse(pairing, why);
        }
        _ => {
            let at = AtWallet {
                key: wallet.clone(),
                wallet: wallet.clone(),
                kind: AccountKind::Wallet,
                email: None,
            };
            if let Err(why) = account.sign_in_at(at, in_use) {
                return refuse(pairing, why);
            }
            tell(state, ChangeKind::SignedIn, None, &account.account);
        }
    }
    pairing.push(PairingState::Done {
        account: account.account.clone(),
        wallet,
    });
}

/// Answer `wallet_connect_status` from a task of its own once the state
/// it asks for is there.
pub(crate) fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    call: Call,
) -> Option<ServerMessage> {
    let Call::AccountWalletConnectStatus(status) = &call else {
        unreachable!("only wallet_connect_status waits here");
    };
    let (session, after) = (status.session.clone(), status.after);
    let mut count = match watch(state, &call, &session) {
        Ok(count) => count,
        Err(error) => return Some(failure(id, error)),
    };
    let want = after.map_or(1, |after| after as usize + 1);
    if let Some(reply) = read(state, &session, after) {
        return Some(result(id, reply));
    }
    let (state, out) = (Arc::clone(state), conn.out.clone());
    tokio::spawn(async move {
        // A dropped connection stops waiting; the pairing goes on, for a
        // window that reconnects.
        tokio::select! {
            _ = count.wait_for(|n| *n >= want) => {}
            () = out.closed() => return,
        }
        let reply = match read(&state, &session, after) {
            Some(reply) => result(id, reply),
            None => failure(id, gone()),
        };
        let _ = out.send(reply).await;
    });
    None
}

fn watch(state: &State, call: &Call, session: &str) -> Result<watch::Receiver<usize>, WireError> {
    crate::account::gate(state, call)?;
    let mut account = state.account.lock().unwrap();
    let now = account.now;
    let pairing = account.wallets.open.get_mut(session).ok_or_else(gone)?;
    if now >= pairing.expires_at {
        pairing.push(PairingState::Expired);
    }
    Ok(pairing.count.subscribe())
}

/// The state the status asks for, if it is there yet: the latest for no
/// `after`, the one after `after`, or the last once the pairing ended.
fn read(state: &State, session: &str, after: Option<u32>) -> Option<Reply> {
    let account = state.account.lock().unwrap();
    let pairing = account.wallets.open.get(session)?;
    let states = &pairing.states;
    let at = match after {
        None => states.len() - 1,
        Some(after) if (after as usize) < states.len() => after as usize,
        Some(_) if pairing.ended() => states.len() - 1,
        Some(_) => return None,
    };
    Some(Reply::PairingStep(PairingStep {
        step: at as u32 + 1,
        state: states[at].clone(),
    }))
}

impl FakeAccount {
    fn pairing(
        &self,
        session: &str,
        f: impl FnOnce(&State, &mut AccountState, &mut Pairing, bool),
    ) -> bool {
        let in_use = self.state.identity.lock().unwrap().kit.in_use;
        let mut account = self.state.account.lock().unwrap();
        let Some(mut pairing) = account.wallets.open.remove(session) else {
            return false;
        };
        let open = !pairing.ended();
        if open {
            f(&self.state, &mut account, &mut pairing, in_use);
        }
        account.wallets.open.insert(session.to_string(), pairing);
        open
    }

    /// Later pairings wait for the test at `waiting` and at `signing`,
    /// instead of running through as they open.
    pub fn hold_pairings(&self, held: bool) {
        self.state.account.lock().unwrap().wallets.held = held;
    }

    /// The held pairings not yet ended: their sessions.
    pub fn open_pairings(&self) -> Vec<String> {
        let account = self.state.account.lock().unwrap();
        let open = account.wallets.open.iter();
        let waiting = open.filter(|(_, pairing)| !pairing.ended());
        waiting.map(|(session, _)| session.clone()).collect()
    }

    /// The phone wallet that scans every later QR code.
    pub fn set_phone_wallet(&self, address: &str, name: &str) {
        let mut account = self.state.account.lock().unwrap();
        account.wallets.wallet = Some((address.into(), name.into()));
    }

    /// The phone scans a held pairing's QR code: `connected`, then
    /// `signing`. False if it is not open.
    pub fn scan_pairing(&self, session: &str) -> bool {
        self.pairing(session, |_, account, pairing, _| {
            if pairing.states.len() == 1 {
                scan(account, pairing)
            }
        })
    }

    /// The person signs on the phone: `done`, or `refused` by the
    /// purpose's rules. False if the pairing is not open.
    pub fn sign_pairing(&self, session: &str) -> bool {
        self.pairing(session, |state, account, pairing, in_use| {
            sign(state, account, pairing, in_use)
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
        self.pairing(session, |_, _, p, _| refuse(p, why))
    }
}
