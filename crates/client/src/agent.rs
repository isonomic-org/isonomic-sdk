// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `agent` interface: the personal assistant's channels, threads and
//! messages, read through the engine's agent service.

use isonomic_proto::agent::{
    Channel, ChannelId, ChannelKind, ListChannels, ListMessages, ListThreads, MessageId,
    MessagePage, Place, Thread,
};
use isonomic_proto::{Call, Reply, Token};

use crate::{Client, ClientError};

/// Read calls on the person's assistant. Needs the `agent` capability (the
/// shell needs none).
#[derive(Clone)]
pub struct Agent {
    client: Client,
    token: Option<Token>,
}

impl Agent {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self { client, token }
    }

    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.send(self.token.clone(), call, None).await
    }

    /// The person's channels, main first. The engine makes the main channel
    /// on the first call, so a fresh engine answers with it alone.
    /// `archived` lists archived channels too.
    pub async fn channels(&self, archived: bool) -> Result<Vec<Channel>, ClientError> {
        match self
            .call(Call::AgentChannels(ListChannels { archived }))
            .await?
        {
            Reply::AgentChannels(items) => Ok(items),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The main channel.
    pub async fn main(&self) -> Result<Channel, ClientError> {
        let channels = self.channels(false).await?;
        let main = channels.into_iter().find(|c| c.kind == ChannelKind::Main);
        main.ok_or(ClientError::UnexpectedReply)
    }

    /// The threads of one channel, oldest first.
    pub async fn threads(&self, channel: &ChannelId) -> Result<Vec<Thread>, ClientError> {
        let call = Call::AgentThreads(ListThreads {
            channel: channel.clone(),
        });
        match self.call(call).await? {
            Reply::AgentThreads(items) => Ok(items),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// One page of a place's messages, oldest first: the newest page, or
    /// the one written just before `before`. `limit` 0 is the engine's
    /// default page size.
    pub async fn messages(
        &self,
        place: Place,
        before: Option<MessageId>,
        limit: u32,
    ) -> Result<MessagePage, ClientError> {
        let call = Call::AgentMessages(ListMessages {
            place,
            before,
            limit,
        });
        match self.call(call).await? {
            Reply::AgentMessages(page) => Ok(page),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}
