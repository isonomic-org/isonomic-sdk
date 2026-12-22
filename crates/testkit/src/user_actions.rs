// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's user-action tokens, as the window mints them: one for a
//! pending approval of one session, for one decider (an app that may decide
//! it, or the shell), spent by the decision it carries and void once the
//! approval is decided by anyone; and one for an open question of one
//! session, for one decider that may answer it, spent by the answer it
//! carries and void once the question is answered or closed. Tokens are
//! opaque and cannot be worked out from the ids they are for, and a token
//! for an approval never answers a question, nor the other way round.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;

use harness_host::{Caller as HostCaller, MemoryHost, UserActionToken as HostUserAction};
use isonomic_proto::agents::{
    AnswerQuestion, ApprovalId, DecideApproval, QuestionId, SessionId, UserActionToken,
};
use isonomic_proto::auth::Caller;
use isonomic_proto::{Call, ErrorCode, Reply, ServerMessage, WireError};

use crate::agents::{self, AgentsState, FakeAgents};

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

/// What a token for answering a question is good for. Question ids are
/// never given twice in a session, so the id names the question.
struct ToAnswer {
    /// The answering app's id, `None` for the shell.
    decider: Option<String>,
    session: SessionId,
    question: QuestionId,
    // TODO(harness pin): the harness pinned now takes no token on
    // `answer_question`. When the pin moves to the revision that does, keep
    // the host's own token here (`memory.answer_action(caller, session,
    // question)` at mint time, as `Minted::host` does for approvals), pass
    // it to `answer_question` for a good token and `VOID` for any other,
    // and refuse an answer with no token.
}

/// What the host is given in place of a token that is not good for the
/// decision it came with. The host never mints it, so it never verifies.
pub(crate) const VOID: &str = "void";

#[derive(Default)]
pub(crate) struct UserActions {
    minted: HashMap<String, Minted>,
    answers: HashMap<String, ToAnswer>,
    next: u64,
    seed: RandomState,
}

fn not_found() -> WireError {
    let message = "no such pending approval for this decider";
    WireError::new(ErrorCode::NotFound, message)
}

fn no_question() -> WireError {
    let message = "no such open question for this decider";
    WireError::new(ErrorCode::NotFound, message)
}

/// Whether `question` of `session` is open and `caller` may answer it:
/// the caller sees the session (its owner, or the shell) and the session
/// is waiting on that question.
fn open(memory: &MemoryHost, caller: &HostCaller, session: &SessionId, q: &QuestionId) -> bool {
    let snapshot = memory.block_on(memory.host.open_session(caller, session));
    snapshot.is_ok_and(|s| s.questions.contains(q))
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
        let token = self.fresh();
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

    /// A token no one can work out from the ids, or from another token.
    fn fresh(&mut self) -> String {
        self.next += 1;
        format!("ua-{}-{:016x}", self.next, self.seed.hash_one(self.next))
    }

    /// Void every answer token whose question is no longer open, however
    /// it ended: answered, cancelled with its turn or purged.
    fn prune_answers(&mut self, memory: &MemoryHost) {
        let shell = HostCaller::shell();
        self.answers
            .retain(|_, a| open(memory, &shell, &a.session, &a.question));
    }

    /// Mint a token for `decider` (`None` for the shell) to answer
    /// `question` of `session`: only while that question is open and the
    /// decider may answer it.
    pub(crate) fn mint_answer(
        &mut self,
        memory: &MemoryHost,
        caller: &HostCaller,
        decider: Option<&str>,
        session: &SessionId,
        question: &QuestionId,
    ) -> Result<String, WireError> {
        self.prune_answers(memory);
        if !open(memory, caller, session, question) {
            return Err(no_question());
        }
        let token = self.fresh();
        let minted = ToAnswer {
            decider: decider.map(str::to_string),
            session: session.clone(),
            question: question.clone(),
        };
        self.answers.insert(token.clone(), minted);
        Ok(token)
    }

    /// Check the token an answer carries, after what the host checks first
    /// (an open question the caller may answer; otherwise the host answers
    /// `not_found`). A token that is not good for this decider and this
    /// question is refused with `missing_user_action`. A good one is not
    /// spent here: [`Self::answered`] voids it, with its siblings, once the
    /// host took the answer, so an answer the host refuses spends none. An
    /// answer with no token goes on to the host: the harness this testkit
    /// is pinned to does not require one yet (see [`ToAnswer`]).
    pub(crate) fn check_answer(
        &mut self,
        memory: &MemoryHost,
        caller: &HostCaller,
        decider: Option<&str>,
        answer: &mut AnswerQuestion,
    ) -> Result<(), WireError> {
        self.prune_answers(memory);
        let Some(token) = answer.user_action.take() else {
            return Ok(());
        };
        if !open(memory, caller, &answer.session, &answer.question) {
            return Ok(());
        }
        let good = self.answers.get(token.as_str()).is_some_and(|a| {
            a.decider.as_deref() == decider
                && a.session == answer.session
                && a.question == answer.question
        });
        if good {
            return Ok(());
        }
        let message = "Answering a question needs a user action.";
        Err(WireError::new(ErrorCode::MissingUserAction, message))
    }

    /// A question was answered (the host took the answer): every token for
    /// it, the one that answered included, is void.
    pub(crate) fn answered(&mut self, session: &SessionId, question: &QuestionId) {
        self.answers
            .retain(|_, a| !(&a.session == session && &a.question == question));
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

impl AgentsState {
    /// Mint the person's token for answering, for `app` (the shell when
    /// `None`).
    pub(crate) fn mint_answer(
        &mut self,
        app: Option<&str>,
        session: &SessionId,
        question: &QuestionId,
    ) -> Result<String, WireError> {
        let caller = match app {
            None => HostCaller::shell(),
            Some(app) => self.app(app),
        };
        self.actions
            .mint_answer(&self.memory, &caller, app, session, question)
    }
}

impl FakeAgents {
    /// A user-action token, as the window mints one when a person answers
    /// the open `question` of `session`, for the app `app` (the shell when
    /// `None`). Pass it in `AnswerQuestion::user_action`; the first answer
    /// spends it. For a question that is not open, or one `app` may not
    /// answer, nothing is minted and the token returned answers nothing.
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
}

/// Mint a user-action token for `approvals.user_action` or
/// `questions.user_action`, shell only, for the app named (the shell's own
/// when none).
pub(crate) fn mint_reply(state: &crate::State, id: u64, call: Call) -> ServerMessage {
    let mut agents = state.agents.lock().unwrap();
    let minted = match &call {
        Call::ApprovalsUserAction(r) => {
            let app = r.app.as_ref().map(|app| app.as_str());
            agents.mint(app, &r.session, &r.approval)
        }
        Call::QuestionsUserAction(r) => {
            let app = r.app.as_ref().map(|app| app.as_str());
            agents.mint_answer(app, &r.session, &r.question)
        }
        _ => Err(WireError::new(ErrorCode::Internal, "not a mint call")),
    };
    match minted {
        Ok(token) => crate::conn::result(
            id,
            Reply::UserAction {
                token: isonomic_proto::agents::UserActionToken::new(token),
            },
        ),
        Err(error) => crate::conn::failure(id, error),
    }
}

/// Answer a call the host serves, swapping a decision's token for the
/// host's on the way in, and checking an answer's token.
pub(crate) fn answer(
    agents: &mut AgentsState,
    caller: Caller<'_>,
    remote_app: Option<&str>,
    call: Call,
) -> Result<Reply, WireError> {
    let host = agents.caller(caller, remote_app);
    if matches!(call, Call::SessionsCreate(_) | Call::SessionsFork(_)) {
        return crate::components::answer(agents, &host, call);
    }
    let decider = match caller {
        Caller::Shell => None,
        Caller::App { id, .. } => Some(id),
        // A device acts for the app in its connection's scope. It never
        // decides an approval: `approvals.decide` is refused to it before
        // here, by the allow-list.
        Caller::Remote { .. } => remote_app,
    };
    let mut decide = match call {
        Call::ApprovalsDecide(decide) => decide,
        Call::QuestionsAnswer(mut answer) => {
            let actions = &mut agents.actions;
            actions.check_answer(&agents.memory, &host, decider, &mut answer)?;
            let (session, question) = (answer.session.clone(), answer.question.clone());
            let call = Call::QuestionsAnswer(answer);
            let reply = agents::answer(&agents.memory, &host, call)?;
            agents.actions.answered(&session, &question);
            return Ok(reply);
        }
        call => return agents::answer(&agents.memory, &host, call),
    };
    agents.actions.redeem(&agents.memory, decider, &mut decide);
    let (session, approval) = (decide.session.clone(), decide.approval.clone());
    let reply = agents::answer(&agents.memory, &host, Call::ApprovalsDecide(decide))?;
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
        let mut agents =
            AgentsState::with_skills(std::sync::Arc::new(harness_skills::MemorySkills::new()));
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

    #[test]
    fn a_checked_token_is_spent_only_by_an_answer_the_host_takes() {
        let mut agents =
            AgentsState::with_skills(std::sync::Arc::new(harness_skills::MemorySkills::new()));
        let app = agents.app(CHAT);
        let created = agents::answer(
            &agents.memory,
            &app,
            call("sessions.create", r#"{"preset":"test"}"#),
        );
        let Ok(Reply::SessionCreated { session }) = created else {
            panic!("no session: {created:?}");
        };
        agents
            .memory
            .model
            .calls(&[("ask_user", r#"{"prompt":"Which one?"}"#)]);
        let send =
            format!(r#"{{"session":"{session}","content":[{{"type":"text","text":"Ask."}}]}}"#);
        agents::answer(&agents.memory, &app, call("sessions.send", &send)).unwrap();
        let snapshot = agents
            .memory
            .block_on(agents.memory.host.open_session(&app, &session));
        let question = snapshot.unwrap().questions[0].clone();
        let token = agents.mint_answer(Some(CHAT), &session, &question).unwrap();
        let params = format!(
            r#"{{"session":"{session}","question":"{question}","text":"Yes","user_action":"{token}"}}"#
        );
        // The token is good; as if the host then refused the answer, it
        // is not spent and still answers.
        let Call::QuestionsAnswer(mut checked) = call("questions.answer", &params) else {
            unreachable!()
        };
        let actions = &mut agents.actions;
        actions
            .check_answer(&agents.memory, &app, Some(CHAT), &mut checked)
            .unwrap();
        assert!(agents.actions.answers.contains_key(&token));
        let capabilities = isonomic_proto::Capabilities::default();
        let chat = Caller::App {
            id: CHAT,
            capabilities: &capabilities,
        };
        let answered = answer(&mut agents, chat, None, call("questions.answer", &params));
        assert_eq!(answered.unwrap(), Reply::Done {});
        assert!(agents.actions.answers.is_empty(), "spent once taken");
    }
}
