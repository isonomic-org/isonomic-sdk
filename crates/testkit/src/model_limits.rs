// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Input over a fake model's limit: `models.stream` and `models.embed`
//! answer `context_exceeded`, as a model refuses input over its context.

use isonomic_proto::models::StreamRequest;
use isonomic_proto::{ErrorCode, WireError};

use crate::{FakeModels, State};

impl FakeModels {
    /// The model takes at most `max_chars` characters (where the engine
    /// counts tokens): a stream whose messages hold more, or an embedding
    /// input longer than that, is refused with `context_exceeded` and
    /// nothing runs. `None` lifts the limit. The fake never ends a reply
    /// with it part way; script that with `Step::Fail`.
    pub fn limit_input(&self, id: &str, max_chars: Option<usize>) {
        self.with_model(id, |model| model.input_limit = max_chars);
    }
}

/// Refuse a stream whose messages, together, are over the model's limit.
/// Every message counts, system ones too; the reply's `max_tokens` does not.
pub(crate) fn stream(state: &State, id: &str, request: &StreamRequest) -> Result<(), WireError> {
    let chars: usize = request
        .messages
        .iter()
        .map(|m| m.content.chars().count())
        .sum();
    match limit(state, id) {
        Some(limit) if chars > limit => Err(WireError::new(
            ErrorCode::ContextExceeded,
            format!("the messages are over the context of {limit} for model {id}"),
        )),
        _ => Ok(()),
    }
}

/// Refuse embeddings when any one input is over the model's limit; the
/// message names the first such input, counting from 1.
pub(crate) fn embed(state: &State, id: &str, input: &[String]) -> Result<(), WireError> {
    let Some(limit) = limit(state, id) else {
        return Ok(());
    };
    match input.iter().position(|t| t.chars().count() > limit) {
        Some(index) => Err(WireError::new(
            ErrorCode::ContextExceeded,
            format!(
                "input {} is over the limit of {limit} for model {id}",
                index + 1
            ),
        )),
        None => Ok(()),
    }
}

fn limit(state: &State, id: &str) -> Option<usize> {
    let models = state.models.lock().unwrap();
    models
        .models
        .iter()
        .find(|m| m.info.id == id)
        .and_then(|m| m.input_limit)
}
