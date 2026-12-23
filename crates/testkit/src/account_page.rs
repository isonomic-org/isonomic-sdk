// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's sign-in page: `account.sign_in_begin`, a
//! `sign_in_finish` that waits for the page, `sign_in_cancel`, and the
//! passkey read.
//!
//! A page finishes as soon as it opens, signing in as [`PAGE_EMAIL`] with
//! [`EMAIL_WALLET`] or with [`WALLET_ADDRESS`], unless the test holds
//! pages: then each waits for `finish_page`, `decline_page` or
//! `expire_page` (the clock alone never ends a waiting page; a finish
//! called after `expires_at` answers `code_expired`). A first sign-in
//! makes the account at the wallet's address with this computer in it.
//! Signing in to an account that already has computers follows the join
//! rule of `account_email::join`.

use std::collections::HashMap;
use std::sync::Arc;

use isonomic_proto::account::{
    Account, AccountKind, Anchor, ChangeKind, Passkey, SignInMethod, SignInMethods, SignInPage,
    SignedIn,
};
use isonomic_proto::{Call, ErrorCode, Reply, ServerMessage, WireError};
use tokio::sync::watch;

use crate::account::{refused, tell, AccountState, FakeAccount};
use crate::account_email::Remote;
use crate::conn::{failure, result, Conn};
use crate::State;

/// The email the page signs in with, unless a test sets another.
pub const PAGE_EMAIL: &str = "name@example.com";

/// The wallet the sign-in service keeps for [`PAGE_EMAIL`].
pub const EMAIL_WALLET: &str = "0x8c3f1a6e2d9b47c05e1f8a3d6b2c9e4f7a0d1b58";

/// The wallet the person connects on the page.
pub const WALLET_ADDRESS: &str = "0x3b7e9d1c5a2f48e06d9c1b7a4e3f2d8c6a5b0e19";

/// The code every page shows.
pub const PAGE_CODE: &str = "WDJB-MJHT";

/// Where every page lives. Opaque, as a real page's address is.
pub const SIGN_IN_PAGE_URL: &str = "http://127.0.0.1/account/sign-in";

/// How a page ended, or that it has not yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Open,
    Finished,
    Declined,
    Cancelled,
    Expired,
}

pub(crate) struct Page {
    method: SignInMethod,
    expires_at: u64,
    outcome: watch::Sender<Outcome>,
}

#[derive(Default)]
pub(crate) struct Pages {
    open: HashMap<String, Page>,
    held: bool,
    /// `(email, its wallet)` and the person's own wallet, when set.
    email: Option<(String, String)>,
    wallet: Option<String>,
    passkey: Option<u64>,
}

fn unreachable_service() -> WireError {
    let message = "Isonomic's sign-in service could not be reached. Nothing changed.";
    WireError::new(ErrorCode::ServiceUnreachable, message)
}

fn expired() -> WireError {
    WireError::new(
        ErrorCode::CodeExpired,
        "The sign-in page expired. Start again.",
    )
}

/// Answer `sign_in_begin`, `sign_in_cancel` and `passkey`.
pub(crate) fn answer(account: &mut AccountState, call: Call) -> Result<Reply, WireError> {
    match call {
        Call::AccountSignInBegin(begin) => {
            if !account.service.reachable {
                return Err(unreachable_service());
            }
            if account.account.signed_in() {
                return Err(refused("This computer is already signed in."));
            }
            let session = account.mint("si");
            let expires_at = account.now + 600;
            let outcome = match account.pages.held {
                true => Outcome::Open,
                false => Outcome::Finished,
            };
            let page = Page {
                method: begin.method,
                expires_at,
                outcome: watch::channel(outcome).0,
            };
            account.pages.open.insert(session.clone(), page);
            Ok(Reply::SignInPage(SignInPage {
                url: SIGN_IN_PAGE_URL.into(),
                session,
                code: PAGE_CODE.into(),
                expires_at,
            }))
        }
        Call::AccountSignInCancel(cancel) => {
            if let Some(page) = account.pages.open.remove(&cancel.session) {
                page.outcome.send_replace(Outcome::Cancelled);
            }
            Ok(Reply::Done {})
        }
        Call::AccountPasskey(_) => {
            let added = account
                .pages
                .passkey
                .filter(|_| account.account.signed_in());
            Ok(Reply::Passkey(Passkey {
                set_up: added.is_some(),
                added,
            }))
        }
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("{} is not an account method", other.method()),
        )),
    }
}

/// Answer an `account.*` call: `sign_in_finish` from a task of its own
/// once its page ends, every other call here and now.
pub(crate) async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    call: Call,
) -> Option<ServerMessage> {
    let Call::AccountSignInFinish(finish) = &call else {
        return Some(match crate::account::answer(state, call) {
            Ok(reply) => result(id, reply),
            Err(error) => failure(id, error),
        });
    };
    let session = finish.session.clone();
    let mut outcome = match watch_page(state, &call, &session) {
        Ok(outcome) => outcome,
        Err(error) => return Some(failure(id, error)),
    };
    let (state, out) = (Arc::clone(state), conn.out.clone());
    tokio::spawn(async move {
        // A connection that drops gives the sign-in up: a cancel.
        let ended = tokio::select! {
            ended = outcome.wait_for(|o| *o != Outcome::Open) => {
                ended.map(|o| *o).unwrap_or(Outcome::Cancelled)
            }
            () = out.closed() => Outcome::Cancelled,
        };
        // Best effort: the connection may still close between this check
        // and the reply. One finish waits per page; a dropped one ends it.
        if out.is_closed() {
            state.account.lock().unwrap().pages.open.remove(&session);
            return;
        }
        let reply = match complete(&state, &session, ended) {
            Ok(reply) => result(id, reply),
            Err(error) => failure(id, error),
        };
        let _ = out.send(reply).await;
    });
    None
}

fn watch_page(
    state: &State,
    call: &Call,
    session: &str,
) -> Result<watch::Receiver<Outcome>, WireError> {
    crate::account::gate(state, call)?;
    let mut account = state.account.lock().unwrap();
    if !account.service.reachable {
        return Err(unreachable_service());
    }
    let now = account.now;
    let page = account.pages.open.get(session).ok_or_else(expired)?;
    if now >= page.expires_at {
        account.pages.open.remove(session);
        return Err(expired());
    }
    Ok(page.outcome.subscribe())
}

/// The page ended: sign in, or say why not.
fn complete(state: &State, session: &str, ended: Outcome) -> Result<Reply, WireError> {
    let in_use = state.identity.lock().unwrap().kit.in_use;
    let mut account = state.account.lock().unwrap();
    let account = &mut *account;
    let page = account.pages.open.remove(session);
    let declined = |why: &str| Err(WireError::new(ErrorCode::SignInDeclined, why));
    let method = match (ended, page) {
        (Outcome::Finished, Some(page)) => page.method,
        (Outcome::Declined, _) => {
            return declined("The signature was declined on the sign-in page. Nothing changed.")
        }
        (Outcome::Cancelled, _) => return declined("The sign-in was cancelled. Nothing changed."),
        // Expired, or already answered to another finish.
        _ => return Err(expired()),
    };
    // The network may have gone while the person was on the page.
    if !crate::account::network_on(state) {
        let message = "Only this device is on. Turn it off for this step.";
        return Err(WireError::new(ErrorCode::RemoteDisabled, message));
    }
    if !account.service.reachable {
        return Err(unreachable_service());
    }
    if account.account.signed_in() {
        return Err(refused("This computer is already signed in."));
    }
    let pages = &account.pages;
    let (email, wallet) = match method {
        SignInMethod::Email => {
            let (email, wallet) = pages
                .email
                .clone()
                .unwrap_or_else(|| (PAGE_EMAIL.to_string(), EMAIL_WALLET.to_string()));
            (Some(email), wallet)
        }
        _ => (None, pages.wallet.clone().unwrap_or(WALLET_ADDRESS.into())),
    };
    let key = email.clone().unwrap_or_else(|| wallet.clone());
    let kind = match method {
        SignInMethod::Email => AccountKind::Email,
        _ => AccountKind::Wallet,
    };
    let this: Vec<_> = account.devices.iter().filter(|d| d.this).cloned().collect();
    let now = account.now;
    let remote = account
        .service
        .accounts
        .entry(key)
        .or_insert_with(|| Remote {
            address: wallet.clone(),
            created: now,
            strict: false,
            devices: Vec::new(),
        });
    let joining = !remote.devices.is_empty();
    if joining && in_use {
        return Err(refused(
            "This computer has apps and chats under its own identity. Joining another account with them is not available yet.",
        ));
    }
    if joining && remote.strict && kind == AccountKind::Email {
        return Err(refused(
            "This account asks for approval from one of its computers, or its recovery kit.",
        ));
    }
    let mut devices = this.clone();
    devices.extend(remote.devices.iter().cloned());
    remote.devices.extend(this);
    account.account = Account {
        address: remote.address.clone(),
        kind,
        deployed: joining,
        anchor: match joining {
            true => Anchor::Checking,
            false => Anchor::NotAnchored,
        },
        created: remote.created,
    };
    account.methods = SignInMethods {
        email: email.clone(),
        wallet: Some(wallet.clone()),
        managed: kind == AccountKind::Email,
        strict: remote.strict,
    };
    account.devices = devices;
    tell(state, ChangeKind::SignedIn, None, &account.account);
    Ok(Reply::SignedIn(SignedIn {
        account: account.account.clone(),
        method,
        wallet,
        email,
    }))
}

impl FakeAccount {
    fn pages<T>(&self, f: impl FnOnce(&mut Pages) -> T) -> T {
        f(&mut self.state.account.lock().unwrap().pages)
    }

    fn end_page(&self, session: &str, outcome: Outcome) -> bool {
        self.pages(|p| match p.open.get(session) {
            Some(page) if *page.outcome.borrow() == Outcome::Open => {
                page.outcome.send_replace(outcome);
                true
            }
            _ => false,
        })
    }

    /// Later pages wait for `finish_page`, `decline_page` or
    /// `expire_page` instead of finishing as they open.
    pub fn hold_pages(&self, held: bool) {
        self.pages(|p| p.held = held);
    }

    /// The held pages still waiting for the person: their sessions.
    pub fn open_pages(&self) -> Vec<String> {
        self.pages(|p| {
            let open = p.open.iter();
            let waiting = open.filter(|(_, page)| *page.outcome.borrow() == Outcome::Open);
            waiting.map(|(session, _)| session.clone()).collect()
        })
    }

    /// The person finishes on a held page. False if it is not open.
    pub fn finish_page(&self, session: &str) -> bool {
        self.end_page(session, Outcome::Finished)
    }

    /// The person declines on a held page (a wallet signature refused,
    /// the page closed): `sign_in_finish` answers `sign_in_declined`.
    pub fn decline_page(&self, session: &str) -> bool {
        self.end_page(session, Outcome::Declined)
    }

    /// A held page expires, as when a wallet never answered:
    /// `sign_in_finish` answers `code_expired`.
    pub fn expire_page(&self, session: &str) -> bool {
        self.end_page(session, Outcome::Expired)
    }

    /// The email a page signs in with, and the wallet the service keeps
    /// for it.
    pub fn set_page_email(&self, email: &str, wallet: &str) {
        self.pages(|p| p.email = Some((email.into(), wallet.into())));
    }

    /// The wallet the person connects on the page.
    pub fn set_page_wallet(&self, wallet: &str) {
        self.pages(|p| p.wallet = Some(wallet.into()));
    }

    /// The service already has a wallet account at `address`, with one
    /// other computer in it.
    pub fn existing_wallet(&self, address: &str) {
        let mut account = self.state.account.lock().unwrap();
        let now = account.now;
        account.service.existing(address, address, now);
    }

    /// The person added a passkey at `added` (Unix seconds), or removed
    /// it. `account.passkey` reads it only while signed in.
    pub fn set_passkey(&self, added: Option<u64>) {
        self.pages(|p| p.passkey = added);
    }
}
