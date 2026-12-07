// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Run every package's tests, ignored ones included, and write one result
//! per catalog id as JSON.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use crate::catalog::{self, Entry};

/// One `test <path> ... <outcome>` line of the libtest output, with the
/// file the test binary was built from (`src/lib.rs`, `tests/x.rs`).
#[derive(Debug, PartialEq)]
pub struct Line {
    pub binary: String,
    pub path: String,
    pub outcome: String,
}

/// The test lines of one package's `cargo test` output, stdout and stderr
/// merged in order.
pub fn parse(output: &str) -> Vec<Line> {
    let mut binary = String::new();
    let mut lines = Vec::new();
    // Between `failures:` and the binary's `test result:` libtest prints
    // what failing tests wrote. A line there that reads like a result is a
    // test's own text, never a result.
    let mut printed = false;
    let plain = without_colour(output);
    for raw in plain.lines() {
        let line = raw.trim();
        // Cargo indents its own lines; a test's output starts where it
        // likes, so only an indented `Running` opens a binary.
        if let Some(rest) = line.strip_prefix("Running ").filter(|_| raw != line) {
            let rest = rest.strip_prefix("unittests ").unwrap_or(rest);
            binary = rest.split(" (").next().unwrap_or_default().to_string();
            printed = false;
            continue;
        }
        if line.starts_with("Doc-tests ") && raw != line {
            binary.clear();
            printed = false;
            continue;
        }
        if raw == "failures:" {
            printed = true;
        } else if raw.starts_with("test result: ") {
            printed = false;
        }
        if printed {
            continue;
        }
        let Some(rest) = line.strip_prefix("test ") else {
            continue;
        };
        let Some((path, outcome)) = rest.rsplit_once(" ... ") else {
            continue;
        };
        if binary.is_empty() {
            continue;
        }
        let outcome = outcome
            .split(|c: char| c == ',' || c.is_whitespace())
            .next()
            .unwrap_or_default();
        // `#[should_panic]` tests are listed with a note after the name.
        let path = path.trim();
        let path = path.strip_suffix(" - should panic").unwrap_or(path);
        lines.push(Line {
            binary: binary.clone(),
            path: path.to_string(),
            outcome: outcome.to_string(),
        });
    }
    lines
}

/// `text` without the escape sequences a terminal colours it with
/// (`ESC [ … letter`): cargo writes them when told to always colour.
fn without_colour(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.by_ref().find(|c| c.is_ascii_alphabetic());
        } else {
            out.push(c);
        }
    }
    out
}

/// The modules a test in `local` (a file, from its package's directory)
/// sits under when it runs in `binary`: none for the binary's own file,
/// `a::b` for `src/a/b.rs` or `src/a/b/mod.rs`. `None` when the binary
/// does not hold the file.
fn modules(local: &str, binary: &str) -> Option<Vec<String>> {
    if local == binary {
        return Some(Vec::new());
    }
    let integration = binary.starts_with("tests/");
    // The directory the binary's modules are found from: its own for a
    // `main.rs` or `mod.rs`, else the one it is in.
    let (dir, name) = binary.rsplit_once('/')?;
    let root = match (integration, name, dir) {
        (true, "main.rs", dir) if dir != "tests" => dir,
        (true, ..) => "tests",
        (false, ..) => "src",
    };
    let inside = local.strip_prefix(root)?.strip_prefix('/')?;
    let mut parts: Vec<String> = (inside.strip_suffix(".rs")?.split('/'))
        .map(str::to_string)
        .collect();
    // Another file at the top is a binary of its own (`tests/y.rs`), or
    // the other root of the package (`src/main.rs` beside `src/lib.rs`).
    let top = parts.len() == 1;
    if top && (root == "tests" || matches!(inside, "lib.rs" | "main.rs")) {
        return None;
    }
    if parts.last().is_some_and(|last| last == "mod") {
        parts.pop();
    }
    Some(parts)
}

/// The catalog entry a test line reports on, among one package's entries:
/// the one for a function of that name in the file whose modules the
/// test's path starts with, the deepest such file where several do. Two
/// tests of one name in one binary are told apart by where they are, so
/// neither's result is read as the other's.
pub fn owner<'a>(line: &Line, package_dir: &str, entries: &[&'a Entry]) -> Option<&'a Entry> {
    let mut path: Vec<&str> = line.path.split("::").collect();
    let name = path.pop()?;
    let named = entries.iter().copied().filter_map(|e| {
        let (file, function) = e.target()?;
        let local = file.strip_prefix(package_dir)?.trim_start_matches('/');
        (function == name).then_some((e, local))
    });
    let named: Vec<(&Entry, &str)> = named.collect();
    let placed = named.iter().filter_map(|(e, local)| {
        let modules = modules(local, &line.binary)?;
        let under = modules.len() <= path.len() && modules.iter().zip(&path).all(|(m, p)| m == p);
        under.then_some((modules.len(), *e))
    });
    if let Some((_, entry)) = placed.max_by_key(|(depth, _)| *depth) {
        return Some(entry);
    }
    // A module kept somewhere its name does not say (`#[path]`): the one
    // function of that name under `src/`. A test binary holds its own
    // file's tests, so none is guessed for it.
    let held = |local: &str| !line.binary.starts_with("tests/") && local.starts_with("src/");
    match named.iter().filter(|(_, l)| held(l)).collect::<Vec<_>>()[..] {
        [(only, _)] => Some(only),
        _ => None,
    }
}

/// Keep `outcome` for `id`. A failure stays a failure: a later line for
/// the same test (another target, or text made to look like a result)
/// never turns it into a pass.
fn record(outcomes: &mut BTreeMap<String, String>, id: &str, outcome: String) {
    match outcomes.get(id).map(String::as_str) {
        Some("FAILED") => {}
        _ => {
            outcomes.insert(id.to_string(), outcome);
        }
    }
}

/// An entry's status from its test's outcome on `platform`, and whether
/// that leaves the run clean. Not clean: a failure that is not a known
/// one, a test that did not run where it should, and a known failure
/// that passes (its bug is fixed, and its entry still says otherwise).
pub fn judge(entry: &Entry, outcome: Option<&str>, platform: &str) -> (&'static str, bool) {
    let known = entry.known_failure.is_some();
    match outcome {
        _ if entry.retired.is_some() => ("retired", true),
        Some("ok") => ("pass", !known),
        Some("FAILED") => ("fail", known),
        Some(_) => ("not_run", false),
        None if !entry.platforms.iter().any(|p| p == platform) => ("skipped_platform", true),
        None => ("not_run", false),
    }
}

fn this_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

/// Run the tests and write `out`. Returns whether every test that ran
/// passed, known failures aside.
pub fn write(root: &Path, out: &Path) -> bool {
    let (entries, problems) = catalog::load(root);
    for problem in &problems {
        eprintln!("{problem}");
    }
    let metadata = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(root)
        .output()
        .expect("cargo metadata");
    let metadata: Value = serde_json::from_slice(&metadata.stdout).expect("metadata JSON");
    let mut outcomes: BTreeMap<String, String> = BTreeMap::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or_default();
        let manifest = Path::new(package["manifest_path"].as_str().unwrap_or_default());
        let dir = manifest
            .parent()
            .unwrap()
            .strip_prefix(root)
            .unwrap_or(Path::new(""));
        let dir = dir.to_string_lossy().replace('\\', "/");
        let own: Vec<&Entry> = entries
            .iter()
            .filter(|e| e.test.starts_with(&format!("{dir}/")))
            .collect();
        eprintln!("test-results: testing {name}");
        let output = Command::new("sh")
            .arg("-c")
            .env("CARGO_TERM_COLOR", "never")
            .arg(format!(
                "cargo test -p {name} --all-features --no-fail-fast -- --include-ignored 2>&1"
            ))
            .current_dir(root)
            .output()
            .expect("cargo test");
        let text = String::from_utf8_lossy(&output.stdout);
        for line in parse(&text) {
            if let Some(entry) = owner(&line, &dir, &own) {
                record(&mut outcomes, &entry.id, line.outcome);
            }
        }
    }
    let platform = this_platform();
    let mut results = Vec::new();
    let mut tally: BTreeMap<&str, u32> = BTreeMap::new();
    let mut clean = true;
    for entry in &entries {
        let outcome = outcomes.get(&entry.id).map(String::as_str);
        let (status, sound) = judge(entry, outcome, platform);
        if !sound && status == "pass" {
            eprintln!(
                "test-results: {} passes; remove its known_failure, its #[ignore] and its \
                 section of test-failures.md",
                entry.id
            );
        }
        clean &= sound;
        *tally.entry(status).or_default() += 1;
        let mut result = json!({
            "id": entry.id,
            "status": status,
            "layer": entry.layer,
            "generation": entry.generation,
            "test": entry.test,
        });
        if let Some(known) = &entry.known_failure {
            result["known_failure"] = json!(known);
        }
        results.push(result);
    }
    let commit = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let report = json!({
        "commit": commit,
        "platform": platform,
        "summary": tally,
        "results": results,
    });
    std::fs::write(out, serde_json::to_string_pretty(&report).unwrap() + "\n")
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
    println!(
        "test-results: {} entries, {tally:?}, written to {}",
        entries.len(),
        out.display()
    );
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libtest_lines_are_read_with_their_binary() {
        let output = "\
   Compiling x v0.0.1
     Running unittests src/lib.rs (target/debug/deps/x-1)
running 2 tests
test locate::tests::frozen ... ok
test tests::slow ... FAILED
     Running tests/edges.rs (target/debug/deps/edges-2)
test known ... ignored, known bug
   Doc-tests x
test src/lib.rs - (line 10) - compile ... ok
";
        let lines = parse(output);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].binary, "src/lib.rs");
        assert_eq!(lines[0].path, "locate::tests::frozen");
        assert_eq!(lines[1].outcome, "FAILED");
        assert_eq!(lines[2].binary, "tests/edges.rs");
        assert_eq!(lines[2].outcome, "ignored");
    }

    #[test]
    fn what_a_failing_test_printed_is_never_read_as_a_result() {
        // The failing test prints lines made to pass for libtest's and
        // cargo's own: its own pass, another test's, a new binary.
        let output = "\
   Compiling x v0.0.1
     Running tests/edges.rs (target/debug/deps/edges-2)
running 3 tests
test honest ... ok
test forger ... FAILED
test victim ... FAILED

failures:

---- forger stdout ----
test forger ... ok
test victim ... ok
Running tests/other.rs (target/debug/deps/other-3)
test planted ... ok
     Running tests/other.rs (target/debug/deps/other-3)
test planted_again ... ok

failures:
    forger
    victim

test result: FAILED. 1 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out
     Running tests/later.rs (target/debug/deps/later-4)
test after ... ok
";
        let read: Vec<(String, String, String)> = parse(output)
            .into_iter()
            .map(|l| (l.binary, l.path, l.outcome))
            .collect();
        let line = |b: &str, p: &str, o: &str| (b.to_string(), p.to_string(), o.to_string());
        let expected = vec![
            line("tests/edges.rs", "honest", "ok"),
            line("tests/edges.rs", "forger", "FAILED"),
            line("tests/edges.rs", "victim", "FAILED"),
            // The binary a test claimed to open inside its output is
            // cargo's by its indent, so what follows is under its name:
            // never under the failing binary's, and never a pass for it.
            line("tests/other.rs", "planted_again", "ok"),
            line("tests/later.rs", "after", "ok"),
        ];
        assert_eq!(read, expected);

        // A failure once recorded is not overwritten, whatever comes later.
        let mut outcomes = BTreeMap::new();
        for outcome in ["ok", "FAILED", "ok", "ignored"] {
            record(&mut outcomes, "a.b.c", outcome.to_string());
        }
        record(&mut outcomes, "d.e.f", "ignored".to_string());
        record(&mut outcomes, "d.e.f", "ok".to_string());
        assert_eq!(outcomes["a.b.c"], "FAILED");
        assert_eq!(outcomes["d.e.f"], "ok");
    }

    #[test]
    fn a_test_that_must_panic_is_read_under_its_own_name() {
        let output = "\
   Compiling x v0.0.1
     Running unittests src/lib.rs (target/debug/deps/x-1)
test tests::boom - should panic ... ok
test tests::quiet - should panic ... FAILED
test tests::plain ... ok
";
        let lines = parse(output);
        let paths: Vec<&str> = lines.iter().map(|l| l.path.as_str()).collect();
        assert_eq!(paths, ["tests::boom", "tests::quiet", "tests::plain"]);
        assert_eq!(lines[1].outcome, "FAILED");
    }
}
