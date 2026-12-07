// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of the repository that a change can break without failing a
//! build: every source file names its copyright and licence, every crate
//! carries the licence, and no source or doc file outgrows the size the
//! file check allows. Run here so a change learns of it before it is
//! pushed.

use std::path::PathBuf;
use std::process::Command;

/// The size the file check allows, in bytes (`max-file-bytes`).
const LIMIT: u64 = 20_480;

fn repository() -> PathBuf {
    let xtask = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    xtask.parent().expect("xtask is in the repository").into()
}

/// Every file git tracks, and every new one it would not ignore.
fn files() -> Vec<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repository())
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .output()
        .expect("git runs");
    assert!(output.status.success());
    let names = String::from_utf8(output.stdout).expect("file names are text");
    let names = names.split('\0').filter(|name| !name.is_empty());
    let mut files: Vec<String> = names
        .filter(|name| repository().join(name).is_file())
        .map(str::to_string)
        .collect();
    files.sort();
    files.dedup();
    assert!(
        files.len() > 100,
        "git lists the repository: {}",
        files.len()
    );
    files
}

#[test]
fn every_source_file_and_crate_names_the_licence() {
    let mut missing = Vec::new();
    let mut crates = 0;
    for file in files() {
        let text = std::fs::read_to_string(repository().join(&file)).unwrap_or_default();
        if file.ends_with(".rs") {
            let mut lines = text.lines();
            let head = (lines.next(), lines.next());
            let wanted = (
                Some("// Copyright 2026 Anud Inc."),
                Some("// SPDX-License-Identifier: GPL-3.0-or-later"),
            );
            if head != wanted {
                missing.push(format!("{file}: does not start with the two notice lines"));
            }
        }
        if file == "Cargo.toml" || file.ends_with("/Cargo.toml") {
            crates += 1;
            let own = text
                .lines()
                .any(|l| l.trim() == "license = \"GPL-3.0-or-later\"");
            let inherited = text.lines().any(|l| l.trim() == "license.workspace = true");
            if !own && !inherited {
                missing.push(format!("{file}: carries no licence"));
            }
        }
    }
    assert!(crates >= 9, "every crate's manifest is listed: {crates}");
    assert!(missing.is_empty(), "{missing:#?}");
    let licence = std::fs::read_to_string(repository().join("LICENSE")).unwrap();
    assert!(licence.contains("GNU GENERAL PUBLIC LICENSE"));
    assert!(licence.contains("Version 3, 29 June 2007"));
}

#[test]
fn no_source_or_doc_file_is_over_the_size_the_file_check_allows() {
    let checked = ["rs", "md", "toml", "yml", "yaml", "json"];
    let mut over = Vec::new();
    let mut seen = 0;
    for file in files() {
        let kind = file.rsplit('.').next().unwrap_or_default();
        if !checked.contains(&kind) {
            continue;
        }
        seen += 1;
        let size = std::fs::metadata(repository().join(&file)).unwrap().len();
        if size > LIMIT {
            over.push(format!("{file}: {size} bytes"));
        }
    }
    assert!(
        seen > 500,
        "sources, docs and the catalog are listed: {seen}"
    );
    assert!(over.is_empty(), "over {LIMIT} bytes: {over:#?}");
    // The limit here is the one the file check uses.
    let workflow = std::fs::read_to_string(repository().join(".github/workflows/rust-ci.yml"));
    let workflow = workflow.unwrap();
    let at = workflow.find("max-file-bytes:").expect("the input exists");
    let default = workflow[at..]
        .lines()
        .find(|l| l.trim().starts_with("default:"));
    assert_eq!(
        default.map(str::trim),
        Some(format!("default: {LIMIT}").as_str())
    );
}
