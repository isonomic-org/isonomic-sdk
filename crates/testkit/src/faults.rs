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

/// How long a call on `interface` waits before it is answered, if at all.
/// The connection answers a waiting call from a task of its own, so the
/// delay holds that call and the calls behind it on the same interface,
/// and no other.
pub(crate) fn delay(state: &State, interface: Interface) -> Option<Duration> {
    let faults = state.faults.lock().unwrap();
    let delay = faults.get(&interface).and_then(|fault| fault.delay);
    delay.filter(|delay| !delay.is_zero())
}

/// The interface's error, if it fails every call.
pub(crate) fn error(state: &State, interface: Interface) -> Result<(), WireError> {
    let faults = state.faults.lock().unwrap();
    match faults.get(&interface).and_then(|fault| fault.error.clone()) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}
