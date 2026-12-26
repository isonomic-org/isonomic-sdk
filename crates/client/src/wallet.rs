// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `wallet` interface. An app with the `wallet` capability asks the
//! person to approve calls on the chain ([`WalletAsks`]); the window shows
//! what waits, approves or declines it, and reads the balance and what was
//! sent ([`WalletCalls`]).

use isonomic_proto::wallet::{
    Activity, ChainCall, Operation, Pending, PendingList, Read, Request, RequestId, Sent, Wallet,
    WalletChange,
};
use isonomic_proto::{Call, Reply, Token};
use tokio::sync::watch;

use crate::{Client, ClientError};

/// Asking the person: an app through its token, or the window for its own
/// Send.
#[derive(Clone)]
pub struct WalletAsks {
    client: Client,
    token: Option<Token>,
}

impl WalletAsks {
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
        expect!(self.call(Call::WalletRequest(request)), Reply::WalletRequest(r) => r.id)
    }

    /// Wait for the person's decision on request `id`: the operation sent,
    /// or `wallet_declined`. No call timeout applies.
    pub async fn result(&self, id: impl Into<String>) -> Result<Sent, ClientError> {
        let id = RequestId { id: id.into() };
        expect!(self.call(Call::WalletResult(id)), Reply::WalletSent(s) => s)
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
    /// The account's address, whether it is on the chain, and its balance.
    pub async fn get(&self) -> Result<Wallet, ClientError> {
        expect!(self.client.call(Call::WalletGet(Read {})), Reply::Wallet(w) => w)
    }

    /// The requests waiting for the person, oldest first.
    pub async fn pending(&self) -> Result<Vec<Pending>, ClientError> {
        let reply = self.client.call(Call::WalletPending(Read {}));
        expect!(reply, Reply::WalletPending(PendingList { requests }) => requests)
    }

    /// Approve request `id`: the engine asks for the person's touch, then
    /// signs and sends. No call timeout applies.
    pub async fn approve(&self, id: impl Into<String>) -> Result<Sent, ClientError> {
        let id = RequestId { id: id.into() };
        expect!(self.client.call(Call::WalletApprove(id)), Reply::WalletSent(s) => s)
    }

    /// Decline request `id`; its asker's `result` answers `wallet_declined`.
    pub async fn decline(&self, id: impl Into<String>) -> Result<(), ClientError> {
        let id = RequestId { id: id.into() };
        expect!(self.client.call(Call::WalletDecline(id)), Reply::Done {} => ())
    }

    /// Recent operations, newest first.
    pub async fn activity(&self) -> Result<Vec<Operation>, ClientError> {
        let reply = self.client.call(Call::WalletActivity(Read {}));
        expect!(reply, Reply::WalletActivity(Activity { operations }) => operations)
    }

    /// The window's own asks (Send).
    pub fn asks(&self) -> WalletAsks {
        WalletAsks::new(self.client.clone(), None)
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
