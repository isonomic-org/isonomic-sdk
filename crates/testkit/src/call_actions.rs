// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's tokens for calls of the model's: an answer with values to
//! an open ask call (`tools.result`), and an action on a shown component
//! (`sessions.send`), minted with `calls.user_action`. The host keeps and
//! checks them: a token is for one call of one session and one decider,
//! spent by its first use and void once the call is answered, or the
//! component has taken an action. The testkit only refuses to mint for a
//! call that is not open to the decider, as the engine does, and hands the
//! host's opaque token out as it is.
//!
//! Also the testkit's minting for questions, kept here for size.

use harness_host::{Caller as HostCaller, MemoryHost};
use isonomic_proto::agents::display::display_spec;
use isonomic_proto::agents::schema::{Event, ToolKind};
use isonomic_proto::agents::{Block, CallId, CallTarget, QuestionId, SessionId, UserActionToken};
use isonomic_proto::{ErrorCode, WireError};

use crate::agents::{AgentsState, FakeAgents};
use crate::user_actions::VOID;

fn not_open() -> WireError {
    let message = "no such open call for this decider";
    WireError::new(ErrorCode::NotFound, message)
}

/// Whether a block is a component action on `call`.
fn acts_on(block: &Block, call: &CallId) -> bool {
    let Block::Json { value } = block else {
        return false;
    };
    value.get("action").is_some()
        && value.get("call").and_then(|c| c.as_str()) == Some(call.as_str())
}

/// Whether `call` of `session` is open to `target` now, read from the log:
/// for `result`, a client call with no result yet; for `action`, a display
/// call that was shown, whose spec lists actions, with none sent for it.
fn open(memory: &MemoryHost, session: &SessionId, call: &CallId, target: CallTarget) -> bool {
    let (mut client, mut answered) = (false, false);
    let (mut tool, mut shown, mut acted) = (None, false, false);
    for e in memory.log(session) {
        match &e.event {
            Event::ToolCall(c) if &c.call == call => {
                client = c.kind == ToolKind::Client;
                if c.kind == ToolKind::Display {
                    tool = Some(c.tool.clone());
                }
            }
            Event::ToolResult(r) if &r.call == call => {
                answered = true;
                shown = r.display == Some(isonomic_proto::agents::display::DisplayOutcome::Shown);
            }
            Event::User(u) if u.content.iter().any(|b| acts_on(b, call)) => acted = true,
            _ => {}
        }
    }
    match target {
        CallTarget::Result => client && !answered,
        CallTarget::Action => {
            let lists = tool
                .and_then(|t| display_spec(&t))
                .is_some_and(|s| !s.actions.is_empty());
            shown && lists && !acted
        }
    }
}

impl AgentsState {
    /// Mint the person's token for `app` (the shell when `None`) to answer
    /// or act on `call` of `session`: only while the call is open to it.
    pub(crate) fn mint_call(
        &mut self,
        app: Option<&str>,
        session: &SessionId,
        call: &CallId,
        target: CallTarget,
    ) -> Result<String, WireError> {
        let caller = match app {
            None => HostCaller::shell(),
            Some(app) => self.app(app),
        };
        let memory = &self.memory;
        // The decider sees the session: its owner, or the shell.
        let seen = memory.block_on(memory.host.open_session(&caller, session));
        if seen.is_err() || !open(memory, session, call, target) {
            return Err(not_open());
        }
        let token = match target {
            CallTarget::Result => memory.result_action(&caller, session, call),
            CallTarget::Action => memory.component_action(&caller, session, call),
        };
        Ok(token.0)
    }
}

impl FakeAgents {
    /// A user-action token, as the window mints one when a person answers
    /// the open `question` of `session`, for the app `app` (the shell when
    /// `None`). Pass it in `AnswerQuestion::user_action`; the first answer
    /// the host takes spends it. For a question that is not open, or one
    /// `app` may not answer, nothing is minted and the token returned
    /// answers nothing.
    pub fn answer_action(
        &self,
        app: Option<&str>,
        session: &SessionId,
        question: &QuestionId,
    ) -> UserActionToken {
        let mut agents = self.state.agents.lock().unwrap();
        let minted = agents.mint_answer(app, session, question);
        UserActionToken::new(minted.unwrap_or_else(|_| VOID.to_string()))
    }

    /// A user-action token, as the window mints one when a person answers
    /// the ask card of `call` (`CallTarget::Result`: pass it in
    /// `ClientToolResult::user_action`) or acts on the shown component of
    /// `call` (`CallTarget::Action`: pass it in `SendInput::user_action`),
    /// for the app `app` (the shell when `None`). The first use spends it.
    /// For a call that is not open to it, nothing is minted and the token
    /// returned is good for nothing.
    pub fn call_action(
        &self,
        app: Option<&str>,
        session: &SessionId,
        call: &CallId,
        target: CallTarget,
    ) -> UserActionToken {
        let mut agents = self.state.agents.lock().unwrap();
        let minted = agents.mint_call(app, session, call, target);
        UserActionToken::new(minted.unwrap_or_else(|_| VOID.to_string()))
    }
}
