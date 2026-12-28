// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The agents interface, served by harness-host's `MemoryHost`: the same
//! host logic the engine links, over in-memory stores, a scripted model and
//! a manual clock. Every granted app is first-party, and the token check
//! comes first, through `proto::auth`, as for every interface.
//!
//! The host runs no runtime of its own. Each call drives it to completion
//! (`MemoryHost::block_on` runs whatever the call started), so a test sees
//! a scripted turn finished by the time `sessions.send` answers. Timers move
//! only with [`FakeAgents::advance`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use harness_host::{
    memory_config, AppKind, Caller as HostCaller, CapabilityToken, HostConfig, HostError,
    MemoryHost, Update, UserActionToken as HostUserAction,
};
use harness_toolkit::files::MemoryFs;
use isonomic_proto::agents::schema::Event as Event_;
use isonomic_proto::agents::{
    ApprovalId, CallId, CreateSession, EndReason, ForkReason, ListSessions, PresetId, SessionEnded,
    SessionEvent, SessionId, ToolKind, UserActionToken,
};
use isonomic_proto::auth::{authorize_model, session_models, Caller};
use isonomic_proto::{Call, ErrorCode, Event, Reply, ServerMessage, Token, WireError};

use crate::agents_map as map;
use crate::conn::{failure, result, Conn};
use crate::oversize;
use crate::user_actions::{self, UserActions};
use crate::State;

/// The host, and which apps it has been told about.
pub(crate) struct AgentsState {
    pub(crate) memory: MemoryHost,
    /// The linked folders the host's files kit works on, in memory.
    pub(crate) files: Arc<MemoryFs>,
    /// The skills the host offers, kept across restarts.
    pub(crate) skills: Arc<dyn harness_skills::SkillStore>,
    /// The settings the host was started with, kept for the next restart.
    pub(crate) cfg: HostConfig,
    pub(crate) known: HashSet<String>,
    /// Whether each granted app may save skills, from its manifest's
    /// `agents.skills.save`, given again to every fresh host.
    pub(crate) skill_save: HashMap<String, bool>,
    /// The person's tokens the testkit handed out.
    pub(crate) actions: UserActions,
    /// Each session's components text, as its model is given it.
    pub(crate) components: crate::components::Texts,
}

impl AgentsState {
    /// A fresh host over `files` and `skills`, with the files kit and the
    /// skill tools registered.
    pub(crate) fn over(
        cfg: HostConfig,
        files: Arc<MemoryFs>,
        skills: Arc<dyn harness_skills::SkillStore>,
    ) -> Self {
        let (f, s) = (Some(files.clone()), Some(skills.clone()));
        Self {
            memory: MemoryHost::with_services(cfg.clone(), f, s),
            files,
            skills,
            cfg,
            known: HashSet::new(),
            skill_save: HashMap::new(),
            actions: UserActions::default(),
            components: Default::default(),
        }
    }

    pub(crate) fn with_skills(skills: Arc<dyn harness_skills::SkillStore>) -> Self {
        Self::over(memory_config(), Arc::new(MemoryFs::new()), skills)
    }
}

impl AgentsState {
    /// The host's caller for an SDK caller. An app is introduced to the
    /// host (and counted as connected) the first time it calls. A remote
    /// caller acts as `remote_app`, the app in the scope of its own
    /// connection: two connections from one device may drive different
    /// apps.
    pub(crate) fn caller(&mut self, caller: Caller<'_>, remote_app: Option<&str>) -> HostCaller {
        match caller {
            Caller::Shell => HostCaller::shell(),
            Caller::App { id, .. } => self.app(id),
            Caller::Remote { .. } => self.app(remote_app.unwrap_or_default()),
        }
    }

    pub(crate) fn app(&mut self, id: &str) -> HostCaller {
        let caller = HostCaller::app(id, AppKind::FirstParty);
        if self.known.insert(id.to_string()) {
            let token = CapabilityToken(format!("testkit:{id}"));
            self.memory.insert_token(token, caller.clone());
        }
        caller
    }
}

/// Drive one host call to completion, with whatever it started.
fn run<T>(
    memory: &MemoryHost,
    call: impl std::future::Future<Output = Result<T, HostError>>,
) -> Result<T, HostError> {
    memory.block_on(call)
}

pub(crate) fn answer(
    memory: &MemoryHost,
    caller: &HostCaller,
    call: Call,
) -> Result<Reply, WireError> {
    let host = &memory.host;
    let done = |r: Result<(), HostError>| r.map(|()| Reply::Done {});
    let reply = match call {
        Call::SessionsCreate(r) => {
            let (preset, options) = map::create(r);
            run(memory, host.create_session(caller, &preset, options))
                .map(|session| Reply::SessionCreated { session })
        }
        // A page holds as many sessions as fit in one frame.
        Call::SessionsList(f) => {
            let count = |reply: &Reply| match reply {
                Reply::Sessions { items, .. } => items.len(),
                _ => 0,
            };
            oversize::paged(f.limit, count, |limit| {
                let f = map::filter(ListSessions { limit, ..f.clone() });
                run(memory, host.list_sessions(caller, f)).map(|page| Reply::Sessions {
                    items: page.items.into_iter().map(map::summary).collect(),
                    next: page.next,
                })
            })
        }
        Call::SessionsOpen(r) => run(memory, host.open_session(caller, &r.session))
            .map(|s| Reply::SessionSnapshot(Box::new(map::snapshot(s)))),
        Call::SessionsFork(r) => {
            let reason = r.reason.unwrap_or(ForkReason::Branch);
            let at = map::fork_point(r.at);
            run(memory, host.fork_session(caller, &r.session, at, reason))
                .map(|session| Reply::SessionCreated { session })
        }
        Call::SessionsArchive(r) => done(run(
            memory,
            host.archive_session(caller, &r.session, r.archived),
        )),
        Call::SessionsRename(r) => done(run(
            memory,
            host.rename_session(caller, &r.session, r.title),
        )),
        Call::SessionsSend(r) => {
            let session = r.session.clone();
            run(memory, host.send(caller, &session, map::input(r)))
                .map(|a| Reply::Accepted { queued: a.queued })
        }
        Call::SessionsContinue(r) => done(run(memory, host.continue_reply(caller, &r.session))),
        Call::SessionsCancel(r) => done(run(memory, host.cancel(caller, &r.session))),
        // Shell only: `proto::auth` has refused every app token, and the
        // shell's purge that names no app, so the `else` below is a second
        // guard: should a nameless purge ever get here, it is an error,
        // never a purge of the caller's own sessions.
        Call::SessionsPurge(r) => {
            let Some(app) = r.app else {
                let message = "sessions.purge must name the app whose sessions to purge";
                return Err(WireError::new(ErrorCode::BadRequest, message));
            };
            run(memory, host.purge(caller, &app)).map(|r| Reply::Purged(map::purged(r)))
        }
        Call::ApprovalsList(r) => {
            let scope = r.app;
            run(memory, host.list_approvals(caller)).map(|list| {
                let list = list
                    .into_iter()
                    .filter(|a| scope.as_ref().is_none_or(|app| &a.owner == app));
                Reply::Approvals(list.map(map::approval).collect())
            })
        }
        Call::ApprovalsDecide(r) => {
            let token = r.user_action.map(|t| HostUserAction(t.into_string()));
            let decision = map::decision(r.decision);
            let (session, approval) = (&r.session, &r.approval);
            let decide =
                host.decide_approval(caller, session, approval, decision, r.remember, token);
            done(run(memory, decide))
        }
        Call::QuestionsAnswer(mut r) => {
            let (session, question) = (r.session.clone(), r.question.clone());
            let token = r
                .user_action
                .take()
                .map(|t| HostUserAction(t.into_string()));
            let answer = host.answer_question(caller, &session, &question, map::answer(r), token);
            done(run(memory, answer))
        }
        Call::ToolsRegisterClient(r) => done(run(
            memory,
            host.register_client_tools(caller, &r.session, r.specs),
        )),
        Call::ToolsResult(r) if display_call(memory, &r.session, &r.call) => {
            let message = format!("{} is a display call, which the host answers", r.call);
            return Err(WireError::new(ErrorCode::NotFound, message));
        }
        Call::ToolsResult(mut r) => {
            let (session, call) = (r.session.clone(), r.call.clone());
            let token = r
                .user_action
                .take()
                .map(|t| HostUserAction(t.into_string()));
            let result = host.client_tool_result(caller, &session, &call, map::outcome(r), token);
            done(run(memory, result))
        }
        Call::PresetsList(_) => run(memory, host.list_presets(caller))
            .map(|list| Reply::Presets(list.into_iter().map(map::preset_summary).collect())),
        Call::PresetsGet(r) => run(memory, host.get_preset(caller, &r.preset))
            .map(|p| Reply::Preset(Box::new(map::preset(p)))),
        Call::PresetsPut(r) => {
            crate::components::reserved_sections(&r.text)?;
            run(memory, host.put_preset(caller, r.text))
                .map(|reference| Reply::PresetSaved { reference })
        }
        Call::ArtifactsGet(r) => {
            let found = run(memory, host.get_artifact(caller, &r.artifact, r.version));
            let chunk = map::artifact(found.map_err(map::error)?, r.offset, r.length)?;
            return Ok(Reply::Artifact(Box::new(chunk)));
        }
        Call::ArtifactsList(r) => {
            run(memory, host.list_artifacts(caller, &r.session)).map(Reply::Artifacts)
        }
        call => {
            let message = format!("{} is not an agents call", call.method());
            return Err(WireError::new(ErrorCode::UnknownMethod, message));
        }
    };
    reply.map_err(map::error)
}

/// Whether `call` of `session` is a display call: the host records its
/// result itself, so an app's `tools.result` for it is `not_found`.
fn display_call(memory: &MemoryHost, session: &SessionId, call: &CallId) -> bool {
    memory.log(session).iter().any(|e| {
        matches!(&e.event, Event_::ToolCall(c) if &c.call == call && c.kind == ToolKind::Display)
    })
}

/// The models an app's own preset names: its reply model and its title
/// model. None for a built-in preset, or one the host does not find (it
/// answers that itself).
fn own_preset_models(
    state: &State,
    caller: Caller<'_>,
    remote_app: Option<&str>,
    preset: &PresetId,
) -> Option<(String, Option<String>)> {
    if matches!(caller, Caller::Shell) {
        return None;
    }
    let mut agents = state.agents.lock().unwrap();
    let host_caller = agents.caller(caller, remote_app);
    let memory = &agents.memory;
    let stored = run(memory, memory.host.get_preset(&host_caller, preset)).ok()?;
    match (&stored.owner, stored.preset) {
        (Some(_), Some(parsed)) => Some((parsed.model.id, parsed.model.title_model)),
        _ => None,
    }
}

/// Check every model a `sessions.create` lets the session run on: the one
/// it names, and those of the app's own preset, title model included.
/// Built-in presets are the engine's choice and are not checked. Every
/// name against the manifest first, then whether each runs.
fn create_models(
    state: &State,
    caller: Caller<'_>,
    remote_app: Option<&str>,
    create: &mut CreateSession,
) -> Result<(), WireError> {
    // A bad project is refused before any model is chosen.
    crate::remote::project_ok(create.project.as_deref())?;
    if let Some(named) = create.model.take() {
        create.model = Some(isonomic_proto::agents::model_name(&named)?.to_string());
    }
    let own = own_preset_models(state, caller, remote_app, &create.preset);
    let own = own
        .as_ref()
        .map(|(id, title)| (id.as_str(), title.as_deref()));
    let models = session_models(create.model.as_deref(), own);
    models
        .iter()
        .try_for_each(|m| authorize_model(caller, m, false))?;
    models
        .iter()
        .try_for_each(|m| crate::models::session_model(state, caller, m))
}

/// Answer one agents call, or `None` when a subscription answered itself.
pub(crate) async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    caller: Caller<'_>,
    token: Option<Token>,
    call: Call,
) -> Option<ServerMessage> {
    let remote_app = conn.remote.as_ref().and_then(|peer| peer.app.clone());
    let remote_app = remote_app.as_deref();
    let call = match call {
        Call::SessionsCreate(mut create) => {
            match create_models(state, caller, remote_app, &mut create) {
                Ok(()) => Call::SessionsCreate(create),
                Err(error) => return Some(failure(id, error)),
            }
        }
        call => call,
    };
    match call {
        Call::SessionsSubscribe(r) => {
            let opened = {
                let mut agents = state.agents.lock().unwrap();
                let caller = agents.caller(caller, remote_app);
                let host = &agents.memory.host;
                agents
                    .memory
                    .block_on(host.subscribe(&caller, &r.session, r.from_seq))
            };
            let mut feed = match opened {
                Ok(feed) => feed,
                Err(e) => return Some(failure(id, map::error(e))),
            };
            let session = r.session.clone();
            let subscription = conn.open_subscription();
            let reply = result(id, Reply::SessionStream { subscription });
            let _ = conn.out.send(reply).await;
            let out = conn.out.clone();
            let task = tokio::spawn(async move {
                // Deltas wake the subscriber as they come, ahead of the
                // durable event that makes them final.
                while let Some(update) = feed.next_update().await {
                    let event = match update {
                        Update::Event(event) => Event::SessionEvent(Box::new(event)),
                        Update::Delta(delta) => Event::LiveDelta(delta),
                        // Lossy news the wire has no event for yet: how
                        // full the context is, a capture's progress and a
                        // running command's output. None is ever stored.
                        Update::Context(_) | Update::Capture(_) | Update::Output(_) => continue,
                    };
                    let message = ServerMessage::Event {
                        subscription,
                        event,
                    };
                    if out.send(message).await.is_err() {
                        return;
                    }
                }
                // The host ends a subscription when its session is purged.
                let event = Event::SessionEnded(SessionEnded {
                    session: r.session,
                    reason: EndReason::Purged,
                });
                let _ = out
                    .send(ServerMessage::Event {
                        subscription,
                        event,
                    })
                    .await;
            });
            let kind = crate::ending::Kind::Session(session);
            conn.track_kind(subscription, task, None, token, kind);
            None
        }
        call @ (Call::ApprovalsUserAction(_)
        | Call::QuestionsUserAction(_)
        | Call::CallsUserAction(_)) => Some(user_actions::mint_reply(state, id, call)),
        Call::SessionsUnsubscribe { subscription } => {
            Some(match conn.close_owned(subscription, token.as_ref()) {
                true => result(id, Reply::Unsubscribed {}),
                false => failure(
                    id,
                    WireError::new(ErrorCode::UnknownSubscription, "no such session stream"),
                ),
            })
        }
        call => {
            let project = crate::remote::session_project(&call);
            let mut agents = state.agents.lock().unwrap();
            let answered = user_actions::answer(&mut agents, caller, remote_app, call);
            drop(agents);
            Some(match answered {
                Ok(reply) => {
                    crate::remote::created(state, project, &reply);
                    result(id, reply)
                }
                Err(error) => failure(id, error),
            })
        }
    }
}

/// The test engine's agent host, for scripting what the engine side does:
/// the model's replies, the clock, a person approving, an app going away.
/// From [`TestEngine::agents`](crate::TestEngine::agents).
#[derive(Clone)]
pub struct FakeAgents {
    pub(crate) state: Arc<State>,
}

impl FakeAgents {
    /// Work with the host directly: its scripted model
    /// (`memory.model.text(..)`, `.calls(..)`, `.push(..)`), its store, its
    /// clients. Do not hold the host across an `.await`.
    pub fn with<T>(&self, f: impl FnOnce(&MemoryHost) -> T) -> T {
        let out = f(&self.state.agents.lock().unwrap().memory);
        // Whatever ran may have changed files: tell the shell.
        crate::files::sync(&self.state);
        out
    }

    /// The model's next reply: this text, then the end of the turn. With
    /// nothing scripted, the model answers "OK.".
    pub fn reply(&self, text: &str) {
        self.with(|memory| memory.model.text(text));
    }

    /// Move the host's clock, then run its timers, its watchdog and what
    /// they start.
    pub fn advance(&self, ms: u64) {
        self.with(|memory| memory.advance(ms));
    }

    /// A user-action token, as the window mints one when a person acts on
    /// `approval` in `session`, for the app `app` (the shell when `None`).
    /// Pass it to `Agents::decide`; the first decision spends it. For an
    /// approval that is not pending, or one `app` may not see, nothing is
    /// minted and the token returned is good for nothing.
    pub fn user_action(
        &self,
        app: Option<&str>,
        session: &SessionId,
        approval: &ApprovalId,
    ) -> UserActionToken {
        let mut agents = self.state.agents.lock().unwrap();
        let minted = agents.mint(app, session, approval);
        UserActionToken::new(minted.unwrap_or_else(|_| user_actions::VOID.to_string()))
    }

    /// The app goes away: its open client tool calls wait for it, and its
    /// sessions say `awaiting_client`.
    pub fn disconnect(&self, app: &str) {
        let mut agents = self.state.agents.lock().unwrap();
        agents.app(app);
        agents.memory.disconnect(app);
    }

    /// The app comes back.
    pub fn reconnect(&self, app: &str) {
        let mut agents = self.state.agents.lock().unwrap();
        agents.app(app);
        agents.memory.reconnect(app);
    }

    /// A session's events as the host stored them.
    pub fn log(&self, session: &SessionId) -> Vec<SessionEvent> {
        self.with(|memory| memory.log(session))
    }
}

#[cfg(test)]
mod tests {
    use isonomic_proto::agents::PurgeSessions;

    use super::*;

    /// `proto::auth` stops a nameless purge first; if one ever got past
    /// it, the dispatch here refuses it too, before the host sees it, and
    /// nothing is purged.
    #[test]
    fn a_purge_naming_no_app_is_refused_past_auth() {
        let skills = Arc::new(harness_skills::MemorySkills::new());
        let mut state = AgentsState::with_skills(skills);
        let app = state.app("com.isonomic.chat");
        let memory = &state.memory;
        run(
            memory,
            memory
                .host
                .create_session(&app, &"chat".into(), Default::default()),
        )
        .unwrap();
        let nameless = || Call::SessionsPurge(PurgeSessions { app: None });
        for caller in [HostCaller::shell(), app.clone()] {
            let error = answer(memory, &caller, nameless()).unwrap_err();
            assert_eq!(error.code, ErrorCode::BadRequest);
        }
        let left = run(memory, memory.host.list_sessions(&app, Default::default())).unwrap();
        assert_eq!(left.items.len(), 1, "nothing was purged");
    }
}
