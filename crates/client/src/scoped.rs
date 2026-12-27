// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The client an app is given: every call names the app's token, so the
//! engine checks it against the app's manifest.

use isonomic_proto::{Call, Reply, Token};
use tokio::sync::watch;

use crate::{
    Agent, Agents, Blobs, Client, ClientError, Documents, Events, Files, Live, Memory, Models,
    Permissions, Settings, Skills, Sql, Subscription, WalletAsks,
};

/// A [`Client`] scoped to one app's capability token. Cheap to clone.
#[derive(Clone)]
pub struct AppClient {
    client: Client,
    token: Token,
}

impl AppClient {
    pub(crate) fn new(client: Client, token: Token) -> Self {
        Self { client, token }
    }

    /// The same app client, with calls waiting `timeout` for a reply
    /// instead of `Options::call_timeout`; `None` for no limit.
    pub fn with_call_timeout(&self, timeout: Option<std::time::Duration>) -> Self {
        Self {
            client: self.client.with_call_timeout(timeout),
            token: self.token.clone(),
        }
    }

    pub fn token(&self) -> &Token {
        &self.token
    }

    /// Whether the engine is reachable, for an app's own "reconnecting"
    /// state. Await `changed()` on it; never poll.
    pub fn live(&self) -> watch::Receiver<Live> {
        self.client.live()
    }

    /// The `models` interface, under this app's token.
    pub fn models(&self) -> Models {
        Models::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `blobs` interface, under this app's token.
    pub fn blobs(&self) -> Blobs {
        Blobs::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `memory` interface: this app's own scope, and the person's when
    /// its manifest asks for it.
    pub fn memory(&self) -> Memory {
        Memory::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `documents` interface: this app's shared documents. Needs the
    /// `documents` and `blobs` capabilities.
    pub fn documents(&self) -> Documents {
        Documents::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `shared` interface: the state of the artifacts this app reaches.
    pub fn shared(&self) -> crate::Shared {
        crate::Shared::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `events` interface, scoped to this app.
    pub fn events(&self) -> Events {
        Events::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The agents interface: this app's own sessions, presets and artifacts.
    pub fn agents(&self) -> Agents {
        Agents::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `permissions` interface: this app's linked folders, kit switches
    /// and remembered approvals, and asking the window for more.
    pub fn permissions(&self) -> Permissions {
        Permissions::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `skills` interface: the skills enabled for this app, and
    /// proposing one when the person acts.
    pub fn skills(&self) -> Skills {
        Skills::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `files` interface: the changes this app's sessions made in
    /// linked folders. Only the window undoes one.
    pub fn files(&self) -> Files {
        Files::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `settings` interface: this app's own settings.
    pub fn settings(&self) -> Settings {
        Settings::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `agent` interface: needs the `agent` capability.
    pub fn agent(&self) -> Agent {
        Agent::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `wallet` interface: asking the person to approve calls on the
    /// chain. Needs the `wallet` capability.
    pub fn wallet(&self) -> WalletAsks {
        WalletAsks::new(self.client.clone(), Some(self.token.clone()))
    }

    /// The `sql` interface, in this app's schemas.
    pub fn sql(&self) -> Sql {
        Sql::new(self.client.clone(), Some(self.token.clone()))
    }

    /// Make one call under this app's token.
    pub async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.send(Some(self.token.clone()), call, None).await
    }

    /// Make one call under this app's token whose reply opens a
    /// subscription.
    pub async fn subscribe(&self, call: Call) -> Result<(Reply, Subscription), ClientError> {
        self.client.open(Some(self.token.clone()), call).await
    }
}
