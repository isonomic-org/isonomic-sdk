// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Properties of the wire types over generated inputs: decoders never
//! panic and never quote their input, every frame round-trips, and the
//! small pure functions (`negotiate`, `body_len`, base64) hold their laws.

use isonomic_proto::blobs::{decode as unbase64, encode as base64};
use isonomic_proto::frame::{self, FrameError};
use isonomic_proto::lenient::{decode_client, decode_server, FromClient};
use isonomic_proto::{negotiate, Bytes, Call, ClientMessage, Json, SqlValue, MAX_FRAME_BYTES};
use proptest::prelude::*;
use serde_json::Value;

/// A planted secret: no decoder's message may contain it.
const MARKER: &str = "quokkasentinel";

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        (-1e300f64..1e300).prop_map(Value::from),
        ".{0,12}".prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 48, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::btree_map(".{0,8}", inner, 0..6)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

fn sql_value() -> impl Strategy<Value = SqlValue> {
    prop_oneof![
        Just(SqlValue::Null),
        any::<bool>().prop_map(SqlValue::Bool),
        any::<i64>().prop_map(SqlValue::Int),
        any::<f64>()
            .prop_filter("finite", |f| f.is_finite())
            .prop_map(SqlValue::Float),
        ".{0,16}".prop_map(SqlValue::Text),
        prop::collection::vec(any::<u8>(), 0..64).prop_map(|b| SqlValue::Bytes { bytes: Bytes(b) }),
    ]
}

/// A client call built from generated parts, over the interfaces whose
/// params carry free-form data.
fn call() -> impl Strategy<Value = Call> {
    prop_oneof![
        (".{0,16}", prop::option::of(any::<u32>()))
            .prop_map(|(service, limit)| Call::SystemLogs { service, limit }),
        (".{0,16}", json_value(), prop::option::of(".{0,8}")).prop_map(|(topic, data, sender)| {
            Call::EventsPublish {
                topic,
                data: Json(data),
                sender,
                app: None,
            }
        }),
        (".{0,32}", prop::collection::vec(sql_value(), 0..6)).prop_map(|(sql, params)| {
            Call::SqlQuery {
                sql,
                params,
                schema: None,
            }
        }),
        (".{0,16}", prop::collection::vec(any::<u8>(), 0..256)).prop_map(|(content_type, data)| {
            Call::BlobsPut {
                content_type,
                data: Bytes(data),
            }
        }),
        any::<u64>().prop_map(|subscription| Call::SystemUnsubscribe { subscription }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn client_decoder_never_panics_on_any_bytes(body in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = decode_client(&body);
        let _ = decode_server(&body);
    }

    #[test]
    fn client_decoder_never_panics_on_any_json(value in json_value()) {
        let body = serde_json::to_vec(&value).unwrap();
        let _ = decode_client(&body);
        let _ = decode_server(&body);
    }

    #[test]
    fn a_request_envelope_is_always_answered_with_its_own_id(
        id in any::<u64>(),
        method in "[a-z_]{1,10}\\.[a-z_]{1,10}",
        params in json_value(),
    ) {
        let body = serde_json::json!({"type": "request", "id": id, "method": method, "params": params});
        match decode_client(&serde_json::to_vec(&body).unwrap()) {
            FromClient::Message(ClientMessage::Request { id: got, .. }) => prop_assert_eq!(got, id),
            FromClient::Rejected { id: got, .. } => prop_assert_eq!(got, id),
            other => prop_assert!(false, "{other:?}"),
        }
    }

    #[test]
    fn decoder_errors_never_quote_the_frame(
        before in ".{0,24}",
        after in ".{0,24}",
        place in 0usize..4,
    ) {
        let secret = format!("{before}{MARKER}{after}");
        let bodies = [
            secret.clone().into_bytes(),
            serde_json::json!({"type": "request", "id": 1, "method": secret}).to_string().into_bytes(),
            serde_json::json!({"type": secret, "id": 1}).to_string().into_bytes(),
            format!(r#"{{"type":"request","id":2,"method":"system.logs","params":{{"service":{}}}}}"#,
                serde_json::json!([secret])).into_bytes(),
        ];
        let message = match decode_client(&bodies[place]) {
            FromClient::Message(_) => return Ok(()),
            FromClient::Rejected { error, .. } | FromClient::Garbage(error) => error.message,
        };
        prop_assert!(!message.contains(MARKER), "{message}");
    }

    #[test]
    fn every_generated_call_round_trips_through_a_frame(id in any::<u64>(), call in call()) {
        let message = ClientMessage::Request { id, token: None, call };
        let frame = frame::encode(&message).unwrap();
        let len = frame::body_len(frame[..4].try_into().unwrap()).unwrap();
        prop_assert_eq!(len, frame.len() - 4);
        match decode_client(&frame[4..]) {
            FromClient::Message(back) => prop_assert_eq!(back, message),
            other => prop_assert!(false, "{other:?}"),
        }
    }

    #[test]
    fn body_len_accepts_exactly_the_lengths_within_the_limit(len in any::<u32>()) {
        match frame::body_len(len.to_be_bytes()) {
            Ok(n) => prop_assert!(n == len as usize && n <= MAX_FRAME_BYTES),
            Err(FrameError::TooLarge(n)) => prop_assert!(n == len as usize && n > MAX_FRAME_BYTES),
            Err(other) => prop_assert!(false, "{other}"),
        }
    }

    #[test]
    fn negotiate_picks_the_highest_common_version(
        client in prop::collection::vec(0u32..8, 0..6),
        engine in prop::collection::vec(0u32..8, 0..6),
    ) {
        let common: Vec<u32> = client.iter().copied().filter(|v| engine.contains(v)).collect();
        prop_assert_eq!(negotiate(&client, &engine), common.iter().copied().max());
        prop_assert_eq!(negotiate(&client, &engine), negotiate(&engine, &client));
    }

    #[test]
    fn base64_round_trips_and_decode_never_panics(
        bytes in prop::collection::vec(any::<u8>(), 0..200),
        text in ".{0,40}",
    ) {
        prop_assert_eq!(unbase64(&base64(&bytes)), Some(bytes));
        if let Some(decoded) = unbase64(&text) {
            prop_assert!(decoded.len() <= text.len() / 4 * 3);
        }
    }

    #[test]
    fn finite_sql_values_round_trip(value in sql_value()) {
        let text = serde_json::to_string(&value).unwrap();
        let back: SqlValue = serde_json::from_str(&text).unwrap();
        prop_assert_eq!(back, value);
    }

    #[test]
    fn json_payloads_round_trip_by_value(value in json_value()) {
        let json = Json(value.clone());
        let back: Json = serde_json::from_slice(&serde_json::to_vec(&json).unwrap()).unwrap();
        prop_assert_eq!(back.0, value);
    }
}

/// A float that is not finite has no JSON form. Encoding writes `null`, so
/// a query parameter `NaN` reaches the database as SQL `NULL`: a different
/// value, silently. The encoder should refuse it instead.
#[test]
#[ignore = "known bug, tests/catalog/test-failures.md, proto.sql.non_finite_float_refused"]
fn a_non_finite_sql_float_is_refused_not_sent_as_null() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let message = ClientMessage::Request {
            id: 1,
            token: None,
            call: Call::SqlQuery {
                sql: "select $1".into(),
                params: vec![SqlValue::Float(value)],
                schema: None,
            },
        };
        assert!(
            frame::encode(&message).is_err(),
            "{value} was encoded as {}",
            String::from_utf8_lossy(&frame::encode(&message).unwrap()[4..])
        );
    }
}
