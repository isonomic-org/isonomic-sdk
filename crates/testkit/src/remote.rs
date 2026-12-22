// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `models.usage`, `models.remote` and `models.remote_state` in the
//! in-memory engine, and what tests script around them.
//!
//! Usage is counted from what a fake remote model's stream reports: each
//! chunk with `usage` counts one reply to the caller's app, the request's
//! `project` and the model. Local models count nothing. Turning remote
//! models off refuses new remote streams with `remote_disabled` and ends
//! the running ones with their last chunk, `stop: cancelled`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use isonomic_proto::agents::SessionId;
use isonomic_proto::auth::Caller;
use isonomic_proto::models::Usage;
use isonomic_proto::usage::{check_project, ModelUsage};
use isonomic_proto::{Call, ErrorCode, Reply, WireError};

use crate::{FakeAgents, FakeModels, State};

/// App, project, model.
type Key = (Option<String>, Option<String>, String);

/// What the test engine keeps about remote models beside the models
/// themselves. Never lock anything else while this is held.
#[derive(Default)]
pub(crate) struct Remote {
    usage: BTreeMap<Key, ModelUsage>,
    /// The project each session was created with.
    projects: BTreeMap<SessionId, String>,
    /// The key each provider was last given, for `provider_key`.
    pub(crate) keys: HashMap<String, String>,
    /// Providers scripted to fail, with the words to say.
    pub(crate) faults: HashMap<String, String>,
}

impl Remote {
    fn add(&mut self, row: ModelUsage) {
        let key = (row.app.clone(), row.project.clone(), row.model.clone());
        let kept = self.usage.entry(key).or_insert_with(|| ModelUsage {
            app: row.app.clone(),
            project: row.project.clone(),
            model: row.model.clone(),
            ..ModelUsage::default()
        });
        kept.replies += row.replies;
        kept.input_tokens += row.input_tokens;
        kept.output_tokens += row.output_tokens;
        kept.reasoning_tokens += row.reasoning_tokens;
        kept.cached_input_tokens += row.cached_input_tokens;
    }
}

fn app_of(caller: Caller<'_>) -> Option<String> {
    match caller {
        // A device never streams a model itself (`models.stream` is not on
        // its allow-list), so nothing of its is counted here.
        Caller::Shell | Caller::Remote { .. } => None,
        Caller::App { id, .. } => Some(id.to_string()),
    }
}

/// Counts one remote stream's replies to its app, project and model.
pub(crate) struct Meter {
    state: Arc<State>,
    row: ModelUsage,
}

impl Meter {
    pub(crate) fn new(
        state: &Arc<State>,
        caller: Caller<'_>,
        project: Option<String>,
        model: &str,
    ) -> Self {
        let row = ModelUsage {
            app: app_of(caller),
            project,
            model: model.to_string(),
            ..ModelUsage::default()
        };
        Self {
            state: Arc::clone(state),
            row,
        }
    }

    /// One reply's usage, as a chunk reported it.
    pub(crate) fn count(&self, usage: &Usage) {
        let reasoning = usage.reasoning_tokens.unwrap_or(0);
        self.state.remote.lock().unwrap().add(ModelUsage {
            replies: 1,
            input_tokens: usage.input_tokens.into(),
            output_tokens: usage.output_tokens.into(),
            reasoning_tokens: reasoning.into(),
            ..self.row.clone()
        });
    }
}

/// Refuse a `project` that is not short plain text.
pub(crate) fn project_ok(project: Option<&str>) -> Result<(), WireError> {
    project.map_or(Ok(()), check_project)
}

/// The project of a `sessions.create` that names one.
pub(crate) fn session_project(call: &Call) -> Option<String> {
    match call {
        Call::SessionsCreate(create) => create.project.clone(),
        _ => None,
    }
}

/// Keep the project of a session that was created.
pub(crate) fn created(state: &State, project: Option<String>, reply: &Reply) {
    if let (Some(project), Reply::SessionCreated { session }) = (project, reply) {
        let mut remote = state.remote.lock().unwrap();
        remote.projects.insert(session.clone(), project);
    }
}

/// The person's switch, as `models.remote` sets it: off ends every remote
/// stream that is running.
pub(crate) fn switch(state: &State, on: bool) {
    let was = {
        let mut models = state.models.lock().unwrap();
        models.remote_chosen = true;
        std::mem::replace(&mut models.remote_enabled, on)
    };
    if was != on {
        // Told to the shell's status subscriptions; the account follows.
        let _ = state.remote_changes.send(on);
    }
    if !on {
        crate::ending::end_remote(state);
    }
}

/// Answer `models.usage`, `models.remote` or `models.remote_state`. The
/// token check has already kept apps out.
pub(crate) fn answer(state: &State, call: Call) -> Result<Reply, WireError> {
    match call {
        Call::ModelsUsage(get) => {
            let remote = state.remote.lock().unwrap();
            let rows = remote.usage.values();
            let wanted = |row: &&ModelUsage| get.app.is_none() || row.app == get.app;
            Ok(Reply::Usage(rows.filter(wanted).cloned().collect()))
        }
        Call::ModelsRemote(set) => {
            switch(state, set.on);
            Ok(Reply::Done {})
        }
        Call::ModelsRemoteState(_) => Ok(Reply::RemoteState {
            on: state.models.lock().unwrap().remote_enabled,
        }),
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("the testkit has no method {}", other.method()),
        )),
    }
}

/// Remote usage, the switch and provider faults.
impl FakeModels {
    /// The person's switch for remote models, as `models.remote` sets it.
    /// Off at first; connecting a provider turns it on unless it was set
    /// before. Turning it off ends every running remote stream with
    /// `stop: cancelled`.
    pub fn set_remote_enabled(&self, enabled: bool) {
        switch(&self.state, enabled);
    }

    /// Whether remote models are on.
    pub fn remote_enabled(&self) -> bool {
        self.state.models.lock().unwrap().remote_enabled
    }

    /// Add to what `models.usage` reports, as if replies had been counted:
    /// the row's numbers are added to the row with the same app, project
    /// and model.
    pub fn add_usage(&self, row: ModelUsage) {
        self.state.remote.lock().unwrap().add(row);
    }

    /// From now on the provider cannot be reached: `models.provider_test`
    /// answers it `failed` with these words, and a `models.provider_edit`
    /// that changes its URL or key is refused with them.
    pub fn fail_provider(&self, id: &str, words: &str) {
        let mut remote = self.state.remote.lock().unwrap();
        remote.faults.insert(id.to_string(), words.to_string());
    }

    /// The provider can be reached again.
    pub fn recover_provider(&self, id: &str) {
        self.state.remote.lock().unwrap().faults.remove(id);
    }

    /// The key the provider was last given, to check that it arrived. The
    /// test engine keeps it for this alone.
    pub fn provider_key(&self, id: &str) -> Option<String> {
        self.state.remote.lock().unwrap().keys.get(id).cloned()
    }
}

impl FakeAgents {
    /// The `project` a session was created with, if it named one.
    pub fn project(&self, session: &SessionId) -> Option<String> {
        let remote = self.state.remote.lock().unwrap();
        remote.projects.get(session).cloned()
    }
}
