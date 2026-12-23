// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Slow and failing calls, per interface, for any interface; and one-shot
//! failures of the next calls of one method, for scripting an engine that
//! refuses once and then works.

use std::collections::{HashMap, VecDeque};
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

/// The errors the next calls of a method answer, one per call, by method.
pub(crate) type Once = HashMap<&'static str, VecDeque<WireError>>;

/// How long a call on `interface` waits before it is answered, if at all.
/// The connection answers a waiting call from a task of its own, so the
/// delay holds that call and the calls behind it on the same interface,
/// and no other.
pub(crate) fn delay(state: &State, interface: Interface) -> Option<Duration> {
    let faults = state.faults.lock().unwrap();
    let delay = faults.get(&interface).and_then(|fault| fault.delay);
    delay.filter(|delay| !delay.is_zero())
}

/// The interface's error, if it fails every call; otherwise the next
/// one-shot error queued for `method`, which this call spends.
pub(crate) fn error(state: &State, interface: Interface, method: &str) -> Result<(), WireError> {
    let faults = state.faults.lock().unwrap();
    if let Some(error) = faults.get(&interface).and_then(|f| f.error.clone()) {
        return Err(error);
    }
    drop(faults);
    let mut once = state.once.lock().unwrap();
    match once.get_mut(method).and_then(VecDeque::pop_front) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

impl crate::TestEngine {
    /// The next call of `method` (`connections.add`, `models.remove`, ...)
    /// answers `error` and does nothing; the call after it is answered as
    /// usual. Called again, the errors queue up, one per call. For a
    /// refusal that a second try gets past: a wrong token, a sign-in that
    /// will not start, a removal the engine refuses while the model is in
    /// use. Panics on a method this build does not know.
    pub fn fail_next(&self, method: &str, error: WireError) {
        let call = isonomic_proto::Call::METHODS.iter().find(|m| **m == method);
        let method = *call.unwrap_or_else(|| panic!("no method {method}"));
        let mut once = self.state.once.lock().unwrap();
        once.entry(method).or_default().push_back(error);
    }
}
