// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What never goes in a report. The window and the engine both scrub with
//! these rules:
//!
//! - Paths under the home folder become `~/…`, however the folder is
//!   spelled: with a separator at its end, with the other separator, with
//!   its drive letter in the other case, or inside a link (`%20` for a
//!   space, `%C3%A9` for a letter a link may not hold).
//! - Quoted text of any length becomes `[text removed]`: a message or a
//!   line can carry a value the person typed, however short. Everything
//!   from the first quote mark of a kind to the last of that kind goes, so
//!   an apostrophe or an escaped mark cannot leave a value outside its
//!   pair. The kinds are in [`MARKS`]: the two plain marks, the backtick,
//!   and the typographic marks other languages quote with. Prose loses
//!   more than it must; nothing quoted survives.
//! - The person's ID becomes `[id removed]` whatever its length: anything
//!   starting [`ID_PREFIXES`] (`did:iso:`, or the readable `isonomic:` form)
//!   in any case, with the characters that follow. The window adds the ID
//!   back only when the person asks, outside the scrubbed fields.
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
/// The kinds of quote mark. Any two marks of one kind quote what is
/// between them: which opens and which closes differs by language.
pub const MARKS: &[&[char]] = &[
    &['"'],
    &['\''],
    &['`'],
    &['“', '”', '„', '‟'],
    &['‘', '’', '‚', '‛'],
    &['«', '»'],
    &['‹', '›'],
    &['「', '」', '『', '』'],
];
pub const REMOVED: &str = "[text removed]";
pub const KEY_REMOVED: &str = "[key removed]";
pub const ID_REMOVED: &str = "[id removed]";

/// Scrub one line of text.
pub fn line(text: &str, home: Option<&str>) -> String {
    keys(&ids(&quoted(&homed(text, home), QUOTED_LIMIT)))
}

/// `text` with the home folder as `~`, in each way a path can spell it.
fn homed(text: &str, home: Option<&str>) -> String {
    let separators = ['/', '\\'];
    let home = home.unwrap_or_default().trim_end_matches(separators);
    // A root alone (`/`, `C:`) is nobody's folder.
    if home.len() <= 1 || !home.contains(separators) {
        return text.to_string();
    }
    let mut forms = vec![home.to_string()];
    add_distinct(&mut forms, home.replace('\\', "/"));
    add_distinct(&mut forms, home.replace('/', "\\"));
    // A drive letter is the same drive in either case.
    for form in forms.clone() {
        let mut letters = form.chars();
        if let (Some(drive), Some(':')) = (letters.next(), letters.next()) {
            let rest = &form[drive.len_utf8()..];
            forms.push(format!("{}{rest}", drive.to_ascii_lowercase()));
            forms.push(format!("{}{rest}", drive.to_ascii_uppercase()));
        }
    }
    // Inside a link a space is `%20`, and so is every other character a
    // link may not hold: a folder named in another script is written as
    // its bytes, `%C3%A9` or `%c3%a9`.
    for form in forms.clone() {
        forms.push(form.replace(' ', "%20"));
        for upper in [true, false] {
            add_distinct(&mut forms, percent_encoded(&form, upper));
        }
    }
    let text = cut_inside_home(text, &forms);
    forms
        .iter()
        .fold(text, |text, form| text.replace(form.as_str(), "~"))
}

/// A line cut (`…`) part way through the home folder's own name still
/// names it in part: `/Users/om…`. That start of the folder becomes `~`
/// too. A cut above the folder (`/Users/…`) names nobody and stays.
fn cut_inside_home(text: &str, forms: &[String]) -> String {
    let Some(body) = text.strip_suffix('…') else {
        return text.to_string();
    };
    for form in forms {
        let name = form.rfind(['/', '\\']).map_or(0, |at| at + 1);
        let starts = form.char_indices().map(|(at, _)| at);
        let inside = starts.filter(|at| *at > name).rev();
        for end in inside {
            if let Some(before) = body.strip_suffix(&form[..end]) {
                return format!("{before}~…");
            }
        }
    }
    text.to_string()
}

fn add_distinct(forms: &mut Vec<String>, form: String) {
    if !forms.contains(&form) {
        forms.push(form);
    }
}

/// `path` as a link writes it: every byte but letters, digits, `- . _ ~`,
/// the separators and a drive's colon as `%` and two hex digits.
fn percent_encoded(path: &str, upper: bool) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => out.push(byte as char),
            b'-' | b'.' | b'_' | b'~' | b'/' | b'\\' | b':' => out.push(byte as char),
            _ if upper => out.push_str(&format!("%{byte:02X}")),
            _ => out.push_str(&format!("%{byte:02x}")),
        }
    }
    out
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

/// Replace quoted text longer than `limit` with [`REMOVED`]: for each
/// kind of quote mark ([`MARKS`]), everything from the first on the line
/// to the last, and where stretches overlap, all of them as one. Marks
/// are not paired up, because pairing can be wrong: an apostrophe before
/// a quoted value (`can't read 'Lisbon'`) or an escaped mark inside one
/// (`"say \"Lisbon\" twice"`) shifts every pair after it and leaves the
/// value outside. A limit of 0 removes all quoted text. One mark alone is
/// left as text.
pub fn quoted(text: &str, limit: usize) -> String {
    let after = |mark: usize| mark + text[mark..].chars().next().map_or(0, char::len_utf8);
    // Each kind's stretch, as the places of its first and last mark.
    let mut spans: Vec<(usize, usize)> = MARKS
        .iter()
        .filter_map(|kind| {
            let (first, last) = (text.find(*kind)?, text.rfind(*kind)?);
            let inside = text[after(first).min(last)..last].chars().count();
            (first != last && inside > limit).then_some((first, last))
        })
        .collect();
    spans.sort_unstable();
    let mut joined: Vec<(usize, usize)> = Vec::new();
    for (first, last) in spans {
        match joined.last_mut() {
            Some((_, end)) if first < *end => *end = (*end).max(last),
            _ => joined.push((first, last)),
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut kept = 0;
    for (first, last) in joined {
        out.push_str(&text[kept..after(first)]);
        out.push_str(REMOVED);
        out.push_str(&text[last..after(last)]);
        kept = after(last);
    }
    out.push_str(&text[kept..]);
    out
}

/// Replace the person's ID, in either form, with [`ID_REMOVED`]: a prefix on
/// [`ID_PREFIXES`], in any case, and the characters an ID may hold after
/// it, at any length.
fn ids(text: &str) -> String {
    // ASCII case only, so every place is the same place in `text`. Folded
    // once: a line of many prefixes must not be read again for each.
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    // Where each prefix next starts; looked for again only once passed.
    let mut next: Vec<Option<usize>> = ID_PREFIXES.iter().map(|p| lower.find(p)).collect();
    let mut from = 0;
    loop {
        for (place, prefix) in next.iter_mut().zip(ID_PREFIXES) {
            if place.is_some_and(|at| at < from) {
                *place = lower[from..].find(prefix).map(|at| at + from);
            }
        }
        let found = next
            .iter()
            .zip(ID_PREFIXES)
            .filter_map(|(at, p)| at.map(|at| (at, p.len())))
            .min();
        let Some((at, prefix)) = found else {
            out.push_str(&text[from..]);
            return out;
        };
        let after = &text[at + prefix..];
        let body = after.find(|c: char| !id_char(c)).unwrap_or(after.len());
        // A dot or colon at the very end is the sentence's, not the ID's.
        let body = after[..body].trim_end_matches(['.', ':']).len();
        out.push_str(&text[from..at]);
        if body == 0 {
            out.push_str(&text[at..at + prefix]);
        } else {
            out.push_str(ID_REMOVED);
        }
        from = at + prefix + body;
    }
}

/// What an ID may hold after its prefix: key characters, and the dots,
/// colons and percent escapes an identifier of its kind allows.
fn id_char(c: char) -> bool {
    key_char(c) || matches!(c, '.' | ':' | '%')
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
