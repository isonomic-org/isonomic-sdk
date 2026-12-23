// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The window's calls that mint a person's user-action token
//! (`docs/interfaces/user-actions.md`). All are shell only.

use serde::{Deserialize, Serialize};

use super::{AppId, ApprovalId, CallId, QuestionId, SessionId};

/// `approvals.user_action`, shell only: the window mints the token when the
/// person acts on an approval, and hands it to the app that will decide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MintUserAction {
    pub session: SessionId,
    pub approval: ApprovalId,
    /// The app that will call `approvals.decide`; absent for the shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
}

/// `questions.user_action`, shell only: the window mints the token when the
/// person answers an open question, and hands it to the app that will call
/// `questions.answer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MintAnswerAction {
    pub session: SessionId,
    pub question: QuestionId,
    /// The app that will call `questions.answer`; absent for the shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
}

/// What a person acts on through a call of the model's
/// (`calls.user_action`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallTarget {
    /// Answering an open ask call with values: the token goes on
    /// `tools.result`.
    Result,
    /// Acting on a shown component that lists actions: the token goes on
    /// the `sessions.send` that carries the action.
    Action,
}

/// `calls.user_action`, shell only: the window mints the token when the
/// person answers an ask component (`result`) or acts on a shown one
/// (`action`), and hands it to the app that will send it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MintCallAction {
    pub session: SessionId,
    pub call: CallId,
    pub target: CallTarget,
    /// The app that will send the answer or the action; absent for the
    /// shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
}
