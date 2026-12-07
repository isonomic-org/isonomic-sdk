// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The frozen-fixtures gate: which fixture lines a change takes away.
//!
//! The comparison is read from git, and git has many ways to say "these
//! files differ" without printing the lines: a rename, a file it takes for
//! binary, a diff driver or a colour set in the configuration or in a
//! `.gitattributes` file the change itself brings. Each is switched off
//! here, so every line that was in the base and is not in the head is
//! printed as removed.

use std::path::Path;
use std::process::Command;

pub(crate) const FIXTURES: &str = "crates/proto/fixtures/";

/// How git is asked: every fixture file as text, line by line, with no
/// help from the repository's or the person's settings. `--minimal`
/// keeps lines that were only added to from showing as removed.
const DIFF: &[&str] = &[
    "diff",
    "--unified=0",
    "--minimal",
    "--no-renames",
    "--text",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// Lines a unified diff removes, without the file headers. A header
/// stands between `diff --git` and the file's first hunk; inside a hunk
/// a line that starts with `-` is content, whatever follows the dash.
pub(crate) fn removed_lines(diff: &str) -> Vec<&str> {
    let mut in_hunk = false;
    let mut removed = Vec::new();
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            in_hunk = false;
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if line.starts_with('-') && (in_hunk || !line.starts_with("---")) {
            removed.push(line);
        }
    }
    removed
}

/// The fixture lines `base` held that `head` does not, each with its
/// leading `-`, read from the git repository at `repo`.
pub(crate) fn removed_since(repo: &Path, base: &str, head: &str) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(DIFF)
        .args([base, head, "--", FIXTURES])
        .output()
        .map_err(|e| format!("could not run git: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git diff failed: {stderr}"));
    }
    let diff = String::from_utf8_lossy(&output.stdout);
    // With `--text` git prints no such line; if it ever does, a change
    // went unread, and that is a failure, not a pass.
    if let Some(unread) = diff.lines().find(|l| l.starts_with("Binary files ")) {
        return Err(format!("git did not print a change: {unread}"));
    }
    Ok(removed_lines(&diff).into_iter().map(String::from).collect())
}
