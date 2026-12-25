// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `wallet` interface. An app with the `wallet` capability asks the
//! person to approve calls on the chain ([`Wallet`]); the window shows
//! what waits, approves or declines it, and reads the balance and what was
//! sent ([`WalletCalls`]).

use isonomic_proto::wallet::{
    Activity, ChainCall, Operation, Pending, PendingList, Read, Request, RequestId, Sent,
    Wallet as WalletInfo, WalletChange,
};
use isonomic_proto::{Call, Reply, Token};
use tokio::sync::watch;

use crate::{Client, ClientError};

/// Asking the person: an app through its token, or the window for its own
/// Send.
#[derive(Clone)]
pub struct Wallet {
    client: Client,
    token: Option<Token>,
}

impl Wallet {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self { client, token }
    }

    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.send(self.token.clone(), call, None).await
    }

    /// Put `calls` in front of the person, with `reason` shown as written.
    /// Answers the request's id at once; nothing is signed yet.
    pub async fn request(
        &self,
        calls: Vec<ChainCall>,
        reason: impl Into<String>,
    ) -> Result<String, ClientError> {
        let request = Request {
            calls,
            reason: reason.into(),
        };
        expect!(self, Call::WalletRequest(request), Reply::WalletRequest(r) => r.id)
    }

    /// Wait for the person's decision on request `id`: the operation sent,
    /// or `wallet_declined`. No call timeout applies.
    pub async fn result(&self, id: impl Into<String>) -> Result<Sent, ClientError> {
        let id = RequestId { id: id.into() };
        expect!(self, Call::WalletResult(id), Reply::WalletSent(s) => s)
    }

    /// [`request`](Self::request), then [`result`](Self::result).
    pub async fn ask(
        &self,
        calls: Vec<ChainCall>,
        reason: impl Into<String>,
    ) -> Result<Sent, ClientError> {
        let id = self.request(calls, reason).await?;
        self.result(id).await
    }
}

/// The window's wallet calls. Shell only.
#[derive(Clone)]
pub struct WalletCalls {
    client: Client,
}

impl WalletCalls {
    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.call(call).await
    }

    /// The account's address, whether it is on the chain, and its balance.
    pub async fn get(&self) -> Result<WalletInfo, ClientError> {
        expect!(self, Call::WalletGet(Read {}), Reply::Wallet(w) => w)
    }

    /// The requests waiting for the person, oldest first.
    pub async fn pending(&self) -> Result<Vec<Pending>, ClientError> {
        expect!(self, Call::WalletPending(Read {}), Reply::WalletPending(PendingList { requests }) => requests)
    }

    /// Approve request `id`: the engine asks for the person's touch, then
    /// signs and sends. No call timeout applies.
    pub async fn approve(&self, id: impl Into<String>) -> Result<Sent, ClientError> {
        let id = RequestId { id: id.into() };
        expect!(self, Call::WalletApprove(id), Reply::WalletSent(s) => s)
    }

    /// Decline request `id`; its asker's `result` answers `wallet_declined`.
    pub async fn decline(&self, id: impl Into<String>) -> Result<(), ClientError> {
        let id = RequestId { id: id.into() };
        expect!(self, Call::WalletDecline(id), Reply::Done {} => ())
    }

    /// Recent operations, newest first.
    pub async fn activity(&self) -> Result<Vec<Operation>, ClientError> {
        expect!(self, Call::WalletActivity(Read {}), Reply::WalletActivity(Activity { operations }) => operations)
    }

    /// The window's own asks (Send).
    pub fn asks(&self) -> Wallet {
        Wallet::new(self.client.clone(), None)
    }

    /// The latest `wallet_change` event since this client connected:
    /// await `changed()` on it, then read what changed. `None` after a
    /// reconnect until the next change.
    pub fn changes(&self) -> watch::Receiver<Option<WalletChange>> {
        self.client.shell.wallet.subscribe()
    }
}

impl Client {
    /// The `wallet` interface, as the window. Shell only.
    pub fn wallet(&self) -> WalletCalls {
        WalletCalls {
            client: self.clone(),
        }
    }
}
