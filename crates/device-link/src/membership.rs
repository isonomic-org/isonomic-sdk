// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the engine answers for the handshake: who this device is, whether
//! a peer is one of the person's devices, and what this host lets it do.
//!
//! [`Membership`] is the identity library's part, through the engine: the
//! device record, signed by the device key, and the person's key log. This
//! crate never reads a record or an entry; it carries them and asks.
//! [`Access`] is the engine's access list.

use isonomic_proto::link::{LogTip, RefuseCode};
use isonomic_proto::remote::Role;
use isonomic_proto::Json;

use crate::TransportKey;

/// This device, as its `net.hello` says.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnHello {
    /// The owner's principal id.
    pub person: String,
    /// This device's newest device record.
    pub record: Json,
    /// The newest entry of the person's key log this device holds.
    pub tip: LogTip,
}

/// Where another device's key log stands against this one's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipOrder {
    Same,
    /// Theirs is an earlier entry of this log: send them the rest.
    TheyAreBehind,
    /// This log is an earlier entry of theirs: they send the rest.
    WeAreBehind,
    /// The two are branches of one log. The connection is refused and the
    /// person is told; nothing switches by itself.
    Fork,
}

/// The person's key log and this device's record, as the engine holds them.
pub trait Membership: Send + Sync + 'static {
    /// What this device says about itself, once the other side has proved
    /// it is a member.
    fn hello(&self) -> OwnHello;

    /// Is `record` a valid device record of one of the person's devices,
    /// for the transport key that dialled (`key`)? The record's signature
    /// verifies, its device key is current in the person's log, it names
    /// `key` as its transport key, and it has not expired. `person` is the
    /// person the caller claims, absent from the acceptor's hello. The
    /// answer is the device key's fingerprint, or why it was refused.
    fn check(
        &self,
        key: &TransportKey,
        person: Option<&str>,
        record: &Json,
    ) -> Result<String, RefuseCode>;

    /// Where `tip` stands against this device's log.
    fn compare(&self, tip: &LogTip) -> TipOrder;

    /// The entries after `tip`, oldest first, for a device that is behind.
    fn entries_after(&self, tip: &LogTip) -> Vec<Json>;

    /// Entries a device that was ahead sent, to append after verifying each.
    /// A refusal ends the connection with its code.
    fn append(&self, entries: &[Json]) -> Result<(), RefuseCode>;
}

/// The host's access list, by device key fingerprint.
pub trait Access: Send + Sync + 'static {
    /// The roles this host gives `device`, an empty list when none. `None`
    /// refuses the connection with `not_allowed`: this host does not take
    /// connections from that device now.
    fn roles(&self, device: &str) -> Option<Vec<Role>>;
}

/// An access list that gives every member the same roles, or none.
impl Access for Vec<Role> {
    fn roles(&self, _device: &str) -> Option<Vec<Role>> {
        Some(self.clone())
    }
}
