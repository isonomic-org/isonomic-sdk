// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What never goes in a report. The window and the engine both scrub with
//! these rules, in this order, on every text in the report; `docs/reports.md`
//! lists them in full:
//!
//! - A PEM block (`-----BEGIN …` to `-----END …-----`) becomes
//!   `[key removed]`.
//! - A URL's user name and password become `[key removed]`; every value in
//!   a query or fragment becomes `[text removed]`.
//! - Paths under the home folder become `~/…`, and so do other home
//!   folders. The person's user name becomes `[name removed]`.
//! - Quoted text of any length becomes `[text removed]`: a message or a
//!   line can carry a value the person typed, however short. An apostrophe
//!   in prose pairs with the next one, so prose loses a little more than it
//!   must; nothing typed survives.
//! - The value after a secret's name ([`crate::secrets::pairs`]) becomes
//!   `[key removed]`.
//! - The key after `Bearer`, and a JWT, become `[key removed]`.
//! - Email addresses become `[email removed]`.
//! - The person's ID becomes `[id removed]` whatever its length: anything
//!   starting [`ID_PREFIXES`] (`did:iso:`, or the readable `isonomic:` form),
//!   with the characters that follow. The window adds the ID back only
//!   when the person asks, outside the scrubbed fields.
//! - A run of [`KEY_LENGTH`] or more key characters holding at least
//!   [`KEY_DIGITS`] digits becomes `[key removed]`, and so does any part of
//!   a run shaped like a token ([`crate::secrets::token_shaped`]).
//! - A message is cut at [`MESSAGE_LIMIT`] characters.
//!
//! The rules run again, up to [`PASSES`] times, until they change nothing.
//! [`value`] applies [`line`] to every string in a JSON value, its object
//! names included, and replaces whatever a secret's name holds.
//!
//! The person also sees the exact report before anything could be sent.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::secrets::key_char;
use crate::{patterns, secrets};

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
pub const EMAIL_REMOVED: &str = "[email removed]";
pub const NAME_REMOVED: &str = "[name removed]";

/// How many times [`line`] runs its rules at most to reach text they no
/// longer change.
pub const PASSES: usize = 8;

/// Scrub one line of text: the rules run again until they change nothing,
/// so scrubbing twice gives what scrubbing once gave.
pub fn line(text: &str, home: Option<&str>) -> String {
    let mut text = once(text, home);
    for _ in 1..PASSES {
        let next = once(&text, home);
        if next == text {
            break;
        }
        text = next;
    }
    text
}

fn once(text: &str, home: Option<&str>) -> String {
    let text = patterns::urls(&patterns::pem(text));
    let text = quoted(&patterns::homes(&text, home), QUOTED_LIMIT);
    let text = patterns::bearers(&secrets::pairs(&text));
    keys(&ids(&patterns::emails(&text)))
}

/// Scrub every string in `value` with [`line`], object names included.
/// Whatever an object holds under a secret's name
/// ([`secrets::secret_key`]) becomes [`KEY_REMOVED`], however nested, a
/// number too, except a count under a token's name
/// ([`secrets::token_count`]). A name and its value given apart, as
/// `["Cookie", "…"]` or `{"name": "password", "value": "…"}`, count as a
/// secret's name and value. In an array, the strings after one that opens a
/// PEM block go up to the one that closes it.
pub fn value(value: &mut Value, home: Option<&str>) {
    match value {
        Value::String(text) => *text = line(text, home),
        Value::Array(items) => array(items, home),
        Value::Object(map) => object(map, home, &[]),
        _ => {}
    }
}

fn removed() -> Value {
    Value::String(KEY_REMOVED.into())
}

fn array(items: &mut [Value], home: Option<&str>) {
    if let [Value::String(name), value @ Value::String(_)] = items {
        let a_name = name.len() <= 64 && !name.contains(char::is_whitespace);
        if a_name && names_secret(name, home) {
            *value = removed();
        }
    }
    let mut in_pem = false;
    for item in items.iter_mut() {
        if let (true, Value::String(text)) = (in_pem, &*item) {
            in_pem = !text.contains("-----END ");
            *item = removed();
            continue;
        }
        if let Value::String(text) = &*item {
            let begin = text.rfind("-----BEGIN ");
            in_pem = begin.is_some_and(|at| !text[at..].contains("-----END "));
        }
        self::value(item, home);
    }
}

/// Scrub an object as [`value`] does, leaving the fields named in `keep`
/// as they are. Fields keep the map's order (insertion order only when
/// serde_json's `preserve_order` is on); two names that scrub to the
/// same one are both kept, the later one numbered (`[key removed] 2`).
pub fn object(map: &mut Map<String, Value>, home: Option<&str>, keep: &[&str]) {
    let fields = std::mem::take(map).into_iter().collect();
    map.extend(fields_in_order(fields, home, keep));
}

/// [`object`] on fields given as a list: the result keeps their order
/// whatever map type `serde_json` was built with.
pub(crate) fn fields_in_order(
    fields: Vec<(String, Value)>,
    home: Option<&str>,
    keep: &[&str],
) -> Vec<(String, Value)> {
    let named = ["name", "key", "header", "field"].iter().any(|n| {
        fields
            .iter()
            .find(|(name, _)| name == n)
            .and_then(|(_, item)| item.as_str())
            .is_some_and(|name| names_secret(name, home))
    });
    let mut out: Vec<(String, Value)> = Vec::with_capacity(fields.len());
    let mut taken: HashMap<String, usize> = HashMap::with_capacity(fields.len());
    let put =
        |out: &mut Vec<_>, taken: &mut HashMap<_, _>, name: String, item| match taken.get(&name) {
            Some(&at) => out[at] = (name, item),
            None => {
                taken.insert(name.clone(), out.len());
                out.push((name, item));
            }
        };
    for (name, mut item) in fields {
        if keep.contains(&name.as_str()) {
            put(&mut out, &mut taken, name, item);
            continue;
        }
        let count = |item: &Value| match item {
            Value::Number(_) => true,
            Value::String(text) => secrets::digits(text),
            _ => false,
        };
        let base = line(&name, home);
        let paired = named && (name == "value" || name == "values");
        let secret = [&name, &base].iter().any(|n| {
            let n = secrets::without_markers(n);
            secrets::secret_key(&n) && !(secrets::token_count(&n) && count(&item))
        });
        if (paired || secret) && !item.is_null() {
            item = removed();
        } else {
            self::value(&mut item, home);
        }
        let mut scrubbed = base.clone();
        for n in 2.. {
            if !taken.contains_key(&scrubbed) {
                break;
            }
            scrubbed = format!("{base} {n}");
        }
        put(&mut out, &mut taken, scrubbed, item);
    }
    out
}

/// Whether `name` names a secret, before or after it is scrubbed. A marker
/// never does.
fn names_secret(name: &str, home: Option<&str>) -> bool {
    [name.to_string(), line(name, home)]
        .iter()
        .any(|n| secrets::secret_key(&secrets::without_markers(n)))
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

/// Replace quoted runs (`"…"` or `'…'`) longer than `limit` with
/// [`REMOVED`]. A limit of 0 removes every quoted run.
pub fn quoted(text: &str, limit: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            if let Some(len) = chars[i + 1..].iter().position(|&d| d == c) {
                if len > limit {
                    out.push(c);
                    out.push_str(REMOVED);
                    out.push(c);
                    i += len + 2;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Replace the person's ID, in either form, with [`ID_REMOVED`]: a prefix on
/// [`ID_PREFIXES`] and the key characters after it, at any length.
fn ids(text: &str) -> String {
    let mut found: Vec<(usize, usize)> = ID_PREFIXES
        .iter()
        .flat_map(|p| text.match_indices(p).map(|(at, _)| (at, p.len())))
        .collect();
    found.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, prefix) in found {
        if at < done {
            continue;
        }
        let after = &text[at + prefix..];
        let body = after.find(|c: char| !key_char(c)).unwrap_or(after.len());
        if body > 0 {
            out.push_str(&text[done..at]);
            out.push_str(ID_REMOVED);
            done = at + prefix + body;
        }
    }
    out.push_str(&text[done..]);
    out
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
            let parts: Vec<&str> = run
                .split('/')
                .map(|part| match secrets::token_shaped(part) {
                    true => KEY_REMOVED,
                    false => part,
                })
                .collect();
            out.push_str(&parts.join("/"));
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
