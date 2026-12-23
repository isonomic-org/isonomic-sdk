// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `files` interface of the in-memory engine: the changes sessions
//! made in linked folders, and their undo.
//!
//! The list is read from the session logs: every result of a files tool
//! that changed something is one change, with the folder, the path and
//! whether anything was kept for its undo as the tool recorded them. The
//! undo itself is the in-memory file store's, the one the files kit works
//! on, so what an undo puts back, and when it is refused (a later change
//! touched the same places, or a place holds anything but what the change
//! left), is exactly what the kit does. So is an undo told to overwrite:
//! the store puts the places back over what was changed outside, moving
//! what is there now to the Trash, or refuses and changes nothing.
//!
//! Changes list in the order the engine first saw them, which is the
//! order they were made in: it looks after every call that may have made
//! one.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use harness_toolkit::files::{ChangeId, FileSystem};
use isonomic_proto::agents::kits::files_errors;
use isonomic_proto::agents::schema::Event as Event_;
use isonomic_proto::agents::{AppId, Block, CallId, SessionId, ToolKind};
use isonomic_proto::files::{ChangeKind, FileChange, ListChanges, UndoChange};
use isonomic_proto::{Call, ErrorCode, Reply, WireError};

use crate::agents::AgentsState;
use crate::oversize;
use crate::permissions::PermissionsState;
use crate::State;

#[derive(Default)]
pub(crate) struct FilesState {
    /// The changes that were undone, by session and call.
    undone: HashSet<(SessionId, CallId)>,
    /// Every change as the shell was last told of it, by id.
    announced: HashMap<String, FileChange>,
    /// The order the changes were first seen in, by session and call.
    order: HashMap<(SessionId, CallId), u64>,
    next_order: u64,
}

fn error(code: ErrorCode, message: impl Into<String>) -> WireError {
    WireError::new(code, message)
}

fn no_change() -> WireError {
    error(ErrorCode::NotFound, "no such change for this app")
}

/// The files tools that change something, and what each does.
fn kind_of(tool: &str) -> Option<ChangeKind> {
    match tool {
        "write_file" => Some(ChangeKind::Write),
        "edit_file" => Some(ChangeKind::Edit),
        "move_path" => Some(ChangeKind::Move),
        "trash_path" => Some(ChangeKind::Trash),
        _ => None,
    }
}

/// The app a session belongs to.
fn owner(agents: &AgentsState, session: &SessionId) -> Option<AppId> {
    agents
        .memory
        .log(session)
        .iter()
        .find_map(|e| match &e.event {
            Event_::SessionStart(start) => Some(start.app.clone()),
            _ => None,
        })
}

/// One session's changes, in its own order.
fn session_changes(
    agents: &AgentsState,
    permissions: &PermissionsState,
    files: &FilesState,
    session: &SessionId,
) -> Vec<FileChange> {
    let log = agents.memory.log(session);
    let app = log.iter().find_map(|e| match &e.event {
        Event_::SessionStart(start) => Some(start.app.clone()),
        _ => None,
    });
    let Some(app) = app else {
        return Vec::new();
    };
    let mut kinds: HashMap<&CallId, ChangeKind> = HashMap::new();
    let mut changes = Vec::new();
    for event in &log {
        let result = match &event.event {
            Event_::ToolCall(call) if call.kind == ToolKind::Engine => {
                if let Some(kind) = kind_of(&call.tool) {
                    kinds.insert(&call.call, kind);
                }
                continue;
            }
            Event_::ToolResult(result) => result,
            _ => continue,
        };
        let (Some(kind), Some(meta)) = (kinds.get(&result.call), &result.meta) else {
            continue;
        };
        let text = |key: &str| meta.get(key).and_then(|v| v.as_str()).map(str::to_string);
        // A call that failed, or one that found nothing to change, is no
        // change.
        let unchanged = matches!(result.content.first(),
            Some(Block::Text { text }) if text.starts_with("No change"));
        let (Some(folder), Some(path)) = (text("scope"), text("path")) else {
            continue;
        };
        if result.error.is_some() || unchanged {
            continue;
        }
        let kept = meta.get("pre_image").is_some();
        changes.push(FileChange {
            id: format!("{session}:{}", result.call),
            reversible: kept && permissions.links(app.as_str(), &folder),
            undone: files
                .undone
                .contains(&(session.clone(), result.call.clone())),
            app: app.clone(),
            session: session.clone(),
            call: result.call.clone(),
            folder,
            path,
            to: text("to"),
            kind: *kind,
            at: event.at,
        });
    }
    changes
}

/// Every change of every session, oldest first: in the order they were
/// first seen. The engine looks after every call that may have made one,
/// so that is the order they were made in; only changes two sessions made
/// within one such call fall back to their time, then their session.
fn journal(
    agents: &AgentsState,
    permissions: &PermissionsState,
    files: &mut FilesState,
) -> Vec<FileChange> {
    let mut sessions = agents.memory.store.sessions();
    sessions.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    let mut all: Vec<FileChange> = sessions
        .iter()
        .flat_map(|s| session_changes(agents, permissions, files, s))
        .collect();
    all.sort_by_key(|change| change.at);
    let key = |c: &FileChange| (c.session.clone(), c.call.clone());
    files.order.retain(|k, _| all.iter().any(|c| key(c) == *k));
    for change in &all {
        if !files.order.contains_key(&key(change)) {
            files.next_order += 1;
            files.order.insert(key(change), files.next_order);
        }
    }
    all.sort_by_key(|change| files.order[&key(change)]);
    all
}

/// Whether the shell ever approved `app`.
fn approved(state: &State, app: &str) -> bool {
    let grants = state.grants.lock().unwrap();
    grants.values().any(|g| g.manifest.id == app)
}

fn changes(state: &State, app: Option<&str>, request: ListChanges) -> Result<Reply, WireError> {
    let named = request.app.as_ref().map(AppId::as_str).or(app);
    let named = named.unwrap_or_default();
    if !approved(state, named) {
        return Err(error(ErrorCode::NotFound, "no such app"));
    }
    let agents = state.agents.lock().unwrap();
    let permissions = state.permissions.lock().unwrap();
    let mut files = state.files.lock().unwrap();
    // Another app's session or folder answers as if it did not exist.
    if let Some(session) = &request.session {
        if owner(&agents, session).is_none_or(|o| o.as_str() != named) {
            return Err(error(ErrorCode::NotFound, "no such session for this app"));
        }
    }
    if let Some(folder) = &request.folder {
        if !permissions.linked_once(named, folder) {
            return Err(error(ErrorCode::NotFound, "no such folder for this app"));
        }
    }
    let wanted = |change: &FileChange| {
        change.app.as_str() == named
            && request
                .session
                .as_ref()
                .is_none_or(|s| *s == change.session)
            && request.folder.as_ref().is_none_or(|f| *f == change.folder)
    };
    let mut all = journal(&agents, &permissions, &mut files);
    all.retain(wanted);
    all.reverse();
    let from = match &request.cursor {
        None => 0,
        Some(cursor) => match all.iter().position(|c| c.id == *cursor) {
            Some(at) => at + 1,
            None => return Err(error(ErrorCode::BadRequest, "no such cursor")),
        },
    };
    let rest = &all[from..];
    let count = |reply: &Reply| match reply {
        Reply::FileChanges { items, .. } => items.len(),
        _ => 0,
    };
    // A page holds as many changes as fit in one frame.
    oversize::paged(request.page() as u32, count, |limit| {
        let items: Vec<FileChange> = rest.iter().take(limit as usize).cloned().collect();
        let more = items.len() < rest.len();
        let next = items.last().filter(|_| more).map(|c| c.id.clone());
        Ok(Reply::FileChanges { items, next })
    })
}

fn undo(state: &State, request: UndoChange) -> Result<Reply, WireError> {
    if !approved(state, request.app.as_str()) {
        return Err(no_change());
    }
    let agents = state.agents.lock().unwrap();
    let permissions = state.permissions.lock().unwrap();
    let mut files = state.files.lock().unwrap();
    let all = journal(&agents, &permissions, &mut files);
    let found = all
        .iter()
        .position(|c| c.app == request.app && c.id == request.change);
    let at = found.ok_or_else(no_change)?;
    let mut change = all[at].clone();
    if change.undone {
        let message = "This change was already undone.";
        return Err(error(ErrorCode::AlreadyUndone, message));
    }
    if !permissions.links(change.app.as_str(), &change.folder) {
        let message = "The folder this change was made in is no longer linked.";
        return Err(error(ErrorCode::FolderNotLinked, message));
    }
    if !change.reversible {
        let message = "Nothing was kept to undo this change with.";
        return Err(error(ErrorCode::NotUndoable, message));
    }
    let by = ChangeId {
        session: change.session.clone(),
        call: change.call.clone(),
    };
    // The store decides: it refuses while a later change touched the same
    // places, and, unless told to overwrite, where a place holds anything
    // but what the change left. Told to, it puts them back all the same,
    // or refuses and changes nothing.
    let store = Arc::clone(&agents.files);
    // The undo is the person's, so a folder narrowed to reading still
    // takes it: the store, which refuses writes there to the model's
    // tools, sees the folder writable for this undo alone.
    let (app, folder) = (change.app.as_str(), change.folder.as_str());
    let narrowed = permissions.read_only_name(app, folder);
    if let Some(name) = &narrowed {
        store.unlink(app, folder);
        store.link(app, folder, name, false);
    }
    let undo = store.undo_with(&change.app, &by, request.overwrite);
    let done = agents.memory.block_on(undo);
    if let Some(name) = &narrowed {
        store.unlink(app, folder);
        store.link(app, folder, name, true);
    }
    done.map_err(|e| match e.code {
        files_errors::CHANGED_SINCE => {
            let place = covered(&all, at).unwrap_or(&change.path);
            let message = format!("A later change touched {place}. Undo that change first.");
            error(ErrorCode::ChangedSince, message)
        }
        files_errors::UNDO_CONFLICT => error(ErrorCode::UndoConflict, e.message),
        _ => error(ErrorCode::Internal, e.message),
    })?;
    files.undone.insert((by.session, by.call));
    change.undone = true;
    Ok(Reply::Undone(Box::new(change)))
}

/// The places a change touched, as the person names them.
fn places(change: &FileChange) -> impl Iterator<Item = &str> {
    std::iter::once(change.path.as_str()).chain(change.to.as_deref())
}

fn under(path: &str, root: &str) -> bool {
    let rest = path.strip_prefix(root);
    path == root || rest.is_some_and(|rest| rest.starts_with('/'))
}

/// The first place of `all[at]` that a later change, not undone, touched
/// too: in the same folder, one path at or under the other. `all` is
/// oldest first.
fn covered(all: &[FileChange], at: usize) -> Option<&str> {
    let later = || all[at + 1..].iter();
    let shares = |place: &str, c: &FileChange| {
        c.folder == all[at].folder && places(c).any(|p| under(place, p) || under(p, place))
    };
    places(&all[at]).find(|place| later().any(|c| !c.undone && shares(place, c)))
}

/// Tell the shell of every change that is new, or not as it was last told:
/// one `file_change` each, oldest first, on every status subscription.
/// Call it with no lock held. The events go out while the `files` lock is
/// held (a broadcast send never waits), so two syncs cannot send them out
/// of order.
pub(crate) fn sync(state: &State) {
    {
        let agents = state.agents.lock().unwrap();
        let permissions = state.permissions.lock().unwrap();
        // No folder was ever linked: no files tool ever ran.
        if !permissions.ever_linked() {
            return;
        }
        let mut files = state.files.lock().unwrap();
        let all = journal(&agents, &permissions, &mut files);
        let news: Vec<FileChange> = all
            .iter()
            .filter(|c| files.announced.get(&c.id) != Some(c))
            .cloned()
            .collect();
        // A purged session's changes are gone, with no event for each.
        files.announced = all.into_iter().map(|c| (c.id.clone(), c)).collect();
        for change in news {
            let _ = state.file_changes.send(change);
        }
    }
}

/// Answer one `files.*` call. `proto::auth` has already kept apps out of
/// the undo and out of other apps' changes.
pub(crate) fn answer(state: &State, app: Option<&str>, call: Call) -> Result<Reply, WireError> {
    match call {
        Call::FilesChanges(request) => changes(state, app, request),
        Call::FilesUndo(request) => undo(state, request),
        other => Err(error(
            ErrorCode::UnknownMethod,
            format!("the testkit has no method {}", other.method()),
        )),
    }
}

/// Scripting handle for the folders the files kit works on, in memory.
/// Name a folder by its id, as `permissions.grant` answers it. Cheap to
/// clone.
#[derive(Clone)]
pub struct FakeFiles {
    pub(crate) state: Arc<State>,
}

impl FakeFiles {
    /// Put a file in a linked folder, as the person or another program
    /// would: no change is recorded for it. Over a file a session changed,
    /// it is an edit made since, which that change's undo then refuses.
    pub fn put(&self, folder: &str, path: &str, text: &str) {
        self.state
            .agents
            .lock()
            .unwrap()
            .files
            .put(folder, path, text);
    }

    /// A file's text, or `None` when no file is there.
    pub fn read(&self, folder: &str, path: &str) -> Option<String> {
        self.state.agents.lock().unwrap().files.get(folder, path)
    }

    /// Everything in a folder, as (path, text or `None` for a folder), for
    /// comparing it before and after.
    pub fn snapshot(&self, folder: &str) -> Vec<(String, Option<String>)> {
        self.state.agents.lock().unwrap().files.snapshot(folder)
    }

    /// What is in the Trash from `folder`, as paths inside it, oldest
    /// first: what a trash moved there, and what an undo told to
    /// overwrite moved out of its way.
    pub fn trashed(&self, folder: &str) -> Vec<String> {
        let trash = self.state.agents.lock().unwrap().files.trashed();
        let inside = |name: &String| name.strip_prefix(&format!("{folder}/")).map(String::from);
        trash.iter().filter_map(inside).collect()
    }

    /// The undos told to overwrite that went past the check, oldest
    /// first: each change's `id` with the paths inside its folder that it
    /// moved to the Trash (none, where what the change left was only
    /// removed).
    pub fn overwritten(&self) -> Vec<(String, Vec<String>)> {
        let undos = self.state.agents.lock().unwrap().files.overwritten();
        let id = |by: &ChangeId| format!("{}:{}", by.session, by.call);
        undos
            .iter()
            .map(|(by, moved)| (id(by), moved.clone()))
            .collect()
    }

    /// Keep nothing for the undo of changes in `folder` from now on, as an
    /// engine does where it cannot: such a change asks as one that cannot
    /// be undone and lists with `reversible: false`.
    pub fn keep_nothing(&self, folder: &str) {
        self.state.agents.lock().unwrap().files.irreversible(folder);
    }
}

impl crate::TestEngine {
    /// The folders the files kit works on: put a file there, read one
    /// back, or have a folder keep nothing for undo.
    pub fn files(&self) -> FakeFiles {
        FakeFiles {
            state: Arc::clone(&self.state),
        }
    }
}
