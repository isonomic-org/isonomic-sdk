// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test catalog: one YAML file per test under `tests/catalog/`
//! (schema in `tests/catalog/README.md`), checked against the tests that
//! exist in the source.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const CATALOG: &str = "tests/catalog";
pub const LAYERS: &[&str] = &[
    "unit",
    "integration",
    "property",
    "fuzz",
    "golden",
    "platform",
    "performance",
    "adversarial",
    "conformance",
];
pub const PLATFORMS: &[&str] = &["linux", "macos", "windows"];
/// Where tests live: every Rust file under these is scanned.
const SOURCES: &[&str] = &["crates", "examples", "xtask"];

/// One catalog entry, as its file holds it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub layer: String,
    pub platforms: Vec<String>,
    /// `<path from the repository root>::<test function>`.
    pub test: String,
    pub given: String,
    pub when: String,
    pub then: String,
    pub fingerprint: String,
    pub generation: u32,
    pub job: String,
    #[serde(default)]
    pub catalogued_by: Option<String>,
    /// Set while the test is `#[ignore]`d for a bug not yet fixed: the
    /// entry in `tests/catalog/test-failures.md`.
    #[serde(default)]
    pub known_failure: Option<String>,
}

impl Entry {
    /// The test's file and function name.
    pub fn target(&self) -> Option<(&str, &str)> {
        self.test.rsplit_once("::")
    }
}

/// A test function found in the source.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Found {
    pub file: String,
    pub name: String,
}

/// The canonical form of a fingerprint: lowercase words of letters and
/// digits, one space apart, in clauses split by ` | `.
pub fn normalize(fingerprint: &str) -> String {
    fingerprint
        .split('|')
        .map(|clause| {
            clause
                .to_lowercase()
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|clause| !clause.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// Every entry in the catalog, with the problems found reading them.
pub fn load(root: &Path) -> (Vec<Entry>, Vec<String>) {
    let mut entries = Vec::new();
    let mut problems = Vec::new();
    let dir = root.join(CATALOG);
    let mut files: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(read) => read.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(e) => return (entries, vec![format!("{}: {e}", dir.display())]),
    };
    files.sort();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with(".md") {
            continue;
        }
        let Some(stem) = name.strip_suffix(".yaml") else {
            problems.push(format!("{name}: catalog files end in .yaml"));
            continue;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                problems.push(format!("{name}: {e}"));
                continue;
            }
        };
        match serde_yaml::from_str::<Entry>(&text) {
            Ok(entry) => {
                problems.extend(
                    validate(&entry, stem)
                        .into_iter()
                        .map(|p| format!("{name}: {p}")),
                );
                entries.push(entry);
            }
            Err(e) => problems.push(format!("{name}: {e}")),
        }
    }
    (entries, problems)
}

fn validate(entry: &Entry, stem: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if !valid_id(&entry.id) {
        problems.push(format!(
            "id {:?} is not <area>.<feature>.<case> in [a-z0-9_]",
            entry.id
        ));
    }
    if entry.id != stem {
        problems.push(format!("id {:?} does not match the file name", entry.id));
    }
    if !LAYERS.contains(&entry.layer.as_str()) {
        problems.push(format!("layer {:?} is not one of {LAYERS:?}", entry.layer));
    }
    let platforms: BTreeSet<&str> = entry.platforms.iter().map(String::as_str).collect();
    if platforms.is_empty()
        || platforms.len() != entry.platforms.len()
        || !platforms.iter().all(|p| PLATFORMS.contains(p))
    {
        problems.push(format!(
            "platforms {:?} must be distinct, from {PLATFORMS:?}",
            entry.platforms
        ));
    }
    if entry.target().is_none() {
        problems.push(format!("test {:?} is not <file>::<function>", entry.test));
    }
    for (field, value) in [
        ("given", &entry.given),
        ("when", &entry.when),
        ("then", &entry.then),
        ("job", &entry.job),
        (
            "catalogued_by",
            entry.catalogued_by.as_ref().unwrap_or(&entry.job),
        ),
    ] {
        if value.trim().is_empty() {
            problems.push(format!("{field} is empty"));
        }
    }
    let normal = normalize(&entry.fingerprint);
    if normal.is_empty() || normal != entry.fingerprint {
        problems.push(format!(
            "fingerprint is not in canonical form; write {normal:?}"
        ));
    }
    problems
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
                for name in tests_in(&text) {
                    found.push(Found {
                        file: file.clone(),
                        name,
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

/// An attribute line without a comment after it: `#[test] // why` reads
/// as `#[test]`. A `//` inside the attribute (a link in a reason) stays.
fn code(line: &str) -> &str {
    if !line.starts_with("#[") {
        return line;
    }
    line.match_indices("//")
        .map(|(at, _)| line[..at].trim_end())
        .find(|attribute| attribute.ends_with(']'))
        .unwrap_or(line)
}

/// The names of the test functions in one file's text.
pub fn tests_in(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut lines = text.lines().map(|line| code(line.trim()));
    while let Some(line) = lines.next() {
        if !is_test_attribute(line) {
            continue;
        }
        let mut open = !line.ends_with(']');
        for next in lines.by_ref() {
            if open {
                open = !next.ends_with(']');
                continue;
            }
            if next.starts_with("#[") {
                open = !next.ends_with(']');
                continue;
            }
            if next.starts_with("//") || next.is_empty() {
                continue;
            }
            let rest = next
                .trim_start_matches("pub ")
                .trim_start_matches("async ")
                .strip_prefix("fn ");
            if let Some(rest) = rest {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                names.push(name);
            }
            break;
        }
    }
    names
}

/// Run every check. The problems, empty when the catalog is sound.
pub fn check(root: &Path) -> Vec<String> {
    let (entries, mut problems) = load(root);
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut prints: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut targets: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for entry in &entries {
        *ids.entry(entry.id.clone()).or_default() += 1;
        prints
            .entry(normalize(&entry.fingerprint))
            .or_default()
            .push(&entry.id);
        targets.entry(&entry.test).or_default().push(&entry.id);
    }
    for (id, n) in &ids {
        if *n > 1 {
            problems.push(format!("id {id} is catalogued {n} times"));
        }
    }
    for (print, owners) in &prints {
        if owners.len() > 1 {
            problems.push(format!(
                "fingerprint {print:?} is shared by {}",
                owners.join(", ")
            ));
        }
    }
    for (test, owners) in &targets {
        if owners.len() > 1 {
            problems.push(format!(
                "test {test} is catalogued by {}",
                owners.join(", ")
            ));
        }
    }

    let found = scan(root);
    let mut existing: BTreeMap<String, usize> = BTreeMap::new();
    for test in &found {
        *existing
            .entry(format!("{}::{}", test.file, test.name))
            .or_default() += 1;
    }
    for (test, n) in &existing {
        if *n > 1 {
            problems.push(format!(
                "{test} names {n} test functions; give each its own name"
            ));
        }
    }
    for entry in &entries {
        if !existing.contains_key(&entry.test) {
            problems.push(format!("{}: no test {} exists", entry.id, entry.test));
        }
        if entry
            .known_failure
            .as_deref()
            .is_some_and(|k| k.trim().is_empty())
        {
            problems.push(format!("{}: known_failure is empty", entry.id));
        }
    }
    for test in existing.keys() {
        if !targets.contains_key(test.as_str()) {
            problems.push(format!("{test} has no catalog entry in {CATALOG}/"));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_normalize_to_lowercase_words_and_clauses() {
        assert_eq!(
            normalize("  Frame READ| close inside the prefix!|  EOF-error "),
            "frame read | close inside the prefix | eof error"
        );
        assert_eq!(normalize(" | "), "");
    }

    #[test]
    fn ids_are_three_lowercase_parts() {
        assert!(valid_id("proto.frame.truncated_prefix"));
        assert!(!valid_id("proto.frame"));
        assert!(!valid_id("Proto.frame.x"));
        assert!(!valid_id("proto..x"));
        assert!(!valid_id("proto.frame.x-y"));
    }

    #[test]
    fn test_functions_are_found_after_their_attributes() {
        // Written with `@` for `#`, so the catalog scan of this very file
        // does not take the sample for tests of its own.
        let text = "\
@[test]
fn plain() {}

@[tokio::test(flavor = \"multi_thread\")]
@[ignore = \"known\"]
// a comment
async fn awaited() {}

@[tokio::test(
    flavor = \"multi_thread\"
)]
pub async fn spread() {}

proptest! {
    @[test]
    fn property(x in 0u8..3) {}
}

fn helper() {}
@[cfg(test)]
fn not_a_test() {}
"
        .replace('@', "#");
        assert_eq!(tests_in(&text), ["plain", "awaited", "spread", "property"]);
    }

    #[test]
    fn a_comment_after_a_test_attribute_does_not_hide_the_test() {
        // `@` for `#`, as above.
        let text = "\
@[test] // regression
fn commented() {}

@[tokio::test(flavor = \"multi_thread\")] // slow
@[ignore = \"see https://example.invalid/x\"] // a link holds two slashes
async fn both() {}

@[test]
@[ignore = \"see https://example.invalid/x\"]
fn linked() {}

// @[test] in a comment
fn in_a_comment() {}
"
        .replace('@', "#");
        assert_eq!(tests_in(&text), ["commented", "both", "linked"]);
    }

    /// A repository with a catalog and one test file, under the system's
    /// temporary directory. Removed when dropped.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str, entries: &[(&str, String)], tests: &[&str]) -> Self {
            let root = std::env::temp_dir()
                .join(format!("isonomic-catalog-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join(CATALOG)).unwrap();
            std::fs::create_dir_all(root.join("crates/x/tests")).unwrap();
            for (file, text) in entries {
                std::fs::write(root.join(CATALOG).join(file), text).unwrap();
            }
            let source: String = tests
                .iter()
                .map(|name| format!("@[test]\nfn {name}() {{}}\n\n").replace('@', "#"))
                .collect();
            std::fs::write(root.join("crates/x/tests/t.rs"), source).unwrap();
            Self(root)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn entry(id: &str, test: &str, fingerprint: &str) -> (String, String) {
        let text = format!(
            "id: {id}\nlayer: unit\nplatforms: [linux]\ntest: crates/x/tests/t.rs::{test}\n\
             given: \"g\"\nwhen: \"w\"\nthen: \"t\"\nfingerprint: \"{fingerprint}\"\n\
             generation: 2\njob: \"j\"\n"
        );
        (format!("{id}.yaml"), text)
    }

    #[test]
    fn a_shared_fingerprint_a_shared_test_a_missing_test_and_a_stray_test_are_each_reported() {
        let entries = [
            entry("x.a.one", "one", "subject | condition | expectation"),
            entry("x.a.two", "two", "subject | condition | expectation"),
            entry("x.a.again", "one", "subject | again | expectation"),
            entry("x.a.gone", "gone", "subject | gone | expectation"),
        ];
        let entries: Vec<(&str, String)> = entries
            .iter()
            .map(|(f, t)| (f.as_str(), t.clone()))
            .collect();
        let tree = Tree::new("dedup", &entries, &["one", "two", "stray", "stray"]);
        let problems = check(&tree.0).join("\n");
        for expected in [
            "fingerprint \"subject | condition | expectation\" is shared by x.a.one, x.a.two",
            "test crates/x/tests/t.rs::one is catalogued by x.a.again, x.a.one",
            "x.a.gone: no test crates/x/tests/t.rs::gone exists",
            "crates/x/tests/t.rs::stray has no catalog entry",
            "crates/x/tests/t.rs::stray names 2 test functions",
        ] {
            assert!(
                problems.contains(expected),
                "missing {expected:?} in:\n{problems}"
            );
        }
        assert_eq!(check(&tree.0).len(), 5, "{problems}");
        // The same tree, sound: nothing to report.
        let sound = [
            entry("x.a.one", "one", "subject | condition | expectation"),
            entry("x.a.two", "two", "subject | other | expectation"),
        ];
        let sound: Vec<(&str, String)> =
            sound.iter().map(|(f, t)| (f.as_str(), t.clone())).collect();
        let tree = Tree::new("sound", &sound, &["one", "two"]);
        assert_eq!(check(&tree.0), Vec::<String>::new());
    }

    #[test]
    fn an_entry_that_is_malformed_is_reported_and_never_counts_as_cover() {
        let (file, good) = entry("x.a.one", "one", "subject | condition | expectation");
        let cases = [
            ("repeated key", format!("{good}id: x.a.other\n")),
            ("unknown key", format!("{good}owner: nobody\n")),
            ("no fingerprint", good.replace("fingerprint: ", "print: ")),
            ("not yaml", "{{{".to_string()),
            ("empty", String::new()),
            ("a list", format!("- {}", good.replace('\n', "\n  "))),
            ("wrong id", good.replace("id: x.a.one", "id: x.a.two")),
            ("loose print", good.replace("subject |", "Subject  |")),
            ("no platform", good.replace("[linux]", "[]")),
            (
                "unknown platform",
                good.replace("[linux]", "[linux, abacus]"),
            ),
            (
                "twice a platform",
                good.replace("[linux]", "[linux, linux]"),
            ),
            ("unknown layer", good.replace("layer: unit", "layer: smoke")),
            (
                "negative generation",
                good.replace("generation: 2", "generation: -1"),
            ),
            ("blank given", good.replace("given: \"g\"", "given: \" \"")),
        ];
        for (what, text) in cases {
            let tree = Tree::new("malformed", &[(file.as_str(), text)], &["one"]);
            let problems = check(&tree.0);
            assert!(
                problems.iter().any(|p| p.starts_with("x.a.one.yaml: ")),
                "{what}: {problems:?}"
            );
        }
        let tree = Tree::new("extension", &[("x.a.one.yml", good.clone())], &["one"]);
        let problems = check(&tree.0).join("\n");
        assert!(
            problems.contains("x.a.one.yml: catalog files end in .yaml"),
            "{problems}"
        );
        assert!(
            problems.contains("t.rs::one has no catalog entry"),
            "{problems}"
        );
    }
}
