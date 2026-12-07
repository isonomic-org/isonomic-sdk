// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The lenient decoders against a model written from their rules. A
//! frame is built from a table of keys, each absent, sound, unsound,
//! `null` or written twice, in any order; the model says from the table
//! alone how it must be read. The decoders read the bytes. Whatever the
//! order of the keys, the two agree: a frame is answered under its own
//! id exactly when it has one, a call fails exactly when its answer is
//! unreadable, and nothing else is ever taken for a message.

use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::{ClientMessage, ErrorCode, ServerMessage};
use proptest::prelude::*;

/// What each key may hold. The first of each list is the sound value.
const KIND: &[&str] = &[
    "\"request\"",
    "\"response\"",
    "\"hello\"",
    "\"event\"",
    "\"welcome\"",
    "\"zz_newer\"",
    "null",
    "5",
];
const ID: &[&str] = &[
    "7",
    "0",
    "18446744073709551615",
    "-1",
    "1.5",
    "7.0",
    "\"7\"",
    "null",
    "18446744073709551616",
];
const METHOD: &[&str] = &["\"blobs.info\"", "\"zz.newer\"", "5", "null"];
const PARAMS: &[&str] = &["{\"handle\":\"h\"}", "{\"handle\":5}", "[1]", "null", "{}"];
const TOKEN: &[&str] = &["\"zz-tok\"", "null", "5"];
const RESULT: &[&str] = &["{\"unsubscribed\":{}}", "null", "{\"zz_newer\":{}}"];
const ERROR: &[&str] = &["{\"code\":\"not_found\",\"message\":\"m\"}", "null"];
const VERSIONS: &[&str] = &["[0]", "\"zz\""];
const CLIENT: &[&str] = &["\"c\"", "5"];
const SUBSCRIPTION: &[&str] = &["3", "\"zz\""];
const EVENT: &[&str] = &["\"model_chunk\"", "\"zz_newer\""];
const DATA: &[&str] = &["{\"stop\":\"cancelled\"}", "7"];
const VERSION: &[&str] = &["0", "\"zz\""];
const ENGINE: &[&str] = &["\"e\"", "5"];
const EXTRA: &[&str] = &["[\"zz\"]"];

const KEYS: &[(&str, &[&str])] = &[
    ("type", KIND),
    ("id", ID),
    ("method", METHOD),
    ("params", PARAMS),
    ("token", TOKEN),
    ("result", RESULT),
    ("error", ERROR),
    ("versions", VERSIONS),
    ("client", CLIENT),
    ("subscription", SUBSCRIPTION),
    ("event", EVENT),
    ("data", DATA),
    ("version", VERSION),
    ("engine", ENGINE),
    ("zz_extra", EXTRA),
];

/// One key of a frame: how often it is written and what it holds.
#[derive(Debug, Clone, Copy)]
struct Slot {
    times: u8,
    value: usize,
}

impl Slot {
    /// Written once and sound.
    fn sound(&self) -> bool {
        self.times == 1 && self.value == 0
    }
    fn absent(&self) -> bool {
        self.times == 0
    }
}

struct Frame {
    slots: Vec<Slot>,
    text: String,
}

impl Frame {
    fn slot(&self, key: &str) -> Slot {
        self.slots[KEYS.iter().position(|(k, _)| *k == key).unwrap()]
    }
    /// The id, when the frame names exactly one and it is one.
    fn id(&self) -> Option<u64> {
        let slot = self.slot("id");
        (slot.times == 1).then(|| ID[slot.value].parse::<u64>().ok())?
    }
    fn kind(&self) -> Option<&str> {
        let slot = self.slot("type");
        (slot.times == 1).then(|| KIND[slot.value].trim_matches('"'))
    }
    fn twice(&self, key: &str) -> bool {
        self.slot(key).times > 1
    }
}

/// How a client's frame must be read.
#[derive(Debug, PartialEq)]
enum Client {
    Hello,
    Request { id: u64, token: bool },
    Rejected { id: u64, code: ErrorCode },
    Garbage,
}

fn client_model(frame: &Frame) -> Client {
    let sound = |key: &str| frame.slot(key).sound();
    // A hello knows only its own keys; the rest are a newer peer's.
    if frame.kind() == Some("hello") && sound("versions") && sound("client") {
        return Client::Hello;
    }
    // An answer must not go to an id or a method the frame may not mean.
    if frame.twice("type") || frame.twice("id") || frame.twice("method") {
        return Client::Garbage;
    }
    let (Some("request"), Some(id)) = (frame.kind(), frame.id()) else {
        return Client::Garbage;
    };
    let token = frame.slot("token");
    if sound("method") && sound("params") && (token.absent() || token.sound()) {
        return Client::Request {
            id,
            token: token.sound(),
        };
    }
    let method = frame.slot("method");
    let unknown = method.times == 1 && METHOD[method.value] == "\"zz.newer\"";
    let code = match unknown {
        true => ErrorCode::UnknownMethod,
        false => ErrorCode::BadRequest,
    };
    Client::Rejected { id, code }
}

fn client_read(text: &str) -> Client {
    match decode_client(text.as_bytes()) {
        FromClient::Message(ClientMessage::Hello { .. }) => Client::Hello,
        FromClient::Message(ClientMessage::Request { id, token, .. }) => Client::Request {
            id,
            token: token.is_some(),
        },
        FromClient::Rejected { id, error } => {
            assert!(!error.message.contains("zz"), "{}", error.message);
            assert!(error.message.len() < 200, "{}", error.message);
            Client::Rejected {
                id,
                code: error.code,
            }
        }
        FromClient::Garbage(error) => {
            assert_eq!(error.code, ErrorCode::BadRequest);
            assert!(!error.message.contains("zz"), "{}", error.message);
            Client::Garbage
        }
    }
}

/// How an engine's frame must be read.
#[derive(Debug, PartialEq)]
enum Server {
    Welcome,
    Response(u64),
    Event,
    Unreadable(u64),
    Skip,
}

fn server_model(frame: &Frame) -> Server {
    let sound = |key: &str| frame.slot(key).sound();
    let absent = |key: &str| frame.slot(key).absent();
    match frame.kind() {
        Some("welcome") if sound("version") && sound("engine") => Server::Welcome,
        Some("event") if sound("subscription") && sound("event") && sound("data") => Server::Event,
        Some("response") => match frame.id() {
            // Exactly one outcome, named once, and readable.
            Some(id) if sound("result") && absent("error") => Server::Response(id),
            Some(id) if sound("error") && absent("result") => Server::Response(id),
            Some(id) => Server::Unreadable(id),
            None => Server::Skip,
        },
        _ => Server::Skip,
    }
}

fn server_read(text: &str) -> Server {
    match decode_server(text.as_bytes()) {
        FromServer::Message(ServerMessage::Welcome { .. }) => Server::Welcome,
        FromServer::Message(ServerMessage::Response { id, .. }) => Server::Response(id),
        FromServer::Message(ServerMessage::Event { .. }) => Server::Event,
        FromServer::UnreadableResponse { id } => Server::Unreadable(id),
        FromServer::Skip => Server::Skip,
    }
}

/// A frame from the table: each key written `times` times, the pairs in
/// the order `order` sorts them into.
fn frame(slots: Vec<(u8, usize)>, order: Vec<u16>) -> Frame {
    let slots: Vec<Slot> = slots
        .iter()
        .zip(KEYS)
        .map(|(&(times, value), (_, values))| Slot {
            times,
            value: value % values.len(),
        })
        .collect();
    let mut pairs = Vec::new();
    for (slot, (key, values)) in slots.iter().zip(KEYS) {
        for _ in 0..slot.times {
            pairs.push(format!("\"{key}\":{}", values[slot.value]));
        }
    }
    let mut keyed: Vec<(u16, String)> = order.iter().copied().cycle().zip(pairs).collect();
    keyed.sort();
    let body: Vec<String> = keyed.into_iter().map(|(_, pair)| pair).collect();
    Frame {
        slots,
        text: format!("{{{}}}", body.join(",")),
    }
}

/// How often a key is written: mostly once or not at all.
fn times() -> impl Strategy<Value = u8> {
    prop_oneof![4 => Just(1u8), 3 => Just(0u8), 1 => Just(2u8)]
}

/// What a key holds: the sound value half the time.
fn value() -> impl Strategy<Value = usize> {
    prop_oneof![1 => Just(0usize), 1 => 0usize..16]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6000))]

    /// Fifteen keys, each absent, once or twice, sound or not, in any
    /// order: the client's frame is read as the table says. A request
    /// is taken only whole and with a real token or none; it is refused
    /// under its id exactly when it names one `type`, one `id` and at
    /// most one `method`; a method this build does not know is said to
    /// be unknown; everything else is garbage. An engine's frame is a
    /// message, a response that fails its call, or skipped, by the same
    /// table. No refusal quotes the frame.
    #[test]
    fn a_frame_of_any_keys_in_any_order_is_read_as_its_table_says(
        slots in prop::collection::vec((times(), value()), KEYS.len()),
        order in prop::collection::vec(any::<u16>(), 32),
    ) {
        let frame = frame(slots, order);
        prop_assert_eq!(client_read(&frame.text), client_model(&frame), "client: {}", &frame.text);
        prop_assert_eq!(server_read(&frame.text), server_model(&frame), "engine: {}", &frame.text);
        // The same frame inside an array, or after a first object, is
        // never a message.
        for wrapped in [format!("[{}]", frame.text), format!("{{}}{}", frame.text)] {
            prop_assert_eq!(client_read(&wrapped), Client::Garbage, "{}", &wrapped);
            prop_assert_eq!(server_read(&wrapped), Server::Skip, "{}", &wrapped);
        }
    }
}
