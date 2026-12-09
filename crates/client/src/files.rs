// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `files` interface: the changes sessions made in linked folders,
//! and taking one back. An app lists its own; the window lists any app's
//! and is the only one that undoes.

use std::collections::BTreeMap;

use isonomic_proto::files::{FileChange, ListChanges, UndoChange};
use isonomic_proto::{Call, Reply, Token};
use tokio::sync::watch;

use crate::{Client, ClientError};

/// The newest state the engine announced for each change, by id, since
/// this client connected. Cleared when the connection to the engine drops.
pub type FileChangeStates = BTreeMap<String, FileChange>;

/// One page of changes, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangesPage {
    pub items: Vec<FileChange>,
    /// The cursor of the page after this one; `None` on the last.
    pub next: Option<String>,
}

/// File change calls, made as the shell or under an app's token.
#[derive(Clone)]
pub struct Files {
    client: Client,
    token: Option<Token>,
}

impl Files {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self { client, token }
    }

    /// One page of changes, newest first. Under an app's token, its own
    /// (leave `app` out); the shell names the app. `session` and `folder`
    /// narrow; pass a page's `next` as `cursor` for the page after it. A
    /// session or folder that is not the app's is `not_found`.
    pub async fn changes(&self, list: ListChanges) -> Result<ChangesPage, ClientError> {
        let call = Call::FilesChanges(list);
        match self.client.send(self.token.clone(), call, None).await? {
            Reply::FileChanges { items, next } => Ok(ChangesPage { items, next }),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Shell only: take back one change of `app`, after the person acted.
    /// Answers the change as it now stands. The places it touched are as
    /// they were before it; nothing else in the folder moves. Refused,
    /// changing nothing, with `changed_since` while a later change that is
    /// not undone touched one of the same places (undo that one first),
    /// with `undo_conflict` when a place no longer holds what the change
    /// left (something else changed it since), or with `not_undoable`,
    /// `already_undone`, `folder_not_linked` or `not_found`.
    pub async fn undo(&self, app: &str, change: &str) -> Result<FileChange, ClientError> {
        self.undo_with(app, change, false).await
    }

    /// Shell only: the same undo, put over whatever is at the change's
    /// places now. For after `undo_conflict` alone, once the person was
    /// shown that the file changed since and confirmed: what is there is
    /// replaced. A later recorded change still refuses (`changed_since`).
    pub async fn undo_overwriting(
        &self,
        app: &str,
        change: &str,
    ) -> Result<FileChange, ClientError> {
        self.undo_with(app, change, true).await
    }

    async fn undo_with(
        &self,
        app: &str,
        change: &str,
        overwrite: bool,
    ) -> Result<FileChange, ClientError> {
        let call = Call::FilesUndo(UndoChange {
            app: app.into(),
            change: change.to_string(),
            overwrite,
        });
        match self.client.send(self.token.clone(), call, None).await? {
            Reply::Undone(change) => Ok(*change),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Every `file_change` event, folded by id: new changes, and changes
    /// that were undone or can no longer be. The engine sends them to the
    /// shell while it holds a status subscription. Await `changed()`; never
    /// poll. Empty after a reconnect: call [`changes`](Self::changes) then.
    /// An app's changes leave it when this client purges the app's
    /// sessions, since no event says a change is gone.
    pub fn announced(&self) -> watch::Receiver<FileChangeStates> {
        self.client.files_live.clone()
    }
}
