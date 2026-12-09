// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What each change left at the places it touched, so an undo can tell
//! that a place was changed since by something the engine did not record
//! (the person's own edit, another program) and refuse to put the earlier
//! state over it.
//!
//! What a change left is noted place by place when the change is first
//! seen. A place that a later change already covers by then is noted once
//! that later one is undone: only then does it hold what was left again.

use std::collections::HashMap;

use isonomic_proto::agents::{CallId, SessionId};
use isonomic_proto::files::FileChange;

use crate::agents::AgentsState;

/// What is at and under some places: each path with a file's text, or
/// `None` for a folder.
type Held = Vec<(String, Option<String>)>;

/// By session and call: what the change left at each of its places, or
/// `None` for a place while a later change covers it.
pub(crate) type Left = HashMap<(SessionId, CallId), Vec<Option<Held>>>;

fn key(change: &FileChange) -> (SessionId, CallId) {
    (change.session.clone(), change.call.clone())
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
pub(crate) fn covered(all: &[FileChange], at: usize) -> Option<&str> {
    places(&all[at]).find(|place| place_covered(all, at, place))
}

fn place_covered(all: &[FileChange], at: usize, place: &str) -> bool {
    let shares = |c: &FileChange| places(c).any(|p| under(place, p) || under(p, place));
    let later = all[at + 1..].iter();
    let mut later = later.filter(|c| !c.undone && c.folder == all[at].folder);
    later.any(shares)
}

/// What is at and under `place` now.
fn held(agents: &AgentsState, change: &FileChange, place: &str) -> Held {
    let folder = agents.files.snapshot(&change.folder);
    // The folder's name comes first; the store names paths inside it.
    let inside = place.split_once('/').map(|(_, p)| p).unwrap_or_default();
    let here = folder.into_iter().filter(|(path, _)| under(path, inside));
    here.collect()
}

/// Note what every change left at each place not yet noted, and forget
/// changes that are gone. A place a later change covers is noted once
/// that change is undone; the others at once, so an edit made meanwhile
/// is never taken for what the change left. `all` is oldest first.
pub(crate) fn note(left: &mut Left, agents: &AgentsState, all: &[FileChange]) {
    left.retain(|k, _| all.iter().any(|c| key(c) == *k));
    for (at, change) in all.iter().enumerate() {
        if change.undone {
            continue;
        }
        let noted = left.entry(key(change)).or_default();
        for (n, place) in places(change).enumerate() {
            if noted.len() <= n {
                noted.push(None);
            }
            if noted[n].is_none() && !place_covered(all, at, place) {
                noted[n] = Some(held(agents, change, place));
            }
        }
    }
}

/// The first place of `change` that no longer holds what the change left.
pub(crate) fn conflict(left: &Left, agents: &AgentsState, change: &FileChange) -> Option<String> {
    let was = left.get(&key(change))?;
    let differs = |(place, was): (&str, &Option<Held>)| {
        let changed = was.as_ref()? != &held(agents, change, place);
        changed.then(|| place.to_string())
    };
    places(change).zip(was).find_map(differs)
}
