// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `memory` interface of the in-memory engine: one store shared by
//! every connection, a change stream, the person's switches and the
//! user-action tokens apps write with. What a caller reaches is
//! `proto::auth::memory_reaches`, the engine's own check.

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, HashSet};
use std::hash::BuildHasher;
use std::sync::Arc;

use isonomic_proto::auth::{memory_reaches, memory_scope, Caller};
use isonomic_proto::memory::{
    check_query, check_text, normalized, page_size, ExportPage, Memory, MemoryChange, MemoryDetail,
    MemoryId, MemoryKind, MemoryOp, MemoryOrigin, MemoryPage, MemorySettings, MemorySource,
    Resolved, Revision, Scope, ScopeKind,
};
use isonomic_proto::{
    Call, Capabilities, ErrorCode, Event, Reply, ServerMessage, Token, WireError,
};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

use crate::conn::{failure, result, Conn};
use crate::State;

/// Where the test engine's clock starts, in milliseconds since the epoch.
pub const DEFAULT_NOW: u64 = 1_765_600_000_000;

/// One memory as the store keeps it: the revisions, each with its salt.
struct Stored {
    memory: Memory,
    revisions: Vec<(Revision, [u8; 16])>,
}

impl Stored {
    fn detail(&self) -> MemoryDetail {
        MemoryDetail {
            memory: self.memory.clone(),
            revisions: self.revisions.iter().map(|(r, _)| r.clone()).collect(),
        }
    }
}

pub(crate) struct MemoryState {
    store: BTreeMap<MemoryId, Stored>,
    /// Memories ever added, for their ids.
    added: u64,
    /// Salts ever made.
    salts: u64,
    now: u64,
    enabled: bool,
    actions: HashSet<(String, String)>,
    next_action: u64,
    seed: RandomState,
    changes: broadcast::Sender<MemoryChange>,
}

impl Default for MemoryState {
    fn default() -> Self {
        Self {
            store: BTreeMap::new(),
            added: 0,
            salts: 0,
            now: DEFAULT_NOW,
            enabled: true,
            actions: HashSet::new(),
            next_action: 0,
            seed: RandomState::new(),
            changes: broadcast::channel(256).0,
        }
    }
}

fn error(code: ErrorCode, message: impl Into<String>) -> WireError {
    WireError::new(code, message)
}

fn not_found() -> WireError {
    error(ErrorCode::NotFound, "no such memory")
}

/// The test engine's stand-in for the host's never-store detectors: a run
/// of twelve or more digits, spaces and dashes apart, is a card or account
/// number. The engine runs the host's own detectors instead.
fn never_store(text: &str) -> Result<(), WireError> {
    let mut digits = 0;
    for c in text.chars() {
        match c {
            '0'..='9' => digits += 1,
            ' ' | '-' => {}
            _ => digits = 0,
        }
        if digits >= 12 {
            let message =
                "That looks like a card or account number, which is never saved to memory.";
            return Err(error(ErrorCode::MemoryRefused, message));
        }
    }
    Ok(())
}

/// A cursor: the sort key of the last memory on a page.
fn cursor(memory: &Memory) -> String {
    format!("c-{}-{}", memory.updated_at, memory.id.as_str())
}

fn after_cursor(after: Option<&str>) -> Result<Option<(u64, String)>, WireError> {
    let Some(after) = after else {
        return Ok(None);
    };
    let parsed = after.strip_prefix("c-").and_then(|rest| {
        let (at, id) = rest.split_once('-')?;
        Some((at.parse().ok()?, id.to_string()))
    });
    parsed
        .map(Some)
        .ok_or_else(|| error(ErrorCode::BadRequest, "not a cursor from this engine"))
}

/// Every word of `query` is in `text`, case aside.
fn matches(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

/// The scope a call names, as stored, checked for shape and kind.
fn stored_scope(caller: Caller<'_>, named: Option<&Scope>) -> Result<Option<Scope>, WireError> {
    if let Some(scope) = named {
        scope.check()?;
        if !matches!(scope.kind, ScopeKind::User | ScopeKind::App) {
            let message = "the test engine keeps only user and app memory";
            return Err(error(ErrorCode::Unsupported, message));
        }
    }
    Ok(memory_scope(caller, named))
}

impl MemoryState {
    fn tick(&mut self) -> u64 {
        self.now += 1;
        self.now
    }

    fn salt(&mut self) -> [u8; 16] {
        self.salts += 1;
        let a = self.seed.hash_one((self.salts, 1u8)).to_le_bytes();
        let b = self.seed.hash_one((self.salts, 2u8)).to_le_bytes();
        let mut salt = [0; 16];
        salt[..8].copy_from_slice(&a);
        salt[8..].copy_from_slice(&b);
        salt
    }

    fn publish(&self, op: MemoryOp, memory: &Memory, gone: bool) {
        let _ = self.changes.send(MemoryChange {
            op,
            id: memory.id.clone(),
            scope: memory.scope.clone(),
            memory: (!gone).then(|| memory.clone()),
        });
    }

    /// The memories `caller` reaches in `scope`, in list order: newest
    /// change first.
    fn visible<'a>(
        &'a self,
        caller: Caller<'a>,
        scope: Option<&'a Scope>,
    ) -> impl Iterator<Item = &'a Stored> + 'a {
        let mut all: Vec<&Stored> = self
            .store
            .values()
            .filter(move |s| memory_reaches(caller, &s.memory.scope))
            .filter(move |s| scope.is_none_or(|scope| scope.holds(&s.memory.scope)))
            .collect();
        all.sort_by(|a, b| {
            let key = |s: &Stored| (s.memory.updated_at, s.memory.id.clone());
            key(b).cmp(&key(a))
        });
        all.into_iter()
    }

    fn reached(&self, caller: Caller<'_>, id: &MemoryId) -> Result<&Stored, WireError> {
        match self.store.get(id) {
            Some(stored) if memory_reaches(caller, &stored.memory.scope) => Ok(stored),
            _ => Err(not_found()),
        }
    }

    /// Spend an app's user-action token; the shell needs none.
    fn spend(
        &mut self,
        caller: Caller<'_>,
        token: Option<String>,
        what: &str,
    ) -> Result<(), WireError> {
        let Caller::App { id, .. } = caller else {
            return Ok(());
        };
        match self
            .actions
            .remove(&(id.to_string(), token.unwrap_or_default()))
        {
            true => Ok(()),
            false => Err(error(
                ErrorCode::MissingUserAction,
                format!("{what} from an app needs a user action."),
            )),
        }
    }

    fn mint(&mut self, app: &str) -> String {
        self.next_action += 1;
        let n = self.next_action;
        let token = format!("ua-m{n}-{:016x}", self.seed.hash_one(("ua", n)));
        self.actions.insert((app.to_string(), token.clone()));
        token
    }

    /// Save a new revision text of `stored`, or a first one.
    fn revise(
        &mut self,
        id: &MemoryId,
        text: Option<String>,
        kind: Option<MemoryKind>,
        origin: MemoryOrigin,
    ) -> Memory {
        let now = self.tick();
        let salt = self.salt();
        let stored = self.store.get_mut(id).expect("a stored memory");
        let memory = &mut stored.memory;
        let text = text.unwrap_or_else(|| memory.text.clone());
        memory.revision += 1;
        memory.text = text.clone();
        memory.kind = kind.unwrap_or(memory.kind);
        memory.origin = origin;
        memory.updated_at = now;
        memory.hash = hash(&salt, &text);
        let revision = Revision {
            revision: memory.revision,
            hash: memory.hash.clone(),
            text,
            recorded_at: now,
        };
        stored.revisions.push((revision, salt));
        let memory = stored.memory.clone();
        self.publish(MemoryOp::Revised, &memory, false);
        memory
    }

    /// Add a memory, or answer the one with the same text in that scope.
    pub(crate) fn add(
        &mut self,
        scope: Scope,
        kind: MemoryKind,
        text: String,
        origin: MemoryOrigin,
        source: Option<MemorySource>,
    ) -> Result<Memory, WireError> {
        check_text(&text)?;
        never_store(&text)?;
        let same = normalized(&text);
        let existing = self
            .store
            .values()
            .find(|s| s.memory.scope == scope && normalized(&s.memory.text) == same);
        if let Some(existing) = existing {
            return Ok(existing.memory.clone());
        }
        let now = self.tick();
        let salt = self.salt();
        self.added += 1;
        let id = MemoryId::new(format!("m-{}", self.added));
        let hash = hash(&salt, &text);
        let memory = Memory {
            id: id.clone(),
            revision: 1,
            hash: hash.clone(),
            text: text.clone(),
            kind,
            scope,
            origin,
            created_at: now,
            updated_at: now,
            source,
        };
        let revision = Revision {
            revision: 1,
            hash,
            text,
            recorded_at: now,
        };
        let stored = Stored {
            memory: memory.clone(),
            revisions: vec![(revision, salt)],
        };
        self.store.insert(id, stored);
        self.publish(MemoryOp::Created, &memory, false);
        Ok(memory)
    }

    fn forget(&mut self, id: &MemoryId) {
        if let Some(stored) = self.store.remove(id) {
            self.publish(MemoryOp::Deleted, &stored.memory, true);
        }
    }
}

/// SHA-256 over the salt and the text, in lowercase hex.
fn hash(salt: &[u8; 16], text: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(salt);
    digest.update(text.as_bytes());
    digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One page of `items`, after `after`.
fn page<T>(
    items: impl Iterator<Item = T>,
    key: impl Fn(&T) -> &Memory,
    after: Option<&str>,
    limit: usize,
) -> Result<(Vec<T>, Option<String>), WireError> {
    let after = after_cursor(after)?;
    let mut rest = items.skip_while(|item| {
        let memory = key(item);
        after
            .as_ref()
            .is_some_and(|(at, id)| (memory.updated_at, memory.id.as_str()) >= (*at, id.as_str()))
    });
    let items: Vec<T> = rest.by_ref().take(limit).collect();
    let next = match rest.next() {
        Some(_) => items.last().map(|item| cursor(key(item))),
        None => None,
    };
    Ok((items, next))
}

fn answer(state: &State, caller: Caller<'_>, call: Call) -> Result<Reply, WireError> {
    let mut memory = state.memory.lock().unwrap();
    match call {
        Call::MemoryList(list) => {
            let scope = stored_scope(caller, list.scope.as_ref())?;
            if let Some(query) = &list.query {
                check_query(query)?;
            }
            let found = memory.visible(caller, scope.as_ref()).filter(|s| {
                list.kind.is_none_or(|kind| s.memory.kind == kind)
                    && (list.query.as_ref()).is_none_or(|q| matches(q, &s.memory.text))
            });
            let found = found.map(|s| s.memory.clone());
            let limit = page_size(list.limit);
            let (items, next) = page(found, |m| m, list.after.as_deref(), limit)?;
            Ok(Reply::Memories(MemoryPage { items, next }))
        }
        Call::MemoryGet(get) => {
            let detail = memory.reached(caller, &get.id)?.detail();
            Ok(Reply::MemoryDetail(Box::new(detail)))
        }
        Call::MemoryAdd(add) => {
            memory.spend(caller, add.user_action, "Saving to memory")?;
            let scope = stored_scope(caller, Some(&add.scope))?.expect("a named scope");
            if let (Caller::Shell, Some(app)) = (caller, &scope.app) {
                if !state.owners.lock().unwrap().contains_key(app.as_str()) {
                    return Err(error(ErrorCode::NotFound, "no such app"));
                }
            }
            let saved = memory.add(scope, add.kind, add.text, MemoryOrigin::Person, None)?;
            Ok(Reply::Memory(Box::new(saved)))
        }
        Call::MemoryEdit(edit) => {
            memory.spend(caller, edit.user_action, "Saving to memory")?;
            let current = memory.reached(caller, &edit.id)?.memory.clone();
            if let Some(text) = &edit.text {
                check_text(text)?;
                never_store(text)?;
            }
            let text = edit.text.filter(|t| *t != current.text);
            let kind = edit.kind.filter(|k| *k != current.kind);
            if text.is_none() && kind.is_none() {
                return Ok(Reply::Memory(Box::new(current)));
            }
            let saved = memory.revise(&edit.id, text, kind, MemoryOrigin::Person);
            Ok(Reply::Memory(Box::new(saved)))
        }
        Call::MemoryForget(forget) => {
            memory.spend(caller, forget.user_action, "Forgetting a memory")?;
            memory.reached(caller, &forget.id)?;
            memory.forget(&forget.id);
            Ok(Reply::Done {})
        }
        Call::MemoryReset(reset) => {
            memory.spend(caller, reset.user_action, "Forgetting memories")?;
            let scope = stored_scope(caller, Some(&reset.scope))?.expect("a named scope");
            let ids: Vec<MemoryId> = (memory.visible(caller, Some(&scope)))
                .map(|s| s.memory.id.clone())
                .collect();
            for id in &ids {
                memory.forget(id);
            }
            Ok(Reply::Forgotten {
                count: ids.len() as u64,
            })
        }
        Call::MemoryResolve(resolve) => {
            let reference = resolve.reference;
            let stored = memory.reached(caller, &reference.id)?;
            let kept = stored
                .revisions
                .iter()
                .find(|(r, _)| r.revision == reference.revision && r.hash == reference.hash);
            let Some((revision, _)) = kept else {
                return Err(not_found());
            };
            Ok(Reply::Resolved(Resolved {
                text: revision.text.clone(),
                current: revision.revision == stored.memory.revision,
            }))
        }
        Call::MemoryExport(export) => {
            let scope = stored_scope(caller, export.scope.as_ref())?;
            let all = memory.visible(caller, scope.as_ref()).map(Stored::detail);
            let limit = page_size(None);
            let (items, next) = page(all, |d| &d.memory, export.after.as_deref(), limit)?;
            Ok(Reply::MemoryExport(ExportPage { items, next }))
        }
        Call::MemorySettings(_) => Ok(Reply::MemorySettings(MemorySettings {
            enabled: memory.enabled,
        })),
        Call::MemoryConfigure(configure) => {
            if let Some(enabled) = configure.enabled {
                memory.enabled = enabled;
            }
            Ok(Reply::MemorySettings(MemorySettings {
                enabled: memory.enabled,
            }))
        }
        Call::MemoryUserAction(mint) => {
            if !state.owners.lock().unwrap().contains_key(mint.app.as_str()) {
                return Err(error(ErrorCode::NotFound, "no such app"));
            }
            Ok(Reply::UserAction {
                token: memory.mint(mint.app.as_str()),
            })
        }
        other => Err(error(
            ErrorCode::UnknownMethod,
            format!("the testkit has no method {}", other.method()),
        )),
    }
}

/// Answer one `memory.*` call. `proto::auth` has already kept apps out of
/// the shell's calls, other apps' scopes and the person's without the
/// manifest asking for it.
pub(crate) async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    caller: Caller<'_>,
    token: Option<Token>,
    call: Call,
) -> Option<ServerMessage> {
    match call {
        Call::MemorySubscribe(subscribe) => {
            let scope = match stored_scope(caller, subscribe.scope.as_ref()) {
                Ok(scope) => scope,
                Err(error) => return Some(failure(id, error)),
            };
            let mut changes = state.memory.lock().unwrap().changes.subscribe();
            let subscription = conn.open_subscription();
            let reply = result(id, Reply::MemoryStream { subscription });
            let _ = conn.out.send(reply).await;
            // The caller as it was at subscribe time, owned by the task.
            let who: Option<(String, Capabilities)> = match caller {
                Caller::Shell => None,
                Caller::App { id, capabilities } => Some((id.to_string(), capabilities.clone())),
            };
            let out = conn.out.clone();
            let task = tokio::spawn(async move {
                loop {
                    let change = match changes.recv().await {
                        Ok(change) => change,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => return,
                    };
                    let caller = match &who {
                        None => Caller::Shell,
                        Some((id, capabilities)) => Caller::App { id, capabilities },
                    };
                    let seen = memory_reaches(caller, &change.scope)
                        && scope.as_ref().is_none_or(|s| s.holds(&change.scope));
                    if !seen {
                        continue;
                    }
                    let message = ServerMessage::Event {
                        subscription,
                        event: Event::MemoryChanged(Box::new(change)),
                    };
                    if out.send(message).await.is_err() {
                        return;
                    }
                }
            });
            conn.track(subscription, task, None, token);
            None
        }
        Call::MemoryUnsubscribe { subscription } => {
            Some(match conn.close_owned(subscription, token.as_ref()) {
                true => result(id, Reply::Unsubscribed {}),
                false => failure(
                    id,
                    error(ErrorCode::UnknownSubscription, "no such subscription"),
                ),
            })
        }
        call => Some(match answer(state, caller, call) {
            Ok(reply) => result(id, reply),
            Err(error) => failure(id, error),
        }),
    }
}

/// Scripting handle for the memory store. Cheap to clone.
#[derive(Clone)]
pub struct FakeMemory {
    pub(crate) state: Arc<State>,
}

impl FakeMemory {
    /// Save a memory as the host's memory tools do for a model, on the
    /// person's words at `source`: origin `model`, and a `created` change
    /// to every subscriber who reaches it. `scope` names its app for an
    /// app scope. The same text in the same scope answers that memory.
    pub fn save(
        &self,
        scope: Scope,
        kind: MemoryKind,
        text: &str,
        source: Option<MemorySource>,
    ) -> Result<Memory, WireError> {
        scope.check()?;
        let mut memory = self.state.memory.lock().unwrap();
        memory.add(scope, kind, text.to_string(), MemoryOrigin::Model, source)
    }

    /// Every memory with its revisions, in list order.
    pub fn all(&self) -> Vec<MemoryDetail> {
        let memory = self.state.memory.lock().unwrap();
        let all = memory.visible(Caller::Shell, None);
        all.map(Stored::detail).collect()
    }

    /// A user-action token for one memory write by `app`, as the window
    /// mints one when the person acts. Spent by the first `memory.add`,
    /// `edit`, `forget` or `reset` that carries it.
    pub fn user_action(&self, app: &str) -> String {
        self.state.memory.lock().unwrap().mint(app)
    }

    /// Whether the person's memory switch is on (`memory.configure`).
    pub fn enabled(&self) -> bool {
        self.state.memory.lock().unwrap().enabled
    }

    /// Move the store's clock on; each write also moves it 1 ms.
    pub fn advance(&self, ms: u64) {
        self.state.memory.lock().unwrap().now += ms;
    }
}
