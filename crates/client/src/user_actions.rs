// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The shell's user-action calls: the window mints the person's token when
//! they decide an approval or answer a question, for the app that passes it
//! on.

use isonomic_proto::agents::*;
use isonomic_proto::{Call, Reply};

use super::Agents;
use crate::ClientError;

impl Agents {
    /// Shell only: the user-action token for a person's decision on
    /// `approval` in `session`, for `app` to pass to `decide` (the shell's
    /// own when `None`). The window calls this when the person acts.
    pub async fn user_action(
        &self,
        session: &SessionId,
        approval: &ApprovalId,
        app: Option<&str>,
    ) -> Result<UserActionToken, ClientError> {
        let call = Call::ApprovalsUserAction(MintUserAction {
            session: session.clone(),
            approval: approval.clone(),
            app: app.map(AppId::from),
        });
        match self.call(call).await? {
            Reply::UserAction { token } => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Shell only: the user-action token for a person's answer to the open
    /// `question` of `session`, for `app` to pass to `answer` (the shell's
    /// own when `None`). The window calls this when the person answers.
    pub async fn question_user_action(
        &self,
        session: &SessionId,
        question: &QuestionId,
        app: Option<&str>,
    ) -> Result<UserActionToken, ClientError> {
        let call = Call::QuestionsUserAction(MintAnswerAction {
            session: session.clone(),
            question: question.clone(),
            app: app.map(AppId::from),
        });
        match self.call(call).await? {
            Reply::UserAction { token } => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}
