// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's sign-in service: email accounts, one-time codes,
//! strict mode and closing. It keeps what the real service keeps (the
//! email, the address it points to, the computers it let in) and sends
//! every code as [`CODE`](crate::account::CODE). Five wrong codes end a
//! challenge; a code lasts ten minutes and may be resent after thirty
//! seconds.

use std::collections::HashMap;

use isonomic_proto::account::{
    self as wire, check_code, check_email, Account, AccountKind, Anchor, ChangeKind, Device,
    DeviceKind, EmailOutcome, EmailVerified, OneTimeCode, SignInMethods,
};
use isonomic_proto::{Call, ErrorCode, Reply, WireError};

use crate::account::{refused, tell, AccountState, CODE};
use crate::State;

/// Wrong codes one challenge takes before it ends.
const TRIES: u32 = 5;

/// One account the service knows.
#[derive(Clone)]
pub(crate) struct Remote {
    pub(crate) address: String,
    pub(crate) created: u64,
    pub(crate) strict: bool,
    /// The computers it let in.
    pub(crate) devices: Vec<Device>,
}

pub(crate) struct Service {
    pub(crate) reachable: bool,
    /// One record per account.
    records: Vec<Remote>,
    /// Each key (an email or a wallet address) to its account's record:
    /// an account's keys share one record, so they never drift apart.
    keys: HashMap<String, usize>,
    /// When each address may be sent a new code.
    resend_at: HashMap<String, u64>,
    /// `(to, what)`: `code` or `notice`.
    pub(crate) sent: Vec<(String, String)>,
}

impl Default for Service {
    fn default() -> Self {
        Self {
            reachable: true,
            records: Vec::new(),
            keys: HashMap::new(),
            resend_at: HashMap::new(),
            sent: Vec::new(),
        }
    }
}

impl Service {
    pub(crate) fn get(&self, key: &str) -> Option<&Remote> {
        self.keys.get(key).map(|&at| &self.records[at])
    }

    pub(crate) fn get_mut(&mut self, key: &str) -> Option<&mut Remote> {
        self.keys.get(key).map(|&at| &mut self.records[at])
    }

    /// Whether `key` belongs to an account with computers in it.
    pub(crate) fn has_computers(&self, key: &str) -> bool {
        self.get(key).is_some_and(|r| !r.devices.is_empty())
    }

    /// A new account under `key`.
    pub(crate) fn insert(&mut self, key: &str, remote: Remote) {
        self.records.push(remote);
        self.keys.insert(key.into(), self.records.len() - 1);
    }

    /// `key`'s account, made with `make` if it has none.
    pub(crate) fn entry(&mut self, key: &str, make: impl FnOnce() -> Remote) -> &mut Remote {
        if !self.keys.contains_key(key) {
            self.insert(key, make());
        }
        self.get_mut(key).expect("inserted above")
    }

    /// `key` also reaches the account of `of`, or a new one from `make`
    /// when `of` has none.
    pub(crate) fn add_key(&mut self, key: &str, of: Option<&str>, make: impl FnOnce() -> Remote) {
        match of.and_then(|of| self.keys.get(of).copied()) {
            Some(at) => drop(self.keys.insert(key.into(), at)),
            None => self.insert(key, make()),
        }
    }

    /// `old` no longer reaches its account; `new` does instead, if given.
    pub(crate) fn move_key(&mut self, old: &str, new: Option<&str>) {
        if let (Some(at), Some(new)) = (self.keys.remove(old), new) {
            self.keys.insert(new.into(), at);
        }
    }

    pub(crate) fn existing(&mut self, email: &str, address: &str, now: u64) {
        let other = Device {
            id: "dev-other".into(),
            name: "Other computer".into(),
            kind: DeviceKind::Desktop,
            added: now.saturating_sub(86_400),
            fingerprint: "C9XW 2LNE 7TQA 5RFD".into(),
            key_store: None,
            this: false,
            pending: false,
        };
        let remote = Remote {
            address: address.into(),
            created: now.saturating_sub(86_400),
            strict: false,
            devices: vec![other],
        };
        self.insert(email, remote);
    }

    pub(crate) fn set_strict(&mut self, email: &str, on: bool) {
        if let Some(remote) = self.get_mut(email) {
            remote.strict = on;
        }
    }

    /// A computer left the account: its admission closes.
    pub(crate) fn forget_device(&mut self, methods: &SignInMethods, device: &str) {
        let key = methods.email.as_ref().or(methods.wallet.as_ref());
        if let Some(remote) = key.and_then(|key| self.get_mut(key)) {
            remote.devices.retain(|d| d.id != device);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    SignIn,
    Change,
    /// An email for an account that has none.
    Add,
    Close,
}

pub(crate) struct Challenge {
    email: Option<String>,
    purpose: Purpose,
    expires_at: u64,
    tries_left: u32,
    verified: Option<EmailOutcome>,
}

impl Challenge {
    /// Opened by a signed-in account, so it ends when this computer
    /// leaves it; a sign-in challenge belongs to the local computer.
    pub(crate) fn for_the_account(&self) -> bool {
        self.purpose != Purpose::SignIn
    }
}

fn expired() -> WireError {
    let message = "That code has expired. Send a new one.";
    WireError::new(ErrorCode::CodeExpired, message)
}

/// Send a code to `email` (none when `email` is absent) and open a
/// challenge for it.
fn begin(
    account: &mut AccountState,
    purpose: Purpose,
    email: Option<String>,
) -> Result<Reply, WireError> {
    let now = account.now;
    if let Some(to) = &email {
        let wait = account
            .service
            .resend_at
            .get(to)
            .copied()
            .unwrap_or_default();
        if now < wait {
            let message = format!("A new code can be sent in {} seconds.", wait - now);
            return Err(WireError::new(ErrorCode::RateLimited, message));
        }
        account.service.resend_at.insert(to.clone(), now + 30);
        account.service.sent.push((to.clone(), "code".into()));
    }
    let id = account.mint("ch");
    let challenge = Challenge {
        email: email.clone(),
        purpose,
        expires_at: now + 600,
        tries_left: TRIES,
        verified: None,
    };
    account.challenges.insert(id.clone(), challenge);
    Ok(Reply::Challenge(wire::Challenge {
        challenge: id,
        email,
        expires_at: now + 600,
        resend_at: now + 30,
    }))
}

/// Check a code against its challenge, counting a wrong one.
fn check(
    account: &mut AccountState,
    id: &str,
    purpose: Purpose,
    code: &OneTimeCode,
) -> Result<(), WireError> {
    check_code(code)?;
    let now = account.now;
    let Some(challenge) = account.challenges.get_mut(id) else {
        return Err(expired());
    };
    if challenge.purpose != purpose || now >= challenge.expires_at {
        return Err(expired());
    }
    if code.reveal() == CODE {
        return Ok(());
    }
    challenge.tries_left -= 1;
    match challenge.tries_left {
        0 => {
            account.challenges.remove(id);
            let message = "Too many wrong codes. Send a new one.";
            Err(WireError::new(ErrorCode::CodeExpired, message))
        }
        left => {
            let message = format!("That code is not right. {left} tries left.");
            Err(WireError::new(ErrorCode::CodeWrong, message))
        }
    }
}

/// A verified sign-in challenge with this outcome, taken.
pub(crate) fn take_verified(
    account: &mut AccountState,
    id: &str,
    outcome: EmailOutcome,
) -> Result<String, WireError> {
    let found = account.challenges.get(id);
    let found = found.filter(|c| c.purpose == Purpose::SignIn && c.expires_at > account.now);
    let Some(challenge) = found else {
        return Err(expired());
    };
    match challenge.verified {
        Some(got) if got == outcome => {}
        Some(_) => {
            let why = match outcome {
                EmailOutcome::New => "this email has an account: join it",
                _ => "this email has no account: create one",
            };
            return Err(WireError::new(ErrorCode::BadRequest, why));
        }
        None => {
            return Err(WireError::new(
                ErrorCode::BadRequest,
                "verify the code first",
            ))
        }
    }
    let challenge = account.challenges.remove(id).expect("found above");
    Ok(challenge.email.unwrap_or_default())
}

/// This computer joins `email`'s account. Refused while its own identity
/// holds apps and chats: where they would go is not settled yet.
pub(crate) fn join(
    state: &State,
    account: &mut AccountState,
    email: &str,
    in_use: bool,
) -> Result<Reply, WireError> {
    if in_use {
        return Err(refused(crate::account::IN_USE));
    }
    let this = account.devices.iter().find(|d| d.this).cloned();
    let Some(remote) = account.service.get_mut(email) else {
        return Err(expired());
    };
    let mut devices: Vec<Device> = this.into_iter().collect();
    devices.extend(remote.devices.iter().cloned());
    remote
        .devices
        .extend(devices.iter().filter(|d| d.this).cloned());
    account.account = Account {
        address: remote.address.clone(),
        kind: AccountKind::Email,
        deployed: true,
        anchor: Anchor::Checking,
        created: remote.created,
    };
    account.methods = SignInMethods {
        email: Some(email.into()),
        wallet: None,
        managed: true,
        strict: remote.strict,
    };
    account.devices = devices;
    // The service tells the person a new computer signed in.
    account.service.sent.push((email.into(), "notice".into()));
    tell(state, ChangeKind::SignedIn, None, &account.account);
    Ok(Reply::Account(account.account.clone()))
}

/// An email may be added to a signed-in account that has none; one that
/// has an email changes it instead.
fn may_add(account: &AccountState) -> Result<(), WireError> {
    account.signed_in()?;
    match account.methods.email {
        Some(_) => Err(refused("This account has an email. Change it instead.")),
        None => Ok(()),
    }
}

/// Answer the calls that go through the sign-in service.
pub(crate) fn answer(
    state: &State,
    account: &mut AccountState,
    call: Call,
    in_use: bool,
) -> Result<Reply, WireError> {
    if !account.service.reachable {
        return Err(crate::account::unreachable_service());
    }
    match call {
        Call::AccountEmailBegin(begin_) => {
            check_email(&begin_.email)?;
            if account.account.signed_in() {
                return Err(refused(crate::account::ALREADY_IN));
            }
            begin(account, Purpose::SignIn, Some(begin_.email))
        }
        Call::AccountEmailVerify(verify) => {
            check(account, &verify.challenge, Purpose::SignIn, &verify.code)?;
            let challenge = account.challenges.get_mut(&verify.challenge);
            let challenge = challenge.expect("checked above");
            let email = challenge.email.clone().unwrap_or_default();
            let address = account.service.get(&email).map(|r| r.address.clone());
            let outcome = match address {
                Some(_) => EmailOutcome::Existing,
                None => EmailOutcome::New,
            };
            challenge.verified = Some(outcome);
            Ok(Reply::EmailVerified(EmailVerified {
                challenge: verify.challenge,
                outcome,
                address,
            }))
        }
        Call::AccountEmailCreate(create) => {
            let email = take_verified(account, &create.challenge, EmailOutcome::New)?;
            account.make_own(AccountKind::Email, Some(email));
            tell(state, ChangeKind::SignedIn, None, &account.account);
            Ok(Reply::Account(account.account.clone()))
        }
        Call::AccountEmailJoin(join_) => {
            let email = take_verified(account, &join_.challenge, EmailOutcome::Existing)?;
            let strict = account.service.get(&email).is_some_and(|r| r.strict);
            if strict {
                return Err(refused(crate::account::STRICT));
            }
            join(state, account, &email, in_use)
        }
        Call::AccountEmailChangeBegin(change) => {
            check_email(&change.email)?;
            account.signed_in()?;
            if account.methods.email.is_none() {
                return Err(refused("This account has no email to change."));
            }
            begin(account, Purpose::Change, Some(change.email))
        }
        Call::AccountEmailChangeFinish(finish) => {
            check_code(&finish.old_code)?;
            check(account, &finish.challenge, Purpose::Change, &finish.code)?;
            if finish.old_code.reveal() != CODE {
                let message = "The code sent to your old address is not right.";
                return Err(WireError::new(ErrorCode::CodeWrong, message));
            }
            let challenge = account.challenges.remove(&finish.challenge);
            let new = challenge.and_then(|c| c.email).unwrap_or_default();
            let old = account.methods.email.replace(new.clone());
            if let Some(old) = old {
                account.service.move_key(&old, Some(&new));
            }
            tell(state, ChangeKind::MethodChanged, None, &account.account);
            Ok(Reply::SignInMethods(account.methods.clone()))
        }
        Call::AccountEmailRemove(_) => {
            account.signed_in()?;
            let Some(email) = account.methods.email.clone() else {
                return Err(refused("This account has no email."));
            };
            if account.methods.wallet.is_none() {
                return Err(refused(
                    "The email is this account's only way to sign in. Link a wallet first.",
                ));
            }
            account.service.move_key(&email, None);
            account.methods.email = None;
            account.methods.managed = false;
            account.methods.strict = false;
            tell(state, ChangeKind::MethodChanged, None, &account.account);
            Ok(Reply::SignInMethods(account.methods.clone()))
        }
        Call::AccountEmailStrict(strict) => {
            account.signed_in()?;
            let Some(email) = account.methods.email.clone() else {
                return Err(refused("Strict mode is for an account with an email."));
            };
            account.service.set_strict(&email, strict.on);
            account.methods.strict = strict.on;
            tell(state, ChangeKind::MethodChanged, None, &account.account);
            Ok(Reply::SignInMethods(account.methods.clone()))
        }
        Call::AccountEmailAddBegin(add) => {
            check_email(&add.email)?;
            may_add(account)?;
            begin(account, Purpose::Add, Some(add.email))
        }
        Call::AccountEmailAddFinish(add) => {
            check(account, &add.challenge, Purpose::Add, &add.code)?;
            // A checked code spends the challenge, whatever comes next.
            let challenge = account.challenges.remove(&add.challenge);
            let email = challenge.and_then(|c| c.email).unwrap_or_default();
            may_add(account)?;
            if account.service.get(&email).is_some() {
                return Err(refused(
                    "This email has an account of its own. Use another email.",
                ));
            }
            account.link_email(&email);
            tell(state, ChangeKind::MethodChanged, None, &account.account);
            Ok(Reply::SignInMethods(account.methods.clone()))
        }
        Call::AccountCloseBegin(_) => {
            account.signed_in()?;
            let email = account.methods.email.clone();
            begin(account, Purpose::Close, email)
        }
        Call::AccountCloseFinish(close) => {
            if !close.person_confirmed {
                return Err(refused("Closing an account needs your typed confirmation."));
            }
            let email = account.methods.email.clone();
            match (&email, &close.code) {
                (Some(_), Some(code)) => check(account, &close.challenge, Purpose::Close, code)?,
                (Some(_), None) => {
                    return Err(WireError::new(
                        ErrorCode::BadRequest,
                        "closing an email account needs its code",
                    ))
                }
                (None, _) => {
                    let open = account.challenges.get(&close.challenge);
                    if !open.is_some_and(|c| c.purpose == Purpose::Close) {
                        return Err(expired());
                    }
                }
            }
            account.challenges.remove(&close.challenge);
            let wallet = account.methods.wallet.clone();
            for key in email.into_iter().chain(wallet) {
                account.service.move_key(&key, None);
            }
            crate::account::leave(state, account);
            tell(state, ChangeKind::Closed, None, &account.account);
            Ok(Reply::Account(account.account.clone()))
        }
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("{} is not an account method", other.method()),
        )),
    }
}
