// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Values that never go in a report, found by the name they follow or by
//! their shape. [`crate::scrub::line`] runs these in order; each one leaves
//! the markers of the others alone, so scrubbing twice gives what scrubbing
//! once gave.

use crate::scrub::{EMAIL_REMOVED, ID_REMOVED, KEY_REMOVED, NAME_REMOVED, REMOVED};

const MARKERS: &[&str] = &[
    REMOVED,
    KEY_REMOVED,
    ID_REMOVED,
    EMAIL_REMOVED,
    NAME_REMOVED,
];

/// A name holding one of these words (in snake, kebab, camel or any case)
/// names a secret or personal value.
pub const SECRET_WORDS: &[&str] = &[
    "auth",
    "authorization",
    "authorisation",
    "bearer",
    "cookie",
    "cookies",
    "credential",
    "credentials",
    "creds",
    "csrf",
    "email",
    "jwt",
    "key",
    "keys",
    "mail",
    "mnemonic",
    "mobile",
    "nonce",
    "otp",
    "passphrase",
    "passwd",
    "password",
    "phone",
    "pwd",
    "recovery",
    "salt",
    "secret",
    "secrets",
    "seed",
    "session",
    "sid",
    "sig",
    "signature",
    "token",
    "tokens",
    "totp",
    "xsrf",
];

/// A name whose letters and digits, run together, hold one of these names a
/// secret too: `apiKey`, `APIKEY`, `x-api-key`, `setcookie`.
pub const SECRET_PARTS: &[&str] = &[
    "accesskey",
    "accesstoken",
    "apikey",
    "authoris",
    "authoriz",
    "authtoken",
    "bearer",
    "clientsecret",
    "cookie",
    "credential",
    "email",
    "idtoken",
    "mnemonic",
    "passphrase",
    "passwd",
    "password",
    "phonenumber",
    "privatekey",
    "refreshtoken",
    "secret",
    "sessionid",
    "sessiontoken",
    "signature",
];

/// After these names the rest of the line is the value.
const WHOLE_LINE: &[&str] = &["authorization", "proxyauthorization", "cookie", "setcookie"];

/// Whether `name` names a secret or personal value.
pub fn secret_key(name: &str) -> bool {
    let joined = squash(name);
    SECRET_PARTS.iter().any(|p| joined.contains(p))
        || words(name)
            .iter()
            .any(|w| SECRET_WORDS.contains(&w.as_str()))
}

fn squash(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// `name` split at anything but a letter or digit and where a lower-case
/// letter or digit meets a capital, in lower case.
fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut after_lower = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() {
            out.push(std::mem::take(&mut word));
            after_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && after_lower {
            out.push(std::mem::take(&mut word));
        }
        after_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        word.push(c.to_ascii_lowercase());
    }
    out.push(word);
    out.retain(|w| !w.is_empty());
    out
}

fn marker_len(s: &str) -> Option<usize> {
    MARKERS.iter().find(|m| s.starts_with(**m)).map(|m| m.len())
}

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

/// The home folder `home` becomes `~`, any other person's home folder
/// (`/Users/<name>`, `/home/<name>`, `C:\Users\<name>`) too, and the
/// person's user name, the last part of `home`, becomes [`NAME_REMOVED`]
/// wherever it stands as a word, in any case.
pub fn homes(text: &str, home: Option<&str>) -> String {
    let home = home.map(|h| h.trim_end_matches(['/', '\\']));
    let mut out = match home.filter(|h| h.len() > 1) {
        Some(home) => replace_home(text, home),
        None => text.to_string(),
    };
    out = other_homes(&out);
    let user = home.and_then(|h| h.rsplit(['/', '\\']).next()).filter(|u| {
        u.chars().count() > 1
            && !u.eq_ignore_ascii_case("removed")
            && marker_len(&format!("[{} removed]", u.to_ascii_lowercase())).is_none()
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
        let ends = rest.as_bytes().get(end).is_none_or(|&b| !name_byte(b));
        out.push_str(&rest[..at]);
        out.push_str(if ends { "~" } else { home });
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn other_homes(text: &str) -> String {
    const ROOTS: &[&str] = &["/Users/", "/home/", "\\Users\\", "/users/", "\\users\\"];
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut done, mut i) = (0, 0);
    while i < bytes.len() {
        let Some(root) = ROOTS.iter().find(|r| text[i..].starts_with(**r)) else {
            i += 1;
            continue;
        };
        let mut start = i;
        let drive = i >= 2 && bytes[i - 1] == b':' && bytes[i - 2].is_ascii_alphabetic();
        if drive {
            start = i - 2;
        }
        let before_ok = start == 0 || {
            let b = bytes[start - 1];
            let url = text[..start].ends_with("://");
            url || !(name_byte(b) || matches!(b, b'/' | b'\\' | b'~'))
        };
        let seg = text[i + root.len()..]
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.')))
            .unwrap_or(text.len() - i - root.len());
        if !before_ok || seg == 0 {
            i += root.len();
            continue;
        }
        out.push_str(&text[done..start]);
        out.push('~');
        i += root.len() + seg;
        done = i;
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
    let mut from = 0;
    while let Some(found) = lower[from..].find(&needle) {
        let at = from + found;
        let end = at + needle.len();
        let before = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after = text[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before && after {
            out.push_str(&text[done..at]);
            out.push_str(with);
            done = end;
        }
        from = end;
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
        let after = &rest[start..];
        let len = after
            .find(|c: char| url_end(c) || matches!(c, '/' | '?' | '#'))
            .unwrap_or(after.len());
        let authority = &after[..len];
        match authority.rfind('@') {
            Some(user) if user > 0 && marker_len(authority).is_none() => {
                out.push_str(KEY_REMOVED);
                out.push_str(&authority[user..]);
            }
            _ => out.push_str(authority),
        }
        rest = &after[len..];
    }
    out.push_str(rest);
    out
}

fn queries(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['?', '#']) {
        let glued = rest[..at]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace());
        out.push_str(&rest[..=at]);
        let after = &rest[at + 1..];
        let len = query_len(after);
        let query = &after[..len];
        let first = query.split('&').next().unwrap_or("");
        let named = first.find('=').is_some_and(|eq| eq > 0);
        if glued && named {
            let parts: Vec<String> = query.split('&').map(query_part).collect();
            out.push_str(&parts.join("&"));
            rest = &after[len..];
        } else {
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// How far a query runs: to a space, a quote or a `#`, a marker counting
/// as one piece.
fn query_len(query: &str) -> usize {
    let mut at = 0;
    while let Some(c) = query[at..].chars().next() {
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

/// The value after a secret's name (`password=…`, `api_key: …`,
/// `"token":"…"`, `Authorization: Bearer …`) becomes [`KEY_REMOVED`]. After
/// `Authorization`, `Cookie` and `Set-Cookie` the whole rest of the line
/// goes.
pub fn pairs(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut done, mut i) = (0, 0);
    // A name here stops at a dot, so `session.rs:12` names no secret.
    let name_byte = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
    while i < bytes.len() {
        if !name_byte(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && name_byte(bytes[i]) {
            i += 1;
        }
        let name = &text[start..i];
        if !secret_key(name) {
            continue;
        }
        let Some(value) = value_start(text, i) else {
            continue;
        };
        if marker_len(&text[value..]).is_some() {
            continue;
        }
        let whole_line = WHOLE_LINE.contains(&squash(name).as_str());
        let end = if whole_line {
            text[value..]
                .find(['\n', '\r'])
                .map_or(text.len(), |n| value + n)
        } else {
            value_end(text, value)
        };
        if end > value {
            out.push_str(&text[done..value]);
            out.push_str(KEY_REMOVED);
            done = end;
            i = end;
        }
    }
    out.push_str(&text[done..]);
    out
}

/// Where the value starts after a name ending at `at`: past quotes, spaces
/// and one `=` or `:` (not `::`, `==` or `=>`), and past a scheme word.
fn value_start(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let skip = |mut i: usize| {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'"' | b'\'') {
            i += 1;
        }
        i
    };
    let sep = skip(at);
    let next = bytes.get(sep + 1).copied();
    match bytes.get(sep) {
        Some(b':') if next != Some(b':') && (sep == 0 || bytes[sep - 1] != b':') => {}
        Some(b'=') if !matches!(next, Some(b'=') | Some(b'>')) => {}
        _ => return None,
    }
    let mut value = skip(sep + 1);
    let lower = text[value..].to_ascii_lowercase();
    for scheme in ["bearer ", "basic ", "digest ", "token "] {
        if lower.starts_with(scheme) {
            value = skip(value + scheme.len());
        }
    }
    Some(value)
}

fn value_end(text: &str, value: usize) -> usize {
    text[value..]
        .find(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    ',' | ';' | '&' | ')' | '}' | ']' | '"' | '\'' | '<' | '>'
                )
        })
        .map_or(text.len(), |n| value + n)
}

/// The key after `Bearer`, and a JWT anywhere, become [`KEY_REMOVED`].
pub fn bearers(text: &str) -> String {
    let jwt_char =
        |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '=' | '+' | '/');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let lower = rest.to_ascii_lowercase();
        let bearer = lower.find("bearer ").map(|at| (at, at + 7));
        let jwt = rest.find("eyJ").map(|at| (at, at));
        let found = [bearer, jwt].into_iter().flatten().min();
        let Some((at, body)) = found else {
            out.push_str(rest);
            return out;
        };
        let lead = rest[body..].len() - rest[body..].trim_start_matches(' ').len();
        let from = body + lead;
        let len = rest[from..]
            .find(|c| !jwt_char(c))
            .unwrap_or(rest.len() - from);
        let boundary = rest[..at].chars().next_back().is_none_or(|c| !jwt_char(c));
        out.push_str(&rest[..from]);
        let min = if body == at { 16 } else { 8 };
        if boundary && len >= min {
            out.push_str(KEY_REMOVED);
        } else {
            out.push_str(&rest[from..from + len]);
        }
        rest = &rest[from + len..];
    }
}

/// Email addresses become [`EMAIL_REMOVED`].
pub fn emails(text: &str) -> String {
    let local = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-');
    let domain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-');
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'@' {
            i += 1;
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
        let tld = host.rsplit_once('.').map(|(_, t)| t).unwrap_or("");
        if start < i && tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic()) {
            out.push_str(&text[done..start]);
            out.push_str(EMAIL_REMOVED);
            done = end;
            i = end;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[done..]);
    out
}

/// Whether one part of a run of key characters (between `/`) is shaped like
/// a token: an app token (`tok-…`), a user action (`ua-…`), 16 or more hex
/// digits, or 20 or more characters mixing capitals, small letters and
/// digits.
pub fn token_shaped(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    let prefixed = ["tok-", "tok_", "ua-", "ua_"]
        .iter()
        .any(|p| lower.len() > p.len() && lower.starts_with(p));
    let inner = ["_tok_", "-tok-", "_tok-", "-tok_"]
        .iter()
        .any(|p| lower.contains(p));
    let count = |f: fn(&char) -> bool| part.chars().filter(f).count();
    let digits = count(char::is_ascii_digit);
    let hex = part.len() >= 16 && digits >= 4 && part.chars().all(|c| c.is_ascii_hexdigit());
    let mixed = part.len() >= 20
        && digits > 0
        && count(char::is_ascii_uppercase) > 0
        && count(char::is_ascii_lowercase) > 0;
    prefixed || inner || hex || mixed
}
