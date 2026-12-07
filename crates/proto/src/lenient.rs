// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Decoding that survives a peer newer than this build (design rule 6:
//! unknown fields and events are ignored, not fatal).
//!
//! Unknown fields are already ignored by every type. What remains is an
//! unknown method, reply or event: decoding the frame as a typed message
//! fails, but the frame is intact, so the connection goes on.

use serde_json::Value;

use crate::frame::DecodeFailure;
use crate::{Call, ClientMessage, ErrorCode, ServerMessage, WireError};

/// A frame the engine read from a client.
#[derive(Debug)]
pub enum FromClient {
    Message(ClientMessage),
    /// A request the engine cannot run. Answer it with this id and error,
    /// so the caller is not left waiting.
    Rejected {
        id: u64,
        error: WireError,
    },
    /// Not a request at all. Answer with id 0.
    Garbage(WireError),
}

pub fn decode_client(body: &[u8]) -> FromClient {
    let failure = match serde_json::from_slice::<ClientMessage>(body) {
        Ok(message) => return FromClient::Message(message),
        Err(failure) => DecodeFailure::of(&failure),
    };
    // No message below quotes the frame: it may hold the person's recovery
    // words, in any field, in the method name, or as the whole frame. Only
    // serde's category and place are said, never a method name: even one in
    // a method's form can be words joined by dots.
    let bad = |text: String| WireError::new(ErrorCode::BadRequest, text);
    let not_a_message = || bad(format!("the frame is not a client message ({failure})"));
    // Only the envelope is read: everything else is skipped unparsed, so a
    // request whose params nest too deep, or hold a number out of range,
    // still gets its answer. An envelope naming a key twice is ambiguous,
    // so it is garbage: its answer must not go to an id it may not mean.
    let Some(envelope) = envelope::<Envelope>(body) else {
        return FromClient::Garbage(not_a_message());
    };
    let method = envelope.method.as_ref().and_then(Value::as_str);
    let id = envelope.id.as_ref().and_then(Value::as_u64);
    match (envelope.kind.as_ref().and_then(Value::as_str), id, method) {
        (Some("request"), Some(id), Some(method)) if !Call::METHODS.contains(&method) => {
            FromClient::Rejected {
                id,
                error: WireError::new(ErrorCode::UnknownMethod, "this engine has no such method"),
            }
        }
        (Some("request"), Some(id), _) => FromClient::Rejected {
            id,
            error: bad(format!(
                "the request does not have the shape its method takes ({failure})"
            )),
        },
        _ => FromClient::Garbage(not_a_message()),
    }
}

/// The keys of a client frame that say how to answer it. Each is read as
/// any JSON value, so a key of the wrong type is not a parse failure.
#[derive(serde::Deserialize)]
struct Envelope {
    #[serde(rename = "type", default)]
    kind: Option<Value>,
    #[serde(default)]
    id: Option<Value>,
    #[serde(default)]
    method: Option<Value>,
}

/// The keys of an engine's frame that say which call it answers.
#[derive(serde::Deserialize)]
struct ServerEnvelope {
    #[serde(rename = "type", default)]
    kind: Option<Value>,
    #[serde(default)]
    id: Option<Value>,
}

/// A frame the client read from the engine.
#[derive(Debug)]
pub enum FromServer {
    Message(ServerMessage),
    /// A response this build cannot read, probably a reply kind from a
    /// newer engine. The pending call with this id should fail.
    UnreadableResponse {
        id: u64,
    },
    /// Anything else unreadable, such as an event kind from a newer engine.
    /// Skip it.
    Skip,
}

pub fn decode_server(body: &[u8]) -> FromServer {
    match serde_json::from_slice::<ServerMessage>(body) {
        // serde takes the first of `result` and `error` and ignores the
        // other. An answer that is both, or names one twice, is neither.
        Ok(ServerMessage::Response { id, .. }) if !one_outcome(body) => {
            return FromServer::UnreadableResponse { id };
        }
        Ok(message) => return FromServer::Message(message),
        Err(_) => {}
    }
    // As in `decode_client`, only the envelope is read, so a response too
    // deep or too large in number to parse still fails its call. A
    // response has no `method`: one named twice hides nothing here.
    let Some(envelope) = envelope::<ServerEnvelope>(body) else {
        return FromServer::Skip;
    };
    match (
        envelope.kind.as_ref().and_then(Value::as_str),
        envelope.id.as_ref().and_then(Value::as_u64),
    ) {
        (Some("response"), Some(id)) => FromServer::UnreadableResponse { id },
        _ => FromServer::Skip,
    }
}

/// The frame's envelope, if it is a JSON object naming each key at most
/// once (serde would also read a struct from an array).
fn envelope<E: serde::de::DeserializeOwned>(body: &[u8]) -> Option<E> {
    let is_object = body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
    let envelope = serde_json::from_slice::<E>(body).ok();
    envelope.filter(|_| is_object)
}

/// Whether a response names exactly one of `result` and `error`, once.
fn one_outcome(body: &[u8]) -> bool {
    use serde::de::IgnoredAny;
    // A key that is there counts, whatever it holds: `"error":null`
    // beside a result is read by serde or not as the keys happen to be
    // ordered, and an object's keys have no order.
    fn named<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
        serde::Deserialize::deserialize(deserializer).map(|_: IgnoredAny| true)
    }
    #[derive(serde::Deserialize)]
    struct Outcomes {
        #[serde(default, deserialize_with = "named")]
        result: bool,
        #[serde(default, deserialize_with = "named")]
        error: bool,
    }
    match serde_json::from_slice::<Outcomes>(body) {
        Ok(outcomes) => outcomes.result != outcomes.error,
        Err(_) => false,
    }
}
