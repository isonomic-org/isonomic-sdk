// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The same JSON, spelled another way. A peer written in another
//! language writes an object's keys in whatever order its map gives,
//! may escape any character, and may put white space between tokens.
//! Every fixture line respelled in those ways must read as the message
//! the fixture itself reads as, through the strict decoder and the
//! lenient one, and write back as the fixture's own JSON.

use std::path::PathBuf;

use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::{ClientMessage, ServerMessage, PROTOCOL_VERSION};
use serde_json::Value;

/// Every fixture line.
fn fixture_lines() -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(format!("v{PROTOCOL_VERSION}"));
    let mut lines = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        lines.extend(text.lines().map(str::to_string));
    }
    assert!(lines.len() > 300, "only {} fixture lines", lines.len());
    lines
}

/// How a value is written out.
struct Spelling {
    /// Where each object's sorted keys start, and whether they run
    /// backwards: together they reach every rotation in both directions.
    turn: usize,
    backwards: bool,
    /// Every character of every string and key as a `\u` escape.
    escaped: bool,
    /// White space between tokens.
    spaced: bool,
}

impl Spelling {
    fn gap(&self, out: &mut String, n: usize) {
        if self.spaced {
            out.push_str([" ", "\n", "\t", "\r\n  ", ""][n % 5]);
        }
    }

    fn text(&self, text: &str, out: &mut String) {
        if !self.escaped {
            out.push_str(&serde_json::to_string(text).unwrap());
            return;
        }
        out.push('"');
        let mut units = [0u16; 2];
        for character in text.chars() {
            for unit in character.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
        out.push('"');
    }

    fn write(&self, value: &Value, depth: usize, out: &mut String) {
        self.gap(out, depth);
        match value {
            Value::Object(object) => {
                let mut keys: Vec<&String> = object.keys().collect();
                keys.sort();
                if self.backwards {
                    keys.reverse();
                }
                let turn = (self.turn + depth) % keys.len().max(1);
                keys.rotate_left(turn);
                out.push('{');
                for (n, key) in keys.into_iter().enumerate() {
                    if n > 0 {
                        out.push(',');
                    }
                    self.gap(out, n + 1);
                    self.text(key, out);
                    self.gap(out, n + 2);
                    out.push(':');
                    self.write(&object[key], depth + 1, out);
                }
                self.gap(out, depth + 3);
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (n, item) in items.iter().enumerate() {
                    if n > 0 {
                        out.push(',');
                    }
                    self.write(item, depth + 1, out);
                }
                self.gap(out, depth + 1);
                out.push(']');
            }
            Value::String(text) => self.text(text, out),
            other => out.push_str(&other.to_string()),
        }
        self.gap(out, depth + 2);
    }

    fn spell(&self, value: &Value) -> String {
        let mut out = String::new();
        self.write(value, 0, &mut out);
        out
    }
}

/// What a line reads as: through the strict decoder and the lenient one.
#[derive(Debug, PartialEq)]
enum Read {
    Client(ClientMessage),
    Server(ServerMessage),
}

fn read(line: &str, respelled: &str) -> Read {
    let from_client = line.contains("\"type\":\"request\"") || line.contains("\"type\":\"hello\"");
    if from_client {
        let strict: ClientMessage = serde_json::from_str(respelled)
            .unwrap_or_else(|e| panic!("{e}\nfixture:   {line}\nrespelled: {respelled}"));
        match decode_client(respelled.as_bytes()) {
            FromClient::Message(lenient) => assert_eq!(lenient, strict, "{respelled}"),
            other => panic!("lenient: {other:?}\nfixture: {line}\nrespelled: {respelled}"),
        }
        return Read::Client(strict);
    }
    let strict: ServerMessage = serde_json::from_str(respelled)
        .unwrap_or_else(|e| panic!("{e}\nfixture:   {line}\nrespelled: {respelled}"));
    match decode_server(respelled.as_bytes()) {
        FromServer::Message(lenient) => assert_eq!(lenient, strict, "{respelled}"),
        other => panic!("lenient: {other:?}\nfixture: {line}\nrespelled: {respelled}"),
    }
    Read::Server(strict)
}

fn written(message: &Read) -> String {
    match message {
        Read::Client(message) => serde_json::to_string(message).unwrap(),
        Read::Server(message) => serde_json::to_string(message).unwrap(),
    }
}

/// Each respelling of each fixture line reads as the fixture does and
/// writes back as the fixture's JSON.
fn same_message_however_spelled(spellings: &[Spelling]) {
    for line in fixture_lines() {
        let value: Value = serde_json::from_str(&line).unwrap();
        let original = read(&line, &line);
        for spelling in spellings {
            let respelled = spelling.spell(&value);
            // The respelling is the same JSON value, and another text.
            assert_eq!(serde_json::from_str::<Value>(&respelled).unwrap(), value);
            let message = read(&line, &respelled);
            assert_eq!(message, original, "fixture: {line}\nrespelled: {respelled}");
            // As values: an app's own JSON payload keeps the key order
            // it came in when the JSON library is built to keep order.
            let back: Value = serde_json::from_str(&written(&message)).unwrap();
            assert_eq!(back, value, "respelled: {respelled}");
        }
    }
}

/// JSON objects have no order. Every fixture line is rewritten with the
/// keys of every object, at every depth, in fourteen other orders
/// (sorted, backwards, and turned by one to six places either way, a
/// different turn at each depth), so `type` comes last, `params` before
/// `method`, a variant's content before its tag. Each reads, strictly
/// and leniently, as the message the fixture reads as, and that message
/// writes the fixture's JSON back.
#[test]
fn a_fixture_with_its_keys_in_any_order_is_the_same_message() {
    let mut spellings = Vec::new();
    for turn in 0..7 {
        for backwards in [false, true] {
            spellings.push(Spelling {
                turn,
                backwards,
                escaped: false,
                spaced: false,
            });
        }
    }
    same_message_however_spelled(&spellings);
}

/// Any character of a JSON string may be written as an escape, and
/// white space may stand between any two tokens. Every fixture line is
/// rewritten with every character of every key and string as a `\u`
/// escape (surrogate pairs beyond the basic plane), with spaces, tabs
/// and line ends of both kinds between tokens, and with both at once
/// in another key order. Each reads as the fixture's message and writes
/// its JSON back: no key, tag, token, secret or id is compared as raw
/// text.
#[test]
fn a_fixture_respelled_with_escapes_and_white_space_is_the_same_message() {
    let spelling = |escaped, spaced, turn| Spelling {
        turn,
        backwards: turn > 0,
        escaped,
        spaced,
    };
    let spellings = [
        spelling(true, false, 0),
        spelling(false, true, 0),
        spelling(true, true, 0),
        spelling(true, true, 3),
    ];
    same_message_however_spelled(&spellings);
}
