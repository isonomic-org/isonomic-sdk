// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Scripting the test engine's wallet: the balance and fee the chain
//! shows, a chain that can't be reached, a cancelled touch, and the
//! operations sent moving on.

use std::sync::Arc;

use isonomic_proto::wallet::{Amount, OperationState, Pending, WalletChangeKind};

use crate::wallet::{Inner, Wallets};
use crate::{State, TestEngine};

/// The test engine's wallet.
#[derive(Clone)]
pub struct FakeWallet {
    state: Arc<State>,
}

impl TestEngine {
    /// The wallet and its stand-in chain.
    pub fn wallet(&self) -> FakeWallet {
        FakeWallet {
            state: Arc::clone(&self.state),
        }
    }
}

impl FakeWallet {
    fn wallets(&self) -> &Wallets {
        &self.state.wallet
    }

    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        f(&mut self.wallets().inner.lock().unwrap())
    }

    /// The balance the chain shows; `None` while it is not known.
    pub fn set_balance(&self, balance: Option<Amount>) {
        self.with(|inner| inner.balance = balance);
        self.wallets()
            .announce(WalletChangeKind::Balance, None, None);
    }

    /// The fee the next requests show; `None` when it can't be known.
    pub fn set_fee(&self, fee: Option<Amount>) {
        self.with(|inner| inner.fee = fee);
    }

    /// Whether the chain can be reached: while not, approving answers
    /// `wallet_unavailable` and the request waits on.
    pub fn set_reachable(&self, reachable: bool) {
        self.with(|inner| inner.reachable = reachable);
    }

    /// Whether the person gives the touch: while not, approving answers
    /// `wallet_declined` and the request waits on.
    pub fn set_touch(&self, given: bool) {
        self.with(|inner| inner.touch = given);
    }

    /// Every request asked, waiting or decided, oldest first.
    pub fn requests(&self) -> Vec<Pending> {
        self.with(|inner| inner.requests.iter().map(|a| a.pending.clone()).collect())
    }

    /// How many `wallet.result` calls wait on request `id` now, so a test
    /// can act once one does.
    pub fn waiting_results(&self, id: &str) -> usize {
        self.with(|inner| {
            let asked = inner.requests.iter().find(|a| a.pending.id == id);
            asked.map_or(0, |a| a.outcome.receiver_count())
        })
    }

    /// Move operation `operation` on to `to` and tell the window. False
    /// when there is no such operation.
    pub fn move_operation(&self, operation: &str, to: OperationState) -> bool {
        let found = self.with(|inner| {
            let found = inner.activity.iter_mut().find(|o| o.operation == operation);
            found.map(|o| o.state = to).is_some()
        });
        if found {
            let kind = WalletChangeKind::OperationChanged;
            self.wallets().announce(kind, None, Some(operation));
        }
        found
    }
}
