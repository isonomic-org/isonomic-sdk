// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `tests/catalog/README.md` that an entry can break while it
//! still parses and names a test of its own: an id filed under another
//! crate, a fingerprint that is the old one with its clause marks moved
//! or its words joined or split,
//! a fingerprint without its three clauses, a generation and a job that
//! contradict each other, and a test both retired and a known failure.

use std::collections::BTreeMap;

use crate::catalog::Entry;

/// The job of every entry written before the campaign.
pub const PRE_CAMPAIGN: &str = "pre-campaign";

/// Where the tests of an area live: its crate's directory.
pub fn area_dir(area: &str) -> String {
    match area {
        "hello_app" => "examples/hello-app/".to_string(),
        "xtask" => "xtask/".to_string(),
        area => format!("crates/{area}/"),
    }
}

/// The words of a fingerprint, in order, whatever its clauses.
fn words(fingerprint: &str) -> String {
    let words = fingerprint.split(|c: char| !c.is_ascii_alphanumeric());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join(" ").to_lowercase()
}

/// The letters and digits of a fingerprint, in order, whatever its
/// clauses and wherever its words are split: `eof error` and `eoferror`
/// name one thing.
fn letters(fingerprint: &str) -> String {
    let letters = fingerprint.chars().filter(char::is_ascii_alphanumeric);
    letters.map(|c| c.to_ascii_lowercase()).collect()
}

/// The problems the entries have under these rules.
pub fn rules(entries: &[Entry]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut by_words: BTreeMap<String, Vec<&Entry>> = BTreeMap::new();
    for entry in entries {
        let id = &entry.id;
        let area = id.split('.').next().unwrap_or_default();
        if !entry.test.starts_with(&area_dir(area)) {
            problems.push(format!(
                "{id}: the area {area:?} is not the crate of {}",
                entry.test
            ));
        }
        let clauses = entry.fingerprint.split('|').count();
        let (wanted, right) = match entry.generation {
            0 => ("at least two", clauses >= 2),
            _ => ("three", clauses == 3),
        };
        if !right {
            problems.push(format!(
                "{id}: a fingerprint has {wanted} clauses, subject | condition | expectation"
            ));
        }
        if (entry.generation == 0) != (entry.job == PRE_CAMPAIGN) {
            problems.push(format!(
                "{id}: generation 0 and the job {PRE_CAMPAIGN:?} go together"
            ));
        }
        if entry.known_failure.is_some() && entry.retired.is_some() {
            problems.push(format!(
                "{id}: a retired test has no known failure; remove one of the two"
            ));
        }
        by_words
            .entry(letters(&entry.fingerprint))
            .or_default()
            .push(entry);
    }
    for owners in by_words.values() {
        let mut prints: Vec<&str> = owners.iter().map(|e| e.fingerprint.as_str()).collect();
        prints.dedup();
        // The same fingerprint twice is reported as shared already.
        if owners.len() > 1 && prints.len() > 1 {
            let ids: Vec<&str> = owners.iter().map(|e| e.id.as_str()).collect();
            problems.push(format!(
                "fingerprints of the same words {:?}, split differently, are held by {}",
                words(prints[0]),
                ids.join(", ")
            ));
        }
    }
    problems
}
