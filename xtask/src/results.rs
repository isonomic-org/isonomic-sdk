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
    for line in output.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Running ") {
            let rest = rest.strip_prefix("unittests ").unwrap_or(rest);
            binary = rest.split(" (").next().unwrap_or_default().to_string();
            continue;
        }
        if line.starts_with("Doc-tests ") {
            binary.clear();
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
        lines.push(Line {
            binary: binary.clone(),
            path: path.trim().to_string(),
            outcome: outcome.to_string(),
        });
    }
    lines
}

/// The catalog entry a test line reports on, among one package's entries.
fn owner<'a>(line: &Line, package_dir: &str, entries: &[&'a Entry]) -> Option<&'a Entry> {
    let name = line.path.rsplit("::").next()?;
    let candidates: Vec<&Entry> = entries
        .iter()
        .copied()
        .filter(|e| e.target().is_some_and(|(_, f)| f == name))
        .filter(|e| {
            let (file, _) = e.target().unwrap();
            let Some(local) = file.strip_prefix(package_dir) else {
                return false;
            };
            let local = local.trim_start_matches('/');
            if line.binary.starts_with("tests/") {
                local == line.binary
            } else {
                local.starts_with("src/")
            }
        })
        .collect();
    match candidates.as_slice() {
        [one] => Some(one),
        many => many.iter().copied().find(|e| {
            let stem = Path::new(e.target().unwrap().0)
                .file_stem()
                .unwrap()
                .to_string_lossy();
            line.path.split("::").any(|segment| segment == stem)
        }),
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
            .arg(format!(
                "cargo test -p {name} --all-features --no-fail-fast -- --include-ignored 2>&1"
            ))
            .current_dir(root)
            .output()
            .expect("cargo test");
        let text = String::from_utf8_lossy(&output.stdout);
        for line in parse(&text) {
            if let Some(entry) = owner(&line, &dir, &own) {
                outcomes.insert(entry.id.clone(), line.outcome);
            }
        }
    }
    let platform = this_platform();
    let mut results = Vec::new();
    let mut tally: BTreeMap<&str, u32> = BTreeMap::new();
    let mut clean = true;
    for entry in &entries {
        let status = match outcomes.get(&entry.id).map(String::as_str) {
            _ if entry.retired.is_some() => "retired",
            Some("ok") => "pass",
            Some("FAILED") => "fail",
            Some(_) => "not_run",
            None if !entry.platforms.iter().any(|p| p == platform) => "skipped_platform",
            None => "not_run",
        };
        if (status == "fail" && entry.known_failure.is_none()) || status == "not_run" {
            clean = false;
        }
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
}
