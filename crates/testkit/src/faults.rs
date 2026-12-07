// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Slow and failing calls, per interface, for any interface.

use std::time::Duration;

use isonomic_proto::auth::Interface;
use isonomic_proto::WireError;

use crate::State;

/// What happens to every call on one interface until it is cleared.
#[derive(Debug, Clone, Default)]
pub(crate) struct Fault {
    pub(crate) delay: Option<Duration>,
    pub(crate) error: Option<WireError>,
}

/// What is set for `interface` now, if anything. The connection waits out
/// the delay and then answers with the error, if any.
pub(crate) fn of(state: &State, interface: Interface) -> Option<Fault> {
    state.faults.lock().unwrap().get(&interface).cloned()
}
