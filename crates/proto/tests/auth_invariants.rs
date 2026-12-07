// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What `proto::auth` holds for every frozen request and any manifest: an
//! app with nothing granted reaches nothing but its own events, no
//! capability opens the shell's or the window's calls or another app's
//! scope, writes stay in an app's own schemas, and a manifest's identity
//! is plain ASCII.

use std::path::PathBuf;

use isonomic_proto::auth::{authorize, authorize_schema, Caller, Interface};
use isonomic_proto::manifest::{
    AgentsAccess, BlobAccess, ConnectionAccess, ModelAccess, Schema, SqlAccess,
};
use isonomic_proto::{
    Bytes, Call, Capabilities, ClientMessage, ErrorCode, Manifest, PROTOCOL_VERSION,
};
use proptest::prelude::*;
use serde_json::json;

const APP: &str = "com.isonomic.subject";

/// The call of every request line of the frozen fixtures.
fn fixture_calls() -> Vec<Call> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(format!("v{PROTOCOL_VERSION}"));
    let mut calls = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        for line in text.lines() {
            if let Ok(ClientMessage::Request { call, .. }) = serde_json::from_str(line) {
                calls.push(call);
            }
        }
    }
    assert!(calls.len() > 50, "only {} fixture requests", calls.len());
    calls
}

fn as_app(capabilities: &Capabilities, call: &Call) -> Result<(), ErrorCode> {
    let caller = Caller::App {
        id: APP,
        capabilities,
    };
    authorize(caller, call).map_err(|e| e.code)
}

fn call_of(value: serde_json::Value) -> Call {
    serde_json::from_value(value).unwrap()
}

/// Calls that name `other` as the app whose scope to reach.
fn calls_naming(other: &str) -> Vec<Call> {
    vec![
        call_of(
            json!({"method": "events.publish", "params": {"topic": "t", "data": 1, "app": other}}),
        ),
        call_of(json!({"method": "events.subscribe", "params": {"app": other}})),
        call_of(json!({"method": "sessions.purge", "params": {"app": other}})),
        call_of(json!({"method": "approvals.list", "params": {"app": other}})),
        call_of(json!({"method": "permissions.list", "params": {"app": other}})),
    ]
}

fn strings() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec("[a-z*._ -]{0,10}", 0..4)
}

fn capabilities() -> impl Strategy<Value = Capabilities> {
    let sql = prop::option::of(strings().prop_map(|schemas| SqlAccess { schemas }));
    let models = prop::option::of((any::<bool>(), strings(), any::<bool>()))
        .prop_map(|m| m.map(|(any, ids, remote)| ModelAccess { any, ids, remote }));
    let blobs = prop::option::of(prop::option::of(any::<u64>()))
        .prop_map(|b| b.map(|max_bytes| BlobAccess { max_bytes }));
    let agents = prop::option::of(strings().prop_map(|kits| AgentsAccess { kits }));
    (sql, models, strings(), strings(), blobs, agents).prop_map(
        |(sql, models, providers, egress, blobs, agents)| Capabilities {
            sql,
            models,
            connections: providers
                .into_iter()
                .map(|provider| ConnectionAccess { provider })
                .collect(),
            egress,
            blobs,
            agents,
        },
    )
}

#[test]
fn an_app_with_no_capabilities_reaches_only_its_own_events() {
    let none = Capabilities::default();
    let mut allowed = 0;
    for call in fixture_calls() {
        let verdict = as_app(&none, &call);
        if call.interface() == Interface::Events {
            let own = !matches!(
                &call,
                Call::EventsPublish { app: Some(app), .. }
                | Call::EventsSubscribe { app: Some(app), .. } if app != APP
            );
            assert_eq!(verdict.is_ok(), own, "{call:?}");
            allowed += usize::from(own);
        } else {
            assert_eq!(verdict, Err(ErrorCode::CapabilityDenied), "{call:?}");
        }
    }
    assert!(allowed > 0, "no events fixture was tried");
}

#[test]
fn a_blob_limit_holds_at_its_boundary() {
    let limited = |max_bytes| Capabilities {
        blobs: Some(BlobAccess { max_bytes }),
        ..Capabilities::default()
    };
    let put = |len: usize| Call::BlobsPut {
        content_type: "x".into(),
        data: Bytes(vec![0; len]),
    };
    let create = |size| Call::BlobsCreate {
        content_type: "x".into(),
        size,
    };
    for max in [0u64, 1, 4096] {
        let caps = limited(Some(max));
        assert_eq!(as_app(&caps, &put(max as usize)), Ok(()));
        assert_eq!(
            as_app(&caps, &put(max as usize + 1)),
            Err(ErrorCode::TooLarge)
        );
        assert_eq!(as_app(&caps, &create(max)), Ok(()));
        assert_eq!(as_app(&caps, &create(max + 1)), Err(ErrorCode::TooLarge));
        assert_eq!(as_app(&caps, &create(u64::MAX)), Err(ErrorCode::TooLarge));
    }
    // No limit of its own: the engine's applies later, not this check.
    assert_eq!(as_app(&limited(None), &create(u64::MAX)), Ok(()));
    assert_eq!(as_app(&limited(Some(u64::MAX)), &create(u64::MAX)), Ok(()));
}

fn manifest(id: &str, name: &str, version: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: name.into(),
        version: version.into(),
        icon: "sparkle".into(),
        capabilities: Capabilities::default(),
        schemas: vec![],
    }
}

#[test]
fn a_manifest_identity_that_only_looks_right_is_refused() {
    assert!(manifest(APP, "Subject", "1.2.3").validate().is_ok());
    let ids = [
        "",
        "...",
        "com.isonomic",
        "com..chat",
        ".com.isonomic.chat",
        "com.isonomic.chat.",
        "Com.isonomic.chat",
        "com.isonomic.chat ",
        " com.isonomic.chat",
        "com.isonomic.chat\n",
        "com.isonomic.chat\0",
        "com.isonomic.cha\u{0442}",
        "com.isonomic.ch\u{00e4}t",
        "com.isonomic.chat\u{200b}",
        "com.isonomic.\u{ff43}hat",
        "com.isonomic.chat/../shell",
        "com.isonomic.chat:8080",
        "com.isonomic.chat_two",
        "com.isonomic.٣",
    ];
    for id in ids {
        assert!(
            manifest(id, "Subject", "1.2.3").validate().is_err(),
            "{id:?}"
        );
    }
    let versions = [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "1.2.x",
        "1.2.-3",
        "+1.2.3",
        " 1.2.3",
        "1.2.3\n",
        "1..3",
        "1.2.3-beta",
        "v1.2.3",
        "١.٢.٣",
        "1.2.3\0",
        "1,2,3",
    ];
    for version in versions {
        let bad = manifest(APP, "Subject", version);
        assert!(bad.validate().is_err(), "{version:?}");
    }
    for schema in [
        "",
        "Notes",
        "no tes",
        "notes;drop",
        "notes.public",
        "nötes",
        "notes\"",
        "a-b",
    ] {
        let mut bad = manifest(APP, "Subject", "1.2.3");
        bad.schemas = vec![Schema {
            name: schema.into(),
        }];
        assert!(bad.validate().is_err(), "{schema:?}");
    }
}

/// A name the rail and the approval prompt would show as nothing, or as
/// something else: invisible characters only, or control and direction
/// characters inside. `validate` only refuses names that are whitespace.
#[test]
#[ignore = "known bug, tests/catalog/test-failures.md, proto.manifest.invisible_name_refused"]
fn a_manifest_name_nobody_can_read_is_refused() {
    let names = [
        "\u{200b}",
        "\u{200b}\u{200d}\u{feff}",
        "\0",
        "\u{202e}tahC",
        "Chat\nSystem settings",
        "Chat\u{7}",
    ];
    for name in names {
        let bad = manifest(APP, name, "1.2.3");
        assert!(bad.validate().is_err(), "{name:?} was accepted");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn no_capabilities_open_the_shells_or_the_windows_calls(caps in capabilities()) {
        for call in fixture_calls() {
            if call.interface().shell_only() || call.window_only() {
                prop_assert_eq!(as_app(&caps, &call), Err(ErrorCode::CapabilityDenied), "{:?}", call);
            }
        }
    }

    #[test]
    fn no_capabilities_reach_another_apps_scope(
        caps in capabilities(),
        other in prop_oneof![
            "[a-z]{1,8}\\.[a-z]{1,8}\\.[a-z]{1,8}",
            ".{0,12}",
            Just(format!("{APP} ")),
            Just(format!(" {APP}")),
            Just(APP.to_uppercase()),
            Just(format!("{APP}.")),
            Just(format!("{APP}\0")),
            Just(APP[..APP.len() - 1].to_string()),
            Just("*".to_string()),
            Just(String::new()),
        ],
    ) {
        prop_assume!(other != APP);
        for call in calls_naming(&other) {
            prop_assert!(as_app(&caps, &call).is_err(), "{:?}", call);
        }
        // Naming itself is no more than leaving the name out.
        for (named, bare) in calls_naming(APP).into_iter().zip([
            json!({"method": "events.publish", "params": {"topic": "t", "data": 1}}),
            json!({"method": "events.subscribe", "params": {}}),
            json!({"method": "sessions.purge", "params": {}}),
            json!({"method": "approvals.list", "params": {}}),
            json!({"method": "permissions.list", "params": {}}),
        ]) {
            prop_assert_eq!(as_app(&caps, &named), as_app(&caps, &call_of(bare)));
        }
    }

    #[test]
    fn an_app_writes_only_to_its_own_schemas(
        own in prop::collection::vec("[a-c]{1,2}", 0..3),
        listed in prop::option::of(prop::collection::vec("[a-c]{1,2}", 0..3)),
        named in prop::option::of("[a-c]{1,2}"),
        write in any::<bool>(),
    ) {
        let mut subject = manifest(APP, "Subject", "1.2.3");
        subject.schemas = own.iter().map(|name| Schema { name: name.clone() }).collect();
        subject.capabilities.sql = listed.clone().map(|schemas| SqlAccess { schemas });
        let listed = listed.unwrap_or_default();
        match authorize_schema(Some(&subject), named.as_deref(), write) {
            Ok(schema) => {
                // The schema named, or the app's first when none was.
                prop_assert_eq!(Some(&schema), named.as_ref().or(own.first()));
                let is_own = own.contains(&schema);
                prop_assert!(is_own || (listed.contains(&schema) && !write));
            }
            Err(error) => {
                prop_assert_eq!(error.code, ErrorCode::CapabilityDenied);
                let schema = named.as_ref().or(own.first());
                let may = schema.is_some_and(|s| own.contains(s) || (listed.contains(s) && !write));
                prop_assert!(!may, "refused {:?}", schema);
            }
        }
    }
}
