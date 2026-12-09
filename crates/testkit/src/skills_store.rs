// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's skill store. What sessions are offered comes from
//! harness-skills' own in-memory store, so the store's rules are the
//! harness's: a personal skill is off until approved, another app's skills
//! do not exist, a name any kept skill has is taken. Beside it sits a
//! record of every kept skill, which is what the window's list reads (the
//! harness store answers only for enabled skills) and what a removal
//! rebuilds the harness store from.
//!
//! The store answers for an app only when its approved manifest has
//! `agents.skills`: to any other app no skill is enabled. A session
//! proposes only when the manifest also has `save`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use harness_skills::store::contract::wait;
use harness_skills::store::{file_ok, StoreResult};
use harness_skills::{
    errors, header, MemorySkills, Root, SkillAt, SkillStore, StoreError, StoredSkill,
};
use isonomic_proto::agents::schema::future::BoxFuture;
use isonomic_proto::agents::schema::Millis;
use isonomic_proto::agents::AppId;
use isonomic_proto::skills::{Skill, SkillDetail, SkillRoot, SkillState};
use tokio::sync::broadcast;

/// One kept skill, in any state.
#[derive(Clone)]
pub(crate) struct Kept {
    pub(crate) root: Root,
    pub(crate) name: String,
    owner: Option<String>,
    document: String,
    files: BTreeMap<String, String>,
    on: bool,
    pub(crate) approved: bool,
    pinned: bool,
    last_used: Option<Millis>,
    proposed_by: Option<String>,
}

impl Kept {
    pub(crate) fn proposed(&self) -> bool {
        self.root == Root::Personal && !self.approved
    }

    fn at(&self) -> SkillAt {
        SkillAt {
            root: self.root,
            folder: self.name.clone(),
        }
    }

    /// The harness store's own content hash, for skills it does not hand
    /// over (off or proposed): the same bytes in the same order.
    fn hash(&self) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |text: &str| {
            for b in text.bytes().chain([0xff]) {
                h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        eat(&self.document);
        for (name, text) in &self.files {
            eat(name);
            eat(text);
        }
        format!("{h:016x}")
    }

    /// The skill on the wire. `whole` is the shell's view, which says who
    /// proposed it.
    pub(crate) fn wire(&self, whole: bool) -> Skill {
        let state = match (self.proposed(), self.on) {
            (true, _) => SkillState::Proposed,
            (false, true) => SkillState::On,
            (false, false) => SkillState::Off,
        };
        let described = header::read(&self.document)
            .ok()
            .and_then(|d| d.header.description);
        Skill {
            name: self.name.clone(),
            root: wire_root(self.root),
            state,
            description: described.unwrap_or_default(),
            hash: self.hash(),
            pinned: self.pinned,
            last_used: self.last_used,
            owner: self.owner.as_deref().map(AppId::from),
            proposed_by: (self.proposed_by.as_deref().filter(|_| whole)).map(AppId::from),
        }
    }

    pub(crate) fn detail(&self, whole: bool) -> SkillDetail {
        SkillDetail {
            skill: self.wire(whole),
            document: self.document.clone(),
            files: (self.files.keys().filter(|f| file_ok(f)).cloned()).collect(),
        }
    }
}

pub(crate) fn wire_root(root: Root) -> SkillRoot {
    match root {
        Root::Bundled => SkillRoot::Bundled,
        Root::App => SkillRoot::App,
        Root::Personal => SkillRoot::Personal,
    }
}

pub(crate) fn store_root(root: SkillRoot) -> Option<Root> {
    match root {
        SkillRoot::Bundled => Some(Root::Bundled),
        SkillRoot::App => Some(Root::App),
        SkillRoot::Personal => Some(Root::Personal),
        _ => None,
    }
}

pub(crate) struct Inner {
    memory: MemorySkills,
    pub(crate) kept: Vec<Kept>,
    /// The apps whose manifests have `agents.skills`.
    /// and whether with `save`.
    pub(crate) allowed: HashMap<String, bool>,
    /// Answer for every app: for the harness's contract suite.
    open: bool,
    /// The person's user-action tokens.
    pub(crate) actions: crate::skills_actions::Actions,
}

impl Inner {
    fn allows(&self, app: &AppId) -> bool {
        self.open || self.allowed.contains_key(app.as_str())
    }

    /// Whether `app` may propose: its manifest has `agents.skills.save`.
    pub(crate) fn saves(&self, app: &str) -> bool {
        self.open || self.allowed.get(app) == Some(&true)
    }

    /// The kept skill of a name: the one in `root`, or the one that wins.
    pub(crate) fn find(&mut self, name: &str, root: Option<Root>) -> Option<&mut Kept> {
        let wanted = |k: &&mut Kept| k.name == name && root.is_none_or(|r| k.root == r);
        self.kept.iter_mut().rfind(wanted)
    }

    /// The harness store again, from the record.
    fn rebuild(&mut self) {
        self.memory = MemorySkills::new();
        for k in &self.kept {
            (self.memory).put(k.root, k.owner.as_deref(), &k.name, &k.document);
            for (path, text) in &k.files {
                self.memory.put_file(k.root, &k.name, path, text);
            }
            if k.approved {
                self.memory.approve(&k.name);
            }
            self.memory.pin(k.root, &k.name, k.pinned);
            if let Some(at) = k.last_used.filter(|_| !k.proposed()) {
                let app = AppId::from(k.owner.as_deref().unwrap_or_default());
                self.memory.switch(k.root, &k.name, true);
                wait(self.memory.used(&app, &k.at(), at));
            }
            self.memory.switch(k.root, &k.name, k.on);
        }
    }

    fn keep(&mut self, kept: Kept) {
        self.kept
            .retain(|k| (k.root, &k.name) != (kept.root, &kept.name));
        self.kept.push(kept);
        self.kept.sort_by_key(|a| a.at());
    }
}

/// The store the test engine's host and its `skills` interface share.
pub(crate) struct Store {
    inner: Mutex<Inner>,
    /// Every change to a kept skill, as the skill then stands.
    pub(crate) changes: broadcast::Sender<Skill>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                memory: MemorySkills::new(),
                kept: Vec::new(),
                allowed: HashMap::new(),
                open: false,
                actions: Default::default(),
            }),
            changes: broadcast::channel(64).0,
        }
    }
}

impl Store {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn tell(&self, skill: Skill) {
        let _ = self.changes.send(skill);
    }

    /// The shell approved a manifest for `app`: `Some(save)` when it has
    /// `agents.skills`.
    pub(crate) fn allow(&self, app: &str, skills: Option<bool>) {
        let mut inner = self.lock();
        match skills {
            Some(save) => inner.allowed.insert(app.to_string(), save),
            None => inner.allowed.remove(app),
        };
    }

    /// Put a skill as an install would, and tell the window. A bundled or
    /// app skill is on; a personal one is proposed. Putting it again
    /// replaces it.
    pub(crate) fn put(&self, root: Root, owner: Option<&str>, name: &str, document: &str) {
        let mut inner = self.lock();
        inner.memory.put(root, owner, name, document);
        let kept = Kept {
            root,
            name: name.to_string(),
            owner: owner.map(str::to_string),
            document: document.to_string(),
            files: BTreeMap::new(),
            on: root != Root::Personal,
            approved: false,
            pinned: false,
            last_used: None,
            proposed_by: None,
        };
        let skill = kept.wire(true);
        inner.keep(kept);
        drop(inner);
        self.tell(skill);
    }

    pub(crate) fn put_file(&self, root: Root, name: &str, path: &str, text: &str) {
        let mut inner = self.lock();
        inner.memory.put_file(root, name, path, text);
        if let Some(kept) = inner.find(name, Some(root)) {
            kept.files.insert(path.to_string(), text.to_string());
        }
    }

    /// Change one kept skill and the harness store with it, and tell the
    /// window. `None` when there is no such skill.
    pub(crate) fn change(
        &self,
        name: &str,
        root: Option<Root>,
        change: impl FnOnce(&mut Kept, &MemorySkills),
    ) -> Option<SkillDetail> {
        let mut inner = self.lock();
        let Inner { memory, kept, .. } = &mut *inner;
        let wanted = |k: &&mut Kept| k.name == name && root.is_none_or(|r| k.root == r);
        let found = kept.iter_mut().rfind(wanted)?;
        change(found, memory);
        let detail = found.detail(true);
        drop(inner);
        self.tell(detail.skill.clone());
        Some(detail)
    }

    pub(crate) fn switch(&self, name: &str, root: Option<Root>, on: bool) -> Option<SkillDetail> {
        self.change(name, root, |k, memory| {
            k.on = on;
            memory.switch(k.root, &k.name, on);
        })
    }

    pub(crate) fn approve(&self, name: &str) -> Option<SkillDetail> {
        let approved = self.change(name, Some(Root::Personal), |k, memory| {
            (k.approved, k.on) = (true, true);
            memory.approve(&k.name);
        })?;
        self.lock().actions.acted(name);
        Some(approved)
    }

    pub(crate) fn pin(&self, name: &str, root: Option<Root>, pinned: bool) -> Option<SkillDetail> {
        self.change(name, root, |k, memory| {
            k.pinned = pinned;
            memory.pin(k.root, &k.name, pinned);
        })
    }

    /// Delete a personal skill. `false` when there is none of that name.
    pub(crate) fn remove(&self, name: &str) -> bool {
        let mut inner = self.lock();
        let Some(at) = (inner.kept.iter()).position(|k| k.root == Root::Personal && k.name == name)
        else {
            return false;
        };
        let mut gone = inner.kept.remove(at).wire(true);
        inner.rebuild();
        inner.actions.acted(name);
        drop(inner);
        gone.state = SkillState::Removed;
        self.tell(gone);
        true
    }

    /// Keep a new personal skill, proposed by `app` (the window when
    /// `None`), under the harness store's own rules.
    pub(crate) fn propose_as(
        &self,
        app: Option<&AppId>,
        name: &str,
        document: &str,
        now: Millis,
    ) -> StoreResult<SkillDetail> {
        let mut inner = self.lock();
        let nobody = AppId::from("");
        let proposer = app.unwrap_or(&nobody);
        wait(inner.memory.propose(proposer, name, document, now))?;
        let kept = Kept {
            root: Root::Personal,
            name: name.to_string(),
            owner: None,
            document: document.to_string(),
            files: BTreeMap::new(),
            on: false,
            approved: false,
            pinned: false,
            last_used: None,
            proposed_by: app.map(|a| a.as_str().to_string()),
        };
        let detail = kept.detail(true);
        inner.keep(kept);
        inner.actions.acted(name);
        drop(inner);
        self.tell(detail.skill.clone());
        Ok(detail)
    }

    /// The skills enabled for `app`, as the harness store hands them over.
    pub(crate) fn enabled_for(&self, app: &AppId) -> Vec<StoredSkill> {
        let inner = self.lock();
        match inner.allows(app) {
            true => wait(inner.memory.enabled(app)),
            false => Vec::new(),
        }
    }

    fn open<T>(&self, app: &AppId, f: impl FnOnce(&mut Inner) -> StoreResult<T>) -> StoreResult<T> {
        let mut inner = self.lock();
        match inner.allows(app) {
            true => f(&mut inner),
            false => Err(StoreError::new(
                errors::NOT_FOUND,
                "No such skill is enabled.",
            )),
        }
    }
}

impl SkillStore for Store {
    fn enabled<'a>(&'a self, app: &'a AppId) -> BoxFuture<'a, Vec<StoredSkill>> {
        Box::pin(async move { self.enabled_for(app) })
    }

    fn skill<'a>(&'a self, app: &'a AppId, at: &'a SkillAt) -> BoxFuture<'a, Option<StoredSkill>> {
        Box::pin(async move {
            let inner = self.lock();
            match inner.allows(app) {
                true => wait(inner.memory.skill(app, at)),
                false => None,
            }
        })
    }

    fn files<'a>(
        &'a self,
        app: &'a AppId,
        at: &'a SkillAt,
    ) -> BoxFuture<'a, StoreResult<Vec<String>>> {
        Box::pin(async move { self.open(app, |inner| wait(inner.memory.files(app, at))) })
    }

    fn read<'a>(
        &'a self,
        app: &'a AppId,
        at: &'a SkillAt,
        file: &'a str,
    ) -> BoxFuture<'a, StoreResult<String>> {
        Box::pin(async move { self.open(app, |inner| wait(inner.memory.read(app, at, file))) })
    }

    fn used<'a>(&'a self, app: &'a AppId, at: &'a SkillAt, now: Millis) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let _ = self.open(app, |inner| {
                if wait(inner.memory.skill(app, at)).is_some() {
                    wait(inner.memory.used(app, at, now));
                    if let Some(kept) = inner.find(&at.folder, Some(at.root)) {
                        kept.last_used = Some(now);
                    }
                }
                Ok(())
            });
        })
    }

    fn taken<'a>(&'a self, app: &'a AppId, folder: &'a str) -> BoxFuture<'a, bool> {
        // The host has no switch yet to withhold `skill_save` from a session
        // of an app that may not save. For such an app every name answers
        // taken, so its save is refused before the person is asked.
        Box::pin(async move {
            let inner = self.lock();
            !inner.saves(app.as_str()) || wait(inner.memory.taken(app, folder))
        })
    }

    fn propose<'a>(
        &'a self,
        app: &'a AppId,
        folder: &'a str,
        document: &'a str,
        now: Millis,
    ) -> BoxFuture<'a, StoreResult<String>> {
        Box::pin(async move {
            if !self.lock().saves(app.as_str()) {
                let message = "This app cannot save skills.";
                return Err(StoreError::new(errors::UNAVAILABLE, message));
            }
            let kept = self.propose_as(Some(app), folder, document, now)?;
            Ok(kept.skill.hash)
        })
    }
}

/// The harness's own suite, over this store answering for every app.
#[cfg(test)]
mod tests {
    use super::*;
    use harness_skills::store::contract::{self, Bench};

    fn open() -> Store {
        let store = Store::default();
        store.lock().open = true;
        store
    }

    impl Bench for Store {
        fn put(&self, root: Root, owner: Option<&str>, folder: &str, document: &str) {
            Store::put(self, root, owner, folder, document);
        }
        fn put_file(&self, root: Root, folder: &str, path: &str, text: &str) {
            Store::put_file(self, root, folder, path, text);
        }
        fn switch(&self, root: Root, folder: &str, on: bool) {
            Store::switch(self, folder, Some(root), on);
        }
        fn approve(&self, folder: &str) {
            Store::approve(self, folder);
        }
        fn pin(&self, root: Root, folder: &str, pinned: bool) {
            Store::pin(self, folder, Some(root), pinned);
        }
    }

    #[test]
    fn the_store_passes_the_harness_contract() {
        contract::run(open);
    }

    /// The record's hash is the one sessions see, and a removal keeps
    /// every other skill as it was: on or off, approved, pinned, used.
    #[test]
    fn a_removal_keeps_the_rest_and_hashes_agree() {
        let store = open();
        let app = AppId::from("com.isonomic.chat");
        let doc = |name: &str| contract::document(name, "What it does.");
        store.put(Root::Bundled, None, "one", &doc("one"));
        store.put_file(Root::Bundled, "one", "references/a.md", "A.");
        store.put(Root::Bundled, None, "two", &doc("two"));
        store.put(Root::App, Some(app.as_str()), "three", &doc("three"));
        for name in ["four", "five"] {
            store.propose_as(Some(&app), name, &doc(name), 5).unwrap();
        }
        store.approve("four");
        store.switch("two", None, false);
        store.pin("three", None, true);
        let at = |root, folder: &str| SkillAt {
            root,
            folder: folder.to_owned(),
        };
        wait(store.used(&app, &at(Root::App, "three"), 9));
        let before = store.enabled_for(&app);
        for skill in &before {
            let kept = store.lock().find(&skill.at.folder, None).unwrap().clone();
            assert_eq!(kept.wire(true).hash, skill.hash, "{}", skill.at.folder);
        }
        assert!(store.remove("five") && !store.remove("five") && !store.remove("one"));
        assert_eq!(store.enabled_for(&app), before);
        assert!(!wait(store.taken(&app, "five")) && wait(store.taken(&app, "two")));
        let three = before.iter().find(|s| s.at.folder == "three").unwrap();
        assert!(three.pinned && three.last_used == Some(9));
    }
}
