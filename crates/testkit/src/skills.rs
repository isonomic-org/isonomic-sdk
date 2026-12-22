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
use isonomic_proto::agents::schema::skills::name_problems;
use isonomic_proto::agents::schema::Value;
use isonomic_proto::agents::{AppId, UserActionToken};
use isonomic_proto::skills::{
    MintSkillAction, PutSkill, Skill, SkillAction, SkillDetail, SkillRoot,
};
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

/// Whether the call carries the person's token for this decider (the
/// shell when `None`), this action and this skill.
fn acted(
    store: &Store,
    app: Option<&str>,
    token: &Option<UserActionToken>,
    action: SkillAction,
    skill: &str,
) -> Result<(), WireError> {
    let good = (store.lock().actions).good(
        token.as_ref().map(UserActionToken::as_str),
        app,
        action,
        skill,
    );
    let what = match action {
        SkillAction::Approve => "Approving",
        _ => "Proposing",
    };
    match good {
        true => Ok(()),
        false => Err(error(
            ErrorCode::MissingUserAction,
            format!("{what} a skill needs a user action."),
        )),
    }
}

/// `skills.user_action`: mint the person's token, only for something the
/// decider can act on.
fn mint(store: &Store, r: MintSkillAction) -> Result<UserActionToken, WireError> {
    let mut inner = store.lock();
    let app = r.app.as_ref().map(AppId::as_str);
    let bad = |why: &str| Err(error(ErrorCode::BadRequest, why));
    match (r.action, app) {
        (SkillAction::Approve, None) => {
            let found = inner.find(&r.skill, Some(Root::Personal));
            if !found.is_some_and(|k| k.proposed()) {
                return Err(error(ErrorCode::NotFound, "no such proposed skill"));
            }
        }
        (SkillAction::Put, Some(app)) => {
            if !inner.saves(app) {
                let message = "no such app that may propose a skill";
                return Err(error(ErrorCode::NotFound, message));
            }
            if !name_problems(&r.skill).is_empty() || Root::parse(&r.skill).is_some() {
                let message = "the name is not a skill's name";
                return Err(error(ErrorCode::InvalidSkill, message));
            }
            if inner.kept.iter().any(|k| k.name == r.skill) {
                let message = format!("A skill named {} already exists.", r.skill);
                return Err(error(ErrorCode::SkillExists, message));
            }
        }
        (SkillAction::Approve, Some(_)) => return bad("only the shell approves a skill"),
        (SkillAction::Put, None) => return bad("the shell's own put needs no token"),
        _ => return bad("no such action"),
    }
    Ok(UserActionToken::new(
        inner.actions.mint(app, r.action, &r.skill),
    ))
}

fn put(store: &Store, app: Option<&str>, put: PutSkill) -> Result<SkillDetail, WireError> {
    if app.is_some() {
        acted(store, app, &put.user_action, SkillAction::Put, &put.name)?;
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
/// without `agents.skills`, kept every app out of approve, enable, pin,
/// remove and the token mint and out of other apps' lists, and kept `skills.put` to apps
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
            acted(store, None, &r.user_action, SkillAction::Approve, &r.name)?;
            approve(store, &r.name).map(|kept| Reply::Skill(Box::new(kept)))
        }
        Call::SkillsUserAction(r) => mint(store, r).map(|token| Reply::UserAction { token }),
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

    /// A user-action token, as the window mints one with
    /// `skills.user_action` when the person acts: for `app`'s put of
    /// `skill`, or with `None` for the shell's approval of it. It is good
    /// for that call alone, and void once the skill is put, approved or
    /// removed. Where the engine would mint none (an app that may not
    /// propose, a name already kept, no such proposal), the token
    /// returned is good for nothing.
    pub fn user_action(&self, app: Option<&str>, skill: &str) -> UserActionToken {
        let action = match app {
            Some(_) => SkillAction::Put,
            None => SkillAction::Approve,
        };
        let mint = MintSkillAction {
            skill: skill.to_string(),
            action,
            app: app.map(AppId::from),
        };
        crate::skills::mint(&self.state.skills, mint)
            .unwrap_or_else(|_| UserActionToken::new(crate::user_actions::VOID))
    }

    /// Every kept skill as the window's list shows it, by root and name.
    pub fn kept(&self) -> Vec<Skill> {
        let inner = self.state.skills.lock();
        inner.kept.iter().map(|k| k.wire(true)).collect()
    }
}

/// At a grant: which skills the app may use and save, for the store and
/// the host. The host offers `skill_save` only to sessions of an app that
/// may save; one already open keeps the tool but is refused at the call.
pub(crate) fn on_grant(state: &State, app: &str, manifest: &isonomic_proto::Manifest) {
    let asked = manifest.capabilities.agents.as_ref();
    let skills = asked.and_then(|a| a.skills.as_ref()).map(|s| s.save);
    state.skills.allow(&manifest.id, skills);
    let save = skills == Some(true);
    state.agents.lock().unwrap().allow_skill_save(app, save);
}

impl crate::TestEngine {
    /// The skills the engine keeps: add bundled, app and personal skills,
    /// and mint the person's user-action tokens.
    pub fn skills(&self) -> FakeSkills {
        FakeSkills {
            state: Arc::clone(&self.state),
        }
    }
}
