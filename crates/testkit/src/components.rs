// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The components text an app passes on `sessions.create`. The pinned host
//! takes none yet, so the test engine checks it, keeps it beside the host
//! for each session whose model the engine would give it to, and lets a
//! fork inherit it, as the engine does through the session's log.

use std::collections::HashMap;

use harness_host::{Caller as HostCaller, MemoryHost};
use isonomic_proto::agents::components::{check, check_sections, offered};
use isonomic_proto::agents::schema::Event as Event_;
use isonomic_proto::agents::{CreateSession, SessionId};
use isonomic_proto::{Call, Reply, WireError};

use crate::agents::{self, AgentsState, FakeAgents};

/// Each session's components text.
pub(crate) type Texts = HashMap<SessionId, String>;

/// Answer a `sessions.create` or `sessions.fork`, and keep the text.
pub(crate) fn answer(
    agents: &mut AgentsState,
    host: &HostCaller,
    call: Call,
) -> Result<Reply, WireError> {
    match call {
        Call::SessionsCreate(create) => created(agents, host, create),
        Call::SessionsFork(fork) => {
            let parent = agents.components.get(&fork.session).cloned();
            let reply = agents::answer(&agents.memory, host, Call::SessionsFork(fork))?;
            if let (Reply::SessionCreated { session }, Some(text)) = (&reply, parent) {
                agents.components.insert(session.clone(), text);
            }
            Ok(reply)
        }
        call => agents::answer(&agents.memory, host, call),
    }
}

fn created(
    agents: &mut AgentsState,
    host: &HostCaller,
    mut create: CreateSession,
) -> Result<Reply, WireError> {
    let text = create.components.take();
    if let Some(text) = &text {
        check(text)?;
    }
    let reply = agents::answer(&agents.memory, host, Call::SessionsCreate(create))?;
    if let (Reply::SessionCreated { session }, Some(text)) = (&reply, text) {
        if display_capable(&agents.memory, host, session) {
            agents.components.insert(session.clone(), text);
        }
    }
    Ok(reply)
}

/// Whether the session's model, on its profile, is offered display tools:
/// the model it was created on, or else its preset's.
fn display_capable(memory: &MemoryHost, host: &HostCaller, session: &SessionId) -> bool {
    let log = memory.log(session);
    let Some(Event_::SessionStart(start)) = log.first().map(|e| &e.event) else {
        return false;
    };
    let model = match &start.model {
        Some(model) => model.clone(),
        None => memory
            .block_on(memory.host.get_preset(host, &start.preset.id))
            .ok()
            .and_then(|stored| stored.preset)
            .map(|preset| preset.model.id)
            .unwrap_or_default(),
    };
    offered(Some(""), start.profile.as_ref(), &model).is_some()
}

impl FakeAgents {
    /// The components text the session's model is given, as the engine adds
    /// it to the system text: what `sessions.create` passed, where the
    /// session's model and profile are offered display tools, or what the
    /// session it was forked from had.
    pub fn components(&self, session: &SessionId) -> Option<String> {
        let agents = self.state.agents.lock().unwrap();
        agents.components.get(session).cloned()
    }
}

/// Refuse a preset whose `[[prompt]]` sections use an id the engine
/// writes itself (`components::check_sections`). Indexes count the
/// `[[prompt]]` tables as written, so the persona's section is left out. A
/// preset that does not parse is the host's to refuse.
pub(crate) fn reserved_sections(text: &str) -> Result<(), WireError> {
    let Some(preset) = harness_preset::parse(text).preset else {
        return Ok(());
    };
    let ids = preset.prompt.iter().map(|s| s.id.as_str());
    check_sections(ids.filter(|id| *id != "persona"))
}
