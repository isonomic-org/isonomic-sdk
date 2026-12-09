// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's user-action tokens for approvals, as the window mints them:
//! one for a pending approval of one session, for one decider (an app that
//! may decide it, or the shell), spent by the decision it carries and void
//! once the approval is decided by anyone. Tokens are opaque and cannot be
//! worked out from the ids they are for.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;

use harness_host::{Caller as HostCaller, MemoryHost, UserActionToken};
use isonomic_proto::agents::{ApprovalId, DecideApproval, SessionId};
use isonomic_proto::auth::Caller;
use isonomic_proto::{Call, ErrorCode, Reply, WireError};

use crate::agents::{self, AgentsState};

/// What a token the testkit handed out is good for.
struct Minted {
    /// The deciding app's id, `None` for the shell.
    decider: Option<String>,
    session: SessionId,
    approval: ApprovalId,
    /// The host's own token for the same decision, which never leaves the
    /// testkit.
    host: UserActionToken,
}

/// What the host is given in place of a token that is not good for the
/// decision it came with. The host never mints it, so it never verifies.
pub(crate) const VOID: &str = "void";

#[derive(Default)]
pub(crate) struct UserActions {
    minted: HashMap<String, Minted>,
    next: u64,
    seed: RandomState,
}

fn not_found() -> WireError {
    let message = "no such pending approval for this decider";
    WireError::new(ErrorCode::NotFound, message)
}

impl UserActions {
    /// Mint a token for `decider` (`None` for the shell) to decide
    /// `approval` of `session`: only while that approval is pending and the
    /// decider may see it.
    pub(crate) fn mint(
        &mut self,
        memory: &MemoryHost,
        caller: &HostCaller,
        decider: Option<&str>,
        session: &SessionId,
        approval: &ApprovalId,
    ) -> Result<String, WireError> {
        let pending = memory
            .block_on(memory.host.list_approvals(caller))
            .map_err(|_| not_found())?;
        let waiting = pending
            .iter()
            .any(|p| &p.session == session && &p.request.approval == approval);
        if !waiting {
            return Err(not_found());
        }
        self.next += 1;
        let token = format!("ua-{}-{:016x}", self.next, self.seed.hash_one(self.next));
        let minted = Minted {
            decider: decider.map(str::to_string),
            session: session.clone(),
            approval: approval.clone(),
            host: memory.user_action(caller, session, approval),
        };
        self.minted.insert(token.clone(), minted);
        Ok(token)
    }

    /// Swap the token a decision carries for the host's, if it is good for
    /// this decider and this approval; otherwise for one that never
    /// verifies. A token is spent by the first decision it is good for,
    /// whether the host then takes that decision or refuses it.
    pub(crate) fn redeem(&mut self, decider: Option<&str>, decide: &mut DecideApproval) {
        let Some(token) = decide.user_action.take() else {
            return;
        };
        let good = self.minted.get(&token).is_some_and(|m| {
            m.decider.as_deref() == decider
                && m.session == decide.session
                && m.approval == decide.approval
        });
        let host = good.then(|| self.minted.remove(&token)).flatten();
        decide.user_action = Some(host.map_or_else(|| VOID.to_string(), |m| m.host.0));
    }

    /// An approval was decided: every token for it is void.
    pub(crate) fn decided(&mut self, session: &SessionId, approval: &ApprovalId) {
        self.minted
            .retain(|_, m| !(&m.session == session && &m.approval == approval));
    }
}

impl AgentsState {
    /// Mint the person's token for `app` (the shell when `None`).
    pub(crate) fn mint(
        &mut self,
        app: Option<&str>,
        session: &SessionId,
        approval: &ApprovalId,
    ) -> Result<String, WireError> {
        let caller = match app {
            None => HostCaller::shell(),
            Some(app) => self.app(app),
        };
        self.actions
            .mint(&self.memory, &caller, app, session, approval)
    }
}

/// Answer a call the host serves, swapping a decision's token for the
/// host's on the way in.
pub(crate) fn answer(
    agents: &mut AgentsState,
    caller: Caller<'_>,
    call: Call,
) -> Result<Reply, WireError> {
    let host = agents.caller(caller);
    let Call::ApprovalsDecide(mut decide) = call else {
        return agents::answer(&agents.memory, &host, call);
    };
    let decider = match caller {
        Caller::Shell => None,
        Caller::App { id, .. } => Some(id),
    };
    agents.actions.redeem(decider, &mut decide);
    let (session, approval) = (decide.session.clone(), decide.approval.clone());
    let reply = agents::answer(&agents.memory, &host, Call::ApprovalsDecide(decide))?;
    agents.actions.decided(&session, &approval);
    Ok(reply)
}
