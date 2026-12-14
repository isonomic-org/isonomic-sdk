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

use harness_host::{Caller as HostCaller, MemoryHost, UserActionToken as HostUserAction};
use isonomic_proto::agents::{ApprovalId, DecideApproval, SessionId, UserActionToken};
use isonomic_proto::auth::Caller;
use isonomic_proto::{Call, ErrorCode, Reply, WireError};

use crate::agents::{self, AgentsState};
use crate::call_actions::{Act, CallActions};

/// What a token the testkit handed out is good for.
struct Minted {
    /// The deciding app's id, `None` for the shell.
    decider: Option<String>,
    session: SessionId,
    approval: ApprovalId,
    /// When the approval was requested, so a later approval that reused
    /// its id is not this one.
    requested_at: u64,
    /// The host's own token for the same decision, which never leaves the
    /// testkit.
    host: HostUserAction,
}

/// What the host is given in place of a token that is not good for the
/// decision it came with. The host never mints it, so it never verifies.
pub(crate) const VOID: &str = "void";

#[derive(Default)]
pub(crate) struct UserActions {
    minted: HashMap<String, Minted>,
    next: u64,
    seed: RandomState,
    /// Tokens for an ask call's answer or a component action.
    calls: CallActions,
}

fn not_found() -> WireError {
    let message = "no such pending approval for this decider";
    WireError::new(ErrorCode::NotFound, message)
}

/// The approvals pending now, in every session: (session, id, requested).
fn pending(memory: &MemoryHost) -> Vec<(SessionId, ApprovalId, u64)> {
    let all = memory.block_on(memory.host.list_approvals(&HostCaller::shell()));
    let all = all.unwrap_or_default().into_iter();
    all.map(|p| (p.session, p.request.approval, p.requested_at))
        .collect()
}

impl UserActions {
    /// Void every token whose approval is no longer pending, however it
    /// ended: decided, cancelled with its turn, timed out or purged.
    fn prune(&mut self, memory: &MemoryHost) {
        let pending = pending(memory);
        self.minted.retain(|_, m| {
            pending.iter().any(|(session, approval, at)| {
                (session, approval, *at) == (&m.session, &m.approval, m.requested_at)
            })
        });
    }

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
        self.prune(memory);
        let seen = memory
            .block_on(memory.host.list_approvals(caller))
            .map_err(|_| not_found())?;
        let waiting = seen
            .iter()
            .find(|p| &p.session == session && &p.request.approval == approval);
        let Some(requested_at) = waiting.map(|p| p.requested_at) else {
            return Err(not_found());
        };
        self.next += 1;
        let token = format!("ua-{}-{:016x}", self.next, self.seed.hash_one(self.next));
        let minted = Minted {
            decider: decider.map(str::to_string),
            session: session.clone(),
            approval: approval.clone(),
            requested_at,
            host: memory.user_action(caller, session, approval),
        };
        self.minted.insert(token.clone(), minted);
        Ok(token)
    }

    /// Swap the token a decision carries for the host's, if it is good for
    /// this decider and this approval; otherwise for one that never
    /// verifies. A token is spent by the first decision it is good for,
    /// whether the host then takes that decision or refuses it.
    pub(crate) fn redeem(
        &mut self,
        memory: &MemoryHost,
        decider: Option<&str>,
        decide: &mut DecideApproval,
    ) {
        self.prune(memory);
        let Some(token) = decide.user_action.take().map(UserActionToken::into_string) else {
            return;
        };
        let good = self.minted.get(&token).is_some_and(|m| {
            m.decider.as_deref() == decider
                && m.session == decide.session
                && m.approval == decide.approval
        });
        let host = good.then(|| self.minted.remove(&token)).flatten();
        decide.user_action = Some(UserActionToken::new(
            host.map_or_else(|| VOID.to_string(), |m| m.host.0),
        ));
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
    if matches!(call, Call::SessionsCreate(_) | Call::SessionsFork(_)) {
        return crate::components::answer(agents, &host, call);
    }
    let decider = match caller {
        Caller::Shell => None,
        Caller::App { id, .. } => Some(id),
    };
    let (act, mint) = match call {
        Call::ToolsUserAction(r) => (Act::Answer, r),
        Call::SessionsUserAction(r) => (Act::Action, r),
        call => return decide(agents, &host, decider, call),
    };
    let who = match &mint.app {
        None => HostCaller::shell(),
        Some(app) => agents.app(app.as_str()),
    };
    let app = mint.app.as_ref().map(|a| a.as_str());
    let token = (agents.actions.calls).mint(&agents.memory, &who, app, &mint, act)?;
    Ok(Reply::UserAction {
        token: UserActionToken::new(token),
    })
}

/// Answer the rest, swapping the person's token a call carries for the
/// host's on the way in.
fn decide(
    agents: &mut AgentsState,
    host: &HostCaller,
    decider: Option<&str>,
    call: Call,
) -> Result<Reply, WireError> {
    let calls = &mut agents.actions.calls;
    let call = match call {
        Call::ToolsResult(mut r) => {
            let (session, id) = (r.session.clone(), r.call.clone());
            calls.redeem(
                decider,
                &session,
                Some(&id),
                Act::Answer,
                &mut r.user_action,
            );
            Call::ToolsResult(r)
        }
        Call::SessionsSend(mut r) => {
            let session = r.session.clone();
            let acted = crate::call_actions::acted_on(&r.content);
            let on = acted.as_ref();
            calls.redeem(decider, &session, on, Act::Action, &mut r.user_action);
            Call::SessionsSend(r)
        }
        call => call,
    };
    let Call::ApprovalsDecide(mut decide) = call else {
        return agents::answer(&agents.memory, host, call);
    };
    agents.actions.redeem(&agents.memory, decider, &mut decide);
    let (session, approval) = (decide.session.clone(), decide.approval.clone());
    let reply = agents::answer(&agents.memory, host, Call::ApprovalsDecide(decide))?;
    agents.actions.decided(&session, &approval);
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use isonomic_proto::lenient::{decode_client, FromClient};
    use isonomic_proto::{Call, ClientMessage};

    use super::*;

    const CHAT: &str = "com.isonomic.chat";

    fn call(method: &str, params: &str) -> Call {
        let line = format!(r#"{{"type":"request","id":1,"method":"{method}","params":{params}}}"#);
        match decode_client(line.as_bytes()) {
            FromClient::Message(ClientMessage::Request { call, .. }) => call,
            _ => panic!("not a request: {line}"),
        }
    }

    /// A session of the app's, waiting on one approval.
    fn waiting(agents: &mut AgentsState) -> (HostCaller, SessionId, ApprovalId) {
        let app = agents.app(CHAT);
        let created = agents::answer(
            &agents.memory,
            &app,
            call("sessions.create", r#"{"preset":"test"}"#),
        );
        let Ok(Reply::SessionCreated { session }) = created else {
            panic!("no session: {created:?}");
        };
        let tool = r#"[{"name":"post","description":"Post.","input_schema":{"type":"object"},"kind":"client","effects":["acts_outward"],"concurrency":"serial"}]"#;
        let register = format!(r#"{{"session":"{session}","specs":{tool}}}"#);
        agents::answer(
            &agents.memory,
            &app,
            call("tools.register_client", &register),
        )
        .unwrap();
        agents.memory.model.calls(&[("post", "{}")]);
        let send =
            format!(r#"{{"session":"{session}","content":[{{"type":"text","text":"Post."}}]}}"#);
        agents::answer(&agents.memory, &app, call("sessions.send", &send)).unwrap();
        let (_, approval, _) = pending(&agents.memory).pop().expect("an approval");
        (app, session, approval)
    }

    #[test]
    fn a_token_is_void_once_its_approval_ends_without_a_decision() {
        let mut agents = AgentsState::default();
        let (app, session, approval) = waiting(&mut agents);
        agents.mint(Some(CHAT), &session, &approval).unwrap();
        assert_eq!(agents.actions.minted.len(), 1);
        let cancel = format!(r#"{{"session":"{session}"}}"#);
        agents::answer(&agents.memory, &app, call("sessions.cancel", &cancel)).unwrap();
        assert!(pending(&agents.memory).is_empty(), "the cancel ended it");
        // The next mint or decision finds it gone and voids its tokens.
        let again = agents.mint(Some(CHAT), &session, &approval);
        assert_eq!(again.unwrap_err().code, ErrorCode::NotFound);
        assert!(agents.actions.minted.is_empty(), "nothing left to spend");
    }
}
