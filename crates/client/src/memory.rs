// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `memory` interface: what the person asked Isonomic to remember. The
//! window lists, searches, edits and forgets every memory; an app reaches
//! its own scope, and the person's when its manifest asks for it. An app's
//! writes carry the person's user-action token.

use isonomic_proto::agents::UserActionToken;
use isonomic_proto::memory::{
    AddMemory, ConfigureMemory, EditMemory, ExportMemories, ExportPage, ForgetMemory, GetMemory,
    GetMemorySettings, ListMemories, Memory as Entry, MemoryChange, MemoryDetail, MemoryId,
    MemoryKind, MemoryPage, MemoryRef, MemorySettings, MintMemoryAction, ResetMemories,
    ResolveMemory, Resolved, Scope, SubscribeMemory,
};
use isonomic_proto::{Call, Event, Reply, Token};

use crate::{Client, ClientError, Subscription};

/// Memory calls, made as the shell or under an app's token.
#[derive(Clone)]
pub struct Memory {
    client: Client,
    token: Option<Token>,
}

fn token(user_action: Option<&UserActionToken>) -> Option<UserActionToken> {
    user_action.cloned()
}

impl Memory {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self { client, token }
    }

    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.send(self.token.clone(), call, None).await
    }

    async fn entry(&self, call: Call) -> Result<Entry, ClientError> {
        match self.call(call).await? {
            Reply::Memory(entry) => Ok(*entry),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// One page of the memories the caller reaches, narrowed by `list`'s
    /// scope, kind and query. Pass the page's `next` as `after` for the
    /// next page.
    pub async fn list(&self, list: ListMemories) -> Result<MemoryPage, ClientError> {
        match self.call(Call::MemoryList(list)).await? {
            Reply::Memories(page) => Ok(page),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// One memory with every revision still kept. `not_found` for one the
    /// caller does not reach.
    pub async fn get(&self, id: &MemoryId) -> Result<MemoryDetail, ClientError> {
        let call = Call::MemoryGet(GetMemory { id: id.clone() });
        match self.call(call).await? {
            Reply::MemoryDetail(detail) => Ok(*detail),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Save the person's own words in `scope`. The same text already there
    /// answers that memory. An app passes the person's `user_action`
    /// token; without one the engine refuses with `missing_user_action`.
    /// Text the engine never stores is `memory_refused`.
    pub async fn add(
        &self,
        scope: Scope,
        kind: MemoryKind,
        text: &str,
        user_action: Option<&UserActionToken>,
    ) -> Result<Entry, ClientError> {
        let text = text.to_string();
        let user_action = token(user_action);
        let add = AddMemory {
            text,
            kind,
            scope,
            user_action,
        };
        self.entry(Call::MemoryAdd(add)).await
    }

    /// A new revision with `text` or `kind` changed; `None` keeps it.
    pub async fn edit(
        &self,
        id: &MemoryId,
        text: Option<&str>,
        kind: Option<MemoryKind>,
        user_action: Option<&UserActionToken>,
    ) -> Result<Entry, ClientError> {
        let edit = EditMemory {
            id: id.clone(),
            text: text.map(str::to_string),
            kind,
            user_action: token(user_action),
        };
        self.entry(Call::MemoryEdit(edit)).await
    }

    /// Delete a memory, every revision and its salts.
    pub async fn forget(
        &self,
        id: &MemoryId,
        user_action: Option<&UserActionToken>,
    ) -> Result<(), ClientError> {
        let id = id.clone();
        let user_action = token(user_action);
        let call = Call::MemoryForget(ForgetMemory { id, user_action });
        match self.call(call).await? {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Forget every memory in `scope`; answers how many. An app resets
    /// only its own scope.
    pub async fn reset(
        &self,
        scope: Scope,
        user_action: Option<&UserActionToken>,
    ) -> Result<u64, ClientError> {
        let user_action = token(user_action);
        let call = Call::MemoryReset(ResetMemories { scope, user_action });
        match self.call(call).await? {
            Reply::Forgotten { count } => Ok(count),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The text a session's `memory_ref` names. `not_found` once it is
    /// forgotten, or outside the caller's scopes: show "memory deleted".
    pub async fn resolve(&self, reference: &MemoryRef) -> Result<Resolved, ClientError> {
        let reference = reference.clone();
        match self
            .call(Call::MemoryResolve(ResolveMemory { reference }))
            .await?
        {
            Reply::Resolved(resolved) => Ok(resolved),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Every change in `scope` (every scope the caller reaches when
    /// `None`), as it happens: a chat saving a memory, the editor
    /// forgetting one.
    pub async fn subscribe(&self, scope: Option<Scope>) -> Result<MemoryStream, ClientError> {
        let call = Call::MemorySubscribe(SubscribeMemory { scope });
        let (_, events) = self.client.open(self.token.clone(), call).await?;
        Ok(MemoryStream {
            events,
            behind: false,
            client: self.client.clone(),
            token: self.token.clone(),
        })
    }

    /// Shell only: one page of whole memories with their revisions, for
    /// the person's export.
    pub async fn export(
        &self,
        scope: Option<Scope>,
        after: Option<&str>,
    ) -> Result<ExportPage, ClientError> {
        let after = after.map(str::to_string);
        match self
            .call(Call::MemoryExport(ExportMemories { scope, after }))
            .await?
        {
            Reply::MemoryExport(page) => Ok(page),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Shell only: the person's memory switches.
    pub async fn settings(&self) -> Result<MemorySettings, ClientError> {
        self.settings_call(Call::MemorySettings(GetMemorySettings {}))
            .await
    }

    /// Shell only: change the switches; `None` keeps one.
    pub async fn configure(&self, enabled: Option<bool>) -> Result<MemorySettings, ClientError> {
        self.settings_call(Call::MemoryConfigure(ConfigureMemory { enabled }))
            .await
    }

    async fn settings_call(&self, call: Call) -> Result<MemorySettings, ClientError> {
        match self.call(call).await? {
            Reply::MemorySettings(settings) => Ok(settings),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Shell only: the person's token for one memory write by `app`, minted
    /// when the person acts in it.
    pub async fn user_action(&self, app: &str) -> Result<UserActionToken, ClientError> {
        let app = app.into();
        match self
            .call(Call::MemoryUserAction(MintMemoryAction { app }))
            .await?
        {
            Reply::UserAction { token } => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}

/// Live memory changes. Dropping it unsubscribes.
pub struct MemoryStream {
    events: Subscription,
    /// The engine said it dropped changes for this stream.
    behind: bool,
    client: Client,
    token: Option<Token>,
}

impl MemoryStream {
    pub fn subscription(&self) -> u64 {
        self.events.id()
    }

    /// Whether it ended because changes were missed: it was not read fast
    /// enough here (see [`crate::MAX_QUEUED`]), or the engine fell behind
    /// and sent `memory_behind`. List again and subscribe again to catch
    /// up.
    pub fn overflowed(&self) -> bool {
        self.behind || self.events.overflowed()
    }

    /// Why the engine ended the stream with `subscription_ended`, once it
    /// has (a revoked token, an engine shutting down).
    pub fn ended(&self) -> Option<isonomic_proto::SubscriptionEndReason> {
        self.events.ended()
    }

    /// The next change; `None` once the connection drops, the engine ends
    /// the stream (`ended` then says why) or the stream overflowed. List
    /// and subscribe again then.
    pub async fn next(&mut self) -> Option<MemoryChange> {
        if self.behind {
            return None;
        }
        loop {
            match self.events.next().await? {
                Event::MemoryChanged(change) => return Some(*change),
                Event::MemoryBehind {} => {
                    self.behind = true;
                    return None;
                }
                _ => continue,
            }
        }
    }
}

impl std::fmt::Debug for MemoryStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MemoryStream({})", self.events.id())
    }
}

impl Drop for MemoryStream {
    fn drop(&mut self) {
        if !self.events.release() {
            return;
        }
        let call = Call::MemoryUnsubscribe {
            subscription: self.events.id(),
        };
        self.client
            .send_now(self.events.connection(), self.token.clone(), call);
    }
}
