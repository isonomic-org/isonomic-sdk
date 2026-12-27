// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `shared` interface: the `shared` scope of a view, one store
//! per artifact, the same for every viewer and kept live between them. An
//! artifact's state is its app's own, as settings are: an app reaches only
//! its own and needs no capability; the shell names the app.
//!
//! Every viewer holds a copy. It opens the artifact's state, takes every
//! write that still counts and a replica number of its own, sends its own
//! writes and hears the others'. The engine keeps the writes that still
//! count by the rules below ([`Store`]), so a copy that joins late gets a
//! bounded record, not the whole history.
//!
//! The rules, the same on every copy and in the engine:
//!
//! - Writes are ordered by their [`Stamp`]: clock, then replica.
//! - Of two writes to the same path, the greater stamp wins.
//! - A `set` hides every write at or under its path with a smaller stamp.
//! - A `fill` (a viewer's starting record) only adds missing fields, so it
//!   never undoes a write; a later `set` of the whole record hides it.
//! - A write heard twice, or one a later write hides, changes nothing.

use serde::{Deserialize, Serialize};

use crate::agents::{AppId, ArtifactId};
use crate::{ErrorCode, Json, WireError};

/// The greatest clock a write may carry. A copy never moves its own clock
/// past it, so a broken copy cannot stop the others'.
pub const MAX_CLOCK: u64 = u64::MAX / 2;
/// The most the writes that still count may take, encoded. So the whole
/// state always fits in the answer to `shared.open`.
pub const MAX_STATE_BYTES: usize = 256 * 1024;
/// The most one `shared.write` may carry, encoded.
pub const MAX_WRITE_BYTES: usize = 64 * 1024;
/// How deep a path may go.
pub const MAX_PATH_DEPTH: usize = 32;
/// The longest a path segment may be, in bytes.
pub const MAX_SEGMENT_BYTES: usize = 256;
/// How far a write's clock may run past the greatest clock already kept
/// for the artifact. A copy's clock moves past every stamp it has heard
/// and one step for each write of its own, so an honest copy stays well
/// inside it; a broken one cannot push every copy's clock to the end.
pub const MAX_CLOCK_STEP: u64 = 1 << 20;
/// How many artifacts' shared state one app may keep.
pub const MAX_ARTIFACTS: usize = 1024;

/// Orders writes: by `clock`, then by `replica`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Stamp {
    pub clock: u64,
    pub replica: u64,
}

/// What a write does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum WriteKind {
    /// Replace the value at the path.
    Set,
    /// Add the fields of the value that are missing, at any depth. Only at
    /// the root, with a record.
    Fill,
    /// A kind from a newer build. The engine refuses it.
    #[serde(other)]
    Unrecognized,
}

/// One write to an artifact's shared state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateWrite {
    /// Field names from the root of `shared`; empty for the whole record.
    pub path: Vec<String>,
    pub value: Json,
    pub kind: WriteKind,
    pub stamp: Stamp,
}

impl StateWrite {
    /// Whether `other` takes this write's place: it sets this path or one
    /// above it, later.
    pub fn hidden_by(&self, other: &StateWrite) -> bool {
        other.kind == WriteKind::Set
            && other.stamp > self.stamp
            && self.path.starts_with(&other.path)
    }

    fn encoded_len(&self) -> usize {
        serde_json::to_vec(self).map_or(usize::MAX, |bytes| bytes.len())
    }
}

/// `shared.open`: the artifact's state and its live stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenState {
    /// The shell's alone: open an app's artifact. Absent, the caller's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
    /// The id the app gave the artifact; 1 to [`MAX_ARTIFACT_BYTES`].
    pub artifact: ArtifactId,
}

/// The longest an artifact id may be, in bytes.
pub const MAX_ARTIFACT_BYTES: usize = 128;

/// The engine's check on the id `shared.open` names.
pub fn check_artifact(artifact: &ArtifactId) -> Result<(), WireError> {
    let len = artifact.as_str().len();
    if len == 0 || len > MAX_ARTIFACT_BYTES {
        return Err(bad("an artifact id is 1 to 128 bytes"));
    }
    Ok(())
}

/// `shared.write`: writes made on an open copy, oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WriteState {
    pub subscription: u64,
    pub writes: Vec<StateWrite>,
}

/// `shared.close`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseState {
    pub subscription: u64,
}

/// The answer to `shared.open`: `shared_writes` events follow
/// on `subscription`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    pub subscription: u64,
    /// This copy's number. The engine never gives it out again for this
    /// artifact; every write this copy makes carries it.
    pub replica: u64,
    /// Every write that still counts, oldest first.
    pub writes: Vec<StateWrite>,
}

/// `shared_writes`: writes another copy made, oldest first. A
/// copy never hears its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Writes {
    pub writes: Vec<StateWrite>,
}

fn bad(message: impl Into<String>) -> WireError {
    WireError::new(ErrorCode::BadRequest, message)
}

/// The engine's checks on one `shared.write` from the copy numbered
/// `replica`: known kinds, its own replica number, a clock from 1 to
/// [`MAX_CLOCK`], a `fill` only at the root with a record, paths within
/// the limits, and the call within [`MAX_WRITE_BYTES`] (`too_large`).
pub fn check_writes(replica: u64, writes: &[StateWrite]) -> Result<(), WireError> {
    let mut bytes = 0usize;
    for w in writes {
        if w.stamp.replica != replica {
            return Err(bad("a copy writes under its own replica number"));
        }
        if w.stamp.clock == 0 || w.stamp.clock > MAX_CLOCK {
            return Err(bad("a write's clock is from 1 to MAX_CLOCK"));
        }
        match w.kind {
            WriteKind::Set => {}
            WriteKind::Fill if w.path.is_empty() && w.value.0.is_object() => {}
            WriteKind::Fill => return Err(bad("a fill is a record at the root")),
            WriteKind::Unrecognized => return Err(bad("unknown write kind")),
        }
        if w.path.len() > MAX_PATH_DEPTH {
            return Err(bad("a path is at most 32 fields deep"));
        }
        if w.path
            .iter()
            .any(|s| s.is_empty() || s.len() > MAX_SEGMENT_BYTES)
        {
            return Err(bad("a path field is 1 to 256 bytes"));
        }
        bytes = bytes.saturating_add(w.encoded_len());
    }
    if bytes > MAX_WRITE_BYTES {
        let message = format!("one write call carries at most {MAX_WRITE_BYTES} bytes");
        return Err(WireError::new(ErrorCode::TooLarge, message));
    }
    Ok(())
}

/// One artifact's shared state as the engine keeps it: the writes that
/// still count, their encoded size, and the next replica number to give
/// out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    writes: Vec<StateWrite>,
    bytes: usize,
    next_replica: u64,
}

impl Store {
    /// A number for a copy that opens the state, never given out before.
    pub fn replica(&mut self) -> u64 {
        self.next_replica += 1;
        self.next_replica
    }

    /// Every write that still counts, oldest first.
    pub fn writes(&self) -> &[StateWrite] {
        &self.writes
    }

    /// The writes that still count, encoded.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The greatest clock a write kept here carries; 0 when empty. A
    /// write that hides another has a greater stamp, so this never falls.
    pub fn clock(&self) -> u64 {
        self.writes.last().map_or(0, |w| w.stamp.clock)
    }

    /// Take in writes already checked with [`check_writes`]. Gives the
    /// ones kept, for the other copies. Nothing is kept if a write's clock
    /// runs more than [`MAX_CLOCK_STEP`] past every clock kept before the call
    /// (`bad_request`), or the state would pass [`MAX_STATE_BYTES`]
    /// (`too_large`).
    pub fn apply(&mut self, writes: Vec<StateWrite>) -> Result<Vec<StateWrite>, WireError> {
        let mut next = self.clone();
        let mut kept = Vec::new();
        // From the clock before the call, so a call of many writes cannot
        // walk it further.
        let bound = self.clock().saturating_add(MAX_CLOCK_STEP);
        for w in writes {
            if w.stamp.clock > bound {
                return Err(bad("a write's clock runs too far past the others'"));
            }
            if next.take(&w) {
                kept.push(w);
            }
        }
        if next.bytes > MAX_STATE_BYTES {
            let message = format!("shared state is at most {MAX_STATE_BYTES} bytes");
            return Err(WireError::new(ErrorCode::TooLarge, message));
        }
        // A later write of the same call may have hidden an earlier one:
        // pass on only what is still kept.
        kept.retain(|w| next.writes.iter().any(|o| o.stamp == w.stamp));
        *self = next;
        Ok(kept)
    }

    /// Keep `w` (by stamp) unless it is known or hidden; drop what it
    /// hides. True if kept.
    fn take(&mut self, w: &StateWrite) -> bool {
        if self
            .writes
            .iter()
            .any(|o| o.stamp == w.stamp || w.hidden_by(o))
        {
            return false;
        }
        let mut dropped = 0;
        self.writes.retain(|o| {
            let hidden = o.hidden_by(w);
            if hidden {
                dropped += o.encoded_len();
            }
            !hidden
        });
        let at = self.writes.partition_point(|o| o.stamp < w.stamp);
        self.writes.insert(at, w.clone());
        self.bytes = self.bytes - dropped + w.encoded_len();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(path: &[&str], value: serde_json::Value, clock: u64, replica: u64) -> StateWrite {
        StateWrite {
            path: path.iter().map(|s| s.to_string()).collect(),
            value: Json(value),
            kind: WriteKind::Set,
            stamp: Stamp { clock, replica },
        }
    }

    #[test]
    fn the_greater_stamp_wins_in_any_order() {
        let a = set(&["seats"], 1.into(), 3, 1);
        let b = set(&["seats"], 2.into(), 3, 2);
        let mut one = Store::default();
        one.apply(vec![a.clone(), b.clone()]).unwrap();
        let mut two = Store::default();
        two.apply(vec![b.clone()]).unwrap();
        assert!(two.apply(vec![a]).unwrap().is_empty());
        assert_eq!(one.writes(), two.writes());
        assert_eq!(one.writes(), &[b]);
    }

    #[test]
    fn a_set_hides_what_is_under_it_and_later_writes_stay_on_top() {
        let inner = set(&["a", "b"], 1.into(), 1, 1);
        let outer = set(&["a"], serde_json::json!({}), 2, 2);
        let after = set(&["a", "c"], 3.into(), 3, 1);
        let mut store = Store::default();
        store
            .apply(vec![inner, outer.clone(), after.clone()])
            .unwrap();
        assert_eq!(store.writes(), &[outer, after]);
    }

    #[test]
    fn a_write_heard_twice_changes_nothing() {
        let w = set(&["x"], 1.into(), 1, 1);
        let mut store = Store::default();
        assert_eq!(store.apply(vec![w.clone()]).unwrap().len(), 1);
        assert!(store.apply(vec![w]).unwrap().is_empty());
        assert_eq!(store.writes().len(), 1);
    }

    #[test]
    fn a_clock_far_past_the_others_is_refused_and_keeps_nothing() {
        let mut store = Store::default();
        store.apply(vec![set(&["a"], 1.into(), 10, 1)]).unwrap();
        let near = set(&["c"], 3.into(), 11, 2);
        let far = set(&["b"], 2.into(), 11 + MAX_CLOCK_STEP + 1, 2);
        let error = store.apply(vec![near, far]).unwrap_err();
        assert_eq!(error.code, ErrorCode::BadRequest);
        assert_eq!(store.writes().len(), 1);
        let edge = set(&["b"], 2.into(), 10 + MAX_CLOCK_STEP, 2);
        assert_eq!(store.apply(vec![edge]).unwrap().len(), 1);
    }

    #[test]
    fn a_write_hidden_later_in_the_same_call_is_not_passed_on() {
        let inner = set(&["a", "b"], 1.into(), 1, 1);
        let outer = set(&["a"], 2.into(), 2, 1);
        let mut store = Store::default();
        let kept = store.apply(vec![inner, outer.clone()]).unwrap();
        assert_eq!(kept, [outer]);
        let bytes: usize = store.writes().iter().map(StateWrite::encoded_len).sum();
        assert_eq!(store.bytes(), bytes, "the running count matches");
    }

    #[test]
    fn replica_numbers_are_never_given_twice() {
        let mut store = Store::default();
        assert_eq!((store.replica(), store.replica()), (1, 2));
    }

    #[test]
    fn checks_refuse_what_the_rules_forbid() {
        let own = set(&["x"], 1.into(), 1, 7);
        assert!(check_writes(7, std::slice::from_ref(&own)).is_ok());
        assert!(check_writes(8, std::slice::from_ref(&own)).is_err());
        let zero = set(&["x"], 1.into(), 0, 7);
        assert!(check_writes(7, &[zero]).is_err());
        let late = set(&["x"], 1.into(), MAX_CLOCK + 1, 7);
        assert!(check_writes(7, &[late]).is_err());
        let mut fill = set(&["x"], serde_json::json!({}), 1, 7);
        fill.kind = WriteKind::Fill;
        assert!(check_writes(7, std::slice::from_ref(&fill)).is_err());
        fill.path.clear();
        assert!(check_writes(7, &[fill]).is_ok());
        let blank = set(&[""], 1.into(), 1, 7);
        assert!(check_writes(7, &[blank]).is_err());
        let big = set(&["x"], "y".repeat(MAX_WRITE_BYTES).into(), 1, 7);
        let error = check_writes(7, &[big]).unwrap_err();
        assert_eq!(error.code, ErrorCode::TooLarge);
    }

    #[test]
    fn nothing_is_kept_past_the_state_limit() {
        let mut store = Store::default();
        let chunk = "y".repeat(MAX_WRITE_BYTES - 100);
        for (i, clock) in (1..=3).enumerate() {
            let w = set(&[&format!("f{i}")], chunk.clone().into(), clock, 1);
            store.apply(vec![w]).unwrap();
        }
        let before = store.writes().to_vec();
        let more = set(&["f3"], chunk.clone().into(), 4, 1);
        store.apply(vec![more.clone()]).unwrap();
        let last = set(&["f4"], chunk.into(), 5, 1);
        let error = store.apply(vec![last]).unwrap_err();
        assert_eq!(error.code, ErrorCode::TooLarge);
        assert_eq!(store.writes().len(), before.len() + 1);
        // Overwriting a path does not grow the state.
        let again = set(&["f3"], "small".into(), 6, 1);
        store.apply(vec![again]).unwrap();
        assert!(store.bytes() < MAX_STATE_BYTES);
    }
}
