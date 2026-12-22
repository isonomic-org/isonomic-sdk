// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The messages each side sends, and version negotiation.

use serde::{Deserialize, Serialize};

use crate::{agents, Call, Event, Reply, Token, WireError};

/// What a client sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// Must be first. Lists every protocol version the client can speak.
    Hello { versions: Vec<u32>, client: String },
    /// One call. `id` is chosen by the client and echoed in the response.
    /// `token` is the calling app's capability token; a call without one
    /// comes from the shell, and only on the window endpoint: the engine
    /// endpoint answers it with `capability_denied`.
    Request {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<Token>,
        #[serde(flatten)]
        call: Call,
    },
}

/// What the engine sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Answer to `hello`.
    Welcome {
        version: u32,
        engine: String,
        /// The agent session event schema the engine writes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schema: Option<agents::SchemaVersion>,
    },
    Response {
        id: u64,
        #[serde(flatten)]
        outcome: Outcome,
    },
    Event {
        subscription: u64,
        #[serde(flatten)]
        event: Event,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Result(Reply),
    Error(WireError),
}

/// Pick the version to speak: the highest one both sides support.
pub fn negotiate(client_versions: &[u32], engine_versions: &[u32]) -> Option<u32> {
    client_versions
        .iter()
        .copied()
        .filter(|v| engine_versions.contains(v))
        .max()
}
