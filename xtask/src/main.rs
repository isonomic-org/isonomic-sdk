// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Repository tasks, run as `cargo xtask <task>`.
//!
//! - `frozen-fixtures [base]`: fail if this change edits or removes an
//!   existing fixture line. Shapes are frozen; a shape change needs a new
//!   protocol version and its own fixture directory (`docs/versioning.md`).
//!   The fixtures are the `*.jsonl` files directly in each
//!   `crates/proto/fixtures/v<N>/`, as the fixture tests read them. Every
//!   line of them at the base must still be in the same `v<N>` at this
//!   commit, byte for byte and as often as before; it may move to another
//!   file there (a full file goes on as `<interface>-2.jsonl`). Files are
//!   read from git as they are stored, whatever `.gitattributes` says, and
//!   only regular files count. `base` defaults to the pull request's base
//!   branch; outside a pull request there is nothing to compare.

use std::collections::HashMap;
use std::process::{exit, Command};

const FIXTURES: &str = "crates/proto/fixtures/";

/// Fixture lines, keyed by version folder and text, with how often each
/// occurs there.
type Lines = HashMap<(String, Vec<u8>), usize>;

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("frozen-fixtures") => frozen_fixtures(args.next()),
        _ => {
            eprintln!("usage: cargo xtask frozen-fixtures [base-branch]");
            exit(2);
        }
    }
}

fn git(args: &[&str]) -> Vec<u8> {
    let output = Command::new("git")
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("could not run git: {e}"));
    if !output.status.success() {
        eprintln!("git {} failed:", args.join(" "));
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        exit(1);
    }
    output.stdout
}

/// The version folder of a fixture file: `v<N>` for a regular file
/// `crates/proto/fixtures/v<N>/<name>.jsonl`, nothing for any other path
/// or kind of entry (a link, a file in a subfolder).
fn version_of<'a>(mode: &str, path: &'a str) -> Option<&'a str> {
    if mode != "100644" && mode != "100755" {
        return None;
    }
    let (version, name) = path.strip_prefix(FIXTURES)?.split_once('/')?;
    let numbered = version
        .strip_prefix('v')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    // `<stem>.jsonl`, the stem lower-case letters, digits and dashes: the
    // names the fixture tests read.
    let plain = name.strip_suffix(".jsonl").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    });
    (numbered && plain).then_some(version)
}

/// Every fixture line at `rev`.
fn fixture_lines(rev: &str) -> Lines {
    // `-z`: paths as stored, never quoted.
    let listing = git(&["ls-tree", "-r", "-z", "--full-tree", rev, "--", FIXTURES]);
    let mut lines = Lines::new();
    let listing = String::from_utf8_lossy(&listing);
    for entry in listing.split('\0').filter(|e| !e.is_empty()) {
        // `<mode> <type> <object>\t<path>`
        let Some((meta, path)) = entry.split_once('\t') else {
            continue;
        };
        let fields: Vec<&str> = meta.split(' ').collect();
        let (Some(mode), Some(object)) = (fields.first(), fields.get(2)) else {
            continue;
        };
        let Some(version) = version_of(mode, path) else {
            continue;
        };
        for line in split_lines(&git(&["cat-file", "blob", object])) {
            *lines.entry((version.to_string(), line)).or_default() += 1;
        }
    }
    lines
}

/// Non-empty lines, split on `\n` alone, so a `\r` is part of a line.
fn split_lines(text: &[u8]) -> Vec<Vec<u8>> {
    text.split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// The base lines missing at head, once for each missing copy.
fn missing(base: &Lines, head: &Lines) -> Vec<(String, String)> {
    let mut gone = Vec::new();
    for (key, &count) in base {
        let kept = head.get(key).copied().unwrap_or(0);
        for _ in kept..count {
            let text = String::from_utf8_lossy(&key.1).into_owned();
            gone.push((key.0.clone(), text));
        }
    }
    gone.sort();
    gone
}

fn frozen_fixtures(base: Option<String>) {
    let base = base
        .or_else(|| std::env::var("GITHUB_BASE_REF").ok())
        .filter(|base| !base.is_empty());
    let Some(base) = base else {
        println!("frozen-fixtures: not a pull request, nothing to compare");
        return;
    };
    git(&["fetch", "--quiet", "--depth=1", "origin", &base]);
    let gone = missing(&fixture_lines("FETCH_HEAD"), &fixture_lines("HEAD"));
    if gone.is_empty() {
        println!("frozen-fixtures: no existing fixture line changed");
        return;
    }
    eprintln!(
        "An existing fixture line was changed or removed. Shapes are frozen: raise \
         PROTOCOL_VERSION and add fixtures/v<N>/ instead (docs/versioning.md)."
    );
    for (version, line) in gone {
        eprintln!("{version}: {line}");
    }
    exit(1);
}

#[cfg(test)]
mod tests {
    use super::{missing, split_lines, version_of, Lines};

    fn set(lines: &[(&str, &str)]) -> Lines {
        let mut set = Lines::new();
        for (version, line) in lines {
            let key = (version.to_string(), line.as_bytes().to_vec());
            *set.entry(key).or_default() += 1;
        }
        set
    }

    #[test]
    fn only_regular_jsonl_files_directly_in_a_version_folder_count() {
        let f = "crates/proto/fixtures/";
        let at = |path: &str| format!("{f}{path}");
        assert_eq!(version_of("100644", &at("v0/agents.jsonl")), Some("v0"));
        assert_eq!(version_of("100644", &at("v12/a-2.jsonl")), Some("v12"));
        for path in [
            "v0/.jsonl",
            "v0/\u{e9}.jsonl",
            "v0/A.jsonl",
            "v0/a b.jsonl",
            "v0/a_b.jsonl",
            "v0/old/a.jsonl",
            "agents.jsonl",
            "v0/a.txt",
            "vx/a.jsonl",
            "v/a.jsonl",
        ] {
            assert_eq!(version_of("100644", &at(path)), None, "{path}");
        }
        assert_eq!(version_of("120000", &at("v0/a.jsonl")), None);
        assert_eq!(version_of("100644", "docs/v0/a.jsonl"), None);
    }

    #[test]
    fn a_line_may_move_within_its_version_but_not_change_or_leave() {
        let (a, b) = ("{\"a\":1}", "{\"b\":2}");
        let base = set(&[("v0", a), ("v0", a), ("v0", b)]);
        // The key holds no file name: a move between files of v0 is kept.
        assert!(missing(&base, &base).is_empty());
        let one_copy = set(&[("v0", a), ("v0", b)]);
        assert_eq!(missing(&base, &one_copy), [("v0".into(), a.into())]);
        let other_version = set(&[("v0", a), ("v1", a), ("v0", b)]);
        assert_eq!(missing(&base, &other_version).len(), 1);
        let crlf = set(&[("v0", a), ("v0", a), ("v0", "{\"b\":2}\r")]);
        assert_eq!(missing(&base, &crlf), [("v0".into(), b.into())]);
    }

    #[test]
    fn lines_split_on_newline_alone() {
        let lines = split_lines(b"{\"a\":1}\r\n\n{\"b\":2}\n");
        assert_eq!(lines, [b"{\"a\":1}\r".to_vec(), b"{\"b\":2}".to_vec()]);
    }
}
