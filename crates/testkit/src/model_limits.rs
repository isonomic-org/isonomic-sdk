// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Input over a fake model's limit: `models.stream` and `models.embed`
//! answer `context_exceeded`, as a model refuses input over its context.

use isonomic_proto::models::StreamRequest;
use isonomic_proto::{ErrorCode, WireError};

use crate::{FakeModels, State};

impl FakeModels {
    /// The model takes at most `max_chars` characters: a stream whose
    /// messages hold more, or an embedding input longer than that, is
    /// refused with `context_exceeded` and nothing runs. `None` lifts the
    /// limit.
    pub fn limit_input(&self, id: &str, max_chars: Option<usize>) {
        self.with_model(id, |model| model.input_limit = max_chars);
    }
}

/// Refuse a stream whose messages, together, are over the model's limit.
pub(crate) fn stream(state: &State, id: &str, request: &StreamRequest) -> Result<(), WireError> {
    let chars = request
        .messages
        .iter()
        .map(|m| m.content.chars().count())
        .sum();
    within(state, id, chars, "the messages are")
}

/// Refuse embeddings when any one input is over the model's limit.
pub(crate) fn embed(state: &State, id: &str, input: &[String]) -> Result<(), WireError> {
    let longest = input.iter().map(|t| t.chars().count()).max();
    within(state, id, longest.unwrap_or(0), "an input is")
}

fn within(state: &State, id: &str, chars: usize, what: &str) -> Result<(), WireError> {
    let models = state.models.lock().unwrap();
    let limit = models
        .models
        .iter()
        .find(|m| m.info.id == id)
        .and_then(|m| m.input_limit);
    match limit {
        Some(limit) if chars > limit => Err(WireError::new(
            ErrorCode::ContextExceeded,
            format!("{what} {chars} characters, over the limit of {limit} for model {id}"),
        )),
        _ => Ok(()),
    }
}
