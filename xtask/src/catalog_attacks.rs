// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Entries that get a second test of one behaviour, or a test filed
//! where nobody looks for it, past a check that compares ids,
//! fingerprints and tests as text.

use std::path::PathBuf;

use crate::catalog::{check, CATALOG};

/// A repository with a catalog and test files of two crates, under the
/// system's temporary directory. Removed when dropped.
struct Tree(PathBuf);

impl Tree {
    /// One test per name in `tests`, in `crates/x/tests/t.rs`, and the
    /// same again in `crates/y/tests/t.rs`.
    fn new(name: &str, entries: &[String], tests: &[&str]) -> Self {
        let root =
            std::env::temp_dir().join(format!("isonomic-attacks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(CATALOG)).unwrap();
        for text in entries {
            let id = text.lines().next().unwrap().trim_start_matches("id: ");
            std::fs::write(root.join(CATALOG).join(format!("{id}.yaml")), text).unwrap();
        }
        // `@` for `#`, so the scan of this file finds no test in it.
        let source: String = tests
            .iter()
            .map(|test| format!("@[test]\nfn {test}() {{}}\n"))
            .collect();
        for krate in ["x", "y"] {
            let dir = root.join("crates").join(krate).join("tests");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("t.rs"), source.replace('@', "#")).unwrap();
        }
        Self(root)
    }

    /// What the check reports, but for crate `y`'s tests: they are
    /// there to be named wrongly, and have no entries of their own.
    fn problems(&self) -> Vec<String> {
        let mut problems = check(&self.0);
        problems.retain(|p| !p.starts_with("crates/y/"));
        problems
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An entry of crate `x` (or of `area`'s id over crate `krate`'s test).
fn entry(area: &str, krate: &str, test: &str, print: &str, tail: &str) -> String {
    format!(
        "id: {area}.a.{test}\nlayer: unit\nplatforms: [linux]\n\
         test: crates/{krate}/tests/t.rs::{test}\ngiven: \"g\"\nwhen: \"w\"\nthen: \"t\"\n\
         fingerprint: \"{print}\"\n{tail}"
    )
}

const CAMPAIGN: &str = "generation: 3\njob: \"j\"\n";

#[test]
fn a_fingerprint_with_its_clause_marks_moved_is_the_same_fingerprint() {
    let tests = ["first", "second", "third", "fourth", "other"];
    let entries = [
        entry(
            "x",
            "x",
            "first",
            "read frame | stream ends | error",
            CAMPAIGN,
        ),
        // The same words: a mark moved, and the clauses cut elsewhere.
        entry(
            "x",
            "x",
            "second",
            "read | frame stream ends | error",
            CAMPAIGN,
        ),
        entry(
            "x",
            "x",
            "third",
            "read frame stream | ends | error",
            CAMPAIGN,
        ),
        // The same fingerprint as written is reported once, as shared.
        entry(
            "x",
            "x",
            "fourth",
            "read frame | stream ends | error",
            CAMPAIGN,
        ),
        // Other words, or the same in another order, are another test.
        entry(
            "x",
            "x",
            "other",
            "read frame | error | stream ends",
            CAMPAIGN,
        ),
    ];
    let problems = Tree::new("moved", &entries, &tests).problems();
    let expected = [
        "fingerprint \"read frame | stream ends | error\" is shared by x.a.first, x.a.fourth",
        "fingerprints of the same words \"read frame stream ends error\", split differently, \
         are held by x.a.first, x.a.fourth, x.a.second, x.a.third",
    ];
    assert_eq!(problems, expected);
}

#[test]
fn a_fingerprint_names_a_subject_a_condition_and_an_expectation() {
    let tests = ["one", "two", "four", "old", "bare"];
    let before = "generation: 0\njob: \"pre-campaign\"\n";
    let entries = [
        entry("x", "x", "one", "everything works", CAMPAIGN),
        entry("x", "x", "two", "frame | works", CAMPAIGN),
        entry("x", "x", "four", "frame | read | twice | works", CAMPAIGN),
        // Written before the campaign: the area and the test's name.
        entry("x", "x", "old", "x a | old", before),
        entry("x", "x", "bare", "bare", before),
    ];
    let problems = Tree::new("clauses", &entries, &tests).problems();
    let three = "a fingerprint has three clauses, subject | condition | expectation";
    let two = "a fingerprint has at least two clauses, subject | condition | expectation";
    let expected = [
        format!("x.a.bare: {two}"),
        format!("x.a.four: {three}"),
        format!("x.a.one: {three}"),
        format!("x.a.two: {three}"),
    ];
    assert_eq!(problems, expected);
}

#[test]
fn an_entry_is_filed_under_the_crate_of_its_test() {
    let tests = ["own", "elsewhere", "prefix"];
    let entries = [
        entry("x", "x", "own", "a | b | c", CAMPAIGN),
        // Filed under `y`, where a search of `x`'s entries misses it.
        entry("y", "x", "elsewhere", "d | e | f", CAMPAIGN),
        // An area that only starts like the crate's name.
        entry("xy", "x", "prefix", "g | h | i", CAMPAIGN),
    ];
    let problems = Tree::new("area", &entries, &tests).problems();
    let expected = [
        "xy.a.prefix: the area \"xy\" is not the crate of crates/x/tests/t.rs::prefix",
        "y.a.elsewhere: the area \"y\" is not the crate of crates/x/tests/t.rs::elsewhere",
    ];
    assert_eq!(problems, expected);
    // The areas whose crates are not under `crates/`.
    assert_eq!(
        crate::catalog_rules::area_dir("hello_app"),
        "examples/hello-app/"
    );
    assert_eq!(crate::catalog_rules::area_dir("xtask"), "xtask/");
}

#[test]
fn a_generation_and_a_job_that_contradict_each_other_are_reported() {
    let both = "generation: 3\njob: \"j\"\nknown_failure: \"tests/catalog/test-failures.md#x\"\n\
                retired: \"what it tested is gone\"\n";
    let entries = [
        // A campaign test passed off as one that was always there.
        entry(
            "x",
            "x",
            "early",
            "a | b | c",
            "generation: 0\njob: \"j\"\n",
        ),
        entry(
            "x",
            "x",
            "late",
            "d | e | f",
            "generation: 4\njob: \"pre-campaign\"\n",
        ),
        entry(
            "x",
            "x",
            "sound",
            "g | h",
            "generation: 0\njob: \"pre-campaign\"\n",
        ),
        entry("x", "x", "both", "j | k | l", both),
    ];
    // The retired one has no test left.
    let source = ["early", "late", "sound"];
    let mut problems = Tree::new("jobs", &entries, &source).problems();
    problems.retain(|p| !p.contains("test-failures.md"));
    let together = "generation 0 and the job \"pre-campaign\" go together";
    let expected = [
        "x.a.both: a retired test has no known failure; remove one of the two".to_string(),
        format!("x.a.early: {together}"),
        format!("x.a.late: {together}"),
    ];
    assert_eq!(problems, expected);
}
