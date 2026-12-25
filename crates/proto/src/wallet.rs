// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The wallet (`wallet.*`): the account's address on the chain, its
//! balance, the requests waiting for the person, and what was sent.
//!
//! Nothing is ever signed without the person. An app with the `wallet`
//! capability asks (`wallet.request`) and waits for the answer
//! (`wallet.result`); the window shows the request on its sheet
//! (`wallet.pending`), and only the window approves or declines it. The
//! engine asks for the person's touch itself before it signs. Apps never
//! see the balance, a key, or anything another app asked.
//!
//! Changes arrive as `wallet_change` events on the shell's status
//! subscription (`system.subscribe`). See `docs/interfaces/wallet.md`.

use serde::{Deserialize, Serialize};

use crate::account::KeyStore;
use crate::agents::AppId;
use crate::auth::denied;
use crate::error::{ErrorCode, WireError};
use crate::manifest::Capabilities;
use crate::Call;

/// An amount of a token: `value` in its smallest unit, as a decimal
/// string, and how to show it (`value` / 10^`decimals`, then `symbol`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    pub value: String,
    pub decimals: u8,
    pub symbol: String,
}

/// The answer to `wallet.get`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wallet {
    /// The account's address on the chain.
    pub address: String,
    /// The account is on the chain (the account's `deployed`). Until it
    /// is, the first approved request puts it there, and an
    /// `account_change` (`anchor_changed`) tells the window.
    pub on_chain: bool,
    /// Absent while it is not known: offline, or not read yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<Amount>,
    /// Where this computer keeps the key that signs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_store: Option<KeyStore>,
}

/// One call the account makes on the chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainCall {
    /// The address called, `0x` and 40 hex digits.
    pub to: String,
    /// What is sent with it, in the smallest unit, as a decimal string of
    /// at most [`MAX_VALUE`].
    pub value: String,
    /// The call's data, `0x` and at least one hex byte. Left out for a
    /// plain send.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
}

/// Params of `wallet.request`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Made together, in order, as one operation: all or none.
    pub calls: Vec<ChainCall>,
    /// The asker's words for why, shown on the sheet as written.
    pub reason: String,
}

/// Params of `wallet.result`, `wallet.approve` and `wallet.decline`; also
/// the `wallet_request` answer to `wallet.request`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestId {
    pub id: String,
}

/// Params of `wallet.get`, `wallet.pending` and `wallet.activity`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {}

/// The `wallet_sent` answer: the person approved and the operation went
/// to the chain. `wallet.activity` follows it from there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub operation: String,
}

/// A request waiting for the person, as the window's sheet shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub id: String,
    /// The app that asked; absent when the window did (Send).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
    pub reason: String,
    /// The engine's plain words for what the calls do.
    pub summary: String,
    pub calls: Vec<ChainCall>,
    /// What the chain will charge, when it can be known before signing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee: Option<Amount>,
}

/// The `wallet_pending` answer, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingList {
    pub requests: Vec<Pending>,
}

/// Where a sent operation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum OperationState {
    /// Signed, and waiting to reach the chain (offline, or queued).
    Waiting,
    /// On its way: the chain has it.
    Sent,
    /// In a block.
    Confirmed,
    /// The chain refused it or it ran out; nothing it held was spent.
    Failed,
    #[serde(other)]
    Unrecognized,
}

/// One operation the account sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    pub operation: String,
    pub state: OperationState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
    pub summary: String,
    /// When the person approved it, in Unix seconds.
    pub at: u64,
}

/// The `wallet_activity` answer, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub operations: Vec<Operation>,
}

/// What a `wallet_change` event says happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum WalletChangeKind {
    /// The balance changed, or became known.
    Balance,
    /// A request is waiting for the person: show the sheet.
    RequestWaiting,
    /// A waiting request was approved or declined.
    RequestEnded,
    /// A sent operation moved on (`wallet.activity` has its state).
    OperationChanged,
    #[serde(other)]
    Unrecognized,
}

/// A `wallet_change` event. Read the wallet, the pending requests or the
/// activity again for what changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalletChange {
    pub what: WalletChangeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
}

/// The `wallet` capability of a manifest: the app may ask the person to
/// approve calls. Nothing narrows it yet; fields may come later.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalletAccess {}

/// The most calls one request carries.
pub const MAX_CALLS: usize = 16;
/// The largest `value`: 2^256 - 1.
pub const MAX_VALUE: &str = "115792089237316195423570985084696878365799946674457584007913129639935";
/// The longest reason, in bytes.
pub const MAX_REASON: usize = 280;

fn bad(why: &str) -> WireError {
    WireError::new(ErrorCode::BadRequest, why)
}

fn hex_digits(text: &str) -> Option<&str> {
    let digits = text.strip_prefix("0x")?;
    digits
        .bytes()
        .all(|b| b.is_ascii_hexdigit())
        .then_some(digits)
}

fn check_call(call: &ChainCall) -> Result<(), WireError> {
    if !hex_digits(&call.to).is_some_and(|d| d.len() == 40) {
        return Err(bad("`to` is not an address"));
    }
    let value = call.value.as_str();
    let fits =
        value.len() < MAX_VALUE.len() || (value.len() == MAX_VALUE.len() && value <= MAX_VALUE);
    if value.is_empty() || !fits || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad("`value` is not a whole number"));
    }
    let bytes = |d: &str| !d.is_empty() && d.len().is_multiple_of(2);
    match call.data.is_empty() || hex_digits(&call.data).is_some_and(bytes) {
        true => Ok(()),
        false => Err(bad("`data` is not hex bytes")),
    }
}

/// Check what a wallet call carries before anything else: a malformed call
/// is `bad_request` whatever the wallet's state.
pub fn check(call: &Call) -> Result<(), WireError> {
    match call {
        Call::WalletRequest(request) => {
            if request.calls.is_empty() || request.calls.len() > MAX_CALLS {
                return Err(bad("a request carries 1 to 16 calls"));
            }
            if request.reason.trim().is_empty() || request.reason.len() > MAX_REASON {
                return Err(bad("a request needs a reason of at most 280 bytes"));
            }
            request.calls.iter().try_for_each(check_call)
        }
        Call::WalletResult(request)
        | Call::WalletApprove(request)
        | Call::WalletDecline(request)
            if request.id.is_empty() =>
        {
            Err(bad("that is not a wallet request"))
        }
        _ => Ok(()),
    }
}

/// May an app ask? It needs the capability; the rest of the interface is
/// the window's (`Call::window_only`), refused before this. Which answers
/// an app waits for is the engine's: another asker's id is `not_found`.
pub(crate) fn authorize(app: &str, capabilities: &Capabilities) -> Result<(), WireError> {
    match capabilities.wallet {
        Some(_) => Ok(()),
        None => Err(denied(app, "use the wallet")),
    }
}
