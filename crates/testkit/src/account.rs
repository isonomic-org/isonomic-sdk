// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `account` interface of the in-memory engine: this computer's local
//! identity as an account, the computers in it, and a scripted sign-in
//! service (`crate::account_email`) that sends every code as [`CODE`],
//! and its sign-in page (`crate::account_page`).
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
use isonomic_proto::{Call, ErrorCode, Reply, WireError};

use crate::account_email::{self, Challenge, Service};
use crate::State;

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
}

fn this_device(now: u64) -> Device {
    Device {
        id: "dev-this".into(),
        name: "This computer".into(),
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
        }
    }
}

pub(crate) fn refused(message: &str) -> WireError {
    WireError::new(ErrorCode::AccountRefused, message)
}

impl AccountState {
    /// Back to this computer's local identity alone.
    pub(crate) fn go_local(&mut self) {
        self.account = local_account(&self.local, self.local_created);
        self.methods = SignInMethods::default();
        let this = self.devices.iter().find(|d| d.this).cloned();
        self.devices = vec![this.unwrap_or_else(|| this_device(self.now))];
    }

    pub(crate) fn signed_in(&self) -> Result<(), WireError> {
        match self.account.signed_in() {
            true => Ok(()),
            false => Err(refused("This computer is not signed in.")),
        }
    }

    pub(crate) fn mint(&mut self, prefix: &str) -> String {
        let n = self.next;
        self.next += 1;
        format!("{prefix}-{n}")
    }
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

/// Answer an `account.*` call; `sign_in_finish` waits in
/// `crate::account_page` instead.
pub(crate) fn answer(state: &State, call: Call) -> Result<Reply, WireError> {
    let online = gate(state, &call)?;
    // The kit's state, read before the account's lock: identity first.
    let kit_saved = state.identity.lock().unwrap().kit.saved_at.is_some();
    let in_use = state.identity.lock().unwrap().kit.in_use;
    let mut account = state.account.lock().unwrap();
    let account = &mut *account;
    match call {
        Call::AccountGet(_) => {
            let mut now = account.account.clone();
            if !online {
                now.anchor = Anchor::Paused;
            }
            Ok(Reply::Account(now))
        }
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
                return Err(refused("This computer is already signed in."));
            }
            let Some(email) = account.pairings.remove(finish.code.reveal()) else {
                let message = "That code is not right.";
                return Err(WireError::new(ErrorCode::CodeWrong, message));
            };
            account_email::join(state, account, &email, in_use)
        }
        Call::AccountSignOut(sign_out) => {
            account.signed_in()?;
            let alone = account.devices.len() <= 1;
            if alone && !kit_saved && account.account.kind != AccountKind::Wallet {
                return Err(refused(
                    "This is the only computer in your account. Save your recovery kit first.",
                ));
            }
            let this = account.devices.iter().find(|d| d.this).cloned();
            if let Some(this) = &this {
                account.service.forget_device(&account.methods, &this.id);
            }
            account.sign_outs.push(sign_out.keep_data);
            account.go_local();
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
        Call::AccountSignInBegin(_) | Call::AccountSignInCancel(_) | Call::AccountPasskey(_) => {
            crate::account_page::answer(account, call)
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

    /// The clock, in Unix seconds: when codes expire and may be resent.
    pub fn set_now(&self, unix_secs: u64) {
        self.with(|a| a.now = unix_secs);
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
