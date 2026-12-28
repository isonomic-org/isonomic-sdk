// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `account` interface of the in-memory engine: this computer's local
//! identity as an account, the computers in it, and a scripted sign-in
//! service (`crate::account_email`) that sends every code as [`CODE`],
//! its sign-in page (`crate::account_page`) and a scripted phone wallet
//! (`crate::account_wallet`).
//!
//! Every change is told to the shell's status subscriptions as an
//! `account_change` event. The network side follows the test engine's
//! remote switch (`FakeModels::set_remote_enabled`), off by default as for
//! remote models: then the calls of `proto::account::needs_network` answer
//! `remote_disabled` and the chain state reads `paused`.

use std::collections::HashMap;
use std::sync::Arc;

use isonomic_proto::account::{
    check_code, check_device_name, needs_network, Account, AccountChange, AccountKind, Anchor,
    ChangeKind, Device, DeviceKind, KeyStore, OneTimeCode, SignInMethods,
};
use isonomic_proto::{Call, ErrorCode, Reply, ServerMessage, WireError};
use tokio::sync::mpsc;

use crate::account_email::{self, Challenge, Remote, Service};
use crate::conn::respond;
use crate::{account_page, account_wallet, State};

/// The code the scripted sign-in service sends, every time.
pub const CODE: &str = "482913";

/// The code `account.add_device_begin` shows.
pub const PAIRING_CODE: &str = "350127";

/// This computer's local identity's address, unless a test sets another.
pub const LOCAL_ADDRESS: &str = "0x5a1e7d2c9b40f3e6a8d1c7b2e9f04a3d6c8b1e27";

pub(crate) struct AccountState {
    pub(crate) now: u64,
    pub(crate) local: String,
    /// When the local identity was made.
    local_created: u64,
    pub(crate) account: Account,
    pub(crate) methods: SignInMethods,
    /// The computers in the account; this computer first.
    pub(crate) devices: Vec<Device>,
    pub(crate) service: Service,
    pub(crate) challenges: HashMap<String, Challenge>,
    /// Pairing codes other computers of an account show, with the email
    /// of the account each brings this computer into.
    pub(crate) pairings: HashMap<String, String>,
    pub(crate) next: u64,
    /// The `keep_data` of each sign-out, oldest first.
    pub(crate) sign_outs: Vec<bool>,
    pub(crate) pages: crate::account_page::Pages,
    pub(crate) wallets: crate::account_wallet::Pairings,
}

fn this_device(now: u64) -> Device {
    Device {
        id: crate::backup_open::COMPUTER_ID.into(),
        name: crate::backup::COMPUTER.into(),
        kind: DeviceKind::Laptop,
        added: now,
        fingerprint: "7Q4K M2XD 9PLV 3HCA".into(),
        key_store: Some(KeyStore::SecureChip),
        this: true,
        pending: false,
    }
}

pub(crate) fn local_account(address: &str, created: u64) -> Account {
    Account {
        address: address.into(),
        kind: AccountKind::Local,
        deployed: false,
        anchor: Anchor::NotAnchored,
        created,
    }
}

impl Default for AccountState {
    fn default() -> Self {
        let now = crate::DEFAULT_KIT_NOW;
        Self {
            now,
            local: LOCAL_ADDRESS.into(),
            local_created: now,
            account: local_account(LOCAL_ADDRESS, now),
            methods: SignInMethods::default(),
            devices: vec![this_device(now)],
            service: Service::default(),
            challenges: HashMap::new(),
            pairings: HashMap::new(),
            next: 1,
            sign_outs: Vec::new(),
            pages: Default::default(),
            wallets: Default::default(),
        }
    }
}

pub(crate) fn refused(message: &str) -> WireError {
    WireError::new(ErrorCode::AccountRefused, message)
}

/// Why a call that needs a signed-in computer is refused.
pub(crate) const NOT_IN: &str = "This computer is not signed in.";

/// Why a signed-in computer can't sign in again.
pub(crate) const ALREADY_IN: &str = "This computer is already signed in.";

/// Why a computer holding data under its own identity can't join.
pub(crate) const IN_USE: &str = "This computer has apps and chats under its own identity. Joining another account with them is not available yet.";

/// Why an email sign-in can't join an account in strict mode.
pub(crate) const STRICT: &str =
    "This account asks for approval from one of its computers, or its recovery kit.";

/// What the service says when it can't be reached.
pub(crate) const UNREACHABLE: &str =
    "Isonomic's sign-in service could not be reached. Nothing changed.";

pub(crate) fn unreachable_service() -> WireError {
    WireError::new(ErrorCode::ServiceUnreachable, UNREACHABLE)
}

/// A sign-in at a wallet's address, by email or wallet: the sign-in
/// page's and a paired phone wallet's.
pub(crate) struct SignInAt {
    pub(crate) wallet: String,
    pub(crate) kind: AccountKind,
    pub(crate) email: Option<String>,
}

impl SignInAt {
    /// The service's key for the account: the email, or the wallet.
    fn key(&self) -> &str {
        self.email.as_deref().unwrap_or(&self.wallet)
    }
}

impl AccountState {
    /// This computer's account as the service keeps it.
    fn record(&self) -> Remote {
        Remote {
            address: self.account.address.clone(),
            created: self.account.created,
            strict: self.methods.strict,
            devices: self.devices.clone(),
        }
    }

    /// Make this computer's own account, at the local identity's address,
    /// as `kind`; with `email`, the service keeps it and the email can
    /// bring computers in. The caller tells the shell.
    pub(crate) fn make_own(&mut self, kind: AccountKind, email: Option<String>) {
        self.account.kind = kind;
        self.methods = SignInMethods {
            managed: email.is_some(),
            email,
            wallet: None,
            strict: false,
        };
        if let Some(email) = self.methods.email.clone() {
            let record = self.record();
            self.service.insert(&email, record);
        }
    }

    /// Link `wallet` to the signed-in account: it reaches the same
    /// record as the account's email, so either brings computers in.
    pub(crate) fn link_wallet(&mut self, wallet: &str) {
        self.link_key(wallet, self.methods.email.clone());
        self.methods.wallet = Some(wallet.into());
    }

    /// Add `email` to the signed-in account, which has none: it reaches
    /// the same record as the account's wallet, and brings computers in.
    pub(crate) fn link_email(&mut self, email: &str) {
        self.link_key(email, self.methods.wallet.clone());
        self.methods.email = Some(email.into());
        self.methods.managed = true;
    }

    /// `key` reaches the record of the account's `other` key, or a new
    /// record of this account when it has none.
    fn link_key(&mut self, key: &str, other: Option<String>) {
        let record = self.record();
        self.service.add_key(key, other.as_deref(), || record);
    }

    /// Sign this computer in at `at.wallet`: a first sign-in makes the
    /// account there with this computer in it; one with computers follows
    /// the join rule. A refusal is plain words and changes nothing; the
    /// caller tells the shell.
    pub(crate) fn sign_in_at(&mut self, at: SignInAt, in_use: bool) -> Result<(), &'static str> {
        if self.account.signed_in() {
            return Err(ALREADY_IN);
        }
        let this: Vec<_> = self.devices.iter().filter(|d| d.this).cloned().collect();
        let now = self.now;
        let joining = self.service.has_computers(at.key());
        let strict = self.service.get(at.key()).is_some_and(|r| r.strict);
        if joining && in_use {
            return Err(IN_USE);
        }
        if joining && strict && at.kind == AccountKind::Email {
            return Err(STRICT);
        }
        let remote = self.service.entry(at.key(), || Remote {
            address: at.wallet.clone(),
            created: now,
            strict: false,
            devices: Vec::new(),
        });
        let mut devices = this.clone();
        devices.extend(remote.devices.iter().cloned());
        remote.devices.extend(this);
        self.account = Account {
            address: remote.address.clone(),
            kind: at.kind,
            deployed: joining,
            anchor: match joining {
                true => Anchor::Checking,
                false => Anchor::NotAnchored,
            },
            created: remote.created,
        };
        self.methods = SignInMethods {
            managed: at.kind == AccountKind::Email,
            email: at.email,
            wallet: Some(at.wallet),
            strict,
        };
        self.devices = devices;
        Ok(())
    }
}

impl AccountState {
    /// Back to this computer's local identity alone.
    pub(crate) fn go_local(&mut self) {
        self.account = local_account(&self.local, self.local_created);
        self.methods = SignInMethods::default();
        let this = self.devices.iter().find(|d| d.this).cloned();
        self.devices = vec![this.unwrap_or_else(|| this_device(self.now))];
        // A change, an add or a close was for the account just left.
        self.challenges.retain(|_, c| !c.for_the_account());
    }

    pub(crate) fn signed_in(&self) -> Result<(), WireError> {
        match self.account.signed_in() {
            true => Ok(()),
            false => Err(refused(NOT_IN)),
        }
    }

    /// The account as the shell sees it: `paused` while "Only this
    /// device" is on.
    pub(crate) fn view(&self, online: bool) -> Account {
        let mut now = self.account.clone();
        if !online {
            now.anchor = Anchor::Paused;
        }
        now
    }

    pub(crate) fn mint(&mut self, prefix: &str) -> String {
        let n = self.next;
        self.next += 1;
        format!("{prefix}-{n}")
    }
}

/// The account left this computer, signed out or closed: back to the local
/// identity, and the wallet's requests and activity go with it.
pub(crate) fn leave(state: &State, account: &mut AccountState) {
    account.go_local();
    state.wallet.forget();
}

/// Tell every shell status subscription.
pub(crate) fn tell(state: &State, what: ChangeKind, device: Option<Device>, account: &Account) {
    let change = AccountChange {
        what,
        device,
        account: account.clone(),
    };
    let _ = state.account_changes.send(change);
}

/// Whether "Only this device" is off: the remote switch is on.
pub(crate) fn network_on(state: &State) -> bool {
    state.models.lock().unwrap().remote_on()
}

/// What every account call passes first: a well-formed call, then the
/// remote switch for one that reaches the network. Answers whether the
/// switch is on.
pub(crate) fn gate(state: &State, call: &Call) -> Result<bool, WireError> {
    isonomic_proto::account::check(call)?;
    let online = network_on(state);
    if needs_network(call) && !online {
        let message = "Only this device is on. Turn it off for this step.";
        return Err(WireError::new(ErrorCode::RemoteDisabled, message));
    }
    Ok(online)
}

/// Answer an `account.*` call: the two that wait for the person
/// (`sign_in_finish`, `wallet_pair_status`) later, from a task of their
/// own, every other one here and now.
pub(crate) fn dispatch(
    state: &Arc<State>,
    out: mpsc::Sender<ServerMessage>,
    id: u64,
    call: Call,
) -> Option<ServerMessage> {
    match &call {
        Call::AccountSignInFinish(page) => {
            account_page::finish(state, out, id, &call, page.session.clone())
        }
        Call::AccountWalletPairStatus(status) => {
            account_wallet::status(state, out, id, &call, status.clone())
        }
        _ => Some(respond(id, answer(state, call))),
    }
}

/// Answer an `account.*` call that does not wait.
fn answer(state: &State, call: Call) -> Result<Reply, WireError> {
    let online = gate(state, &call)?;
    // The kit's state, read before the account's lock: identity first.
    let (in_use, kit_saved) = {
        let kit = &state.identity.lock().unwrap().kit;
        (kit.in_use, kit.saved_at.is_some())
    };
    let mut account = state.account.lock().unwrap();
    let account = &mut *account;
    match call {
        Call::AccountGet(_) => Ok(Reply::Account(account.view(online))),
        Call::AccountDevices(_) => Ok(Reply::Devices(account.devices.clone())),
        Call::AccountMethods(_) => Ok(Reply::SignInMethods(account.methods.clone())),
        Call::AccountRenameDevice(rename) => {
            check_device_name(&rename.name)?;
            let device = find(account, &rename.device)?;
            device.name = rename.name;
            Ok(Reply::Devices(account.devices.clone()))
        }
        Call::AccountRemoveDevice(remove) => {
            if find(account, &remove.device)?.this {
                let why = "this computer leaves the account with account.sign_out";
                return Err(WireError::new(ErrorCode::BadRequest, why));
            }
            let at = account.devices.iter().position(|d| d.id == remove.device);
            let gone = account.devices.remove(at.unwrap_or_default());
            account.service.forget_device(&account.methods, &gone.id);
            tell(state, ChangeKind::DeviceLeft, Some(gone), &account.account);
            Ok(Reply::Devices(account.devices.clone()))
        }
        Call::AccountAddDeviceBegin(_) => {
            account.signed_in()?;
            Ok(Reply::Pairing {
                code: OneTimeCode::new(PAIRING_CODE),
                expires_at: account.now + 300,
            })
        }
        Call::AccountAddDeviceFinish(finish) => {
            check_code(&finish.code)?;
            if account.account.signed_in() {
                return Err(refused(ALREADY_IN));
            }
            let Some(email) = account.pairings.remove(finish.code.reveal()) else {
                let message = "That code is not right.";
                return Err(WireError::new(ErrorCode::CodeWrong, message));
            };
            account_email::join(state, account, &email, in_use)
        }
        Call::AccountSignOut(sign_out) => {
            // Any signed-in account may leave, even from its only
            // computer with no recovery kit saved: an email account signs
            // in again with its email, a wallet account with its wallet.
            account.signed_in()?;
            let this = account.devices.iter().find(|d| d.this).cloned();
            if let Some(this) = &this {
                account.service.forget_device(&account.methods, &this.id);
            }
            account.sign_outs.push(sign_out.keep_data);
            leave(state, account);
            tell(state, ChangeKind::SignedOut, this, &account.account);
            Ok(Reply::Account(account.account.clone()))
        }
        Call::AccountExport(_) => {
            let file = serde_json::json!({
                "format": "isonomic-test-account",
                "address": account.account.address,
                "kind": account.account.kind,
                "devices": account.devices.len(),
                "email": account.methods.email,
            });
            Ok(Reply::AccountExport {
                file: file.to_string(),
            })
        }
        Call::AccountSignInBegin(begin) => account_page::begin(account, begin),
        Call::AccountSignInCancel(page) => Ok(account_page::cancel(account, &page.session)),
        Call::AccountPasskey(_) => Ok(account_page::passkey(account)),
        Call::AccountWalletCreate(create) => {
            account_wallet::create(state, account, create, kit_saved, online)
        }
        Call::AccountWalletPairBegin(begin) => account_wallet::begin(state, account, begin, in_use),
        Call::AccountWalletPairCancel(pairing) => {
            // A backup's signing pairs the phone too; the account lock is
            // taken before the backup's, as everywhere.
            crate::backup_open::stop(state, &pairing.session);
            Ok(account_wallet::cancel(account, &pairing.session))
        }
        call => account_email::answer(state, account, call, in_use),
    }
}

fn find<'a>(account: &'a mut AccountState, id: &str) -> Result<&'a mut Device, WireError> {
    let found = account.devices.iter_mut().find(|d| d.id == id);
    found.ok_or_else(|| WireError::new(ErrorCode::NotFound, "no computer with that id"))
}

/// Scripting handle for the account and the sign-in service. From
/// [`TestEngine::account`](crate::TestEngine::account).
#[derive(Clone)]
pub struct FakeAccount {
    pub(crate) state: Arc<State>,
}

impl FakeAccount {
    fn with<T>(&self, f: impl FnOnce(&mut AccountState) -> T) -> T {
        f(&mut self.state.account.lock().unwrap())
    }

    /// The account as the engine holds it.
    pub fn account(&self) -> Account {
        self.with(|a| a.account.clone())
    }

    /// The clock, in Unix seconds: when codes expire and may be resent,
    /// and when pairings end.
    pub fn set_now(&self, unix_secs: u64) {
        self.with(|a| {
            a.now = unix_secs;
            a.wallets.expire(unix_secs);
        });
    }

    /// The service already has an account for `email`, at `address`, with
    /// one other computer in it.
    pub fn existing(&self, email: &str, address: &str) {
        self.with(|a| {
            let now = a.now;
            a.service.existing(email, address, now)
        });
    }

    /// Strict mode for `email`'s account, as set from another computer.
    pub fn set_strict(&self, email: &str, on: bool) {
        self.with(|a| a.service.set_strict(email, on));
    }

    /// The sign-in service cannot be reached until `reachable(true)`.
    pub fn set_reachable(&self, reachable: bool) {
        self.with(|a| a.service.reachable = reachable);
    }

    /// A computer of `email`'s account shows `code` for this one to type
    /// in `account.add_device_finish`.
    pub fn offer_pairing(&self, code: &str, email: &str) {
        self.with(|a| a.pairings.insert(code.to_string(), email.to_string()));
    }

    /// Another computer joins the signed-in account, as when it signed in
    /// with the same email. Told to the shell as `device_joined`.
    pub fn device_joins(&self, name: &str) -> Device {
        let mut account = self.state.account.lock().unwrap();
        let id = account.mint("dev");
        let device = Device {
            id,
            name: name.into(),
            kind: DeviceKind::Desktop,
            added: account.now,
            fingerprint: "B2RT 8WQN 4KEZ 6MJS".into(),
            key_store: None,
            this: false,
            pending: true,
        };
        account.devices.push(device.clone());
        let now = account.account.clone();
        tell(
            &self.state,
            ChangeKind::DeviceJoined,
            Some(device.clone()),
            &now,
        );
        device
    }

    /// The chain state changes, as when the engine read the chain.
    pub fn set_anchor(&self, anchor: Anchor) {
        let mut account = self.state.account.lock().unwrap();
        account.account.anchor = anchor;
        let now = account.account.clone();
        tell(&self.state, ChangeKind::AnchorChanged, None, &now);
    }

    /// The emails the service sent, oldest first: `(to, what)`, where
    /// `what` is `code` or `notice`.
    pub fn emails(&self) -> Vec<(String, String)> {
        self.with(|a| a.service.sent.clone())
    }

    /// The `keep_data` of every sign-out, oldest first.
    pub fn sign_outs(&self) -> Vec<bool> {
        self.with(|a| a.sign_outs.clone())
    }
}

impl crate::TestEngine {
    /// The person's account, its computers and the sign-in service.
    pub fn account(&self) -> FakeAccount {
        FakeAccount {
            state: Arc::clone(&self.state),
        }
    }
}
