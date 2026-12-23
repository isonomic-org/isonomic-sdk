// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The frozen wire shapes. Every line under `fixtures/v<PROTOCOL_VERSION>/`
//! is one message exactly as it travels; each must decode and re-encode to
//! the same bytes. A shape change makes this fail, and CI refuses edits to
//! an existing fixture line, so the only way forward is a new protocol
//! version with its own fixture directory. New lines may be added freely.

use std::path::PathBuf;

use isonomic_proto::link::LinkFrame;
use isonomic_proto::{Call, ClientMessage, ServerMessage, PROTOCOL_VERSION};
use serde_json::Value;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(format!("v{PROTOCOL_VERSION}"))
}

/// (file, line number, text) for every fixture line.
fn fixtures() -> Vec<(String, usize, String)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(fixture_dir())
        .expect("a fixture directory for the current protocol version")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();
    files.sort();
    let mut lines = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        for (number, line) in text.lines().enumerate() {
            if !line.trim().is_empty() {
                lines.push((name.clone(), number + 1, line.to_string()));
            }
        }
    }
    assert!(!lines.is_empty(), "no fixtures found");
    lines
}

fn from_client(kind: &str) -> bool {
    matches!(kind, "hello" | "request")
}

#[test]
fn every_fixture_round_trips_byte_for_byte() {
    for (file, number, line) in fixtures() {
        let value: Value = serde_json::from_str(&line)
            .unwrap_or_else(|e| panic!("{file}:{number} is not JSON: {e}"));
        let kind = value["type"].as_str().unwrap_or_default().to_string();
        let again = if kind.starts_with("net.") {
            // The device link's own frames (`isonomic_proto::link`).
            let frame: LinkFrame = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("{file}:{number} no longer decodes: {e}"));
            serde_json::to_string(&frame).unwrap()
        } else if from_client(&kind) {
            let message: ClientMessage = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("{file}:{number} no longer decodes: {e}"));
            serde_json::to_string(&message).unwrap()
        } else {
            let message: ServerMessage = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("{file}:{number} no longer decodes: {e}"));
            serde_json::to_string(&message).unwrap()
        };
        assert_eq!(again, line, "{file}:{number} changed shape");
    }
}

#[test]
fn every_method_has_a_fixture_and_the_right_name() {
    let mut seen = Vec::new();
    for (file, number, line) in fixtures() {
        if let Ok(ClientMessage::Request { call, .. }) = serde_json::from_str(&line) {
            let value: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(
                Some(call.method()),
                value["method"].as_str(),
                "{file}:{number}"
            );
            assert!(Call::METHODS.contains(&call.method()), "{file}:{number}");
            seen.push(call.method());
        }
    }
    for method in Call::METHODS {
        assert!(seen.contains(method), "no fixture calls {method}");
    }
}

#[test]
fn interface_files_hold_only_their_own_methods() {
    for (file, number, line) in fixtures() {
        if let Ok(ClientMessage::Request { call, .. }) = serde_json::from_str(&line) {
            let interface = call.interface().name();
            // A full file goes on as `<interface>-2.jsonl` and so on.
            let stem = file.trim_end_matches(".jsonl");
            let base = match stem.rsplit_once('-') {
                Some((base, n)) if n.parse::<u32>().is_ok_and(|n| n >= 2) => base,
                _ => stem,
            };
            assert_eq!(base, interface, "{file}:{number}");
        }
    }
}

/// The fixture folder holds only `<stem>.jsonl` files (lower-case letters,
/// digits and dashes), no folders or links: the files the frozen-fixtures
/// check counts, so every frozen line is one tested here.
#[test]
fn the_fixture_folder_holds_only_jsonl_files() {
    for entry in std::fs::read_dir(fixture_dir()).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type().unwrap();
        let stem = name.strip_suffix(".jsonl").unwrap_or_default();
        let plain = !stem.is_empty()
            && stem
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        assert!(kind.is_file() && plain, "{name}");
    }
}
