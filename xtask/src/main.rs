// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Repository tasks, run as `cargo xtask <task>`.
//!
//! - `frozen-fixtures [base]`: fail if this change edits or removes an
//!   existing line under `crates/proto/fixtures/`. Shapes are frozen; a
//!   shape change needs a new protocol version and its own fixture
//!   directory (`docs/versioning.md`). `base` defaults to the pull
//!   request's base branch; outside a pull request there is nothing to
//!   compare.
//! - `catalog`: fail if a catalog entry under `tests/catalog/` is malformed,
//!   repeats another's id, fingerprint (also with its clause marks moved
//!   or its words joined or split)
//!   or test, is filed under another crate, or names a test that does
//!   not exist, if a test has no entry, if a test is ignored without its
//!   entry saying why, or if a known failure and its section of
//!   `test-failures.md` do not name each other (`tests/catalog/README.md`).
//! - `test-results [out]`: run every package's tests, ignored ones too,
//!   and write pass or fail per catalog id to `out` (default
//!   `test-results.json`).

use std::path::{Path, PathBuf};
use std::process::{exit, Command};

mod catalog;
#[cfg(test)]
mod catalog_attacks;
#[cfg(test)]
mod catalog_hardening;
mod catalog_rules;
mod failures;
mod fixtures;
#[cfg(test)]
mod fixtures_hardening;
#[cfg(test)]
mod repo_rules;
mod results;
#[cfg(test)]
mod results_attacks;
mod scan;
#[cfg(test)]
mod scan_attacks;
#[cfg(test)]
mod scan_hardening;
#[cfg(test)]
mod scan_lines;

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("frozen-fixtures") => frozen_fixtures(args.next()),
        Some("catalog") => check_catalog(),
        Some("test-results") => {
            let out = args
                .next()
                .map_or_else(|| PathBuf::from("test-results.json"), PathBuf::from);
            if !results::write(&root(), &out) {
                exit(1);
            }
        }
        _ => {
            eprintln!(
                "usage: cargo xtask frozen-fixtures [base-branch] | catalog | test-results [out]"
            );
            exit(2);
        }
    }
}

/// The repository root: the xtask crate's parent.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives inside the repository")
        .to_path_buf()
}

fn check_catalog() {
    let mut problems = catalog::check(&root());
    let (entries, _) = catalog::load(&root());
    problems.extend(failures::check(&root(), &entries));
    if problems.is_empty() {
        println!("catalog: every entry is unique and names a test, and every test has one");
        return;
    }
    eprintln!("The test catalog has problems (tests/catalog/README.md):");
    for problem in &problems {
        eprintln!("  {problem}");
    }
    exit(1);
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

fn frozen_fixtures(base: Option<String>) {
    let base = base
        .or_else(|| std::env::var("GITHUB_BASE_REF").ok())
        .filter(|base| !base.is_empty());
    let Some(base) = base else {
        println!("frozen-fixtures: not a pull request, nothing to compare");
        return;
    };
    git(&["fetch", "--quiet", "--depth=1", "origin", &base]);
    let removed = fixtures::removed_since(&root(), "FETCH_HEAD", "HEAD").unwrap_or_else(|why| {
        eprintln!("frozen-fixtures: {why}");
        exit(1);
    });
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
    use crate::fixtures::removed_lines;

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
}
