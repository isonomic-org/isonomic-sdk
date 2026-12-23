// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The shell's user-action calls: the window mints the person's token when
//! they decide an approval, answer a question or an ask card, or act on a
//! shown component, for the app that passes it on. And sending a component
//! action with its token.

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

    /// Shell only: the user-action token for a person's answer to the open
    /// ask call `call` of `session` (`CallTarget::Result`, for
    /// `ClientToolResult::user_action`), or action on the shown component of
    /// `call` (`CallTarget::Action`, for [`Self::send_action`]), for `app`
    /// (the shell's own when `None`). The window calls this when the person
    /// acts.
    pub async fn call_user_action(
        &self,
        session: &SessionId,
        call: &CallId,
        target: CallTarget,
        app: Option<&str>,
    ) -> Result<UserActionToken, ClientError> {
        let call = Call::CallsUserAction(MintCallAction {
            session: session.clone(),
            call: call.clone(),
            target,
            app: app.map(AppId::from),
        });
        match self.call(call).await? {
            Reply::UserAction { token } => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Send a message that holds a component action, with the person's
    /// token for it (`call_user_action` with `CallTarget::Action`). `true`
    /// when it waits behind a running turn.
    pub async fn send_action(
        &self,
        session: &SessionId,
        content: Vec<Block>,
        user_action: UserActionToken,
    ) -> Result<bool, ClientError> {
        let call = Call::SessionsSend(SendInput {
            session: session.clone(),
            content,
            client_ref: None,
            user_action: Some(user_action),
        });
        match self.call(call).await? {
            Reply::Accepted { queued } => Ok(queued),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}
