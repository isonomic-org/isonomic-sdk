// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `agent` interface of the in-memory engine: the assistant's channels,
//! threads and messages, kept for the engine's life. The main channel is
//! made on the first `agent.*` call, as the engine's agent service does;
//! a test adds the rest through [`FakeAgent`].

use std::sync::Arc;

use isonomic_proto::agent::{
    page_size, Channel, ChannelId, ChannelKind, Message, MessageId, MessagePage, Place, Thread,
};
use isonomic_proto::{Call, ErrorCode, Reply, WireError, MAX_FRAME_BYTES};

use crate::State;

/// The id the test engine gives the main channel.
pub const MAIN_CHANNEL: &str = "ch_00000000000000000000000MAIN";

/// When the test engine's main channel was made, in Unix milliseconds.
pub const MAIN_CREATED_AT: i64 = 1_700_000_000_000;

/// Room left in a frame for the envelope and the page's own fields.
const PAGE_SLACK: usize = 4096;

#[derive(Default)]
pub(crate) struct AgentState {
    /// In the order they were made; main first once it exists.
    channels: Vec<Channel>,
    threads: Vec<Thread>,
    /// Every message, in the order it was written.
    messages: Vec<Message>,
}

impl AgentState {
    /// Make the main channel if there is none yet.
    fn open(&mut self) {
        if self.channels.iter().any(|c| c.kind == ChannelKind::Main) {
            return;
        }
        let main = Channel {
            id: ChannelId::from(MAIN_CHANNEL),
            name: "Main".into(),
            topic: None,
            instructions: None,
            kind: ChannelKind::Main,
            created_at: MAIN_CREATED_AT,
            archived: false,
        };
        self.channels.insert(0, main);
    }

    fn has_channel(&self, id: &ChannelId) -> bool {
        self.channels.iter().any(|c| &c.id == id)
    }

    fn has_place(&self, place: &Place) -> bool {
        match place {
            Place::Channel(id) => self.has_channel(id),
            Place::Thread(id) => self.threads.iter().any(|t| &t.id == id),
        }
    }

    fn page(
        &self,
        place: &Place,
        before: Option<&MessageId>,
        limit: u32,
    ) -> Result<MessagePage, WireError> {
        if !self.has_place(place) {
            return Err(not_found(place));
        }
        let here: Vec<&Message> = self.messages.iter().filter(|m| &m.place == place).collect();
        let end = match before {
            None => here.len(),
            Some(id) => here.iter().position(|m| &m.id == id).ok_or_else(|| {
                WireError::new(ErrorCode::NotFound, "no such message in that place")
            })?,
        };
        let mut start = end.saturating_sub(page_size(limit));
        // Leave out the oldest of the page until it fits in one frame; one
        // message always goes, so a page is never empty while any remain.
        let size = |m: &Message| serde_json::to_vec(m).map_or(usize::MAX, |v| v.len() + 1);
        let mut bytes: usize = here[start..end].iter().map(|m| size(m)).sum();
        while bytes + PAGE_SLACK > MAX_FRAME_BYTES && end - start > 1 {
            bytes -= size(here[start]);
            start += 1;
        }
        Ok(MessagePage {
            items: here[start..end].iter().map(|m| (*m).clone()).collect(),
            earlier: (start > 0).then(|| here[start].id.clone()),
        })
    }
}

fn not_found(place: &Place) -> WireError {
    let what = match place {
        Place::Channel(_) => "no such channel",
        Place::Thread(_) => "no such thread",
    };
    WireError::new(ErrorCode::NotFound, what)
}

/// Answer an `agent.*` call. Capabilities were checked before.
pub(crate) fn answer(state: &State, call: Call) -> Result<Reply, WireError> {
    let mut agent = state.agent.lock().unwrap();
    agent.open();
    match call {
        Call::AgentChannels(list) => Ok(Reply::AgentChannels(
            agent
                .channels
                .iter()
                .filter(|c| list.archived || !c.archived)
                .cloned()
                .collect(),
        )),
        Call::AgentThreads(list) => match agent.has_channel(&list.channel) {
            true => Ok(Reply::AgentThreads(
                agent
                    .threads
                    .iter()
                    .filter(|t| t.channel == list.channel)
                    .cloned()
                    .collect(),
            )),
            false => Err(WireError::new(ErrorCode::NotFound, "no such channel")),
        },
        Call::AgentMessages(list) => agent
            .page(&list.place, list.before.as_ref(), list.limit)
            .map(Reply::AgentMessages),
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("{} is not an agent method", other.method()),
        )),
    }
}

/// Scripting handle for the assistant's places. From
/// [`TestEngine::agent`](crate::TestEngine::agent).
#[derive(Clone)]
pub struct FakeAgent {
    state: Arc<State>,
}

impl FakeAgent {
    /// The main channel, made now if no call made it yet.
    pub fn main(&self) -> Channel {
        let mut agent = self.state.agent.lock().unwrap();
        agent.open();
        agent.channels[0].clone()
    }

    /// Add a channel after the ones there.
    pub fn add_channel(&self, channel: Channel) {
        let mut agent = self.state.agent.lock().unwrap();
        agent.open();
        agent.channels.push(channel);
    }

    /// Add a thread. Its channel must be there.
    pub fn add_thread(&self, thread: Thread) {
        let mut agent = self.state.agent.lock().unwrap();
        agent.open();
        assert!(agent.has_channel(&thread.channel), "add its channel first");
        agent.threads.push(thread);
    }

    /// Write a message after the others. Its place must be there.
    pub fn add_message(&self, message: Message) {
        let mut agent = self.state.agent.lock().unwrap();
        agent.open();
        assert!(agent.has_place(&message.place), "add its place first");
        agent.messages.push(message);
    }

    /// Every channel, archived ones too; empty before the first call.
    pub fn channels(&self) -> Vec<Channel> {
        self.state.agent.lock().unwrap().channels.clone()
    }
}

impl crate::TestEngine {
    /// The assistant's channels, threads and messages behind `agent.*`.
    pub fn agent(&self) -> FakeAgent {
        FakeAgent {
            state: Arc::clone(&self.state),
        }
    }
}
