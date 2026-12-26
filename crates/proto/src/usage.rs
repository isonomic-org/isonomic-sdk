// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What remote models used, the project a reply is counted to, and the
//! person's switch for remote models: part of the `models` interface.
//!
//! A reply from a remote model is counted to the app that asked for it,
//! and within the app to the `project` the request named, if it named one.
//! The engine takes the app from the caller's token, never from the
//! request, so an app cannot count its replies to another app. Reading the
//! usage and turning the switch are the shell's alone.

use serde::{Deserialize, Serialize};

use crate::{ErrorCode, WireError};

/// The longest `project` the engine accepts, in bytes.
pub const MAX_PROJECT_BYTES: usize = 128;

/// The `project` of a `models.stream` or `sessions.create`: an app's own
/// id for one of its projects, plain text the engine only counts by.
/// Blank, longer than [`MAX_PROJECT_BYTES`] or holding a control character
/// is `bad_request`. The engine and the testkit both check it here.
pub fn check_project(project: &str) -> Result<(), WireError> {
    let bad = |why: &str| Err(WireError::new(ErrorCode::BadRequest, why));
    if project.trim().is_empty() {
        return bad("the project is blank");
    }
    if project.len() > MAX_PROJECT_BYTES {
        return bad("the project is too long");
    }
    if project.chars().any(char::is_control) {
        return bad("the project holds a control character");
    }
    Ok(())
}

/// Params of `models.usage`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetUsage {
    /// Only this app's rows. Left out: every app's, and the window's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// What one app's replies from one remote model used, for one project, as
/// the model's provider reported it. Counts only grow; a provider that
/// reports no number for a reply adds nothing to it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelUsage {
    /// The app the replies were for. Absent for the window's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The project the requests named. Absent for replies that named none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The model's id, as in `models.list`.
    pub model: String,
    /// How many replies were counted.
    pub replies: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Output tokens spent on reasoning; part of `output_tokens`.
    pub reasoning_tokens: u64,
    /// Input tokens the provider read from its cache; part of
    /// `input_tokens`.
    pub cached_input_tokens: u64,
}

/// Params of `models.remote`, shell only: turn every remote model on or
/// off. Turning them off ends each remote stream with a last chunk,
/// `stop: cancelled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetRemote {
    pub on: bool,
}

/// Params of `models.remote_state`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetRemoteState {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_short_plain_text() {
        for project in [
            "p-1",
            "Trip to Lisbon",
            "42",
            &"x".repeat(MAX_PROJECT_BYTES),
        ] {
            assert!(check_project(project).is_ok(), "{project}");
        }
        let long = "x".repeat(MAX_PROJECT_BYTES + 1);
        for project in ["", "  ", "a\nb", "a\u{0}", long.as_str()] {
            let error = check_project(project).unwrap_err();
            assert_eq!(error.code, ErrorCode::BadRequest, "{project:?}");
        }
    }

    #[test]
    fn the_windows_own_usage_names_no_app() {
        let row = ModelUsage {
            model: "example/chat-remote".into(),
            replies: 1,
            ..Default::default()
        };
        let json = serde_json::to_string(&row).unwrap();
        assert!(!json.contains("app") && !json.contains("project"), "{json}");
        assert_eq!(serde_json::from_str::<ModelUsage>(&json).unwrap(), row);
    }
}
