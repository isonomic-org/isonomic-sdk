// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Aids for scripting the test engine's model where the host's own rules
//! would otherwise change what a test scripted: the files kit's read
//! before a replace, the guard that stops a reply repeating itself, and
//! compaction taking a scripted reply for its summary.

use isonomic_client::{Agents, ClientError};
use isonomic_proto::agents::SessionId;
use isonomic_proto::manifest::ModelAccess;

use crate::FakeAgents;

/// Reply text of at least `bytes` bytes that never repeats itself: counted
/// words (`1 2 3 … ff 100 …`, in hex), so the host's repeated-text guard
/// lets all of it through. For tests that need a long reply.
pub fn varied_text(bytes: usize) -> String {
    let mut text = String::with_capacity(bytes + 16);
    let mut n: u64 = 0;
    while text.len() < bytes {
        n += 1;
        text.push_str(&format!("{n:x} "));
    }
    text
}

impl FakeAgents {
    /// Queue a model step that reads all of `path` (`Label/rel/path`). The
    /// files kit replaces a file only when the session read it in full at
    /// the version there now, so queue this before a `write_file` over one.
    /// A read of a path that holds nothing fails and changes nothing.
    pub fn read_first(&self, path: &str) {
        let input = serde_json::json!({ "path": path }).to_string();
        self.with(|host| host.model.calls(&[("read_file", &input)]));
    }
}

/// The id of [`many_turns_preset`].
pub const MANY_TURNS: &str = "many-turns";

/// The test engine's default chat model, which the host's scripted model
/// answers like any other.
const MODEL: &str = crate::models::DEFAULT_CHAT;

/// The host's built-in `test` preset as an app's own, [`MANY_TURNS`], on
/// the test engine's default chat model, whose sessions compact only near
/// the model's window. On `test` a session with the files kit's tools
/// compacts from its third turn, and the summary takes the next scripted
/// reply. Everything else is `test`'s own text at the pinned harness.
pub fn many_turns_preset() -> String {
    let (text, _) = harness_preset::builtin("test").expect("the built-in test preset");
    let changes = [
        ("id = \"test\"", format!("id = \"{MANY_TURNS}\"")),
        ("name = \"Test\"", "name = \"Many turns\"".into()),
        ("id = \"test:scripted\"", format!("id = \"{MODEL}\"")),
        (
            "title_model = \"test:small\"",
            format!("title_model = \"{MODEL}\""),
        ),
        ("budget_tokens = 2000", "budget_tokens = 1000000".into()),
    ];
    changes.iter().fold(text.to_string(), |text, (from, to)| {
        assert_eq!(
            text.matches(from).count(),
            1,
            "the test preset changed: {from}"
        );
        text.replacen(from, to, 1)
    })
}

/// The model access an app's manifest needs to run sessions on
/// [`many_turns_preset`], an app's own preset.
pub fn many_turns_models() -> ModelAccess {
    ModelAccess {
        ids: vec![MODEL.into()],
        ..Default::default()
    }
}

/// Put [`many_turns_preset`] for the app of `agents` and start a session
/// on it. The app's manifest needs [`many_turns_models`].
pub async fn many_turns_session(agents: &Agents) -> Result<SessionId, ClientError> {
    agents.put_preset(&many_turns_preset()).await?;
    agents.create(MANY_TURNS).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varied_text_is_long_enough_and_never_repeats_a_word() {
        let text = varied_text(10_000);
        assert!(text.len() >= 10_000);
        let words: Vec<&str> = text.split_whitespace().collect();
        let unique: std::collections::HashSet<&str> = words.iter().copied().collect();
        assert_eq!(unique.len(), words.len());
    }

    #[test]
    fn the_many_turns_preset_is_valid_and_test_in_all_but_its_changes() {
        let text = many_turns_preset();
        let parsed = harness_preset::parse(&text);
        assert!(parsed.preset.is_some(), "{:?}", parsed.diagnostics);
        assert!(text.contains("[kits]\nuse = [\"files\"]"));
    }
}
