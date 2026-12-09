// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `files` interface: the changes agent sessions made in linked
//! folders, and taking one back.
//!
//! Every change a files tool makes is one [`FileChange`]: a write, an
//! edit, a move or a move to the Trash, tied to the session and the call
//! that made it. `files.changes` lists them, newest first; `files.undo`
//! puts the places one change touched back as they were, and nothing
//! else. An undo never replaces a later change: while a later change that
//! is not undone touched any of the same places, it is refused with
//! `changed_since` and changes nothing.
//!
//! An app lists its own changes; the window lists any app's. Only the
//! window undoes: it calls `files.undo` after the person acts.
//!
//! Everything a client decodes here is tolerant: a kind from a newer
//! engine decodes as `unrecognized`.

use serde::{Deserialize, Serialize};

use crate::agents::{AppId, CallId, SessionId};

/// The largest page `files.changes` answers.
pub const MAX_CHANGES_PAGE: u32 = 200;

/// The page size when `limit` is zero or absent.
pub const DEFAULT_CHANGES_PAGE: u32 = 50;

/// What a change did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChangeKind {
    /// A file was created or replaced, or text was added to its end.
    Write,
    /// One place in a file's text was replaced.
    Edit,
    /// A file or folder moved from `path` to `to`, inside one linked
    /// folder.
    Move,
    /// A file or folder moved to the Trash.
    Trash,
    /// A kind from a newer engine.
    #[serde(other)]
    Unrecognized,
}

/// One change a session made in a linked folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    /// Minted by the engine, for `files.undo`. Opaque: never take it
    /// apart.
    pub id: String,
    /// The app whose session made the change.
    pub app: AppId,
    /// The session that made it.
    pub session: SessionId,
    /// The tool call that made it: the `call` of the session's
    /// `tool.call` and `tool.result` events.
    pub call: CallId,
    /// The linked folder's id, as `permissions.list` gives it.
    pub folder: String,
    /// The place it changed, as the person and the model name it: the
    /// folder's name, then the path inside it (`Design/notes.md`).
    pub path: String,
    /// For a move: where it went, named the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub kind: ChangeKind,
    /// When it was made, in milliseconds since the Unix epoch.
    pub at: u64,
    /// Whether the engine holds what an undo needs. `false` for a change
    /// the engine could not keep the earlier state of (a file over the
    /// size it keeps, a folder where it keeps nothing) and for a change in
    /// a folder that is no longer linked: list it, and offer no undo.
    pub reversible: bool,
    /// Whether it was undone. An undone change is never undone again.
    pub undone: bool,
}

impl FileChange {
    /// Whether to offer the person an undo for it: the engine holds what
    /// the undo needs and it was not undone yet. The undo may still wait
    /// for a later change on the same places (`changed_since`).
    pub fn can_undo(&self) -> bool {
        self.reversible && !self.undone
    }
}

fn zero32(n: &u32) -> bool {
    *n == 0
}

/// Params of `files.changes`. `session` and `folder` narrow; neither means
/// every change of the app's sessions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListChanges {
    /// Whose changes. An app's own when absent; the shell must name one,
    /// and only the shell names another app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
    /// Only this session's changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionId>,
    /// Only changes in this linked folder, by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Page size; 0 means [`DEFAULT_CHANGES_PAGE`], and no page is longer
    /// than [`MAX_CHANGES_PAGE`].
    #[serde(default, skip_serializing_if = "zero32")]
    pub limit: u32,
}

impl ListChanges {
    /// How many changes a page holds at most.
    pub fn page(&self) -> usize {
        let limit = match self.limit {
            0 => DEFAULT_CHANGES_PAGE,
            n => n.min(MAX_CHANGES_PAGE),
        };
        limit as usize
    }
}

/// Params of `files.undo`, shell only: take back one change of `app`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoChange {
    pub app: AppId,
    /// The change's `id`.
    pub change: String,
    /// Put the earlier state back even where a place no longer holds what
    /// the change left (`undo_conflict` otherwise). Only after the person
    /// was shown that the file changed since and confirmed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub overwrite: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_from_a_newer_engine_still_decodes() {
        let json = r#"{"id":"change-9","app":"com.isonomic.chat","session":"s-1",
            "call":"c-4","folder":"folder-1","path":"Design/a.md","kind":"copy",
            "at":1,"reversible":true,"undone":false,"later":1}"#;
        let got: FileChange = serde_json::from_str(json).unwrap();
        assert_eq!(got.kind, ChangeKind::Unrecognized);
        assert!(got.can_undo());
    }

    #[test]
    fn an_undo_is_offered_only_for_a_kept_change_not_yet_undone() {
        let json = r#"{"id":"change-1","app":"a","session":"s","call":"c",
            "folder":"f","path":"D/a","kind":"write","at":1,
            "reversible":true,"undone":false}"#;
        let change: FileChange = serde_json::from_str(json).unwrap();
        assert!(change.can_undo());
        let undone = FileChange {
            undone: true,
            ..change.clone()
        };
        let kept_nothing = FileChange {
            reversible: false,
            ..change
        };
        assert!(!undone.can_undo() && !kept_nothing.can_undo());
    }

    #[test]
    fn a_page_is_fifty_by_default_and_never_over_the_most() {
        let page = |limit| ListChanges {
            limit,
            ..Default::default()
        };
        assert_eq!(page(0).page(), 50);
        assert_eq!(page(7).page(), 7);
        assert_eq!(page(9_999).page(), 200);
    }
}
