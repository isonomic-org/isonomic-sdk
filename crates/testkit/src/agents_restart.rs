// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Starting the test engine's agent host afresh with one setting changed,
//! and the per-app switch for `skill_save`, which every fresh host is
//! given again.

use isonomic_proto::agents::schema::Profile;
use isonomic_proto::agents::AppId;

use crate::agents::{AgentsState, FakeAgents};
use harness_host::HostConfig;

impl AgentsState {
    /// Whether `app`'s sessions are offered `skill_save`: only when its
    /// manifest has `agents.skills.save`. Kept across restarts. The host
    /// lets an app save until told otherwise, so an app a test drives
    /// through [`FakeAgents`] without granting it is still offered
    /// `skill_save`; the skill store refuses its proposal.
    pub(crate) fn allow_skill_save(&mut self, app: &str, allowed: bool) {
        self.skill_save.insert(app.to_string(), allowed);
        let scopes = &self.memory.scopes;
        scopes.allow_skill_save(&AppId::from(app), allowed);
    }
}

impl FakeAgents {
    /// Run the host under this hardware profile (`standard` by default),
    /// which decides, among other things, whether display tools are offered.
    /// It starts a fresh host: call it before any session is created.
    pub fn set_profile(&self, profile: Option<Profile>) {
        self.restart(|cfg| cfg.profile = profile);
    }

    /// Let each app spend at most this many tokens across all its sessions
    /// (no limit by default); a turn past it stops on the budget until the
    /// shell purges the app. It starts a fresh host: call it before any
    /// session is created.
    pub fn set_app_token_limit(&self, tokens: Option<u64>) {
        self.restart(|cfg| cfg.app_limits.tokens = tokens);
    }

    /// A fresh host with one setting changed and the others kept.
    fn restart(&self, change: impl FnOnce(&mut HostConfig)) {
        let mut agents = self.state.agents.lock().unwrap();
        let mut cfg = agents.cfg.clone();
        change(&mut cfg);
        // The linked folders stay; the fresh host holds no grants: give it
        // back what was granted.
        let (files, skills) = (agents.files.clone(), agents.skills.clone());
        let saves = std::mem::take(&mut agents.skill_save);
        *agents = AgentsState::over(cfg, files, skills);
        for (app, allowed) in saves {
            agents.allow_skill_save(&app, allowed);
        }
        let permissions = self.state.permissions.lock().unwrap();
        permissions.reissue(&agents.memory.grants);
    }
}
