// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the test functions in the source, for the catalog check.

use std::path::{Path, PathBuf};

/// Where tests live: every Rust file under these is scanned.
const SOURCES: &[&str] = &["crates", "examples", "xtask"];

/// A test function found in the source.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Found {
    pub file: String,
    pub name: String,
    /// It carries `#[ignore]`: it does not run unless asked for.
    pub ignored: bool,
}

/// Every test function under the source directories: a function directly
/// after `#[test]` or `#[tokio::test…]`, other attributes and comments
/// allowed between. `proptest!` blocks use the same attribute.
pub fn scan(root: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    let mut stack: Vec<PathBuf> = SOURCES.iter().map(|s| root.join(s)).collect();
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if path.is_dir() {
                // A build directory is not source. Only a real one is
                // left out: a module that happens to be named `target`
                // holds tests like any other.
                let built = path.file_name().is_some_and(|n| n == "target")
                    && path.join("CACHEDIR.TAG").exists();
                if !built {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let file = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                for (name, ignored) in found_in(&text) {
                    found.push(Found {
                        file: file.clone(),
                        name,
                        ignored,
                    });
                }
            }
        }
    }
    found.sort();
    found
}

/// The path an attribute names: `test` for `#[test]`, `tokio::test` for
/// `#[tokio::test(flavor = "…")]`.
fn attribute_path(attribute: &str) -> &str {
    let end = attribute.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'));
    attribute[..end.unwrap_or(attribute.len())].trim_start_matches("::")
}

/// The attributes a line applies: its own, or for `#[cfg_attr(when, a,
/// b)]` the ones it applies when its condition holds.
fn applied(line: &str) -> Vec<&str> {
    let Some(inner) = line.strip_prefix("#[") else {
        return Vec::new();
    };
    let inner = inner.trim_start();
    let Some(conditional) = inner.strip_prefix("cfg_attr(") else {
        return vec![inner];
    };
    // Split at the commas outside every bracket; the first part is the
    // condition.
    let (mut depth, mut from, mut parts) = (0usize, 0, Vec::new());
    for (at, c) in conditional.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' if depth == 0 => {
                parts.push(&conditional[from..at]);
                from = conditional.len();
                break;
            }
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&conditional[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&conditional[from..]);
    parts.into_iter().skip(1).map(str::trim).collect()
}

/// Whether a line makes the function after it a test: `#[test]` under any
/// path (`#[tokio::test]`, `#[::core::prelude::v1::test]`), also where a
/// `cfg_attr` applies it.
fn is_test_attribute(line: &str) -> bool {
    applied(line).into_iter().any(|attribute| {
        let path = attribute_path(attribute);
        path == "test" || path.ends_with("::test")
    })
}

/// `#[ignore]` itself. One a `cfg_attr` applies holds on some platforms
/// only, so the test still runs and is not counted as ignored.
fn is_ignore_attribute(line: &str) -> bool {
    line.strip_prefix("#[")
        .is_some_and(|inner| attribute_path(inner.trim_start()) == "ignore")
}

/// The source as the compiler takes it for code: comments left out, and
/// every string and character literal emptied. What a comment or a
/// literal holds is never a test, and never opens or closes a comment.
/// Block comments nest. Line breaks stay where they were.
fn code_of(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    // Skip to `end`, keeping only the line breaks passed.
    let skip = |out: &mut String, from: usize, end: usize| {
        out.extend(
            chars[from..end.min(chars.len())]
                .iter()
                .filter(|c| **c == '\n'),
        );
    };
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        match c {
            '/' if next == Some('/') => {
                let end = (at..chars.len()).find(|i| chars[*i] == '\n');
                at = end.unwrap_or(chars.len());
            }
            '/' if next == Some('*') => {
                let (mut depth, mut end) = (1usize, at + 2);
                while end < chars.len() && depth > 0 {
                    match (chars[end], chars.get(end + 1)) {
                        ('/', Some('*')) => (depth, end) = (depth + 1, end + 2),
                        ('*', Some('/')) => (depth, end) = (depth - 1, end + 2),
                        _ => end += 1,
                    }
                }
                skip(&mut out, at, end);
                out.push(' ');
                at = end;
            }
            '"' => {
                let mut end = at + 1;
                while end < chars.len() && chars[end] != '"' {
                    end += 1 + usize::from(chars[end] == '\\');
                }
                out.push('"');
                skip(&mut out, at, end);
                out.push('"');
                at = end + 1;
            }
            // A raw string, `r"…"` or `r#"…"#`, also after `b` or `c`:
            // nothing inside it is an escape.
            'r' if at == 0
                || !word(chars[at - 1])
                || (matches!(chars[at - 1], 'b' | 'c') && (at == 1 || !word(chars[at - 2]))) =>
            {
                let hashes = chars[at + 1..].iter().take_while(|c| **c == '#').count();
                if chars.get(at + 1 + hashes) != Some(&'"') {
                    out.push(c);
                    at += 1;
                    continue;
                }
                let mut end = at + 2 + hashes;
                let closes = |end: usize| {
                    chars[end] == '"'
                        && chars[end + 1..].iter().take_while(|c| **c == '#').count() >= hashes
                };
                while end < chars.len() && !closes(end) {
                    end += 1;
                }
                out.push_str("r\"");
                skip(&mut out, at, end);
                out.push('"');
                at = end + 1 + hashes;
            }
            // A character, not a lifetime: escaped, or closed right after.
            '\'' if next == Some('\\') || chars.get(at + 2) == Some(&'\'') => {
                let mut end = at + 1;
                while end < chars.len() && chars[end] != '\'' {
                    end += 1 + usize::from(chars[end] == '\\');
                }
                out.push_str("' '");
                at = end + 1;
            }
            _ => {
                out.push(c);
                at += 1;
            }
        }
    }
    out
}

/// A function's line without its visibility: `pub`, `pub(crate)`,
/// `pub(in some::path)`.
fn without_visibility(line: &str) -> &str {
    let Some(rest) = line.strip_prefix("pub") else {
        return line;
    };
    let after = match rest.strip_prefix('(') {
        Some(inside) => inside.split_once(')').map(|(_, after)| after),
        None => Some(rest),
    };
    match after {
        Some(after) if after.starts_with(' ') => after.trim_start(),
        _ => line,
    }
}

/// The names of the test functions in one file's text.
#[cfg(test)]
pub fn tests_in(text: &str) -> Vec<String> {
    found_in(text).into_iter().map(|(name, _)| name).collect()
}

/// The code with each attribute on lines of its own, as the formatter
/// leaves it. The formatter does not reach the body of a macro, where
/// `#[test] fn f()` and `#[ignore] #[test]` may share a line; read as
/// written, the first hid its test and the second its attribute.
fn attributes_apart(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    let mut out = String::with_capacity(code.len());
    let mut at = 0;
    while at < chars.len() {
        if chars[at] != '#' || chars.get(at + 1) != Some(&'[') {
            out.push(chars[at]);
            at += 1;
            continue;
        }
        let (mut depth, mut end) = (0usize, at + 1);
        while end < chars.len() {
            match chars[end] {
                '[' | '(' | '{' => depth += 1,
                ']' | ')' | '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            end += 1;
            if depth == 0 {
                break;
            }
        }
        let line = out.rsplit('\n').next().unwrap_or_default();
        if !line.trim().is_empty() {
            out.push('\n');
        }
        out.extend(&chars[at..end]);
        out.push('\n');
        at = end;
    }
    out
}

/// The test functions in one file's text, and whether each is ignored:
/// `#[ignore]` may stand before or after the test attribute.
pub fn found_in(text: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    let code = attributes_apart(&code_of(text));
    let mut lines = code.lines().map(str::trim);
    let mut ignored = false;
    while let Some(line) = lines.next() {
        if !is_test_attribute(line) {
            // An `#[ignore]` above counts until code other than an
            // attribute or a comment comes between.
            let between = line.starts_with("#[") || line.starts_with("//") || line.is_empty();
            ignored = is_ignore_attribute(line) || (ignored && between);
            continue;
        }
        let mut open = !line.ends_with(']');
        for next in lines.by_ref() {
            if open {
                open = !next.ends_with(']');
                continue;
            }
            if next.starts_with("#[") {
                ignored |= is_ignore_attribute(next);
                open = !next.ends_with(']');
                continue;
            }
            if next.starts_with("//") || next.is_empty() {
                continue;
            }
            let rest = without_visibility(next)
                .trim_start_matches("async ")
                .strip_prefix("fn ");
            if let Some(rest) = rest {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                found.push((name, ignored));
            }
            break;
        }
        ignored = false;
    }
    found
}
