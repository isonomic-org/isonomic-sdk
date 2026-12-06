// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The open failures file against the catalog. An ignored test's entry
//! says `known_failure` and points at a section of
//! `tests/catalog/test-failures.md`; that section is where the bug is
//! described until it is fixed. A pointer at no section, or a section no
//! entry points at, is a bug nobody can find or one already fixed and
//! still listed.

use std::collections::BTreeSet;
use std::path::Path;

use crate::catalog::{Entry, CATALOG};

pub const FILE: &str = "test-failures.md";

/// What an entry's `known_failure` must be: the file, and the anchor its
/// section's heading gets (the id without its dots).
pub fn pointer(id: &str) -> String {
    format!("{CATALOG}/{FILE}#{}", id.replace('.', ""))
}

/// The ids the file has a section for: its `## <id>` headings.
fn sections(text: &str) -> Vec<&str> {
    let mut fenced = false;
    let mut found = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        match line.strip_prefix("## ") {
            Some(heading) if !fenced => found.push(heading.trim()),
            _ => {}
        }
    }
    found
}

/// The problems, empty when every known failure has its section and
/// every section its known failure.
pub fn check(root: &Path, entries: &[Entry]) -> Vec<String> {
    let path = root.join(CATALOG).join(FILE);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let sections = sections(&text);
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for section in &sections {
        if !seen.insert(*section) {
            problems.push(format!("{FILE}: section {section} is there twice"));
        }
    }
    let mut open = BTreeSet::new();
    for entry in entries {
        let Some(known) = &entry.known_failure else {
            continue;
        };
        let id = entry.id.as_str();
        open.insert(id);
        if *known != pointer(id) {
            let wanted = pointer(id);
            problems.push(format!(
                "{id}: known_failure is {known:?}; write {wanted:?}"
            ));
        }
        if !seen.contains(id) {
            problems.push(format!("{id}: {FILE} has no section \"## {id}\""));
        }
    }
    for section in seen {
        if !open.contains(section) {
            problems.push(format!(
                "{FILE}: section {section} is of no entry with known_failure; \
                 remove it once the bug is fixed"
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, known: Option<&str>) -> Entry {
        let known = known.map_or(String::new(), |k| format!("known_failure: \"{k}\"\n"));
        let text = format!(
            "id: {id}\nlayer: unit\nplatforms: [linux]\ntest: crates/x/tests/t.rs::t\n\
             given: g\nwhen: w\nthen: t\nfingerprint: \"a | b | c\"\ngeneration: 5\n\
             job: j\n{known}"
        );
        serde_yaml::from_str(&text).unwrap()
    }

    fn problems(name: &str, file: Option<&str>, entries: &[Entry]) -> Vec<String> {
        let unique = format!("isonomic-failures-{name}-{}", std::process::id());
        let root = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(CATALOG)).unwrap();
        if let Some(text) = file {
            std::fs::write(root.join(CATALOG).join(FILE), text).unwrap();
        }
        let found = check(&root, entries);
        let _ = std::fs::remove_dir_all(&root);
        found
    }

    #[test]
    fn a_known_failure_and_its_section_must_name_each_other() {
        let file = "# Open\n\n## x.a.open\n\n- words\n\n## x.a.listed\n\n```\n## x.a.sample\n```\n";
        let sound = [
            entry("x.a.open", Some("tests/catalog/test-failures.md#xaopen")),
            entry("x.a.listed", Some(&pointer("x.a.listed"))),
            entry("x.a.passing", None),
        ];
        assert_eq!(problems("sound", Some(file), &sound), [] as [&str; 0]);
        // No known failures and no file: nothing to say.
        assert!(problems("none", None, &sound[2..]).is_empty());

        let broken = [
            // Points at another entry's section, at no anchor, at another file.
            entry("x.a.open", Some(&pointer("x.a.listed"))),
            entry("x.a.unlisted", Some(&pointer("x.a.unlisted"))),
            entry("x.b.elsewhere", Some("docs/status.md#xbelsewhere")),
        ];
        let twice = format!("{file}\n## x.a.open\n");
        let found = problems("broken", Some(&twice), &broken);
        let expected = [
            "test-failures.md: section x.a.open is there twice",
            "x.a.open: known_failure is \"tests/catalog/test-failures.md#xalisted\"; \
             write \"tests/catalog/test-failures.md#xaopen\"",
            "x.a.unlisted: test-failures.md has no section \"## x.a.unlisted\"",
            "x.b.elsewhere: known_failure is \"docs/status.md#xbelsewhere\"; \
             write \"tests/catalog/test-failures.md#xbelsewhere\"",
            "x.b.elsewhere: test-failures.md has no section \"## x.b.elsewhere\"",
            "test-failures.md: section x.a.listed is of no entry with known_failure; \
             remove it once the bug is fixed",
        ];
        assert_eq!(found, expected);
        // With the file gone, every known failure is without its section.
        let gone = problems("gone", None, &sound);
        assert_eq!(gone.len(), 2, "{gone:?}");
    }
}
