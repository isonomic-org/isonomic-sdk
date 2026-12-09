// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which apps have a connection open, so the agent host hears when an app
//! goes with its connection and when it comes back on a new one.

use std::collections::{HashMap, HashSet};

use crate::State;

/// Open connections per app, and the apps the host was told went.
#[derive(Default)]
pub(crate) struct Presence {
    open: HashMap<String, usize>,
    away: HashSet<String>,
}

/// `app` called for the first time on a connection. If its last connection
/// had dropped, the host hears it is back.
pub(crate) fn arrived(state: &State, app: &str) {
    let mut presence = state.presence.lock().unwrap();
    *presence.open.entry(app.to_string()).or_default() += 1;
    if presence.away.remove(app) {
        came_back(state, app);
    }
}

/// A connection the `apps` had called on dropped. An app with no other
/// connection open is gone: its open client tool calls wait for it and
/// its sessions say `awaiting_client`, as with `FakeAgents::disconnect`.
pub(crate) fn left(state: &State, apps: HashSet<String>) {
    let mut presence = state.presence.lock().unwrap();
    for app in apps {
        let Some(open) = presence.open.get_mut(&app) else {
            continue;
        };
        *open -= 1;
        if *open > 0 {
            continue;
        }
        presence.open.remove(&app);
        if went(state, &app) {
            presence.away.insert(app);
        }
    }
}

/// The host hears an app went, if it ever met the app; `false` if not.
fn went(state: &State, app: &str) -> bool {
    let agents = state.agents.lock().unwrap();
    if !agents.known.contains(app) {
        return false;
    }
    agents.memory.disconnect(app);
    true
}

/// The host hears an app that went is back.
fn came_back(state: &State, app: &str) {
    let mut agents = state.agents.lock().unwrap();
    agents.app(app);
    agents.memory.reconnect(app);
}
