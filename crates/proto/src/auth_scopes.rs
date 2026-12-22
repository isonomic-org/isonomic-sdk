// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory scope and skill checks of [`crate::auth`].

use super::{denied, Caller};
use crate::manifest::{Capabilities, Manifest, MemoryAccess};
use crate::memory::{Scope, ScopeKind};
use crate::{agents, Call, WireError};

/// An app scope that does not say whose.
pub(super) fn names_no_app(scope: &Scope) -> bool {
    scope.kind == ScopeKind::App && scope.app.is_none()
}

/// The scope a memory call names, if it names one.
pub(super) fn named_scope(call: &Call) -> Option<&Scope> {
    match call {
        Call::MemoryList(list) => list.scope.as_ref(),
        Call::MemoryAdd(add) => Some(&add.scope),
        Call::MemoryReset(reset) => Some(&reset.scope),
        Call::MemorySubscribe(subscribe) => subscribe.scope.as_ref(),
        Call::MemoryExport(export) => export.scope.as_ref(),
        _ => None,
    }
}

pub(super) fn skills_of(capabilities: &Capabilities) -> Option<&crate::manifest::SkillsAccess> {
    capabilities.agents.as_ref()?.skills.as_ref()
}

/// May this app's sessions be offered skills, and may the app read the
/// skills enabled for it? Only when its manifest has `agents.skills`. The
/// engine's skill store asks for every app it answers for: to an app
/// without it, no skill is enabled and none can be proposed.
pub fn authorize_skills(manifest: &Manifest) -> Result<(), WireError> {
    match skills_of(&manifest.capabilities) {
        Some(_) => Ok(()),
        None => Err(denied(&manifest.id, "use skills")),
    }
}

/// May a session of this app be offered the `skill_save` tool, and may
/// the app call `skills.put`? Only when its manifest has `agents.skills`
/// with `save`. The engine asks before it offers the tool to a session,
/// whatever the session's preset says.
pub fn authorize_skill_save(manifest: &Manifest) -> Result<(), WireError> {
    match skills_of(&manifest.capabilities) {
        Some(access) if access.save => Ok(()),
        _ => Err(denied(&manifest.id, "save skills")),
    }
}

pub(super) fn app_scope(app: &str, memory: &MemoryAccess, scope: &Scope) -> Result<(), WireError> {
    match &scope.kind {
        ScopeKind::User if memory.user => Ok(()),
        ScopeKind::User => Err(denied(app, "reach the person's memory")),
        ScopeKind::App => match &scope.app {
            Some(other) if other.as_str() != app => Err(denied(
                app,
                format_args!("reach the memory of {}", other.as_str()),
            )),
            _ => Ok(()),
        },
        ScopeKind::Agent | ScopeKind::Other(_) => Err(denied(app, "reach agent memory")),
    }
}

/// Whether `caller` reaches a memory stored in `stored`, whose app scope
/// always names its app. The engine asks before it answers any call that
/// names a memory by id (`get`, `edit`, `forget`, `resolve`) and before it
/// lists or streams one; a memory it does not reach answers `not_found`.
/// The shell reaches every memory; an app its own scope, and the person's
/// when its manifest asks for it; another device none.
pub fn memory_reaches(caller: Caller<'_>, stored: &Scope) -> bool {
    let (id, capabilities) = match caller {
        Caller::Shell => return true,
        Caller::Remote { .. } => return false,
        Caller::App { id, capabilities } => (id, capabilities),
    };
    let Some(memory) = &capabilities.memory else {
        return false;
    };
    match &stored.kind {
        ScopeKind::User => memory.user,
        ScopeKind::App => stored.app.as_ref().is_some_and(|app| app.as_str() == id),
        _ => false,
    }
}

/// The scope a call means by `named`, as the engine stores it: an app's
/// own app scope names the app. `None` stays `None` (every scope the
/// caller reaches).
pub fn memory_scope(caller: Caller<'_>, named: Option<&Scope>) -> Option<Scope> {
    let mut scope = named?.clone();
    if let Caller::App { id, .. } = caller {
        if scope.kind == ScopeKind::App && scope.app.is_none() {
            scope.app = Some(agents::AppId::new(id));
        }
    }
    Some(scope)
}
