// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Minting the person's token for an act on one call: answering an open
//! ask call (`tools.user_action`, spent by `tools.result`) or acting on a
//! shown component (`sessions.user_action`, spent by `sessions.send`).

use serde::{Deserialize, Serialize};

use super::{AppId, CallId, SessionId};

/// `tools.user_action` and `sessions.user_action`, shell only: the window
/// mints the token when the person answers an ask card or acts on a shown
/// component, and hands it to the app that will send it. The engine binds
/// it to this session, this call, this kind of act and this app, for one
/// use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MintCallAction {
    pub session: SessionId,
    pub call: CallId,
    /// The app that will send the answer or the action; absent for the
    /// shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
}
