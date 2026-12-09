// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which names name a secret or personal value, the value after such a name
//! in text, and which runs are shaped like a token. Every scan here moves
//! forward once over the text, at character boundaries.

use crate::scrub::{EMAIL_REMOVED, ID_REMOVED, KEY_REMOVED, NAME_REMOVED, REMOVED};

const MARKERS: &[&str] = &[
    REMOVED,
    KEY_REMOVED,
    ID_REMOVED,
    EMAIL_REMOVED,
    NAME_REMOVED,
];

/// A name holding one of these words (split at punctuation and camel-case
/// humps, in any case) names a secret or personal value.
pub const SECRET_WORDS: &[&str] = &[
    "auth",
    "authorisation",
    "authorization",
    "bearer",
    "cookie",
    "cookies",
    "credential",
    "credentials",
    "creds",
    "csrf",
    "cvc",
    "cvv",
    "cvv2",
    "dsn",
    "email",
    "iban",
    "jwt",
    "mnemonic",
    "otp",
    "passphrase",
    "passwd",
    "password",
    "passwords",
    "phone",
    "privkey",
    "pwd",
    "secret",
    "secrets",
    "signature",
    "ssn",
    "token",
    "tokens",
    "totp",
    "xsrf",
];

/// These name a secret only as the whole name of a JSON field (`key`,
/// `PIN`, `session`), not as one word of a longer name (`sort_key`,
/// `session_count`) and not in running text (`key: Enter pressed`).
pub const WHOLE_NAMES: &[&str] = &[
    "key", "keys", "mail", "mobile", "nonce", "pin", "recovery", "salt", "seed", "session", "sid",
    "sig",
];

/// A name whose letters and digits, run together, hold one of these names a
/// secret too: `apiKey`, `APIKEY`, `x-api-key`, `Set-Cookie`.
pub const SECRET_PARTS: &[&str] = &[
    "accesskey",
    "accesstoken",
    "accountnumber",
    "apikey",
    "authkey",
    "authoris",
    "authoriz",
    "authtoken",
    "bearer",
    "cardnumber",
    "clientsecret",
    "cookie",
    "creditcard",
    "credential",
    "databaseurl",
    "email",
    "encryptionkey",
    "idtoken",
    "licensekey",
    "masterkey",
    "mnemonic",
    "passkey",
    "passphrase",
    "passwd",
    "password",
    "phonenumber",
    "pincode",
    "privatekey",
    "privkey",
    "recoverycode",
    "recoverykey",
    "recoveryphrase",
    "refreshtoken",
    "secret",
    "seedphrase",
    "seedwords",
    "sessioncookie",
    "sessionid",
    "sessionkey",
    "sessiontoken",
    "signature",
    "signingkey",
    "sshkey",
];

/// After these names the rest of the line is the value.
const WHOLE_LINE: &[&str] = &["authorization", "proxyauthorization", "cookie", "setcookie"];

/// A letter or digit that may stand for any other: a non-Latin letter with
/// no look-alike in [`fold`].
const ANY: char = '\0';

/// Whether `name`, as a JSON field's name, names a secret or personal value.
pub fn secret_key(name: &str) -> bool {
    secret_name(name, true)
}

/// Whether `name` is secret only by holding `token` or `tokens`, as a count
/// does (`max_tokens`, `prompt_tokens`, `n_tokens`): a number under it stays.
pub fn token_count(name: &str) -> bool {
    let folded: Vec<Option<(char, bool)>> = name.chars().map(fold).collect();
    let joined: String = folded.iter().flatten().map(|(c, _)| *c).collect();
    let words = words(&folded);
    let token = |w: &String| w == "token" || w == "tokens";
    words.iter().any(token)
        && !SECRET_PARTS.iter().any(|p| joined.contains(p))
        && !words
            .iter()
            .any(|w| !token(w) && SECRET_WORDS.contains(&w.as_str()))
}

/// Whether `text` is all digits, as a count is.
pub fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn secret_name(name: &str, whole: bool) -> bool {
    let folded: Vec<Option<(char, bool)>> = name.chars().map(fold).collect();
    let joined: String = folded.iter().flatten().map(|(c, _)| *c).collect();
    let words = words(&folded);
    let wild = joined.contains(ANY);
    let has = |hay: &str, needle: &str| match wild {
        false => hay.contains(needle),
        true => hay.len() <= 128 && wild_contains(hay, needle),
    };
    let is = |word: &str, list: &[&str]| list.iter().any(|w| wild_eq(word, w));
    SECRET_PARTS.iter().any(|p| has(&joined, p))
        || words.iter().any(|w| is(w, SECRET_WORDS))
        || (whole && words.len() == 1 && is(&words[0], WHOLE_NAMES))
}

/// A character of a name as a small ASCII letter or digit, with whether it
/// was a capital; `None` for a separator. Full-width forms and Cyrillic and
/// Greek look-alikes become their Latin letter; any other letter becomes
/// [`ANY`].
fn fold(c: char) -> Option<(char, bool)> {
    if c.is_ascii_alphanumeric() {
        return Some((c.to_ascii_lowercase(), c.is_ascii_uppercase()));
    }
    if !c.is_alphanumeric() {
        return None;
    }
    let upper = c.is_uppercase();
    if ('\u{FF10}'..='\u{FF5A}').contains(&c) {
        let ascii = char::from_u32(c as u32 - 0xFEE0).unwrap_or(ANY);
        return Some((ascii.to_ascii_lowercase(), upper));
    }
    let latin = match c.to_lowercase().next().unwrap_or(c) {
        'а' | 'α' => 'a',
        'в' | 'β' => 'b',
        'с' | 'ϲ' => 'c',
        'е' | 'ε' => 'e',
        'н' | 'η' => 'h',
        'і' | 'ι' => 'i',
        'ј' => 'j',
        'к' | 'κ' => 'k',
        'м' | 'μ' => 'm',
        'ν' => 'n',
        'о' | 'ο' => 'o',
        'р' | 'ρ' => 'p',
        'ѕ' => 's',
        'т' | 'τ' => 't',
        'υ' => 'u',
        'у' | 'γ' => 'y',
        'х' | 'χ' => 'x',
        'ζ' => 'z',
        _ => ANY,
    };
    Some((latin, upper))
}

/// Folded characters split at separators and where a small letter or digit
/// meets a capital.
fn words(folded: &[Option<(char, bool)>]) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut after_lower = false;
    for &one in folded {
        let Some((c, upper)) = one else {
            out.push(String::new());
            after_lower = false;
            continue;
        };
        if upper && after_lower {
            out.push(String::new());
        }
        after_lower = !upper;
        if let Some(w) = out.last_mut() {
            w.push(c);
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

fn wild_eq(word: &str, want: &str) -> bool {
    word.len() == want.len()
        && word.chars().filter(|&c| c == ANY).count() <= 1
        && word
            .chars()
            .zip(want.chars())
            .all(|(a, b)| a == b || (a == ANY && want.len() >= 4))
}

fn wild_contains(hay: &str, needle: &str) -> bool {
    let hay: Vec<char> = hay.chars().collect();
    let n = needle.chars().count();
    hay.windows(n)
        .any(|w| wild_eq(&w.iter().collect::<String>(), needle))
}

/// `text` with every marker taken out, so a marker never names a secret.
pub fn without_markers(text: &str) -> String {
    MARKERS
        .iter()
        .fold(text.to_string(), |t, m| t.replace(m, " "))
}

pub(crate) fn marker_len(s: &str) -> Option<usize> {
    MARKERS.iter().find(|m| s.starts_with(**m)).map(|m| m.len())
}

fn char_at(text: &str, at: usize) -> Option<char> {
    text.get(at..).and_then(|s| s.chars().next())
}

/// The value after a secret's name (`password=…`, `api_key: …`,
/// `"token":"…"`, `Authorization: Bearer …`, `--password …`) becomes
/// [`KEY_REMOVED`]. After `Authorization`, `Cookie` and `Set-Cookie` the
/// whole rest of the line goes. A name followed by only spaces loses a
/// key-like value of 16 or more characters (`secret wJalr…/K7MD…`). A
/// whole name such as `pin`, `sid`, `session` or `key` counts when `=`
/// follows it directly; a count under a token's name (`max_tokens=512`)
/// stays; on a line that runs `mysql`, `-p<password>` loses its password.
pub fn pairs(text: &str) -> String {
    // A name stops at a dot, so `session.rs:12` names no secret.
    let name_char = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-');
    let mysql = text.to_ascii_lowercase().contains("mysql");
    let mut out = String::with_capacity(text.len());
    let (mut done, mut i) = (0, 0);
    while let Some(c) = char_at(text, i) {
        if !name_char(c) {
            i += c.len_utf8();
            continue;
        }
        let start = i;
        while let Some(c) = char_at(text, i).filter(|&c| name_char(c)) {
            i += c.len_utf8();
        }
        let name = &text[start..i];
        let glued = text.as_bytes().get(i) == Some(&b'=');
        let found = if mysql && name.len() > 2 && name.starts_with("-p") && !name.starts_with("--")
        {
            Some((start + 2, value_end(text, start + 2, false)))
        } else if secret_name(name, false) || (glued && secret_name(name, true)) {
            value_of(text, i, name)
        } else {
            None
        };
        let Some((value, end)) = found else {
            continue;
        };
        out.push_str(&text[done..value]);
        out.push_str(KEY_REMOVED);
        done = end;
        i = end;
    }
    out.push_str(&text[done..]);
    out
}

/// Where the value after a name ending at `at` starts and ends, if there is
/// one to remove.
fn value_of(text: &str, at: usize, name: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let skip = |mut i: usize, quotes: bool| {
        while i < bytes.len()
            && (bytes[i].is_ascii_whitespace() || (quotes && matches!(bytes[i], b'"' | b'\'')))
        {
            i += 1;
        }
        i
    };
    let sep = skip(at, true);
    let next = bytes.get(sep + 1).copied();
    let separated = match bytes.get(sep) {
        Some(b':') => next != Some(b':') && bytes[sep - 1] != b':',
        Some(b'=') => !matches!(next, Some(b'=') | Some(b'>')),
        _ => false,
    };
    let counted = |(value, end): (usize, usize)| {
        let keep = token_count(name) && digits(&text[value..end]);
        (end > value && !keep && marker_len(&text[value..]).is_none()).then_some((value, end))
    };
    if !separated {
        let value = skip(at, false);
        let inline = value > at && !text[at..value].contains(['\n', '\r']);
        let end = value_end(text, value, false);
        let flag = name.starts_with("--") && !text[value..].starts_with('-');
        let keylike = end - value >= 16 && text[value..end].chars().all(key_char);
        return counted((value, end)).filter(|_| inline && (flag || keylike));
    }
    let mut value = skip(sep + 1, true);
    for scheme in ["bearer", "basic", "digest", "token"] {
        let word = bytes.get(value..value + scheme.len());
        let spaced = bytes
            .get(value + scheme.len())
            .is_some_and(u8::is_ascii_whitespace);
        if word.is_some_and(|w| w.eq_ignore_ascii_case(scheme.as_bytes())) && spaced {
            value = skip(value + scheme.len(), false);
        }
    }
    let squashed: String = name.chars().filter_map(fold).map(|(c, _)| c).collect();
    let line = WHOLE_LINE.contains(&squashed.as_str());
    counted((value, value_end(text, value, line)))
}

/// Where a value starting at `value` ends: at a line break when it runs to
/// the end of the line, else at a space or a closing mark. A marker inside
/// counts as one piece.
fn value_end(text: &str, value: usize, line: bool) -> usize {
    let mut at = value;
    while let Some(c) = char_at(text, at) {
        if let Some(len) = marker_len(&text[at..]).filter(|_| at > value) {
            at += len;
            continue;
        }
        let stop = match line {
            true => matches!(c, '\n' | '\r'),
            false => c.is_whitespace() || ",;&)}]\"'<>".contains(c),
        };
        if stop {
            break;
        }
        at += c.len_utf8();
    }
    at
}

/// The characters a key is made of.
pub fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '=')
}

/// Whether one part of a run of key characters (between `/`) is shaped like
/// a token: an app token (`tok-…`), a user action (`ua-…`), an access key
/// id (`AKIA…`), 16 or more hex digits holding 4 digits, a piece (between
/// `-`, `_`, `+`, `=`) of 20 or more characters mixing capitals, small
/// letters and digits, or 24 or more such characters with such a piece of
/// 10.
/// Model and file names (`Model2.5-7B-Instruct-Q4_K_M`) are none of these.
pub fn token_shaped(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    let prefixed = ["tok-", "tok_", "ua-", "ua_"]
        .iter()
        .any(|p| lower.len() > p.len() && lower.starts_with(p));
    let inner = ["_tok_", "-tok-", "_tok-", "-tok_"]
        .iter()
        .any(|p| lower.contains(p));
    let access = part.len() == 20
        && (part.starts_with("AKIA") || part.starts_with("ASIA"))
        && part
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let digits = part.bytes().filter(u8::is_ascii_digit).count();
    let hex = part.len() >= 16 && digits >= 4 && part.bytes().all(|b| b.is_ascii_hexdigit());
    let mixed = |s: &str| {
        s.bytes().any(|b| b.is_ascii_digit())
            && s.bytes().any(|b| b.is_ascii_uppercase())
            && s.bytes().any(|b| b.is_ascii_lowercase())
    };
    let pieces = || part.split(['-', '_', '+', '=']);
    let long_piece = pieces().any(|p| p.len() >= 20 && mixed(p));
    let long_run = part.len() >= 24 && mixed(part) && pieces().any(|p| p.len() >= 10 && mixed(p));
    prefixed || inner || access || hex || long_piece || long_run
}
