// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What each change left at the places it touched, so an undo can tell
//! that a place was changed since by something the engine did not record
//! (the person's own edit, another program) and refuse to put the earlier
//! state over it.
//!
//! Every place is noted when its change is first seen, which is before
//! anything outside can touch the folder. Where a later change of the same
//! turn already covers part of a place, that part is left open: it holds
//! what the later change left, not this one. The rest is noted at once.
//! Each time a change is undone, the open parts are worked out again, and
//! every path no change covers any longer is filled in at that moment,
//! from what that undo put back, so nothing done in between is ever taken
//! for what the change left. A change made in a later turn opens nothing:
//! what the earlier change left was noted before it.

use std::collections::HashMap;

use isonomic_proto::agents::{CallId, SessionId};
use isonomic_proto::files::FileChange;

use crate::agents::AgentsState;

/// Paths inside a folder, each with a file's text or `None` for a folder.
type Held = Vec<(String, Option<String>)>;

/// What a change left at one place.
#[derive(Default)]
pub(crate) struct Noted {
    held: Held,
    /// The parts a later change covers, as the person names them: not
    /// known until that change is undone.
    open: Vec<String>,
}

/// By session and call: what the change left at each of its places.
pub(crate) type Left = HashMap<(SessionId, CallId), Vec<Noted>>;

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

/// A place as the store names it: the path inside the folder, without
/// the folder's name.
fn inside(place: &str) -> &str {
    place.split_once('/').map(|(_, p)| p).unwrap_or_default()
}

/// Whether `path` is in an open part, or a folder on the way to one: a
/// later change may have made that folder, and takes it away again.
fn is_open(path: &str, open: &[String]) -> bool {
    open.iter()
        .map(|part| inside(part))
        .any(|part| under(path, part) || under(part, path))
}

/// What is at and under `place` now, apart from its open parts.
fn held(agents: &AgentsState, change: &FileChange, place: &str, open: &[String]) -> Held {
    let folder = agents.files.snapshot(&change.folder);
    let here = |path: &str| under(path, inside(place)) && !is_open(path, open);
    folder.into_iter().filter(|(path, _)| here(path)).collect()
}

/// The parts of `place` that later changes, not undone, cover: the later
/// change's place when it lies inside, the whole place otherwise.
fn covers(all: &[FileChange], at: usize, place: &str) -> Vec<String> {
    let later = all[at + 1..].iter();
    let later = later.filter(|c| !c.undone && c.folder == all[at].folder);
    let mut parts = Vec::new();
    for other in later.flat_map(places) {
        let part = match (under(other, place), under(place, other)) {
            (true, _) => other,
            (_, true) => place,
            _ => continue,
        };
        if !parts.iter().any(|p| p == part) {
            parts.push(part.to_string());
        }
    }
    parts
}

/// Note what every change seen for the first time left, and forget changes
/// that are gone. `all` is oldest first.
pub(crate) fn note(left: &mut Left, agents: &AgentsState, all: &[FileChange]) {
    left.retain(|k, _| all.iter().any(|c| key(c) == *k));
    for (at, change) in all.iter().enumerate() {
        if change.undone || left.contains_key(&key(change)) {
            continue;
        }
        let noted = |place: &str| {
            let open = covers(all, at, place);
            let held = held(agents, change, place, &open);
            Noted { held, open }
        };
        left.insert(key(change), places(change).map(noted).collect());
    }
}

/// A change was just undone: work out again which parts of each place
/// are still covered, and fill in every path that was open and no longer
/// is, from what is there now: the undo has just put it back. A folder on
/// the way to a part stays open while that part is. Call it before
/// anything else can touch the folder. `all` is oldest first, with that
/// change undone.
pub(crate) fn fill(left: &mut Left, agents: &AgentsState, all: &[FileChange]) {
    for (at, change) in all.iter().enumerate() {
        let Some(noted) = left.get_mut(&key(change)) else {
            continue;
        };
        for (place, noted) in places(change).zip(noted) {
            if noted.open.is_empty() {
                continue;
            }
            // Only what was open stays open: a part covered now lies in
            // an old part, or holds one.
            let was = std::mem::take(&mut noted.open);
            for part in covers(all, at, place) {
                let narrowed: Vec<&String> = match was.iter().any(|old| under(&part, old)) {
                    true => vec![&part],
                    false => was.iter().filter(|old| under(old, &part)).collect(),
                };
                for part in narrowed {
                    if !noted.open.contains(part) {
                        noted.open.push(part.clone());
                    }
                }
            }
            let closed = |path: &str| is_open(path, &was) && !is_open(path, &noted.open);
            let now = held(agents, change, place, &noted.open);
            noted.held.retain(|(path, _)| !closed(path));
            let filled = now.into_iter().filter(|(path, _)| closed(path));
            let filled: Held = filled.collect();
            noted.held.extend(filled);
            noted.held.sort();
        }
    }
}

/// The first place of `change` that no longer holds what the change left.
pub(crate) fn conflict(left: &Left, agents: &AgentsState, change: &FileChange) -> Option<String> {
    let noted = left.get(&key(change))?;
    let differs = |(place, noted): (&str, &Noted)| {
        let changed = noted.held != held(agents, change, place, &noted.open);
        changed.then(|| place.to_string())
    };
    places(change).zip(noted).find_map(differs)
}
