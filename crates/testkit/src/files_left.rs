// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What each change left at the places it touched, so an undo can tell
//! that a place was changed since by something the engine did not record
//! (the person's own edit, another program) and refuse to put the earlier
//! state over it.
//!
//! What a change left is noted when the change is first seen. A change
//! that a later one already covers by then is noted once that later one
//! is undone: only then do its places hold what it left again.

use std::collections::HashMap;

use isonomic_proto::agents::{CallId, SessionId};
use isonomic_proto::files::FileChange;

use crate::agents::AgentsState;

/// What is at and under some places: each path with a file's text, or
/// `None` for a folder.
type Held = Vec<(String, Option<String>)>;

/// By session and call: what the change left, or `None` while a later
/// change covers it.
pub(crate) type Left = HashMap<(SessionId, CallId), Option<Vec<Held>>>;

fn key(change: &FileChange) -> (SessionId, CallId) {
    (change.session.clone(), change.call.clone())
}

/// The places a change touched, as the person names them.
fn places(change: &FileChange) -> impl Iterator<Item = &str> {
    std::iter::once(change.path.as_str()).chain(change.to.as_deref())
}

fn under(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether two changes share a place: in one folder, one path at or under
/// the other.
fn overlap(a: &FileChange, b: &FileChange) -> bool {
    let shared = |x: &str| places(b).any(|y| under(x, y) || under(y, x));
    a.folder == b.folder && places(a).any(shared)
}

/// Whether a later change that is not undone touched one of the places of
/// `all[at]`. `all` is oldest first.
pub(crate) fn covered(all: &[FileChange], at: usize) -> bool {
    let later = all[at + 1..].iter();
    later.filter(|c| !c.undone).any(|c| overlap(&all[at], c))
}

/// What is at each place of `change` now.
fn held(agents: &AgentsState, change: &FileChange) -> Vec<Held> {
    let folder = agents.files.snapshot(&change.folder);
    let at = |place: &str| -> Held {
        // The folder's name comes first; the store names paths inside it.
        let inside = place.split_once('/').map(|(_, p)| p).unwrap_or_default();
        let here = folder.iter().filter(|(path, _)| under(path, inside));
        here.cloned().collect()
    };
    places(change).map(at).collect()
}

/// Note what every change not yet noted left, and forget changes that are
/// gone. `all` is oldest first.
pub(crate) fn note(left: &mut Left, agents: &AgentsState, all: &[FileChange]) {
    left.retain(|k, _| all.iter().any(|c| key(c) == *k));
    for (at, change) in all.iter().enumerate() {
        let noted = match left.get(&key(change)) {
            Some(Some(_)) => continue,
            Some(None) => false,
            None => true,
        };
        if change.undone {
            continue;
        }
        let now = (!covered(all, at)).then(|| held(agents, change));
        if noted || now.is_some() {
            left.insert(key(change), now);
        }
    }
}

/// The first place of `change` that no longer holds what the change left.
pub(crate) fn conflict(left: &Left, agents: &AgentsState, change: &FileChange) -> Option<String> {
    let was = left.get(&key(change))?.as_ref()?;
    let now = held(agents, change);
    let differs = places(change).zip(was.iter().zip(&now));
    let mut differs = differs.filter(|(_, (was, now))| was != now);
    differs.next().map(|(place, _)| place.to_string())
}
