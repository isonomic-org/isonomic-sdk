// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's user-action tokens for an act on one call, as the window
//! mints them: answering an open ask call with values (`tools.user_action`,
//! carried by `tools.result`) and acting on a shown component
//! (`sessions.user_action`, carried by `sessions.send`). Each is for one
//! session, one call, one kind of act and one decider (an app that sees
//! the session, or the shell), and is spent by the first call that carries
//! it. The host holds the rest: a token for a call that is closed, or for
//! a component that took an action already, verifies nothing.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;

use harness_host::{Caller as HostCaller, MemoryHost, UserActionToken as HostUserAction};
use isonomic_proto::agents::schema::Event as Event_;
use isonomic_proto::agents::{
    ask, Block, CallId, MintCallAction, SessionId, ToolKind, UserActionToken,
};
use isonomic_proto::{ErrorCode, WireError};

use crate::user_actions::VOID;

/// What a token is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    /// An ask call's answer with values, on `tools.result`.
    Answer,
    /// An action on a shown component, on `sessions.send`.
    Action,
}

struct Minted {
    /// The app that will send it, `None` for the shell.
    decider: Option<String>,
    session: SessionId,
    call: CallId,
    act: Act,
    /// The host's own token for the same act, which never leaves the
    /// testkit.
    host: HostUserAction,
}

#[derive(Default)]
pub(crate) struct CallActions {
    minted: HashMap<String, Minted>,
    next: u64,
    seed: RandomState,
}

fn no_call(act: Act) -> WireError {
    let message = match act {
        Act::Answer => "no such open ask call for this decider",
        Act::Action => "no such shown component for this decider",
    };
    WireError::new(ErrorCode::NotFound, message)
}

/// Whether `call` of `session` is what `act` acts on, as the log shows it:
/// an ask widget's client call with no result yet, or a display call.
fn takes(memory: &MemoryHost, session: &SessionId, call: &CallId, act: Act) -> bool {
    let log = memory.log(session);
    let called = log.iter().find_map(|e| match &e.event {
        Event_::ToolCall(c) if &c.call == call => Some(c),
        _ => None,
    });
    let Some(c) = called else { return false };
    match act {
        Act::Action => c.kind == ToolKind::Display,
        Act::Answer => {
            let answered = log
                .iter()
                .any(|e| matches!(&e.event, Event_::ToolResult(r) if &r.call == call));
            c.kind == ToolKind::Client && ask::ask_spec(&c.tool).is_some() && !answered
        }
    }
}

/// The call a component action names: the `call` of the first `json`
/// block that holds an `action`. `None` when the content holds no action.
pub(crate) fn acted_on(content: &[Block]) -> Option<CallId> {
    content.iter().find_map(|b| match b {
        Block::Json { value } if value.get("action").is_some() => {
            value.get("call")?.as_str().map(CallId::from)
        }
        _ => None,
    })
}

impl CallActions {
    /// Mint a token for `decider` (`None` for the shell) to act on the
    /// call `r` names: only for a session the decider sees, and a call the
    /// act fits.
    pub(crate) fn mint(
        &mut self,
        memory: &MemoryHost,
        caller: &HostCaller,
        decider: Option<&str>,
        r: &MintCallAction,
        act: Act,
    ) -> Result<String, WireError> {
        let seen = memory.block_on(memory.host.open_session(caller, &r.session));
        if seen.is_err() || !takes(memory, &r.session, &r.call, act) {
            return Err(no_call(act));
        }
        let host = match act {
            Act::Answer => memory.result_action(caller, &r.session, &r.call),
            Act::Action => memory.component_action(caller, &r.session, &r.call),
        };
        self.next += 1;
        let token = format!("ua-{}-{:016x}", self.next, self.seed.hash_one(self.next));
        let minted = Minted {
            decider: decider.map(str::to_string),
            session: r.session.clone(),
            call: r.call.clone(),
            act,
            host,
        };
        self.minted.insert(token.clone(), minted);
        Ok(token)
    }

    /// Swap the token a call carries for the host's, if it is good for
    /// this decider, session and act (and `call`, where the call is named
    /// outside the content); otherwise for one that never verifies. A
    /// token is spent by the first call it is good for.
    pub(crate) fn redeem(
        &mut self,
        decider: Option<&str>,
        session: &SessionId,
        call: Option<&CallId>,
        act: Act,
        token: &mut Option<UserActionToken>,
    ) {
        let Some(given) = token.take().map(UserActionToken::into_string) else {
            return;
        };
        let good = self.minted.get(&given).is_some_and(|m| {
            m.decider.as_deref() == decider
                && &m.session == session
                && m.act == act
                && call.is_none_or(|c| c == &m.call)
        });
        let host = good.then(|| self.minted.remove(&given)).flatten();
        *token = Some(UserActionToken::new(
            host.map_or_else(|| VOID.to_string(), |m| m.host.0),
        ));
    }
}
