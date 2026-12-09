// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `skills` interface of the in-memory engine, over the store the
//! agent host offers skills from ([`crate::skills_store`]): what the
//! window approves here is what a session is offered, and a skill a
//! session saves with `skill_save` shows in the window's list, proposed.
//!
//! `skills.put` is held to the rules of `skill_save`: the harness's own
//! check of the name, the description and the text, and its own writer of
//! the `SKILL.md`.

use std::sync::Arc;

use harness_skills::save::Draft;
use harness_skills::{errors, Root, StoreError};
use isonomic_proto::agents::schema::Value;
use isonomic_proto::agents::AppId;
use isonomic_proto::skills::{PutSkill, Skill, SkillDetail, SkillRoot};
use isonomic_proto::{Call, ErrorCode, Reply, WireError};

use crate::skills_store::{store_root, Store};
use crate::State;

fn error(code: ErrorCode, message: impl Into<String>) -> WireError {
    WireError::new(code, message)
}

fn not_found() -> WireError {
    error(ErrorCode::NotFound, "no such skill")
}

fn no_personal() -> WireError {
    error(ErrorCode::NotFound, "no such personal skill")
}

/// A store refusal as the wire says it.
fn refusal(e: StoreError) -> WireError {
    let code = match e.code {
        errors::EXISTS => ErrorCode::SkillExists,
        errors::INVALID => ErrorCode::InvalidSkill,
        errors::NOT_FOUND | errors::NO_FILE => ErrorCode::NotFound,
        _ => ErrorCode::Unsupported,
    };
    error(code, e.message)
}

/// The root a call names. One this build does not know names no skill.
fn root_of(root: Option<SkillRoot>) -> Result<Option<Root>, WireError> {
    match root {
        None => Ok(None),
        Some(root) => store_root(root).map(Some).ok_or_else(not_found),
    }
}

/// What is enabled for `app`, as its sessions are offered it.
fn enabled(store: &Store, app: &AppId) -> Vec<Skill> {
    let stored = store.enabled_for(app);
    let mut inner = store.lock();
    let wire = |s: &harness_skills::StoredSkill| {
        let kept = inner.find(&s.at.folder, Some(s.at.root))?;
        Some(kept.wire(false))
    };
    stored.iter().filter_map(wire).collect()
}

fn get(store: &Store, app: Option<&str>, name: &str, root: Option<Root>) -> Option<SkillDetail> {
    let whole = app.is_none();
    if let Some(app) = app {
        // An app reaches only what is enabled for it: the winner of the
        // name, or the one in the root it names.
        let stored = store.enabled_for(&AppId::from(app));
        let wanted = |s: &&harness_skills::StoredSkill| {
            s.at.folder == name && root.is_none_or(|r| s.at.root == r)
        };
        let found = stored.iter().rfind(wanted)?;
        return Some(store.lock().find(name, Some(found.at.root))?.detail(whole));
    }
    Some(store.lock().find(name, root)?.detail(whole))
}

/// Spend the person's token for `app` (the shell when `None`).
fn spend(
    store: &Store,
    app: Option<&str>,
    token: Option<String>,
    what: &str,
) -> Result<(), WireError> {
    let key = (app.map(str::to_string), token.unwrap_or_default());
    match store.lock().actions.remove(&key) {
        true => Ok(()),
        false => Err(error(
            ErrorCode::MissingUserAction,
            format!("{what} a skill needs a user action."),
        )),
    }
}

fn put(store: &Store, app: Option<&str>, put: PutSkill) -> Result<SkillDetail, WireError> {
    if app.is_some() {
        spend(store, app, put.user_action, "Proposing")?;
    }
    let input = Value::object([
        ("name", Value::from(put.name.as_str())),
        ("description", Value::from(put.description.as_str())),
        ("text", Value::from(put.text.as_str())),
    ]);
    let draft = Draft::read(&input).map_err(|(_, why)| error(ErrorCode::InvalidSkill, why))?;
    let app = app.map(AppId::from);
    let kept = store.propose_as(app.as_ref(), &draft.name, &draft.document(), 0);
    let mut kept = kept.map_err(refusal)?;
    // An app is not told who proposed a skill, its own included.
    if app.is_some() {
        kept.skill.proposed_by = None;
    }
    Ok(kept)
}

fn approve(store: &Store, name: &str) -> Result<SkillDetail, WireError> {
    {
        let mut inner = store.lock();
        let found = inner.find(name, Some(Root::Personal));
        let found = found.ok_or_else(no_personal)?;
        // Approved already, it stays as the person left it, on or off.
        if !found.proposed() {
            return Ok(found.detail(true));
        }
        // Approved, it would win over a skill that took its name since.
        if inner
            .kept
            .iter()
            .any(|k| k.name == name && k.root != Root::Personal)
        {
            let message = format!("A skill named {name} already exists.");
            return Err(error(ErrorCode::SkillExists, message));
        }
    }
    store.approve(name).ok_or_else(no_personal)
}

/// Answer one `skills.*` call. `proto::auth` has already kept out apps
/// without `agents.skills`, kept every app out of approve, enable, pin and
/// remove and out of other apps' lists, and kept `skills.put` to apps
/// whose manifests allow it.
pub(crate) fn answer(state: &State, app: Option<&str>, call: Call) -> Result<Reply, WireError> {
    let store = &*state.skills;
    let detail = |found: Option<SkillDetail>| {
        let found = found.ok_or_else(not_found)?;
        Ok(Reply::Skill(Box::new(found)))
    };
    match call {
        Call::SkillsList(list) => {
            let named = list.app.or(app.map(AppId::from));
            Ok(Reply::Skills(match named {
                Some(app) => enabled(store, &app),
                None => store.lock().kept.iter().map(|k| k.wire(true)).collect(),
            }))
        }
        Call::SkillsGet(r) => detail(get(store, app, &r.name, root_of(r.root)?)),
        Call::SkillsPut(r) => put(store, app, r).map(|kept| Reply::Skill(Box::new(kept))),
        Call::SkillsApprove(r) => {
            spend(store, None, r.user_action, "Approving")?;
            approve(store, &r.name).map(|kept| Reply::Skill(Box::new(kept)))
        }
        Call::SkillsEnable(r) => {
            let root = root_of(r.root)?;
            let proposed = store.lock().find(&r.name, root).map(|k| k.proposed());
            if proposed.ok_or_else(not_found)? {
                let message = "a proposed skill is approved, not switched on";
                return Err(error(ErrorCode::BadRequest, message));
            }
            detail(store.switch(&r.name, root, r.on))
        }
        Call::SkillsPin(r) => detail(store.pin(&r.name, root_of(r.root)?, r.pinned)),
        Call::SkillsRemove(r) => match store.remove(&r.name) {
            true => Ok(Reply::Done {}),
            false => Err(no_personal()),
        },
        other => Err(error(
            ErrorCode::UnknownMethod,
            format!("the testkit has no method {}", other.method()),
        )),
    }
}

/// Scripting handle for the test engine's skills. Cheap to clone.
#[derive(Clone)]
pub struct FakeSkills {
    pub(crate) state: Arc<State>,
}

impl FakeSkills {
    /// Keep a skill as an install would: `document` is its `SKILL.md`. A
    /// bundled or app skill is on; a personal one is proposed, as if
    /// imported. An app skill belongs to `owner`. Adding a skill again
    /// replaces it and its files. Nothing is checked: a document that
    /// breaks the format is kept, and offered to no session.
    pub fn add(&self, root: SkillRoot, owner: Option<&str>, name: &str, document: &str) {
        let root = store_root(root).expect("a root this build knows");
        self.state.skills.put(root, owner, name, document);
    }

    /// Put a file beside a skill's `SKILL.md`, at any path. Only paths
    /// under `references/` and `assets/` are listed and shown.
    pub fn add_file(&self, root: SkillRoot, name: &str, path: &str, text: &str) {
        let root = store_root(root).expect("a root this build knows");
        self.state.skills.put_file(root, name, path, text);
    }

    /// A user-action token, as the window mints one when the person acts:
    /// for `app`'s next `skills.put`, or with `None` for the shell's next
    /// `skills.approve`. It is spent by the first call that carries it.
    pub fn user_action(&self, app: Option<&str>) -> String {
        let mut inner = self.state.skills.lock();
        inner.next_action += 1;
        let token = format!("ua:skills:{}:{}", app.unwrap_or("shell"), inner.next_action);
        inner
            .actions
            .insert((app.map(str::to_string), token.clone()));
        token
    }

    /// Every kept skill as the window's list shows it, by root and name.
    pub fn kept(&self) -> Vec<Skill> {
        let inner = self.state.skills.lock();
        inner.kept.iter().map(|k| k.wire(true)).collect()
    }
}
