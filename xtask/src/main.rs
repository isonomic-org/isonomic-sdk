// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Repository tasks, run as `cargo xtask <task>`.
//!
//! - `frozen-fixtures [base]`: fail if this change edits or removes an
//!   existing line under `crates/proto/fixtures/`. Shapes are frozen; a
//!   shape change needs a new protocol version and its own fixture
//!   directory (`docs/versioning.md`). A line may move unchanged to another
//!   fixture file (a full file is split as `<interface>-2.jsonl`): each
//!   removed line must still be there, as often as before, somewhere under
//!   the fixtures. Files are compared as text whatever `.gitattributes`
//!   says. `base` defaults to the pull request's base branch; outside a
//!   pull request there is nothing to compare.

use std::collections::HashMap;
use std::process::{exit, Command};

const FIXTURES: &str = "crates/proto/fixtures/";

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

fn git(args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("could not run git: {e}"));
    if !output.status.success() {
        eprintln!("git {} failed:", args.join(" "));
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        exit(1);
    }
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Lines a unified diff removes, without the file headers.
fn removed_lines(diff: &str) -> Vec<&str> {
    diff.lines()
        .filter(|line| line.starts_with('-') && !line.starts_with("---"))
        .collect()
}

/// Lines a unified diff adds to `.jsonl` files, the ones the fixture
/// tests read, without the file headers.
fn added_lines(diff: &str) -> Vec<&str> {
    let mut read = false;
    let mut added = Vec::new();
    for line in diff.lines() {
        if let Some(path) = line.strip_prefix("+++ ") {
            read = path.ends_with(".jsonl");
        } else if read && line.starts_with('+') {
            added.push(line);
        }
    }
    added
}

/// The removed lines that were not added back elsewhere, counting each
/// text as often as it occurs: a line moved between fixture files is the
/// same line, a line changed or dropped is not.
fn not_moved<'a>(removed: Vec<&'a str>, added: &[&str]) -> Vec<&'a str> {
    let mut back: HashMap<&str, usize> = HashMap::new();
    for line in added {
        *back.entry(&line[1..]).or_default() += 1;
    }
    removed
        .into_iter()
        .filter(|line| match back.get_mut(&line[1..]) {
            Some(n) if *n > 0 => {
                *n -= 1;
                false
            }
            _ => true,
        })
        .collect()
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
    let diff = git(&[
        "diff",
        "--unified=0",
        "--text",
        "--no-textconv",
        "--no-ext-diff",
        "--no-renames",
        "FETCH_HEAD",
        "HEAD",
        "--",
        FIXTURES,
    ]);
    let added = added_lines(&diff);
    let removed = not_moved(removed_lines(&diff), &added);
    if removed.is_empty() {
        println!("frozen-fixtures: no existing fixture line changed");
        return;
    }
    eprintln!(
        "An existing fixture line was changed or removed. Shapes are frozen: raise \
         PROTOCOL_VERSION and add fixtures/v<N>/ instead (docs/versioning.md)."
    );
    for line in removed {
        eprintln!("{line}");
    }
    exit(1);
}

#[cfg(test)]
mod tests {
    use super::{added_lines, not_moved, removed_lines};

    #[test]
    fn only_removed_content_lines_count() {
        let diff = "\
diff --git a/x.jsonl b/x.jsonl
--- a/x.jsonl
+++ b/x.jsonl
@@ -2 +2 @@
-{\"old\":1}
+{\"new\":1}
@@ -9,0 +10 @@
+{\"added\":1}
";
        assert_eq!(removed_lines(diff), ["-{\"old\":1}"]);
        assert!(removed_lines("+++ b/x\n+{\"added\":1}\n").is_empty());
    }

    #[test]
    fn a_line_moved_to_another_file_is_not_removed() {
        let diff = "\
diff --git a/a.jsonl b/a.jsonl
--- a/a.jsonl
+++ b/a.jsonl
@@ -2,2 +1,0 @@
-{\"kept\":1}
-{\"kept\":1}
diff --git a/a-2.jsonl b/a-2.jsonl
--- /dev/null
+++ b/a-2.jsonl
@@ -0,0 +1 @@
+{\"kept\":1}
";
        let removed = not_moved(removed_lines(diff), &added_lines(diff));
        // Two copies left, one came back: the other was removed.
        assert_eq!(removed, ["-{\"kept\":1}"]);
        let edited = "+++ b/a.jsonl\n-{\"a\":1}\n+{\"a\":2}\n";
        assert_eq!(
            not_moved(removed_lines(edited), &added_lines(edited)).len(),
            1
        );
        // A line moved out of the files the tests read is removed.
        let hidden = "--- a/a.jsonl\n+++ b/a.jsonl\n-{\"a\":1}\n+++ b/a.txt\n+{\"a\":1}\n";
        assert_eq!(
            not_moved(removed_lines(hidden), &added_lines(hidden)).len(),
            1
        );
    }
}
