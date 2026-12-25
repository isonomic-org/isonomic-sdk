// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Signing in with a wallet, inside the window: Isonomic's built-in wallet
//! (`wallet_create`) and a phone wallet paired by QR code
//! (`wallet_pair_begin`, `wallet_pair_status`,
//! `wallet_pair_cancel`). No browser takes part.
//!
//! The built-in wallet is the person's account itself, signed for by this
//! computer's key, which stays in its chip where it has one. It needs a
//! way back from the start: an email or the recovery kit.
//!
//! A phone wallet scans the pairing's QR code, the engine asks it for one
//! signature and checks it on this computer. The window draws the QR code
//! and follows the pairing's states; it never talks to the phone.

use serde::{Deserialize, Serialize};

use super::Account;

/// Params of `account.wallet_create`. At least one way back is given.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalletCreate {
    /// A challenge `email_verify` answered with `outcome: new`: the email
    /// can bring the account back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_challenge: Option<String>,
    /// True once the person confirmed saving the recovery kit; the engine
    /// checks `identity.kit_saved` was recorded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kit_confirmed: bool,
}

/// What a phone wallet's pairing is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PairingPurpose {
    /// A new account at the wallet's address, with this computer in it.
    SignUp,
    /// This computer joins the account at the wallet's address.
    Join,
    /// Add the wallet to the account this computer is in.
    Link,
    #[serde(other)]
    Unrecognized,
}

/// Params of `account.wallet_pair_begin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingBegin {
    pub purpose: PairingPurpose,
}

/// Answer to `account.wallet_pair_begin`: the pairing to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalletPairing {
    /// Opaque, for `wallet_pair_status` and `wallet_pair_cancel`.
    pub session: String,
    /// The pairing URI, to draw as a QR code and to copy as
    /// given. Opaque: never parse or build one.
    pub uri: String,
    /// When the pairing stops working, in Unix seconds.
    pub expires_at: u64,
    /// This computer's name and key fingerprint, shown beside the QR
    /// code: the signature the phone gives names them.
    pub computer_name: String,
    pub fingerprint: String,
}

/// Params of `account.wallet_pair_status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingStatus {
    pub session: String,
    /// The last step the window saw: the answer is step `after + 1` once
    /// there is one, or the last state if the pairing ends first. Absent:
    /// the latest state now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u32>,
}

/// Params of `account.wallet_pair_cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingSession {
    pub session: String,
}

/// Answer to `account.wallet_pair_status`: one state of a pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingStep {
    /// Counts the pairing's states from 1 (`waiting`).
    pub step: u32,
    #[serde(flatten)]
    pub state: PairingState,
}

/// Where a phone wallet's pairing stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
#[non_exhaustive]
pub enum PairingState {
    /// The QR code is up; nothing scanned it yet.
    Waiting,
    /// A wallet connected.
    Connected {
        /// Its address.
        wallet: String,
        /// The name it gives for itself: show it as given, never trust it.
        wallet_name: String,
    },
    /// The engine asked the phone for the signature.
    Signing,
    /// The signature checked out and this computer is in; an
    /// `account_change` follows.
    Done { account: Account, wallet: String },
    /// The person refused on the phone, or the window cancelled.
    Declined,
    /// The pairing or the signature request ran out.
    Expired,
    /// The engine could not take this wallet; `why` is plain words to
    /// show as written.
    Refused { why: String },
    /// A state from a newer engine.
    #[serde(other)]
    Unrecognized,
}

impl PairingState {
    /// Whether the pairing is over: no later state comes. A state from a
    /// newer engine is not: keep following it.
    pub fn ended(&self) -> bool {
        matches!(
            self,
            PairingState::Done { .. }
                | PairingState::Declined
                | PairingState::Expired
                | PairingState::Refused { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_are_flat_and_newer_ones_decode() {
        let waiting = PairingStep {
            step: 1,
            state: PairingState::Waiting,
        };
        let text = serde_json::to_string(&waiting).unwrap();
        assert_eq!(text, r#"{"step":1,"state":"waiting"}"#);
        let newer: PairingStep =
            serde_json::from_str(r#"{"step":4,"state":"approved_elsewhere","by":"x"}"#).unwrap();
        assert_eq!(newer.state, PairingState::Unrecognized);
        assert!(!newer.state.ended() && !waiting.state.ended());
        let purpose: PairingPurpose = serde_json::from_str(r#""recover""#).unwrap();
        assert_eq!(purpose, PairingPurpose::Unrecognized);
        let none: WalletCreate = serde_json::from_str("{}").unwrap();
        assert_eq!(serde_json::to_string(&none).unwrap(), "{}");
    }
}
