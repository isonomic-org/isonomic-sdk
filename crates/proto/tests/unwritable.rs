// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Values a caller can hold and JSON cannot write. What the encoder
//! does with one decides what the other side runs.

use isonomic_proto::frame::{decode, encode};
use isonomic_proto::{Call, ClientMessage, Message, StreamRequest};

/// A temperature that is not a number, or is infinite, has no JSON
/// form. Written as `null` it reads back as no temperature, so the
/// engine runs the model at its default: another setting than the app
/// asked for, with no error on either side. The call must fail to
/// encode instead, or carry the value; it must not read back as a
/// request without a temperature.
#[test]
#[ignore = "known bug, tests/catalog/test-failures.md, proto.models.non_finite_temperature"]
fn a_non_finite_temperature_is_refused_not_sent_as_the_models_default() {
    for temperature in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let request = ClientMessage::Request {
            id: 1,
            token: None,
            call: Call::ModelsStream(StreamRequest {
                messages: vec![Message::user("hello")],
                temperature: Some(temperature),
                ..Default::default()
            }),
        };
        let Ok(frame) = encode(&request) else {
            continue;
        };
        let back: ClientMessage = decode(&frame[4..]).expect("what was encoded decodes");
        let ClientMessage::Request {
            call: Call::ModelsStream(read),
            ..
        } = back
        else {
            panic!("not the stream request");
        };
        assert!(
            read.temperature.is_some(),
            "a temperature of {temperature} was sent as none"
        );
    }
}
