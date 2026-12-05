// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What never goes in a report. The window and the engine both scrub with
//! these rules:
//!
//! - Paths under the home folder become `~/…`.
//! - Quoted text of any length becomes `[text removed]`: a message or a
//!   line can carry a value the person typed, however short. Everything
//!   from the first quote mark of a kind to the last of that kind goes, so
//!   an apostrophe or an escaped mark cannot leave a value outside its
//!   pair. Prose loses more than it must; nothing quoted survives.
//! - The person's ID becomes `[id removed]` whatever its length: anything
//!   starting [`ID_PREFIXES`] (`did:iso:`, or the readable `isonomic:` form),
//!   with the characters that follow. The window adds the ID back only
//!   when the person asks, outside the scrubbed fields.
//! - A run of [`KEY_LENGTH`] or more key characters holding at least
//!   [`KEY_DIGITS`] digits becomes `[key removed]`: tokens, keys, digests
//!   and the person's ID never go in a report. Model and file names have
//!   too few digits to match.
//! - A message is cut at [`MESSAGE_LIMIT`] characters.
//!
//! The person also sees the exact report before anything could be sent.

/// Quoted text longer than this is removed: any length.
pub const QUOTED_LIMIT: usize = 0;
/// How the person's ID starts, in either of its forms.
pub const ID_PREFIXES: &[&str] = &["did:iso:", "isonomic:"];
/// A report's message is cut at this many characters.
pub const MESSAGE_LIMIT: usize = 300;
/// A run this long may be a key.
pub const KEY_LENGTH: usize = 24;
/// A run with this many digits is taken for a key.
pub const KEY_DIGITS: usize = 6;
pub const REMOVED: &str = "[text removed]";
pub const KEY_REMOVED: &str = "[key removed]";
pub const ID_REMOVED: &str = "[id removed]";

/// Scrub one line of text.
pub fn line(text: &str, home: Option<&str>) -> String {
    let homed = match home.filter(|h| h.len() > 1) {
        Some(home) => text.replace(home, "~"),
        None => text.to_string(),
    };
    keys(&ids(&quoted(&homed, QUOTED_LIMIT)))
}

/// Scrub a report's message: [`line`], then cut to [`MESSAGE_LIMIT`].
pub fn message(text: &str, home: Option<&str>) -> String {
    cut(&line(text, home), MESSAGE_LIMIT)
}

/// `text` cut to `limit` characters, marked when cut.
pub fn cut(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let kept: String = text.chars().take(limit).collect();
    format!("{kept}…")
}

/// Replace quoted text (`"…"` or `'…'`) longer than `limit` with
/// [`REMOVED`]: for each kind of quote mark, everything from the first on
/// the line to the last, and where the two stretches overlap, both as
/// one. Marks are not paired up, because pairing can be wrong: an
/// apostrophe before a quoted value (`can't read 'Lisbon'`) or an escaped
/// mark inside one (`"say \"Lisbon\" twice"`) shifts every pair after it
/// and leaves the value outside. A limit of 0 removes all quoted text.
/// One mark alone is left as text.
pub fn quoted(text: &str, limit: usize) -> String {
    // Each kind's stretch, as the places of its first and last mark.
    let mut spans: Vec<(usize, usize)> = ['"', '\'']
        .into_iter()
        .filter_map(|quote| {
            let (first, last) = (text.find(quote)?, text.rfind(quote)?);
            let inside = text[first + 1..last.max(first + 1)].chars().count();
            (first != last && inside > limit).then_some((first, last))
        })
        .collect();
    spans.sort_unstable();
    if let [(first, last), (next, end)] = spans[..] {
        if next < last {
            spans = vec![(first, last.max(end))];
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut kept = 0;
    for (first, last) in spans {
        // Both marks are one byte, so the stretch ends one past `last`.
        out.push_str(&text[kept..=first]);
        out.push_str(REMOVED);
        out.push_str(&text[last..=last]);
        kept = last + 1;
    }
    out.push_str(&text[kept..]);
    out
}

/// Replace the person's ID, in either form, with [`ID_REMOVED`]: a prefix on
/// [`ID_PREFIXES`] and the key characters after it, at any length.
fn ids(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let found = ID_PREFIXES
            .iter()
            .filter_map(|p| rest.find(p).map(|at| (at, p.len())))
            .min();
        let Some((at, prefix)) = found else {
            out.push_str(rest);
            return out;
        };
        let after = &rest[at + prefix..];
        let body = after.find(|c: char| !key_char(c)).unwrap_or(after.len());
        out.push_str(&rest[..at]);
        if body == 0 {
            out.push_str(&rest[at..at + prefix]);
        } else {
            out.push_str(ID_REMOVED);
        }
        rest = &after[body..];
    }
}

fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '=')
}

/// Replace runs that look like keys with [`KEY_REMOVED`].
fn keys(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        let digits = run.chars().filter(|c| c.is_ascii_digit()).count();
        if run.chars().count() >= KEY_LENGTH && digits >= KEY_DIGITS {
            out.push_str(KEY_REMOVED);
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in text.chars() {
        if key_char(c) {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Option<&str> = Some("/Users/omar");

    #[test]
    fn home_paths_become_a_tilde() {
        assert_eq!(
            line(
                "opened /Users/omar/Library/Application Support/Isonomic",
                HOME
            ),
            "opened ~/Library/Application Support/Isonomic"
        );
    }

    #[test]
    fn a_prompt_in_a_message_is_removed() {
        let typed = "called `Option::unwrap()` on a value: \"Plan one day in Lisbon for my sister's birthday next week\"";
        let scrubbed = message(typed, HOME);
        assert!(!scrubbed.contains("Lisbon"), "{scrubbed}");
        assert!(scrubbed.contains(REMOVED));
        // A short value too: quoted text of any length goes.
        assert_eq!(
            line("bad value 'Lisbon'", HOME),
            "bad value '[text removed]'"
        );
    }

    #[test]
    fn a_long_message_is_cut() {
        let cut = message(&"x ".repeat(400), None);
        assert_eq!(cut.chars().count(), MESSAGE_LIMIT + 1);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn keys_tokens_and_ids_are_removed_but_names_stay() {
        let token = "token iso_tok_7f3a9c21b04e5d6f8a1b2c3d4e5f6a7b refused";
        assert_eq!(line(token, None), "token [key removed] refused");
        let id = "did:iso:3f9c0a7e1b2d4c5f8e6a7b9c0d1e2f3a3f9c0a7e1b2d4c5f8e6a7b9c0d1e2f3a";
        assert_eq!(line(id, None), "[id removed]");
        let name = "loaded chat-small-4b-instruct-q4.gguf on model-server b12387";
        assert_eq!(line(name, None), name);
    }

    #[test]
    fn the_persons_id_goes_in_either_form_at_any_length() {
        assert_eq!(line("for did:iso:3f9c then", None), "for [id removed] then");
        assert_eq!(
            line("shown isonomic:7Q4K-M2XD-9PLV.", None),
            "shown [id removed]."
        );
        let both = "did:iso:ab12 and isonomic:test-person-0001";
        assert_eq!(line(both, None), "[id removed] and [id removed]");
        assert_eq!(
            line("the isonomic: prefix alone", None),
            "the isonomic: prefix alone"
        );
        assert_eq!(line("com.isonomic.chat", None), "com.isonomic.chat");
    }

    #[test]
    fn an_unclosed_quote_is_left_as_text() {
        assert_eq!(line("it's fine", None), "it's fine");
    }
}
