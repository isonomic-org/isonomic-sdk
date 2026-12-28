// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Aids for scripting the test engine's model where the host's own rules
//! would otherwise change what a test scripted: the guard that stops a
//! reply repeating itself, and compaction taking a scripted reply for its
//! summary.

use isonomic_proto::manifest::ModelAccess;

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

/// The id of [`MANY_TURNS_PRESET`].
pub const MANY_TURNS: &str = "many-turns";

/// A preset like the host's built-in `test` (the same kits, limits and
/// policy, on the test engine's default chat model, which the host's
/// scripted model answers) whose sessions compact only
/// near the model's window, not after 2,000 tokens. On `test` a session
/// with the files kit's tools compacts from its third turn, and the
/// compaction's summary takes the next scripted reply. Put it with
/// `presets.put` and create sessions on [`MANY_TURNS`] in tests that run
/// many turns in one session; the app's manifest needs
/// [`many_turns_models`].
pub const MANY_TURNS_PRESET: &str = r#"id = "many-turns"
version = 1
name = "Many turns"
class = "interactive"

[persona]
prompt = "You are a test assistant."

[model]
id = "chat-small"
max_output_tokens = 256
reasoning = "off"
title_model = "chat-small"

[tools]
allow = ["ask_user", "todo", "plan", "now"]
client = true

[kits]
use = ["files"]

[limits]
tokens = 20000
steps = 8
wall_ms = 60000

[policy]
autonomy = "supervised"
approval_timeout_ms = 60000
client_timeout_ms = 5000
hang_ms = 10000

[context]
link = true
location = "opt_in"

[post_turn]
title = "auto"

[compaction]
budget_tokens = 1000000
"#;

/// The model access an app's manifest needs to run sessions on
/// [`MANY_TURNS_PRESET`], an app's own preset: its one model.
pub fn many_turns_models() -> ModelAccess {
    ModelAccess {
        ids: vec!["chat-small".into()],
        ..Default::default()
    }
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
}
