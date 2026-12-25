// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `account` interface: the person's Isonomic Account, its computers
//! and signing in, on the sign-in page or with an email code. Shell only; an app's client has no way to
//! reach it.

use isonomic_proto::account::{
    Account, AccountChange, AddDeviceFinish, Challenge, CloseFinish, Device, EmailBegin,
    EmailChangeFinish, EmailFinish, EmailStrict, EmailVerified, EmailVerify, OneTimeCode, Passkey,
    RemoveDevice, RenameDevice, SignInBegin, SignInMethod, SignInMethods, SignInPage,
    SignInSession, SignOut, SignedIn,
};
use isonomic_proto::{Call, Reply};
use tokio::sync::watch;

use crate::{Client, ClientError};

/// The latest `account_change`, `remote_state` and `backup_change` events
/// on the status subscription. Cleared when the connection to the engine
/// drops.
pub(crate) struct ShellWatches {
    pub(crate) account: watch::Sender<Option<AccountChange>>,
    pub(crate) remote: watch::Sender<Option<bool>>,
    pub(crate) backup: watch::Sender<Option<isonomic_proto::backup::Backup>>,
}

impl Default for ShellWatches {
    fn default() -> Self {
        Self {
            account: watch::channel(None).0,
            remote: watch::channel(None).0,
            backup: watch::channel(None).0,
        }
    }
}

impl ShellWatches {
    pub(crate) fn clear(&self) {
        self.account.send_if_modified(|last| last.take().is_some());
        self.remote.send_if_modified(|last| last.take().is_some());
        self.backup.send_if_modified(|last| last.take().is_some());
    }
}

/// Account calls, made as the shell.
#[derive(Clone)]
pub struct AccountCalls {
    client: Client,
}

macro_rules! expect {
    ($self:ident, $call:expr, $pattern:pat => $out:expr) => {
        match $self.client.call($call).await? {
            $pattern => Ok($out),
            _ => Err(ClientError::UnexpectedReply),
        }
    };
}

impl AccountCalls {
    /// The account: this computer's local identity (kind `local`) until
    /// the person signs in.
    pub async fn get(&self) -> Result<Account, ClientError> {
        expect!(self, Call::AccountGet(Default::default()), Reply::Account(a) => a)
    }

    /// The computers in the account, this one first.
    pub async fn devices(&self) -> Result<Vec<Device>, ClientError> {
        expect!(self, Call::AccountDevices(Default::default()), Reply::Devices(d) => d)
    }

    /// Take another computer out of the account. This one leaves with
    /// [`sign_out`](Self::sign_out).
    pub async fn remove_device(&self, device: &str) -> Result<Vec<Device>, ClientError> {
        let call = Call::AccountRemoveDevice(RemoveDevice {
            device: device.into(),
        });
        expect!(self, call, Reply::Devices(d) => d)
    }

    pub async fn rename_device(
        &self,
        device: &str,
        name: &str,
    ) -> Result<Vec<Device>, ClientError> {
        let call = Call::AccountRenameDevice(RenameDevice {
            device: device.into(),
            name: name.into(),
        });
        expect!(self, call, Reply::Devices(d) => d)
    }

    /// A pairing code to show, for a computer joining the account to type,
    /// and when it stops working (Unix seconds).
    pub async fn add_device_begin(&self) -> Result<(OneTimeCode, u64), ClientError> {
        let call = Call::AccountAddDeviceBegin(Default::default());
        expect!(self, call, Reply::Pairing { code, expires_at } => (code, expires_at))
    }

    /// On the joining computer: the code another computer shows.
    pub async fn add_device_finish(&self, code: OneTimeCode) -> Result<Account, ClientError> {
        let call = Call::AccountAddDeviceFinish(AddDeviceFinish { code });
        expect!(self, call, Reply::Account(a) => a)
    }

    pub async fn methods(&self) -> Result<SignInMethods, ClientError> {
        expect!(self, Call::AccountMethods(Default::default()), Reply::SignInMethods(m) => m)
    }

    /// Send a one-time code to `email`.
    pub async fn email_begin(&self, email: &str) -> Result<Challenge, ClientError> {
        let call = Call::AccountEmailBegin(EmailBegin {
            email: email.into(),
        });
        expect!(self, call, Reply::Challenge(c) => c)
    }

    /// Check the code; the answer says whether the email has an account.
    pub async fn email_verify(
        &self,
        challenge: &str,
        code: OneTimeCode,
    ) -> Result<EmailVerified, ClientError> {
        let call = Call::AccountEmailVerify(EmailVerify {
            challenge: challenge.into(),
            code,
        });
        expect!(self, call, Reply::EmailVerified(v) => v)
    }

    /// After `new`: make the account from this computer's identity.
    pub async fn email_create(&self, challenge: &str) -> Result<Account, ClientError> {
        let call = Call::AccountEmailCreate(EmailFinish {
            challenge: challenge.into(),
        });
        expect!(self, call, Reply::Account(a) => a)
    }

    /// After `existing`: bring this computer into the email's account.
    pub async fn email_join(&self, challenge: &str) -> Result<Account, ClientError> {
        let call = Call::AccountEmailJoin(EmailFinish {
            challenge: challenge.into(),
        });
        expect!(self, call, Reply::Account(a) => a)
    }

    /// Send codes to a new address and to the current one.
    pub async fn email_change_begin(&self, email: &str) -> Result<Challenge, ClientError> {
        let call = Call::AccountEmailChangeBegin(EmailBegin {
            email: email.into(),
        });
        expect!(self, call, Reply::Challenge(c) => c)
    }

    pub async fn email_change_finish(
        &self,
        finish: EmailChangeFinish,
    ) -> Result<SignInMethods, ClientError> {
        expect!(self, Call::AccountEmailChangeFinish(finish), Reply::SignInMethods(m) => m)
    }

    pub async fn email_remove(&self) -> Result<SignInMethods, ClientError> {
        let call = Call::AccountEmailRemove(Default::default());
        expect!(self, call, Reply::SignInMethods(m) => m)
    }

    /// Turn strict mode on or off.
    pub async fn email_strict(&self, on: bool) -> Result<SignInMethods, ClientError> {
        let call = Call::AccountEmailStrict(EmailStrict { on });
        expect!(self, call, Reply::SignInMethods(m) => m)
    }

    /// This computer leaves the account. Asked of the person each time;
    /// `keep_data: false` deletes everything the engine holds here.
    pub async fn sign_out(&self, keep_data: bool) -> Result<Account, ClientError> {
        let call = Call::AccountSignOut(SignOut { keep_data });
        expect!(self, call, Reply::Account(a) => a)
    }

    /// Start closing the account: an email account is sent a code.
    pub async fn close_begin(&self) -> Result<Challenge, ClientError> {
        expect!(self, Call::AccountCloseBegin(Default::default()), Reply::Challenge(c) => c)
    }

    pub async fn close_finish(&self, finish: CloseFinish) -> Result<Account, ClientError> {
        expect!(self, Call::AccountCloseFinish(finish), Reply::Account(a) => a)
    }

    /// The account record, its key log and its sign-in methods, as one
    /// file's text to save as given.
    pub async fn export(&self) -> Result<String, ClientError> {
        let call = Call::AccountExport(Default::default());
        expect!(self, call, Reply::AccountExport { file } => file)
    }

    /// Ask for a sign-in page: open its `url` in the person's browser and
    /// show its `code` beside it, then await
    /// [`sign_in_finish`](Self::sign_in_finish).
    pub async fn sign_in_begin(&self, method: SignInMethod) -> Result<SignInPage, ClientError> {
        let call = Call::AccountSignInBegin(SignInBegin { method });
        expect!(self, call, Reply::SignInPage(p) => p)
    }

    /// Wait until the person finishes on the page: no call timeout
    /// applies unless the handle sets one. `sign_in_declined` when they
    /// declined or the window cancelled, `code_expired` once the page
    /// expired.
    pub async fn sign_in_finish(&self, session: &str) -> Result<SignedIn, ClientError> {
        let call = Call::AccountSignInFinish(SignInSession {
            session: session.into(),
        });
        expect!(self, call, Reply::SignedIn(s) => s)
    }

    /// Stop a sign-in: a waiting `sign_in_finish` answers `sign_in_declined`.
    pub async fn sign_in_cancel(&self, session: &str) -> Result<(), ClientError> {
        let call = Call::AccountSignInCancel(SignInSession {
            session: session.into(),
        });
        expect!(self, call, Reply::Done {} => ())
    }

    /// Whether the person has a passkey for signing in. Added and removed
    /// on the sign-in page; it never makes an account.
    pub async fn passkey(&self) -> Result<Passkey, ClientError> {
        expect!(self, Call::AccountPasskey(Default::default()), Reply::Passkey(p) => p)
    }

    /// The latest `account_change` event since this client connected:
    /// await `changed()` on it and re-read what the view shows. `None`
    /// after a reconnect until the next change.
    pub fn changes(&self) -> watch::Receiver<Option<AccountChange>> {
        self.client.shell.account.subscribe()
    }
}

impl Client {
    /// The `account` interface. Shell only.
    pub fn account(&self) -> AccountCalls {
        AccountCalls {
            client: self.clone(),
        }
    }

    /// "Only this device", as the engine last announced it: `Some(true)`
    /// when remote models and the account's network side may be used,
    /// `Some(false)` when only this device is. `None` until the engine
    /// announces a turn of the switch on this connection.
    pub fn remote_state(&self) -> watch::Receiver<Option<bool>> {
        self.shell.remote.subscribe()
    }
}

impl crate::actor::Watches {
    /// Forget what the shell's status subscription told: connection, skill
    /// and file states, the account and the remote switch. Done when the
    /// connection drops or the engine ends that subscription.
    pub(crate) fn forget_status(&self) {
        self.connections.send_if_modified(|states| {
            let had = !states.is_empty();
            states.clear();
            had
        });
        self.skills.send_if_modified(|states| {
            let had = !states.is_empty();
            states.clear();
            had
        });
        self.files.send_if_modified(|states| {
            let had = !states.is_empty();
            states.clear();
            had
        });
        self.shell.clear();
    }
}
