// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's `wallet.*`: the signed-in account's wallet, the
//! requests waiting for the person, and the operations sent, with a
//! stand-in chain scripted through [`FakeWallet`](crate::FakeWallet).
//!
//! The chain is reachable, every touch is given and every operation stays
//! `sent` until a test says otherwise. Approving the first request puts the
//! account on the chain (`deployed`, told as `anchor_changed`).

use std::sync::{Arc, Mutex};

use isonomic_proto::account::{AccountKind, ChangeKind, KeyStore};
use isonomic_proto::agents::AppId;
use isonomic_proto::wallet::{
    Activity, Amount, ChainCall, Operation, OperationState, Pending, PendingList, Request,
    RequestId, Sent, Wallet, WalletChange, WalletChangeKind,
};
use isonomic_proto::{Call, ErrorCode, Reply, ServerMessage, WireError};
use tokio::sync::{broadcast, mpsc, watch};

use crate::account::{network_on, refused, tell};
use crate::conn::respond;
use crate::waiting::reply_when;
use crate::State;

/// The chain's own token, as balances and fees show it.
pub const NATIVE: &str = "COIN";
/// Its decimals.
pub const NATIVE_DECIMALS: u8 = 18;
/// The fee every request shows until a test sets another.
pub const FEE: &str = "42000000000000";

/// A native amount of `value` in its smallest unit.
pub fn native(value: impl Into<String>) -> Amount {
    Amount {
        value: value.into(),
        decimals: NATIVE_DECIMALS,
        symbol: NATIVE.into(),
    }
}

/// What a request came to: sent, or an error for its asker.
pub(crate) type Outcome = Result<Sent, WireError>;

/// One request, waiting or decided.
pub(crate) struct Asked {
    pub(crate) pending: Pending,
    /// `None` while it waits for the person.
    pub(crate) outcome: watch::Sender<Option<Outcome>>,
}

impl Asked {
    fn is_waiting(&self) -> bool {
        self.outcome.borrow().is_none()
    }
}

pub(crate) struct Inner {
    pub(crate) balance: Option<Amount>,
    pub(crate) fee: Option<Amount>,
    /// False: approving answers `wallet_unavailable`.
    pub(crate) reachable: bool,
    /// False: the person cancels the touch, and approving answers
    /// `wallet_declined` with the request still waiting.
    pub(crate) touch: bool,
    pub(crate) next: u64,
    /// Oldest first.
    pub(crate) requests: Vec<Asked>,
    /// Newest first.
    pub(crate) activity: Vec<Operation>,
}

pub(crate) struct Wallets {
    pub(crate) inner: Mutex<Inner>,
    /// Every change, for shell status subscriptions.
    pub(crate) changes: broadcast::Sender<WalletChange>,
}

impl Default for Wallets {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                balance: None,
                fee: Some(native(FEE)),
                reachable: true,
                touch: true,
                next: 1,
                requests: Vec::new(),
                activity: Vec::new(),
            }),
            changes: broadcast::channel(64).0,
        }
    }
}

fn unknown() -> WireError {
    WireError::new(ErrorCode::NotFound, "no such wallet request")
}

impl Wallets {
    /// Tell every shell status subscription.
    pub(crate) fn announce(
        &self,
        what: WalletChangeKind,
        request: Option<&str>,
        operation: Option<&str>,
    ) {
        let _ = self.changes.send(WalletChange {
            what,
            request: request.map(str::to_string),
            operation: operation.map(str::to_string),
        });
    }

    /// The account left this computer (signed out or closed): every
    /// waiting request answers `wallet_declined`, and the requests, the
    /// activity and the balance go with the account.
    pub(crate) fn forget(&self) {
        let mut inner = self.inner.lock().unwrap();
        let message = "The account left this computer. Nothing was signed.";
        for asked in inner.requests.iter().filter(|a| a.is_waiting()) {
            let left = WireError::new(ErrorCode::WalletDeclined, message);
            asked.outcome.send_replace(Some(Err(left)));
            self.announce(
                WalletChangeKind::RequestEnded,
                Some(&asked.pending.id),
                None,
            );
        }
        inner.requests.clear();
        inner.activity.clear();
        inner.balance = None;
    }
}

impl Inner {
    fn mint(&mut self, prefix: &str) -> String {
        let n = self.next;
        self.next += 1;
        format!("{prefix}-{n}")
    }

    /// The request `id` as `asker` reaches it: an app only its own, the
    /// shell (`None`) any.
    fn find(&self, id: &str, asker: Option<&str>) -> Result<&Asked, WireError> {
        let at = self.at(id, asker)?;
        Ok(&self.requests[at])
    }

    /// Where request `id` is, as `asker` reaches it.
    fn at(&self, id: &str, asker: Option<&str>) -> Result<usize, WireError> {
        let reaches =
            |a: &Asked| asker.is_none() || a.pending.app.as_ref().map(AppId::as_str) == asker;
        self.requests
            .iter()
            .position(|a| a.pending.id == id && reaches(a))
            .ok_or_else(unknown)
    }

    /// Where request `id` is, while it still waits for the person.
    fn undecided(&self, id: &str) -> Result<usize, WireError> {
        let at = self.at(id, None)?;
        match self.requests[at].is_waiting() {
            true => Ok(at),
            false => Err(refused("That request was already decided.")),
        }
    }
}

/// `value` of the chain's token, as people read it: `0.01 COIN`.
fn shown(value: &str) -> String {
    let places = usize::from(NATIVE_DECIMALS);
    let digits = format!("{value:0>width$}", width = places + 1);
    let (whole, fraction) = digits.split_at(digits.len() - places);
    match fraction.trim_end_matches('0') {
        "" => format!("{whole} {NATIVE}"),
        fraction => format!("{whole}.{fraction} {NATIVE}"),
    }
}

/// `0x8c2f…5b62`.
fn short(address: &str) -> String {
    let tail = address.len().saturating_sub(4);
    format!("{}…{}", &address[..6.min(tail)], &address[tail..])
}

/// The engine's plain words for what `calls` do, as the test engine says
/// them.
pub fn summary(calls: &[ChainCall]) -> String {
    let one = |call: &ChainCall| {
        let to = short(&call.to);
        match (call.data.is_empty(), call.value == "0") {
            (true, _) => format!("Send {} to {to}", shown(&call.value)),
            (false, true) => format!("Use the contract at {to}"),
            (false, false) => format!("Use the contract at {to}, sending {}", shown(&call.value)),
        }
    };
    calls.iter().map(one).collect::<Vec<_>>().join(", then ")
}

/// Answer a `wallet.*` call: `result` later, from a task of its own, once
/// the person decides; every other one here and now. `app` is the asker,
/// `None` for the window.
pub(crate) fn dispatch(
    state: &Arc<State>,
    out: mpsc::Sender<ServerMessage>,
    id: u64,
    app: Option<&str>,
    call: Call,
) -> Option<ServerMessage> {
    if let Err(error) = isonomic_proto::wallet::check(&call) {
        return Some(respond(id, Err(error)));
    }
    match call {
        Call::WalletResult(RequestId { id: request }) => {
            let outcome = {
                let inner = state.wallet.inner.lock().unwrap();
                inner.find(&request, app).map(|a| a.outcome.subscribe())
            };
            match outcome {
                Ok(outcome) => {
                    reply_when(out, id, outcome, Option::clone, |found| {
                        found.ok_or_else(unknown)?.map(Reply::WalletSent)
                    });
                    None
                }
                Err(error) => Some(respond(id, Err(error))),
            }
        }
        call => Some(respond(id, answer(state, app, call))),
    }
}

fn answer(state: &State, app: Option<&str>, call: Call) -> Result<Reply, WireError> {
    let wallets = &state.wallet;
    match call {
        Call::WalletGet(_) => {
            let online = network_on(state);
            let account = state.account.lock().unwrap();
            account.signed_in()?;
            let built_in = account.account.kind == AccountKind::IsonomicWallet;
            let inner = wallets.inner.lock().unwrap();
            Ok(Reply::Wallet(Wallet {
                address: account.account.address.clone(),
                on_chain: account.account.deployed,
                balance: inner.balance.clone().filter(|_| online),
                key_store: built_in.then_some(KeyStore::SecureChip),
            }))
        }
        Call::WalletRequest(Request { calls, reason }) => {
            // Held until the request is in, so a sign-out cannot slip
            // between the check and the push and leave it behind.
            let account = state.account.lock().unwrap();
            account.signed_in()?;
            let mut inner = wallets.inner.lock().unwrap();
            let pending = Pending {
                id: inner.mint("req"),
                app: app.map(AppId::from),
                reason,
                summary: summary(&calls),
                calls,
                fee: inner.fee.clone(),
            };
            let id = pending.id.clone();
            let outcome = watch::channel(None).0;
            inner.requests.push(Asked { pending, outcome });
            wallets.announce(WalletChangeKind::RequestWaiting, Some(&id), None);
            Ok(Reply::WalletRequest(RequestId { id }))
        }
        Call::WalletPending(_) => {
            let inner = wallets.inner.lock().unwrap();
            let requests = inner.requests.iter().filter(|a| a.is_waiting());
            let requests = requests.map(|a| a.pending.clone()).collect();
            Ok(Reply::WalletPending(PendingList { requests }))
        }
        Call::WalletApprove(RequestId { id }) => approve(state, &id).map(Reply::WalletSent),
        Call::WalletDecline(RequestId { id }) => {
            let inner = wallets.inner.lock().unwrap();
            let declined = WireError::new(ErrorCode::WalletDeclined, "The request was declined.");
            let at = inner.undecided(&id)?;
            inner.requests[at].outcome.send_replace(Some(Err(declined)));
            wallets.announce(WalletChangeKind::RequestEnded, Some(&id), None);
            Ok(Reply::Done {})
        }
        Call::WalletActivity(_) => {
            let operations = wallets.inner.lock().unwrap().activity.clone();
            Ok(Reply::WalletActivity(Activity { operations }))
        }
        _ => Err(WireError::new(ErrorCode::BadRequest, "not a wallet call")),
    }
}

/// The person's touch, then sign and send: the operation is `sent`, the
/// asker's `result` answers it, and the account is on the chain.
fn approve(state: &State, id: &str) -> Result<Sent, WireError> {
    let online = network_on(state);
    let mut account = state.account.lock().unwrap();
    account.signed_in()?;
    if account.account.kind != AccountKind::IsonomicWallet {
        return Err(refused(
            "Only the built-in wallet signs on this computer for now.",
        ));
    }
    let wallets = &state.wallet;
    let mut inner = wallets.inner.lock().unwrap();
    let at = inner.undecided(id)?;
    let pending = inner.requests[at].pending.clone();
    if !online {
        let message = "Only this device is on. Turn it off for this step.";
        return Err(WireError::new(ErrorCode::RemoteDisabled, message));
    }
    if !inner.reachable {
        let message = "The chain can't be reached. Nothing was sent; try again.";
        return Err(WireError::new(ErrorCode::WalletUnavailable, message));
    }
    if !inner.touch {
        let message = "The touch was cancelled. Nothing was signed.";
        return Err(WireError::new(ErrorCode::WalletDeclined, message));
    }
    let sent = Sent {
        operation: inner.mint("op"),
    };
    let operation = Operation {
        operation: sent.operation.clone(),
        state: OperationState::Sent,
        app: pending.app,
        summary: pending.summary,
        at: account.now,
    };
    inner.activity.insert(0, operation);
    inner.requests[at]
        .outcome
        .send_replace(Some(Ok(sent.clone())));
    wallets.announce(
        WalletChangeKind::RequestEnded,
        Some(id),
        Some(&sent.operation),
    );
    if !account.account.deployed {
        account.account.deployed = true;
        tell(
            state,
            ChangeKind::AnchorChanged,
            None,
            &account.view(online),
        );
    }
    Ok(sent)
}
