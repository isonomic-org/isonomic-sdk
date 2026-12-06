// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a model writes into a widget call, and what an app writes into an
//! ask's answer, is any JSON at all. The checks the SDK re-exports for
//! them must hold their ground on all of it: never panic, give a reason
//! that stays small, and judge the same value the same way twice.

use std::collections::BTreeSet;

use isonomic_proto::agents::ask::{self, ASK_SPECS};
use isonomic_proto::agents::display::{self, DISPLAY_SPECS};
use isonomic_proto::agents::schema::Value as Wire;
use proptest::prelude::*;
use serde_json::Value;

/// Every property name a schema mentions, at any depth: the keys a call
/// has to use to get past the first check.
fn keys(schema: &Value, into: &mut BTreeSet<String>) {
    match schema {
        Value::Object(map) => {
            for (key, value) in map {
                if key == "properties" {
                    if let Value::Object(named) = value {
                        into.extend(named.keys().cloned());
                    }
                }
                keys(value, into);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| keys(item, into)),
        _ => {}
    }
}

fn known_keys() -> Vec<String> {
    let mut all = BTreeSet::new();
    let schemas = (ASK_SPECS.iter().map(|s| s.schema_value()))
        .chain(DISPLAY_SPECS.iter().map(|s| s.schema_value()));
    for schema in schemas {
        keys(&serde_json::to_value(&schema).unwrap(), &mut all);
    }
    for extra in ["answered", "values", "text", "reason", "fallback_text"] {
        all.insert(extra.to_string());
    }
    all.into_iter().collect()
}

/// JSON shaped like a call: objects keyed mostly by names the schemas
/// know, holding numbers at the edges of every width, text of every
/// script and length, dates that are nearly dates, and each other.
fn shaped() -> impl Strategy<Value = Value> {
    let numbers = prop_oneof![
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>()
            .prop_map(|f| serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number)),
        (0u32..2000).prop_map(Value::from),
        prop::sample::select(vec![-1i64, 0, 1, 23, 24, 59, 60, 1439, 1440, 1441])
            .prop_map(Value::from),
    ];
    let texts = prop_oneof![
        ".{0,12}".prop_map(Value::from),
        "[0-9]{4}-[0-9]{2}-[0-9]{2}".prop_map(Value::from),
        prop::sample::select(vec![
            "2026-02-30",
            "0000-00-00",
            "9999-12-31",
            "2026-12-01",
            "skipped",
            "moved_on",
            "",
            "\u{202e}",
            "\u{0}",
        ])
        .prop_map(Value::from),
        ("[a-zé😀\u{301}]{1,3}", 0usize..400).prop_map(|(unit, n)| Value::from(unit.repeat(n))),
    ];
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        numbers,
        texts,
    ];
    let known = known_keys();
    leaf.prop_recursive(5, 96, 8, move |inner| {
        let key = prop_oneof![
            4 => prop::sample::select(known.clone()),
            1 => ".{0,6}",
        ];
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..8).prop_map(Value::Array),
            prop::collection::vec((key, inner), 0..8)
                .prop_map(|pairs| Value::Object(pairs.into_iter().collect())),
        ]
    })
}

fn wire(value: &Value) -> Wire {
    serde_json::from_value(value.clone()).expect("any JSON is a wire value")
}

/// A refusal's reason is for a log and a model: short, and it is the
/// same on the second asking.
fn small(reason: &str) -> bool {
    reason.chars().count() <= 600
}

/// Calls and answers the checks accept, to be spoiled one value at a time.
const ACCEPTED: [(&str, bool, &str); 7] = [
    (
        "ask_time_slot",
        false,
        r#"{"label":"Start","first_hour":9,"last_hour":17,"step_minutes":30,
            "length_minutes":60,"booked_minutes":[570]}"#,
    ),
    (
        "show_metrics",
        false,
        r#"{"metrics":[{"label":"Total","value":"2,340"}],"fallback_text":"Total 2,340."}"#,
    ),
    (
        "ask_time_slot",
        true,
        r#"{"answered":true,"values":{"start_minutes":570}}"#,
    ),
    (
        "ask_period",
        true,
        r#"{"answered":true,"values":{"start":"2026-12-01","end":"2026-12-05"}}"#,
    ),
    (
        "ask_amount",
        true,
        r#"{"answered":true,"values":{"value":12.5}}"#,
    ),
    ("ask_form", true, r#"{"answered":false,"reason":"skipped"}"#),
    (
        "ask_amount",
        true,
        r#"{"answered":true,"values":{"text":"About ten"}}"#,
    ),
];

/// `value` with its `nth` value (counted depth first, containers too)
/// replaced by `with`.
fn spoil(value: &mut Value, nth: &mut usize, with: &Value) -> bool {
    if *nth == 0 {
        *value = with.clone();
        return true;
    }
    *nth -= 1;
    match value {
        Value::Object(map) => map.values_mut().any(|v| spoil(v, nth, with)),
        Value::Array(items) => items.iter_mut().any(|v| spoil(v, nth, with)),
        _ => false,
    }
}

fn judge(name: &str, answer: bool, input: &Wire) -> Result<(), String> {
    match (answer, name.starts_with("ask_")) {
        (true, _) => ask::validate_answer(name, input).map_err(|e| e.reason),
        (false, true) => ask::validate(name, input).map_err(|e| e.reason),
        (false, false) => display::validate(name, input).map_err(|e| format!("{e:?}")),
    }
}

#[test]
fn the_seeds_of_the_fuzz_are_accepted() {
    for (name, answer, json) in ACCEPTED {
        let input: Wire = serde_json::from_str(json).unwrap();
        assert_eq!(judge(name, answer, &input), Ok(()), "{name}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    /// One value of an accepted call or answer is replaced by anything.
    /// The check does not panic, answers the same twice with a small
    /// reason, and judges the value the same once it crossed the wire.
    #[test]
    fn an_accepted_call_with_one_value_replaced_is_judged_without_a_panic(
        seed in 0usize..ACCEPTED.len(),
        nth in 0usize..12,
        with in shaped(),
    ) {
        let (name, answer, json) = ACCEPTED[seed];
        let mut value: Value = serde_json::from_str(json).unwrap();
        let mut left = nth;
        spoil(&mut value, &mut left, &with);
        let input = wire(&value);
        let first = judge(name, answer, &input);
        prop_assert_eq!(&first, &judge(name, answer, &input));
        if let Err(reason) = &first {
            prop_assert!(small(reason), "{}", reason.len());
        }
        let text = serde_json::to_string(&input).unwrap();
        let again: Wire = serde_json::from_str(&text).unwrap();
        prop_assert_eq!(first.is_ok(), judge(name, answer, &again).is_ok(), "{}", text);
    }

    #[test]
    fn an_ask_call_or_answer_of_any_json_is_judged_without_a_panic(value in shaped()) {
        let input = wire(&value);
        for spec in ASK_SPECS {
            let call = ask::validate(spec.name, &input);
            prop_assert_eq!(&call, &ask::validate(spec.name, &input));
            if let Err(refused) = &call {
                prop_assert!(small(&refused.reason), "{}", refused.reason.len());
            }
            let answer = ask::validate_answer(spec.name, &input);
            prop_assert_eq!(&answer, &ask::validate_answer(spec.name, &input));
            if let Err(refused) = &answer {
                prop_assert!(small(&refused.reason), "{}", refused.reason.len());
            }
            // What is accepted is still accepted once it has crossed the
            // wire as text.
            let again: Wire = serde_json::from_str(&serde_json::to_string(&input).unwrap()).unwrap();
            prop_assert_eq!(call.is_ok(), ask::validate(spec.name, &again).is_ok());
            prop_assert_eq!(answer.is_ok(), ask::validate_answer(spec.name, &again).is_ok());
        }
        prop_assert!(ask::validate("ask_nothing", &input).is_err());
        prop_assert!(ask::validate_answer("ask_nothing", &input).is_err());
    }

    #[test]
    fn a_display_call_of_any_json_is_judged_without_a_panic(value in shaped()) {
        let input = wire(&value);
        for spec in DISPLAY_SPECS {
            let call = display::validate(spec.name, &input);
            prop_assert_eq!(call.is_ok(), display::validate(spec.name, &input).is_ok());
            if let Err(refused) = &call {
                prop_assert!(small(&format!("{refused:?}")), "{refused:?}");
            }
            let again: Wire = serde_json::from_str(&serde_json::to_string(&input).unwrap()).unwrap();
            prop_assert_eq!(call.is_ok(), display::validate(spec.name, &again).is_ok());
        }
        prop_assert!(display::validate("show_nothing", &input).is_err());
    }
}
