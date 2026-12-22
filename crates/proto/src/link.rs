// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The device link's own frames: the handshake two of the person's engines
//! run before any service, and the frame that opens each further stream.
//!
//! A connection is QUIC between two transport keys, dialled by key. The
//! first stream carries the handshake:
//!
//! ```text
//! caller    net.hello  { versions, kind, person, record, tip }
//! acceptor  net.hello  { versions, record, tip }   only once the caller's record verifies
//! either    net.log    { entries }                 only if the other side's tip is behind
//! acceptor  net.ready  { roles }   or   net.refuse { code }
//! ```
//!
//! The acceptor says nothing about itself until the caller has proved it is
//! one of the person's devices: a stranger gets `net.refuse` and nothing
//! else, no name, no person, no record. Each further stream starts with one
//! `net.open` naming its service; a stream naming any other service is
//! closed. Framing is the wire's: a 4-byte big-endian length, then JSON, at
//! most [`crate::MAX_FRAME_BYTES`].
//!
//! The device record and the key-log entries are the identity library's
//! signed formats, carried here as they are; this crate does not read them.

use serde::{Deserialize, Serialize};

use crate::remote::Role;
use crate::Json;

/// The handshake versions this build speaks. They negotiate as the wire's
/// do ([`crate::negotiate`]): the highest both list.
pub const LINK_VERSIONS: &[u32] = &[0];

/// The connection's application protocol name. Pairing will have its own.
pub const ALPN: &str = "com.isonomic.link/0";

/// A frame on the device link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
#[non_exhaustive]
pub enum LinkFrame {
    /// Who is calling, then (from the acceptor, once the caller verified)
    /// who answered.
    #[serde(rename = "net.hello")]
    Hello(Hello),
    /// Key-log entries the other side is missing, oldest first.
    #[serde(rename = "net.log")]
    Log { entries: Vec<Json> },
    /// The caller is accepted. `roles` is what this host lets it do; an
    /// empty list is a valid answer.
    #[serde(rename = "net.ready")]
    Ready { roles: Vec<Role> },
    /// The connection is refused; it closes after this frame.
    #[serde(rename = "net.refuse")]
    Refuse { code: RefuseCode },
    /// The first frame of every stream after the handshake.
    #[serde(rename = "net.open")]
    Open { service: Service },
}

/// One side's `net.hello`. The caller sends `kind` and `person`; the
/// acceptor, which only answers a caller of its own person, leaves them out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub versions: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PeerKind>,
    /// The owner's principal id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// The sender's newest device record, as the identity library signs it.
    pub record: Json,
    /// The newest key-log entry the sender holds.
    pub tip: LogTip,
}

/// What dialled. Only `device` exists: an engine refuses a hello of any
/// other kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PeerKind {
    /// One of the person's devices.
    Device,
    /// A kind from a newer build; refused.
    #[serde(other)]
    Unrecognized,
}

/// A key log's newest entry: its position (the first entry is 0) and digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogTip {
    pub position: u64,
    pub digest: String,
}

/// Why a connection was refused. Only the code: a refusal never says who
/// the host is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RefuseCode {
    /// The record did not verify: a bad signature, a key not in the
    /// person's log, a transport key other than the one that dialled, or
    /// another person.
    NotMember,
    /// The record has expired.
    ExpiredRecord,
    /// The two key logs are branches of one log; shown to the person,
    /// nothing switches by itself.
    Fork,
    /// The device key was removed from the log.
    Removed,
    /// A member this host lets do nothing over the link right now: it
    /// does not allow connections, or it is at its limit of devices.
    NotAllowed,
    /// No handshake version in common, or a frame out of turn.
    Version,
    /// A code from a newer build.
    #[serde(other)]
    Unrecognized,
}

/// What runs on a stream after its `net.open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Service {
    /// The engine wire, with the caller set by the link to
    /// [`Caller::Remote`](crate::auth::Caller::Remote). Opened by a device
    /// that holds any role on this host.
    Wire,
    /// Device records and key-log entries, to and from any member.
    Roster,
    /// A service this build does not know: the stream is closed.
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_values_decode_without_failing_the_frame() {
        let open: LinkFrame = serde_json::from_str(r#"{"type":"net.open","service":"shell"}"#)
            .expect("an unknown service still decodes");
        assert_eq!(
            open,
            LinkFrame::Open {
                service: Service::Unknown
            }
        );
        let refuse: LinkFrame =
            serde_json::from_str(r#"{"type":"net.refuse","code":"later"}"#).unwrap();
        assert_eq!(
            refuse,
            LinkFrame::Refuse {
                code: RefuseCode::Unrecognized
            }
        );
        let hello: Hello = serde_json::from_str(
            r#"{"versions":[0],"kind":"attested","record":{},"tip":{"position":0,"digest":"d"}}"#,
        )
        .unwrap();
        assert_eq!(hello.kind, Some(PeerKind::Unrecognized));
    }
}
