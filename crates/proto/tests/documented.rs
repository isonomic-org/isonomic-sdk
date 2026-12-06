// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The fixtures, the interface documents and the error codes name the
//! same things. A method, reply, event or code that travels and is in no
//! document is an interface nobody was told of; a code with no fixture
//! line has a spelling nothing freezes.

use std::collections::BTreeSet;
use std::path::PathBuf;

use isonomic_proto::{ErrorCode, PROTOCOL_VERSION};
use serde_json::Value;

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn document(path: &str) -> String {
    let path = repository().join("docs").join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Each fixture file: its interface and its lines.
fn fixtures() -> Vec<(String, Vec<Value>)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(format!("v{PROTOCOL_VERSION}"));
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let interface = path.file_stem().unwrap().to_str().unwrap().to_string();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines = text.lines().map(|l| serde_json::from_str(l).unwrap());
        files.push((interface, lines.collect()));
    }
    assert!(files.len() >= 10, "only {} fixture files", files.len());
    files
}

/// Whether `text` names `word` as code: in backticks, alone or at the
/// start of a shape such as `` `logs { service, lines }` ``.
fn names(text: &str, word: &str) -> bool {
    let ends = ['`', ' ', '{', '[', '('];
    text.match_indices(&format!("`{word}"))
        .any(|(at, found)| text[at + found.len()..].starts_with(ends))
}

/// The wire's name of each code the enum holds, read from its source so
/// a new variant is seen without a list to keep.
fn every_code() -> Vec<String> {
    let source = include_str!("../src/error.rs");
    let body = source.split("pub enum ErrorCode {").nth(1).unwrap();
    let body = body.split("\n}").next().unwrap();
    let mut codes = Vec::new();
    for line in body.lines() {
        let variant = line.trim().trim_end_matches(',');
        let plain = !variant.is_empty() && variant.chars().all(|c| c.is_ascii_alphabetic());
        if !plain || !line.starts_with("    ") || variant == "Unrecognized" {
            continue;
        }
        let mut name = String::new();
        for (n, letter) in variant.chars().enumerate() {
            if letter.is_ascii_uppercase() && n > 0 {
                name.push('_');
            }
            name.push(letter.to_ascii_lowercase());
        }
        codes.push(name);
    }
    assert!(
        codes.len() >= 38,
        "only {} codes read from the source",
        codes.len()
    );
    codes
}

/// Rule 8 of this repository, held by a test: what a fixture shows is in
/// the document of its interface. For every fixture file, each method of
/// a request, each kind of reply, each kind of event and each error code
/// in it is named, as code, in `docs/interfaces/<interface>.md`; a code
/// that belongs to the wire as a whole may be named in
/// `docs/versioning.md` or `docs/conformance.md` instead.
#[test]
fn what_a_fixture_shows_is_named_in_its_interface_document() {
    let wide = document("versioning.md") + &document("conformance.md");
    let mut missing = Vec::new();
    let mut seen = 0;
    for (interface, lines) in fixtures() {
        let text = document(&format!("interfaces/{interface}.md"));
        let mut shown: BTreeSet<(&str, String)> = BTreeSet::new();
        for line in &lines {
            if let Some(method) = line["method"].as_str() {
                shown.insert(("method", method.to_string()));
            }
            if let Some(event) = line["event"].as_str() {
                shown.insert(("event", event.to_string()));
            }
            if let Some(code) = line["error"]["code"].as_str() {
                shown.insert(("code", code.to_string()));
            }
            match &line["result"] {
                Value::Object(reply) => {
                    shown.extend(reply.keys().map(|kind| ("reply", kind.clone())));
                }
                Value::String(kind) => {
                    shown.insert(("reply", kind.clone()));
                }
                _ => {}
            }
        }
        seen += shown.len();
        for (what, word) in shown {
            let elsewhere = what == "code" && names(&wide, &word);
            if !names(&text, &word) && !elsewhere {
                missing.push(format!("{what} `{word}` is not in {interface}.md"));
            }
        }
    }
    assert!(seen > 150, "only {seen} names were read from the fixtures");
    assert!(missing.is_empty(), "{missing:#?}");
}

/// Every error code is frozen and told of. Each variant of `ErrorCode`
/// (read from the source, so none is forgotten) is spelled on the wire
/// as its name in snake case, reads back as itself and not as
/// `unrecognized`, is the code of at least one fixture line, and is
/// named in a document under `docs/`.
#[test]
fn every_error_code_has_a_fixture_line_and_a_document() {
    let mut frozen = BTreeSet::new();
    for (_, lines) in fixtures() {
        let codes = lines.iter().filter_map(|l| l["error"]["code"].as_str());
        frozen.extend(codes.map(str::to_string));
    }
    let mut documents = document("versioning.md") + &document("conformance.md");
    for entry in std::fs::read_dir(repository().join("docs/interfaces")).unwrap() {
        documents += &std::fs::read_to_string(entry.unwrap().path()).unwrap();
    }
    let mut problems = Vec::new();
    for name in every_code() {
        let quoted = format!("\"{name}\"");
        let code: ErrorCode = serde_json::from_str(&quoted).unwrap();
        assert_ne!(code, ErrorCode::Unrecognized, "{name}");
        assert_eq!(serde_json::to_string(&code).unwrap(), quoted);
        if !frozen.contains(&name) {
            problems.push(format!("`{name}` has no fixture line"));
        }
        if !names(&documents, &name) {
            problems.push(format!("`{name}` is in no document"));
        }
    }
    // And no fixture holds a code this build would not know.
    for name in &frozen {
        let code: ErrorCode = serde_json::from_str(&format!("\"{name}\"")).unwrap();
        assert_ne!(code, ErrorCode::Unrecognized, "{name}");
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
