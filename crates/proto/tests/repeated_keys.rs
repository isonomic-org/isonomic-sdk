// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A key written twice. JSON does not say which of two equal keys an
//! object means, and two parsers can disagree: one side then acts on a
//! value the other never saw. So a message that names one of its own
//! keys twice must not be read as a message at all, whichever value
//! comes first, and even when both values are the same.
//!
//! The one place this crate cannot see a repeat is a JSON value it only
//! carries (an app's event data, a tool's input): there the JSON library
//! keeps the last value. The test finds those places itself: an object
//! is carried when a key nobody knows, put inside it, comes back out.

use std::path::PathBuf;

use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::PROTOCOL_VERSION;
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

/// What is done to the `target`th object key met while writing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Edit {
    /// The key and its value, twice.
    Twice,
    /// Another value under the same key, then the key and its value.
    OtherFirst,
    /// The key and its value, then another value under the same key.
    OtherLast,
    /// A key nobody knows, beside the target key.
    Probe,
}

const PROBE: &str = "zz_probe_key";

/// A value of the same JSON type that is not `value`.
fn other(value: &Value) -> Value {
    match value {
        Value::Null => Value::Null,
        Value::Bool(flag) => Value::Bool(!flag),
        Value::Number(number) => match number.as_u64() {
            Some(n) => Value::from(n ^ 1),
            None => Value::from(1.5),
        },
        Value::String(text) => Value::String(format!("{text}x")),
        Value::Array(_) => Value::Array(Vec::new()),
        Value::Object(_) => Value::Object(Default::default()),
    }
}

struct Writer {
    target: usize,
    edit: Edit,
    /// Object keys met so far.
    seen: usize,
}

impl Writer {
    fn write(&mut self, value: &Value, out: &mut String) {
        match value {
            Value::Object(object) => {
                out.push('{');
                let mut first = true;
                for (key, item) in object {
                    let here = self.seen == self.target;
                    self.seen += 1;
                    let mut pair = |this: &mut Self, item: &Value, out: &mut String| {
                        if !std::mem::take(&mut first) {
                            out.push(',');
                        }
                        out.push_str(&serde_json::to_string(key).unwrap());
                        out.push(':');
                        this.write(item, out);
                    };
                    match (here, self.edit) {
                        (true, Edit::OtherFirst) => {
                            let other = other(item);
                            // Written flat: the keys inside are not counted.
                            let mut flat = Writer::flat();
                            pair(&mut flat, &other, out);
                            pair(self, item, out);
                        }
                        (true, Edit::OtherLast) => {
                            pair(self, item, out);
                            pair(&mut Writer::flat(), &other(item), out);
                        }
                        (true, Edit::Twice) => {
                            pair(self, item, out);
                            pair(&mut Writer::flat(), item, out);
                        }
                        (true, Edit::Probe) => {
                            pair(self, item, out);
                            out.push_str(&format!(",\"{PROBE}\":7"));
                        }
                        (false, _) => pair(self, item, out),
                    }
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (n, item) in items.iter().enumerate() {
                    if n > 0 {
                        out.push(',');
                    }
                    self.write(item, out);
                }
                out.push(']');
            }
            scalar => out.push_str(&scalar.to_string()),
        }
    }

    fn flat() -> Self {
        Writer {
            target: usize::MAX,
            edit: Edit::Twice,
            seen: 0,
        }
    }
}

/// The line with one edit made at the `target`th key, or nothing when
/// the line has fewer keys.
fn edited(value: &Value, target: usize, edit: Edit) -> Option<String> {
    let mut writer = Writer {
        target,
        edit,
        seen: 0,
    };
    let mut out = String::new();
    writer.write(value, &mut out);
    (writer.seen > target).then_some(out)
}

/// The message a frame reads as through the lenient decoders, written
/// back out; nothing when it is not read as a message.
fn read(from_client: bool, text: &str) -> Option<String> {
    if from_client {
        match decode_client(text.as_bytes()) {
            FromClient::Message(message) => Some(serde_json::to_string(&message).unwrap()),
            _ => None,
        }
    } else {
        match decode_server(text.as_bytes()) {
            FromServer::Message(message) => Some(serde_json::to_string(&message).unwrap()),
            _ => None,
        }
    }
}

/// Every key of every object of every fixture line, at every depth, is
/// written twice: with its value both times, with another value of the
/// same type first, and with another value last. Wherever the object is
/// one of this crate's own (a key nobody knows, put beside the repeated
/// one, does not come back out), the frame is not read as a message:
/// neither value is silently chosen. Inside a carried JSON value the
/// frame may be read, and then as the JSON library reads it, the last
/// value. Thousands of objects are the crate's own and dozens carried,
/// so neither half of the rule is empty.
#[test]
fn a_frame_that_names_a_key_twice_is_not_a_message() {
    let (mut own, mut carried) = (0, 0);
    let mut taken = Vec::new();
    for line in fixture_lines() {
        let from_client =
            line.contains("\"type\":\"request\"") || line.contains("\"type\":\"hello\"");
        let value: Value = serde_json::from_str(&line).unwrap();
        let original = read(from_client, &line).expect("a fixture reads as a message");
        for target in 0.. {
            let Some(probed) = edited(&value, target, Edit::Probe) else {
                break;
            };
            // Carried: the unknown key survives reading and writing.
            let is_carried = read(from_client, &probed).is_some_and(|back| back.contains(PROBE));
            match is_carried {
                true => carried += 1,
                false => own += 1,
            }
            for edit in [Edit::Twice, Edit::OtherFirst, Edit::OtherLast] {
                let text = edited(&value, target, edit).unwrap();
                let back = read(from_client, &text);
                if !is_carried {
                    if back.is_some() {
                        taken.push(format!("{edit:?} at key {target}: {text}"));
                    }
                    continue;
                }
                // Carried JSON: read or not, but never as a third thing.
                let last_wins: Value = serde_json::from_str(&text).unwrap();
                if let Some(back) = back {
                    let back: Value = serde_json::from_str(&back).unwrap();
                    let whole: Value = serde_json::from_str(&original).unwrap();
                    assert!(
                        back == last_wins || back == whole,
                        "{edit:?} at key {target} read as neither value: {text}"
                    );
                }
            }
        }
    }
    assert!(
        taken.is_empty(),
        "{} frames with a repeated key were read as messages:\n{}",
        taken.len(),
        taken
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(own > 2000 && carried >= 10, "own {own}, carried {carried}");
}
