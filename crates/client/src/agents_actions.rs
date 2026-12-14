// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shell only: minting the person's token for an act on one call of a
//! session, an ask card's answer or an action on a shown component.

use isonomic_proto::agents::{AppId, CallId, MintCallAction, SessionId, UserActionToken};
use isonomic_proto::{Call, Reply};

use crate::{Agents, ClientError};

fn mint(session: &SessionId, call: &CallId, app: Option<&str>) -> MintCallAction {
    MintCallAction {
        session: session.clone(),
        call: call.clone(),
        app: app.map(AppId::from),
    }
}

impl Agents {
    /// Shell only: the person answered the ask card of `call`. The token is
    /// for `app` (the shell when `None`) to carry on the `tools.result`
    /// that answers it with values.
    pub async fn result_action(
        &self,
        session: &SessionId,
        call: &CallId,
        app: Option<&str>,
    ) -> Result<UserActionToken, ClientError> {
        let call = Call::ToolsUserAction(mint(session, call, app));
        self.token_reply(call).await
    }

    /// Shell only: the person acted on the component shown by `call`. The
    /// token is for `app` (the shell when `None`) to carry on the
    /// `sessions.send` that holds the action.
    pub async fn component_action(
        &self,
        session: &SessionId,
        call: &CallId,
        app: Option<&str>,
    ) -> Result<UserActionToken, ClientError> {
        let call = Call::SessionsUserAction(mint(session, call, app));
        self.token_reply(call).await
    }

    async fn token_reply(&self, call: Call) -> Result<UserActionToken, ClientError> {
        match self.call(call).await? {
            Reply::UserAction { token } => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}
