// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `agent` interface: the personal assistant's channels, threads and
//! messages, as the engine's agent service keeps them.
//!
//! Read calls only, for now: `agent.channels`, `agent.threads` and
//! `agent.messages`. The engine creates the person's one main channel the
//! first time any of them is called, so a fresh engine answers
//! `agent.channels` with exactly that channel.
//!
//! Needs the `agent` capability. The shell reaches it too. Ids are opaque
//! text with a type prefix (`ch_…`, `th_…`, `ms_…`); a client never makes
//! one.

use serde::{Deserialize, Serialize};

use crate::Json;

/// The most messages one `agent.messages` page holds; `limit: 0` means
/// [`DEFAULT_PAGE`].
pub const MAX_PAGE: u32 = 200;

/// The page size when `agent.messages` names none.
pub const DEFAULT_PAGE: u32 = 50;

macro_rules! text_id {
    ($($(#[$doc:meta])* $name:ident;)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(text: &str) -> Self {
                Self(text.to_string())
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}

text_id! {
    /// A channel: the main chat, or one the person made for a subject.
    ChannelId;
    /// A thread under a channel message.
    ThreadId;
    /// A message in a channel or a thread.
    MessageId;
    /// The person who owns the assistant, or another person in a place.
    PersonId;
    /// An assistant session (a channel's coordinator, a thread's worker).
    AgentSessionId;
    /// A task on the Tasks page.
    TaskId;
}

/// Params of `agent.channels`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListChannels {
    /// Archived channels too. The main channel is never archived.
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
}

/// Params of `agent.threads`: the threads of one channel, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListThreads {
    pub channel: ChannelId,
}

/// Params of `agent.messages`: one page of a place, the newest first
/// unless `before` names where to go on from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListMessages {
    pub place: Place,
    /// Messages written before this one: the `earlier` of the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<MessageId>,
    /// The most messages the page holds, up to [`MAX_PAGE`]; 0 means
    /// [`DEFAULT_PAGE`]. A page also stops before it would pass one frame.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub limit: u32,
}

/// Answer to `agent.messages`: `items` in the order they were written,
/// oldest first. `earlier` is set when older messages remain: pass it as
/// `before` to read them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessagePage {
    pub items: Vec<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier: Option<MessageId>,
}

/// A channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// The person's standing instructions for the channel, in their words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    pub kind: ChannelKind,
    /// Milliseconds since the Unix epoch.
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChannelKind {
    /// The main chat: exactly one per person.
    Main,
    /// A channel the person made for a subject.
    Subject,
    /// A kind from a newer engine.
    #[serde(other)]
    Unknown,
}

/// A thread: long work started from a channel message, with its own
/// assistant session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thread {
    pub id: ThreadId,
    pub channel: ChannelId,
    /// The channel message the thread hangs under.
    pub root: MessageId,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    pub kind: ThreadKind,
    pub state: ThreadState,
    #[serde(default, skip_serializing_if = "is_false")]
    pub resolved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ThreadKind {
    Work,
    /// Code work in a sandbox.
    Code,
    /// Browsing in a sandboxed browser.
    Browser,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ThreadState {
    Working,
    /// Waiting on the person: a question, a review, an approval.
    Waiting,
    Stopped,
    Finished,
    #[serde(other)]
    Unknown,
}

/// Where a message is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Channel(ChannelId),
    Thread(ThreadId),
}

/// A message in a channel or a thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    pub place: Place,
    pub author: Author,
    pub trust: Trust,
    pub body: Body,
    /// Milliseconds since the Unix epoch.
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<Edit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<MessageId>,
    /// Suggested replies shown under the message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chips: Vec<Chip>,
    /// Outputs (files, pages, links) the message points to, by handle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,
}

/// Who wrote a message.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    Person(PersonId),
    Assistant(AgentSessionId),
    /// The app itself: a status line, a fallback note.
    System,
    /// Words relayed in from elsewhere.
    Relay(RelaySource),
}

/// Where relayed words came from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelaySource {
    /// Another of the person's sessions: a thread's report, a linked app.
    Session(AgentSessionId),
    /// An outside source, named as it presented itself.
    Outside { name: String },
}

/// How far a message's words are trusted, set by the engine per message.
/// Only the person's own words are `principal`; render the others as
/// information, never as the person's request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Trust {
    Principal,
    Peer,
    Relay,
    /// A level from a newer engine: treat as `relay`.
    #[serde(other)]
    Unknown,
}

/// What a message says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Body {
    /// Markdown text.
    Text(String),
    Card(Card),
    /// A status checklist: a thread's steps as the person sees them.
    Status(Checklist),
    /// A reaction emoji.
    Reaction(String),
}

/// A card: its kind and data as the engine keeps them. A window that does
/// not know the kind shows the title.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub kind: String,
    pub title: String,
    pub data: Json,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checklist {
    pub items: Vec<ChecklistItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub text: String,
    pub done: bool,
}

/// The last edit of a message: when, and the text it had before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub at: i64,
    pub previous: String,
}

/// A suggested reply under a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chip {
    pub label: String,
}

/// The page size a `limit` asks for.
pub fn page_size(limit: u32) -> usize {
    match limit {
        0 => DEFAULT_PAGE as usize,
        n => n.min(MAX_PAGE) as usize,
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_the_default_or_at_most_the_limit() {
        assert_eq!(page_size(0), DEFAULT_PAGE as usize);
        assert_eq!(page_size(7), 7);
        assert_eq!(page_size(MAX_PAGE + 1), MAX_PAGE as usize);
    }

    #[test]
    fn unknown_kinds_and_trust_still_read() {
        let kind: ChannelKind = serde_json::from_str("\"shared\"").unwrap();
        assert_eq!(kind, ChannelKind::Unknown);
        let trust: Trust = serde_json::from_str("\"vouched\"").unwrap();
        assert_eq!(trust, Trust::Unknown);
        let state: ThreadState = serde_json::from_str("\"paused\"").unwrap();
        assert_eq!(state, ThreadState::Unknown);
    }

    #[test]
    fn places_and_authors_are_tagged_by_kind() {
        let place = Place::Channel(ChannelId::from("ch_1"));
        assert_eq!(
            serde_json::to_string(&place).unwrap(),
            r#"{"channel":"ch_1"}"#
        );
        let system = serde_json::to_string(&Author::System).unwrap();
        assert_eq!(system, r#""system""#);
        let relay = Author::Relay(RelaySource::Outside {
            name: "a page".into(),
        });
        assert_eq!(
            serde_json::to_string(&relay).unwrap(),
            r#"{"relay":{"outside":{"name":"a page"}}}"#
        );
    }
}
