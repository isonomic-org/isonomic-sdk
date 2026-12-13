// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Values found by their shape: home folders and the user name, URLs'
//! credentials and queries, bearer keys and JWTs, emails, PEM blocks. Every
//! scan moves forward once over the text and cuts it only at character
//! boundaries.

use crate::scrub::{EMAIL_REMOVED, KEY_REMOVED, NAME_REMOVED, REMOVED};
use crate::secrets::marker_len;

fn name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.')
}

fn before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}

fn after(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

/// A PEM block (`-----BEGIN …-----` to `-----END …-----`) becomes
/// [`KEY_REMOVED`]; one with no end loses the rest of the text.
pub fn pem(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("-----BEGIN ") {
        out.push_str(&rest[..at]);
        out.push_str(KEY_REMOVED);
        let body = &rest[at..];
        rest = match body.find("-----END ") {
            Some(end) => {
                let tail = &body[end + 9..];
                let close = tail.find("-----").map_or(tail.len(), |c| c + 5);
                &tail[close..]
            }
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// The home folder `home` becomes `~`, and so does any other home folder
/// (`/Users/<name>`, `/home/<name>`, `/var/home/<name>`, `/root`,
/// `C:\Users\<name>`). Under a longer path (`/mnt/c/Users/<name>`) the
/// user name becomes [`NAME_REMOVED`], and so does the person's user name,
/// the last part of `home`, wherever it stands as a word, in any case.
pub fn homes(text: &str, home: Option<&str>) -> String {
    let home = home.map(|h| h.trim_end_matches(['/', '\\']));
    let mut out = match home.filter(|h| h.len() > 1) {
        Some(home) => replace_home(text, home),
        None => text.to_string(),
    };
    out = other_homes(&out);
    let user = home.and_then(|h| h.rsplit(['/', '\\']).next()).filter(|u| {
        let lower = u.to_lowercase();
        u.chars().count() > 1
            && !["text", "key", "id", "email", "name", "removed"].contains(&lower.as_str())
    });
    if let Some(user) = user {
        out = replace_word(&out, user, NAME_REMOVED);
    }
    out
}

fn replace_home(text: &str, home: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(home) {
        let end = at + home.len();
        let ends = after(rest, end).is_none_or(|c| !name_char(c));
        out.push_str(&rest[..at]);
        out.push_str(if ends { "~" } else { home });
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn other_homes(text: &str) -> String {
    const ROOTS: &[&str] = &[
        "/var/home/",
        "/Users/",
        "/users/",
        "/home/",
        "\\\\Users\\\\",
        "\\\\users\\\\",
        "\\Users\\",
        "\\users\\",
    ];
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let slashes = text.match_indices(['/', '\\']).map(|(at, _)| at);
    for i in slashes.collect::<Vec<_>>() {
        if i < done {
            continue;
        }
        let tail = &text[i..];
        let mut start = i;
        if i >= done + 2 && bytes[i - 1] == b':' && bytes[i - 2].is_ascii_alphabetic() {
            start = i - 2;
        }
        let url = text[..start].ends_with("://");
        let free = url || before(text, start).is_none_or(|c| !(name_char(c) || "/\\~".contains(c)));
        let (root, user) = if let Some(root) = ROOTS.iter().find(|r| tail.starts_with(**r)) {
            let seg = &tail[root.len()..];
            let len = seg.find(|c| !name_char(c)).unwrap_or(seg.len());
            (root.len(), len)
        } else if tail.starts_with("/root") && after(text, i + 5).is_none_or(|c| !name_char(c)) {
            (5, 0)
        } else {
            continue;
        };
        let users = tail
            .get(1..6)
            .is_some_and(|w| w.eq_ignore_ascii_case("users"));
        if free && (user > 0 || root == 5) {
            out.push_str(&text[done..start]);
            out.push('~');
            done = i + root + user;
        } else if users && user > 0 {
            // Under a longer path (`/mnt/c/Users/…`, `\\?\C:\Users\…`) the
            // folder stays and the user name goes.
            out.push_str(&text[done..i + root]);
            out.push_str(NAME_REMOVED);
            done = i + root + user;
        }
    }
    out.push_str(&text[done..]);
    out
}

/// Every whole-word `word` in `text`, in any case, becomes `with`.
pub fn replace_word(text: &str, word: &str, with: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let needle = word.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in lower.match_indices(&needle) {
        let end = at + needle.len();
        let free = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        if at >= done && free(before(text, at)) && free(after(text, end)) {
            out.push_str(&text[done..at]);
            out.push_str(with);
            done = end;
        }
    }
    out.push_str(&text[done..]);
    out
}

/// A URL's user name and password become [`KEY_REMOVED`]; every value in a
/// query or fragment (`?a=1&b=2`, `#access_token=…`) becomes [`REMOVED`].
pub fn urls(text: &str) -> String {
    queries(&userinfo(text))
}

fn url_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`')
}

fn userinfo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let start = at + 3;
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let len = tail
            .find(|c: char| url_end(c) || matches!(c, '/' | '?' | '#'))
            .unwrap_or(tail.len());
        let authority = &tail[..len];
        match authority.rfind('@') {
            Some(user) if user > 0 && marker_len(authority).is_none() => {
                out.push_str(KEY_REMOVED);
                out.push_str(&authority[user..]);
            }
            _ => out.push_str(authority),
        }
        rest = &tail[len..];
    }
    out.push_str(rest);
    out
}

fn queries(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let marks: Vec<usize> = text.match_indices(['?', '#']).map(|(at, _)| at).collect();
    for at in marks {
        if at < done || before(text, at).is_none_or(char::is_whitespace) {
            continue;
        }
        let tail = &text[at + 1..];
        let first = tail
            .find(|c: char| url_end(c) || "&=?#".contains(c))
            .unwrap_or(tail.len());
        if first == 0 || !tail[first..].starts_with('=') {
            continue;
        }
        let len = query_len(tail);
        let parts: Vec<String> = tail[..len].split('&').map(query_part).collect();
        out.push_str(&text[done..=at]);
        out.push_str(&parts.join("&"));
        done = at + 1 + len;
    }
    out.push_str(&text[done..]);
    out
}

/// How far a query runs: to a space, a quote or a `#`, a marker counting
/// as one piece.
fn query_len(query: &str) -> usize {
    let mut at = 0;
    while let Some(c) = after(query, at) {
        if let Some(len) = marker_len(&query[at..]) {
            at += len;
        } else if url_end(c) || c == '#' {
            break;
        } else {
            at += c.len_utf8();
        }
    }
    at
}

fn query_part(part: &str) -> String {
    match part.split_once('=') {
        Some((name, value)) if !value.is_empty() && marker_len(value).is_none() => {
            format!("{name}={REMOVED}")
        }
        _ => part.to_string(),
    }
}

fn jwt_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '=' | '+' | '/')
}

/// The key after `Bearer` (8 characters or more, after spaces or tabs),
/// and a JWT (`eyJ…`, 16 characters or more), become [`KEY_REMOVED`].
pub fn bearers(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut found: Vec<(usize, usize)> = lower
        .match_indices("bearer")
        .map(|(at, _)| (at, at + 6))
        .chain(text.match_indices("eyJ").map(|(at, _)| (at, at)))
        .collect();
    found.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, body) in found {
        if at < done || before(text, at).is_some_and(jwt_char) {
            continue;
        }
        let gap = text[body..].len() - text[body..].trim_start_matches([' ', '\t']).len();
        if body > at && gap == 0 {
            continue;
        }
        let from = body + gap;
        let len = text[from..]
            .find(|c| !jwt_char(c))
            .unwrap_or(text.len() - from);
        if len >= if body == at { 16 } else { 8 } {
            out.push_str(&text[done..from]);
            out.push_str(KEY_REMOVED);
            done = from + len;
        }
    }
    out.push_str(&text[done..]);
    out
}

/// Email addresses become [`EMAIL_REMOVED`].
pub fn emails(text: &str) -> String {
    let local = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-');
    let domain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-');
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let ats: Vec<usize> = text.match_indices('@').map(|(at, _)| at).collect();
    for i in ats {
        if i < done {
            continue;
        }
        let mut start = i;
        while start > done && local(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = i + 1;
        while end < bytes.len() && domain(bytes[end]) {
            end += 1;
        }
        while end > i + 1 && matches!(bytes[end - 1], b'.' | b'-') {
            end -= 1;
        }
        let host = &text[i + 1..end];
        let tld = host.rsplit_once('.').map_or("", |(_, t)| t);
        if start < i && tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic()) {
            out.push_str(&text[done..start]);
            out.push_str(EMAIL_REMOVED);
            done = end;
        }
    }
    out.push_str(&text[done..]);
    out
}
