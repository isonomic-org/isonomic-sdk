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
                if path.file_name().is_some_and(|n| n != "target") {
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

fn is_test_attribute(line: &str) -> bool {
    line == "#[test]" || line.starts_with("#[tokio::test")
}

fn is_ignore_attribute(line: &str) -> bool {
    line == "#[ignore]" || line.starts_with("#[ignore ") || line.starts_with("#[ignore=")
}

/// An attribute line without a comment after it: `#[test] // why` and
/// `#[test] /* why */` read as `#[test]`. A `//` inside the attribute (a
/// link in a reason) stays.
fn code(line: &str) -> &str {
    if !line.starts_with("#[") {
        return line;
    }
    let mut line = line
        .match_indices("//")
        .map(|(at, _)| line[..at].trim_end())
        .find(|attribute| attribute.ends_with(']'))
        .unwrap_or(line);
    let mut attribute = line;
    while let Some(at) = attribute.rfind("/*").filter(|_| attribute.ends_with("*/")) {
        attribute = attribute[..at].trim_end();
    }
    if attribute.ends_with(']') {
        line = attribute;
    }
    line
}

/// The file's lines as the scan reads them: trimmed, and without what a
/// block comment that starts its line holds. A test commented out that
/// way does not run, so it is not a test; what follows the comment's end
/// on the same line is code again, so a test there still is one. Block
/// comments nest, as the compiler reads them: an inner one that closes
/// does not end the outer one.
fn lines_of(text: &str) -> Vec<&str> {
    let mut depth = 0usize;
    let mut lines = Vec::new();
    for line in text.lines().map(str::trim) {
        let mut rest = line;
        loop {
            if depth > 0 {
                match (rest.find("/*"), rest.find("*/")) {
                    (Some(open), close) if close.is_none_or(|close| open < close) => {
                        depth += 1;
                        rest = &rest[open + 2..];
                    }
                    (_, Some(close)) => {
                        depth -= 1;
                        rest = &rest[close + 2..];
                        if depth == 0 {
                            rest = rest.trim_start();
                        }
                    }
                    _ => {
                        rest = "";
                        break;
                    }
                }
            } else if let Some(inside) = rest.strip_prefix("/*") {
                rest = inside;
                depth = 1;
            } else {
                break;
            }
        }
        lines.push(code(rest));
    }
    lines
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

/// The test functions in one file's text, and whether each is ignored:
/// `#[ignore]` may stand before or after the test attribute.
pub fn found_in(text: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    let mut lines = lines_of(text).into_iter();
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
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                found.push((name, ignored));
            }
            break;
        }
        ignored = false;
    }
    found
}
