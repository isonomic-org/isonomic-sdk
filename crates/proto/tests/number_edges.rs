// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Every number of every fixture, replaced by numbers at the edges of
//! each width a field can have. A frame is refused or read; a frame that
//! is read must say, written again, the number it was sent. A number
//! that reads as some other number (or as none) is a value nobody wrote.

use std::path::PathBuf;

use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::{Call, ClientMessage, ErrorCode, Outcome, Reply, ServerMessage};
use serde_json::Value;

/// Stands where the number goes until the text is written.
const MARK: &str = "\u{1}number\u{1}";

/// The edges of 8, 16, 32, 53 and 64 bits, of both float widths, and
/// some fractions. Text, because the largest have no exact value here.
const EDGES: &[&str] = &[
    "-1",
    "0",
    "1",
    "255",
    "256",
    "65535",
    "65536",
    "2147483647",
    "2147483648",
    "4294967295",
    "4294967296",
    "9007199254740993",
    "9223372036854775807",
    "9223372036854775808",
    "-9223372036854775808",
    "-9223372036854775809",
    "18446744073709551615",
    "18446744073709551616",
    "0.5",
    "-0.5",
    "3.25e38",
    "3.5e38",
    "-3.5e38",
    "1e39",
    "1e308",
    "1e400",
];

fn fixtures() -> Vec<Value> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/v0");
    let mut lines = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for file in files {
        let text = std::fs::read_to_string(file).unwrap();
        lines.extend(text.lines().map(|line| serde_json::from_str(line).unwrap()));
    }
    lines
}

#[derive(Debug, Clone)]
enum Step {
    Key(String),
    Index(usize),
}

/// The path to every number in `value`.
fn numbers(value: &Value, here: &mut Vec<Step>, found: &mut Vec<Vec<Step>>) {
    match value {
        Value::Number(_) => found.push(here.clone()),
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                here.push(Step::Index(index));
                numbers(item, here, found);
                here.pop();
            }
        }
        Value::Object(fields) => {
            for (key, field) in fields {
                here.push(Step::Key(key.clone()));
                numbers(field, here, found);
                here.pop();
            }
        }
        _ => {}
    }
}

fn at<'a>(value: &'a Value, path: &[Step]) -> Option<&'a Value> {
    path.iter().try_fold(value, |value, step| match step {
        Step::Key(key) => value.get(key),
        Step::Index(index) => value.get(index),
    })
}

fn at_mut<'a>(value: &'a mut Value, path: &[Step]) -> &'a mut Value {
    path.iter().fold(value, |value, step| match step {
        Step::Key(key) => &mut value[key.as_str()],
        Step::Index(index) => &mut value[*index],
    })
}

/// The message a frame reads as, written again; `None` when refused.
fn read(frame: &[u8], from_client: bool) -> Option<Value> {
    match from_client {
        true => match decode_client(frame) {
            FromClient::Message(message) => serde_json::to_value(message).ok(),
            _ => None,
        },
        false => match decode_server(frame) {
            FromServer::Message(message) => serde_json::to_value(message).ok(),
            _ => None,
        },
    }
}

/// Whether `got` is the number the text `sent` says. A whole number is
/// compared digit for digit when it came back whole; a float within the
/// rounding of the narrowest float a field has.
fn same_number(sent: &str, got: &Value) -> bool {
    let Some(number) = got.as_number() else {
        return false;
    };
    if let (Ok(sent), true) = (sent.parse::<i128>(), number.is_i64() || number.is_u64()) {
        let got = number.as_i64().map(i128::from);
        return got.or(number.as_u64().map(i128::from)) == Some(sent);
    }
    // A whole number that came back as a float is the open
    // `proto.sql.integer_outside_i64`; here it only has to be as near
    // as a float can be.
    let (sent, got) = (sent.parse::<f64>().unwrap(), number.as_f64().unwrap());
    got.is_finite() && (sent - got).abs() <= sent.abs() * 1e-6
}

#[test]
fn a_fixture_number_at_any_edge_is_refused_or_read_as_itself() {
    let (mut read_back, mut refused) = (0, 0);
    for fixture in fixtures() {
        let from_client = matches!(fixture["type"].as_str(), Some("hello" | "request"));
        let mut paths = Vec::new();
        numbers(&fixture, &mut Vec::new(), &mut paths);
        for path in paths {
            let mut marked = fixture.clone();
            *at_mut(&mut marked, &path) = Value::String(MARK.into());
            let marked = serde_json::to_string(&marked).unwrap();
            let quoted = serde_json::to_string(MARK).unwrap();
            for edge in EDGES {
                let frame = marked.replace(&quoted, edge);
                let Some(written) = read(frame.as_bytes(), from_client) else {
                    refused += 1;
                    continue;
                };
                read_back += 1;
                let zero = edge.parse::<f64>() == Ok(0.0);
                match at(&written, &path) {
                    Some(got) => assert!(
                        same_number(edge, got),
                        "{edge} at {path:?} was read as {got}: {frame}"
                    ),
                    // Only a zero may be left out when written again.
                    None => assert!(zero, "{edge} at {path:?} was read as nothing: {frame}"),
                }
            }
        }
    }
    // Both happen, thousands of times: neither arm above is idle.
    assert!(
        read_back > 1000 && refused > 1000,
        "{read_back} read, {refused} refused"
    );
}

/// The two 32-bit float fields, inside whole frames: read on their own
/// they were always refused, and it was only inside a frame that a
/// number past the range came out as an infinity.
#[test]
fn a_float_past_the_32_bit_range_is_refused_where_the_field_is_32_bits() {
    let request = |temperature: &str| {
        let frame = format!(
            r#"{{"type":"request","id":7,"method":"models.stream","params":{{"messages":[],"temperature":{temperature}}}}}"#
        );
        match decode_client(frame.as_bytes()) {
            FromClient::Message(ClientMessage::Request {
                call: Call::ModelsStream(request),
                ..
            }) => Ok(request.temperature),
            FromClient::Rejected { id: 7, error } => Err(error),
            other => panic!("{temperature}: {other:?}"),
        }
    };
    let largest = format!("{:e}", f32::MAX);
    assert_eq!(request(&largest).unwrap(), Some(f32::MAX));
    assert_eq!(request("0.7").unwrap(), Some(0.7));
    assert_eq!(request("null").unwrap(), None);
    for outside in ["3.5e38", "-3.5e38", "1e39", "1e308"] {
        // Refused under its own id, in words that do not repeat it.
        let error = request(outside).unwrap_err();
        assert_eq!(error.code, ErrorCode::BadRequest, "{outside}");
        assert!(!error.message.contains(outside), "{}", error.message);
    }
    let embeddings = |value: &str| {
        let frame = format!(
            r#"{{"type":"response","id":7,"result":{{"embeddings":{{"model":"m","vectors":[[0.5],[{value}]]}}}}}}"#
        );
        decode_server(frame.as_bytes())
    };
    match embeddings("-0.25") {
        FromServer::Message(ServerMessage::Response {
            outcome: Outcome::Result(Reply::Embeddings { vectors, .. }),
            ..
        }) => assert_eq!(vectors, [[0.5], [-0.25]]),
        other => panic!("{other:?}"),
    }
    for outside in ["3.5e38", "-1e39", "1e308"] {
        // The call it answers fails; it is not skipped as an event is.
        let read = embeddings(outside);
        assert!(
            matches!(read, FromServer::UnreadableResponse { id: 7 }),
            "{outside}: {read:?}"
        );
    }
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(2000))]

    /// Refusing what is out of range must not touch what is in it: every
    /// 32-bit float there is, the smallest and the largest included,
    /// crosses the wire bit for bit, as a temperature and in a vector.
    #[test]
    fn every_finite_32_bit_float_crosses_the_wire_unchanged(
        bits in proptest::collection::vec(proptest::prelude::any::<u32>(), 1..6),
    ) {
        let floats: Vec<f32> = bits.iter().map(|b| f32::from_bits(*b)).collect();
        let floats: Vec<f32> = floats.into_iter().filter(|f| f.is_finite()).collect();
        let edges = [f32::MAX, f32::MIN, f32::MIN_POSITIVE, f32::EPSILON, 0.0, -0.0, 1.0e-45];
        for float in floats.iter().chain(&edges) {
            let request = ClientMessage::Request {
                id: 1,
                token: None,
                call: Call::ModelsStream(isonomic_proto::StreamRequest {
                    temperature: Some(*float),
                    ..Default::default()
                }),
            };
            let frame = serde_json::to_vec(&request).unwrap();
            let FromClient::Message(ClientMessage::Request {
                call: Call::ModelsStream(read),
                ..
            }) = decode_client(&frame)
            else {
                panic!("{float:e} was refused");
            };
            proptest::prop_assert_eq!(read.temperature.map(f32::to_bits), Some(float.to_bits()));
        }
        let reply = Reply::Embeddings { model: "m".into(), vectors: vec![floats.clone(), edges.to_vec()] };
        let response = ServerMessage::Response { id: 1, outcome: Outcome::Result(reply) };
        let frame = serde_json::to_vec(&response).unwrap();
        let FromServer::Message(ServerMessage::Response {
            outcome: Outcome::Result(Reply::Embeddings { vectors, .. }),
            ..
        }) = decode_server(&frame)
        else {
            panic!("{floats:?} were refused");
        };
        let bits_of = |v: &[f32]| v.iter().map(|f| f.to_bits()).collect::<Vec<u32>>();
        proptest::prop_assert_eq!(bits_of(&vectors[0]), bits_of(&floats));
        proptest::prop_assert_eq!(bits_of(&vectors[1]), bits_of(&edges));
    }
}
