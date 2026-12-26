// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `account` interface: the person's Isonomic Account, the computers
//! in it, and signing in with email. Shell only.
//!
//! An account is optional. Every engine has a local identity from its
//! first run (`identity.get`), and `account.get` answers it as an account
//! of kind `local` until the person signs in. Signing in with email keeps
//! the local identity's address: the account is made from it, or this
//! computer joins the account the email already has.
//!
//! Signing in on Isonomic's sign-in page, by email or with a wallet, is
//! [`sign_in`]: `sign_in_begin`, then `sign_in_finish`. Signing in with
//! the built-in wallet or a phone wallet, with no browser, is [`wallet`].
//!
//! The email flow is a one-time code: `email_begin` sends it,
//! `email_verify` checks it and says whether the email has an account,
//! then `email_create` or `email_join` finishes. A computer is a key in
//! the account: there is no password and no session list.
//!
//! The calls that reach the network (see [`needs_network`]) answer
//! `remote_disabled` while the person has "Only this device" on, and the
//! account's chain state reads `paused`. Signing out works offline.
//!
//! Changes arrive as `account_change` events on the shell's status
//! subscription (`system.subscribe`). Everything a client decodes here is
//! tolerant: a kind or state from a newer engine decodes as
//! `unrecognized`.

use serde::{Deserialize, Serialize};

use crate::{Call, ErrorCode, WireError};

pub mod sign_in;
pub mod wallet;

pub use sign_in::{
    GetPasskey, Passkey, SignInBegin, SignInMethod, SignInPage, SignInSession, SignedIn,
};
pub use wallet::{
    PairingBegin, PairingPurpose, PairingSession, PairingState, PairingStatus, PairingStep,
    WalletCreate, WalletPairing,
};

/// How the account came to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum AccountKind {
    /// This computer's identity alone: not signed in.
    Local,
    /// Signed in with email; the sign-in service keeps the email.
    Email,
    /// The account lives at a wallet's address.
    Wallet,
    /// Isonomic's built-in wallet: this computer's own key signs for it.
    IsonomicWallet,
    #[serde(other)]
    Unrecognized,
}

/// Where the account's key log stands against the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Anchor {
    /// Not on the chain yet: an ordinary state, and the only one before a
    /// network is live.
    NotAnchored,
    /// The chain holds this computer's latest key change.
    Anchored,
    /// The chain is behind: a change is waiting to reach it.
    Behind,
    /// The engine is reading the chain.
    Checking,
    /// The chain holds a key change this computer did not make or know.
    Fork,
    /// "Only this device" is on: no check runs.
    Paused,
    #[serde(other)]
    Unrecognized,
}

/// The account, as `account.get` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The account's address. Opaque: show it as given.
    pub address: String,
    pub kind: AccountKind,
    /// Whether the account exists on the chain.
    pub deployed: bool,
    pub anchor: Anchor,
    /// When it was made (the local identity's first run, for `local`), in
    /// Unix seconds.
    pub created: u64,
}

impl Account {
    /// Whether the person is signed in: any kind but `local`.
    pub fn signed_in(&self) -> bool {
        self.kind != AccountKind::Local
    }
}

/// What kind of computer a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DeviceKind {
    Laptop,
    Desktop,
    Other,
    #[serde(other)]
    Unrecognized,
}

/// Where a device keeps its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum KeyStore {
    /// A secure chip; the key never leaves it.
    SecureChip,
    /// The operating system's key store.
    System,
    #[serde(other)]
    Unrecognized,
}

/// One computer in the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// Opaque, for `remove_device` and `rename_device`.
    pub id: String,
    /// The name the person gave it, kept in the account's records on the
    /// person's computers, never on the chain.
    pub name: String,
    pub kind: DeviceKind,
    /// When it joined, in Unix seconds.
    pub added: u64,
    /// Its key's fingerprint, for the person to compare.
    pub fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_store: Option<KeyStore>,
    /// The computer answering.
    pub this: bool,
    /// A key change for it is waiting to reach the chain.
    pub pending: bool,
}

/// The ways the account is signed in to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInMethods {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// A linked wallet's address, or the account's own for `wallet`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallet: Option<String>,
    /// The sign-in service holds a key of the account, so an email code
    /// alone brings a new computer in.
    pub managed: bool,
    /// Strict mode: an email code alone brings no computer in; another
    /// computer of the account must approve, or the recovery kit is used.
    pub strict: bool,
}

/// A one-time code the person typed. `Debug` is redacted; `Serialize` is
/// transparent, as the wire needs, so never log a call as JSON.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OneTimeCode(String);

impl OneTimeCode {
    pub fn new(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    /// The code, only to send it.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for OneTimeCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OneTimeCode(..)")
    }
}

/// A code on its way: answer to `email_begin`, `email_change_begin` and
/// `close_begin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Challenge {
    /// Opaque, for the calls that finish the flow.
    pub challenge: String,
    /// Where the code went; absent when none was sent (closing a wallet
    /// account).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// When the code stops working, in Unix seconds.
    pub expires_at: u64,
    /// When the same call may send a new code, in Unix seconds.
    pub resend_at: u64,
}

/// Whether the email of a checked code has an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EmailOutcome {
    /// No account: `email_create` makes one from this computer's identity.
    New,
    /// An account: `email_join` brings this computer into it.
    Existing,
    #[serde(other)]
    Unrecognized,
}

/// Answer to `email_verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailVerified {
    pub challenge: String,
    pub outcome: EmailOutcome,
    /// The existing account's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
}

/// What an `account_change` event says happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChangeKind {
    SignedIn,
    SignedOut,
    /// A computer joined; `device` names it.
    DeviceJoined,
    /// A computer left or was removed; `device` names it.
    DeviceLeft,
    /// An email or wallet was added, changed or removed, or strict mode
    /// was turned.
    MethodChanged,
    /// The chain state changed.
    AnchorChanged,
    /// The account was closed; this computer is local again.
    Closed,
    #[serde(other)]
    Unrecognized,
}

/// An `account_change` event: what happened, and the account after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountChange {
    pub what: ChangeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<Device>,
    pub account: Account,
}

macro_rules! empty {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
        pub struct $name {}
    )*};
}

empty!(
    /// Params of `account.get`.
    GetAccount,
    /// Params of `account.devices`.
    ListDevices,
    /// Params of `account.methods`.
    GetMethods,
    /// Params of `account.add_device_begin`: show a pairing code on this
    /// computer, for one joining the account to type.
    AddDeviceBegin,
    /// Params of `account.email_remove`.
    EmailRemove,
    /// Params of `account.close_begin`.
    CloseBegin,
    /// Params of `account.export`.
    ExportAccount,
);

/// Params of `account.remove_device`: take another computer out of the
/// account. This computer leaves with `sign_out` instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveDevice {
    pub device: String,
}

/// Params of `account.rename_device`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameDevice {
    pub device: String,
    pub name: String,
}

/// Params of `account.add_device_finish`, on the joining computer: the
/// code a computer of the account shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddDeviceFinish {
    pub code: OneTimeCode,
}

/// Params of `account.email_begin`, `account.email_change_begin` and
/// `account.email_add_begin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailBegin {
    pub email: String,
}

/// Params of `account.email_verify` and `account.email_add_finish`: a
/// challenge and the code sent for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailVerify {
    pub challenge: String,
    pub code: OneTimeCode,
}

/// Params of `account.email_create` and `account.email_join`: a verified
/// challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailFinish {
    pub challenge: String,
}

/// Params of `account.email_change_finish`: the code sent to the new
/// address and the one sent to the old.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailChangeFinish {
    pub challenge: String,
    pub code: OneTimeCode,
    pub old_code: OneTimeCode,
}

/// Params of `account.email_strict`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailStrict {
    pub on: bool,
}

/// Params of `account.sign_out`: this computer leaves the account and is
/// local again. Its data stays unless `keep_data` is false, when the
/// engine deletes everything it holds for the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignOut {
    pub keep_data: bool,
}

/// Params of `account.close_finish`. `code` is the one sent for an email
/// account. `person_confirmed` is true only once the person typed the
/// confirmation in the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseFinish {
    pub challenge: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<OneTimeCode>,
    pub person_confirmed: bool,
}

/// The longest email address, in bytes.
pub const MAX_EMAIL_BYTES: usize = 254;

/// The longest device name, in bytes.
pub const MAX_DEVICE_NAME_BYTES: usize = 64;

fn bad(why: &str) -> WireError {
    WireError::new(ErrorCode::BadRequest, why)
}

/// An email address is well formed: one `@` with text on both sides, a
/// dot inside the domain, no space or control character, at most
/// [`MAX_EMAIL_BYTES`]. The message never repeats the address.
pub fn check_email(email: &str) -> Result<(), WireError> {
    let plain = !email.chars().any(|c| c.is_whitespace() || c.is_control());
    let well_formed = match email.split_once('@') {
        Some((local, domain)) => {
            let dot = domain.trim_matches('.').contains('.') && !domain.starts_with('.');
            !local.is_empty() && !domain.contains('@') && dot
        }
        None => false,
    };
    match plain && well_formed && email.len() <= MAX_EMAIL_BYTES {
        true => Ok(()),
        false => Err(bad("that is not an email address")),
    }
}

/// A code is six ASCII digits. The message never repeats it.
pub fn check_code(code: &OneTimeCode) -> Result<(), WireError> {
    let code = code.reveal();
    match code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()) {
        true => Ok(()),
        false => Err(bad("a code is six digits")),
    }
}

/// A device name is 1 to [`MAX_DEVICE_NAME_BYTES`] bytes, not blank, with
/// no control character.
pub fn check_device_name(name: &str) -> Result<(), WireError> {
    let fine = !name.trim().is_empty()
        && name.len() <= MAX_DEVICE_NAME_BYTES
        && !name.chars().any(char::is_control);
    match fine {
        true => Ok(()),
        false => Err(bad("a computer's name is 1 to 64 bytes of plain text")),
    }
}

/// The longest sign-in session id, in bytes.
pub const MAX_SESSION_BYTES: usize = 256;

/// A sign-in session id is 1 to [`MAX_SESSION_BYTES`] bytes of printable
/// ASCII. The message never repeats it.
pub fn check_session(session: &str) -> Result<(), WireError> {
    let fine = !session.is_empty()
        && session.len() <= MAX_SESSION_BYTES
        && session.bytes().all(|b| b.is_ascii_graphic());
    match fine {
        true => Ok(()),
        false => Err(bad("that is not a sign-in session")),
    }
}

/// Check what an account call carries (an email, a code, a name) before
/// anything else, the switch included: a malformed call is `bad_request`
/// whatever the account's state.
pub fn check(call: &Call) -> Result<(), WireError> {
    match call {
        Call::AccountEmailBegin(begin)
        | Call::AccountEmailChangeBegin(begin)
        | Call::AccountEmailAddBegin(begin) => check_email(&begin.email),
        Call::AccountEmailVerify(verify) | Call::AccountEmailAddFinish(verify) => {
            check_code(&verify.code)
        }
        Call::AccountEmailChangeFinish(finish) => {
            check_code(&finish.code).and_then(|()| check_code(&finish.old_code))
        }
        Call::AccountAddDeviceFinish(finish) => check_code(&finish.code),
        Call::AccountCloseFinish(close) => close.code.as_ref().map_or(Ok(()), check_code),
        Call::AccountRenameDevice(rename) => check_device_name(&rename.name),
        Call::AccountSignInBegin(begin) => match begin.method {
            SignInMethod::Unrecognized => Err(bad("not a sign-in method this engine knows")),
            _ => Ok(()),
        },
        Call::AccountSignInFinish(page) | Call::AccountSignInCancel(page) => {
            check_session(&page.session)
        }
        Call::AccountWalletCreate(create) => match &create.email_challenge {
            Some(challenge) => check_session(challenge),
            None if create.kit_confirmed => Ok(()),
            None => Err(bad("the wallet needs an email or the recovery kit")),
        },
        Call::AccountWalletPairBegin(begin) => match begin.purpose {
            PairingPurpose::Unrecognized => Err(bad("not a pairing this engine knows")),
            _ => Ok(()),
        },
        Call::AccountWalletPairStatus(status) => check_session(&status.session),
        Call::AccountWalletPairCancel(pairing) => check_session(&pairing.session),
        _ => Ok(()),
    }
}

/// The account calls that reach the network: refused with
/// `remote_disabled` while "Only this device" is on. Reading the account,
/// its computers, its methods and its passkey, renaming or removing a
/// computer, signing out, exporting, cancelling a sign-in or a pairing,
/// and making the built-in wallet with the recovery kit alone work offline:
/// a key change made offline reaches the chain when the computer is next
/// online.
pub fn needs_network(call: &Call) -> bool {
    matches!(
        call,
        Call::AccountAddDeviceBegin(_)
            | Call::AccountAddDeviceFinish(_)
            | Call::AccountEmailBegin(_)
            | Call::AccountEmailVerify(_)
            | Call::AccountEmailCreate(_)
            | Call::AccountEmailJoin(_)
            | Call::AccountEmailChangeBegin(_)
            | Call::AccountEmailChangeFinish(_)
            | Call::AccountEmailRemove(_)
            | Call::AccountEmailStrict(_)
            | Call::AccountEmailAddBegin(_)
            | Call::AccountEmailAddFinish(_)
            | Call::AccountCloseBegin(_)
            | Call::AccountCloseFinish(_)
            | Call::AccountSignInBegin(_)
            | Call::AccountSignInFinish(_)
            | Call::AccountWalletPairBegin(_)
            | Call::AccountWalletPairStatus(_)
    ) || matches!(call, Call::AccountWalletCreate(c) if c.email_challenge.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails_are_checked_without_repeating_them() {
        for good in ["name@example.com", "a.b+c@mail.example.org"] {
            assert!(check_email(good).is_ok(), "{good}");
        }
        for wrong in [
            "",
            "name",
            "@example.com",
            "a@b",
            "a@.com",
            "a b@c.de",
            "a@b@c.de",
        ] {
            let error = check_email(wrong).unwrap_err();
            assert_eq!(error.code, ErrorCode::BadRequest);
            assert!(wrong.is_empty() || !error.message.contains(wrong));
        }
    }

    #[test]
    fn a_code_is_six_digits_and_never_printed() {
        assert!(check_code(&OneTimeCode::new("042913")).is_ok());
        for wrong in ["", "12345", "1234567", "12a456"] {
            assert!(check_code(&OneTimeCode::new(wrong)).is_err());
        }
        let shown = format!("{:?}", OneTimeCode::new("042913"));
        assert!(!shown.contains("042913"));
    }

    #[test]
    fn names_and_newer_states_decode() {
        assert!(check_device_name("Work laptop").is_ok());
        assert!(check_device_name(" ").is_err() && check_device_name("a\nb").is_err());
        let anchor: Anchor = serde_json::from_str(r#""sealed""#).unwrap();
        assert_eq!(anchor, Anchor::Unrecognized);
        let kind: AccountKind = serde_json::from_str(r#""passkey""#).unwrap();
        assert_eq!(kind, AccountKind::Unrecognized);
    }
}
