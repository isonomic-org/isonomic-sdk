// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Signing in on Isonomic's sign-in page, by email or with a wallet.
//!
//! `sign_in_begin` asks the sign-in service for a page and answers its
//! address and a short code; the window opens the page in the person's
//! browser and shows the code beside it, so the person can see the page is
//! the one this computer asked for. `sign_in_finish` waits until the
//! person finishes there, then answers the account. `sign_in_cancel` stops
//! waiting. The window and apps never talk to the service themselves.
//!
//! The account's address and the wallet's address are separate fields.
//! They are the same today, and may differ later: show each as given and
//! never derive one from the other.

use serde::{Deserialize, Serialize};

use super::Account;

/// How the person signs in on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SignInMethod {
    /// A code sent to the person's email, typed on the page.
    Email,
    /// A signature from a wallet the person connects on the page.
    Wallet,
    #[serde(other)]
    Unrecognized,
}

/// Params of `account.sign_in_begin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInBegin {
    pub method: SignInMethod,
}

/// Answer to `account.sign_in_begin`: the page to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInPage {
    /// Opaque, for `sign_in_finish` and `sign_in_cancel`.
    pub session: String,
    /// The page, to open in the person's browser as given.
    pub url: String,
    /// A short code the page shows too; the window shows it beside the
    /// button that opens the page. Not a secret, and never typed.
    pub code: String,
    /// When the page stops working, in Unix seconds.
    pub expires_at: u64,
}

/// Params of `account.sign_in_finish` and `account.sign_in_cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInSession {
    pub session: String,
}

/// Answer to `account.sign_in_finish`: this computer is in the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedIn {
    /// The account now; `account.address` is the account's address.
    pub account: Account,
    pub method: SignInMethod,
    /// The address of the wallet that signed this computer in: the
    /// person's own for `wallet`, the one the service keeps for `email`.
    pub wallet: String,
    /// The email the person signed in with, for `email`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

/// Params of `account.passkey`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetPasskey {}

/// Answer to `account.passkey`: whether the person has a passkey for
/// signing in. A passkey is added and removed on the sign-in page, and
/// only to an account that exists: it never makes one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passkey {
    pub set_up: bool,
    /// When it was added, in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_method_decodes() {
        let method: SignInMethod = serde_json::from_str(r#""phone""#).unwrap();
        assert_eq!(method, SignInMethod::Unrecognized);
        let none: Passkey = serde_json::from_str(r#"{"set_up":false}"#).unwrap();
        assert_eq!(none, Passkey::default());
    }
}
