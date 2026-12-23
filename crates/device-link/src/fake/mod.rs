// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An in-process device link for tests: no socket, no key store.
//!
//! [`FakeNetwork`] joins any number of transports in one process; each
//! sees the others as nearby. [`FakeRoster`] stands in for the identity
//! library: a key log of plain entries that add and remove devices, and
//! device records that are not signed. Use it only in tests; it proves the
//! link's rules, not the identity library's.

mod network;
mod roster;

pub use network::{FakeNetwork, FakeTransport};
pub use roster::{record, FakeRoster};
