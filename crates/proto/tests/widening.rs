// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Two laws of the capability check and one of the names it reads. A
//! manifest that asks for more never loses a call it had: every check in
//! `proto::auth` only ever opens with more capabilities. And a model name
//! that `sessions.create` takes is the same name however often it is
//! read.

use std::path::PathBuf;

use isonomic_proto::agents::{model_name, MAX_MODEL_NAME, MAX_MODEL_NAME_BYTES};
use isonomic_proto::auth::{authorize, authorize_model, authorize_schema, Caller};
use isonomic_proto::manifest::{AgentsAccess, BlobAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::{Call, Capabilities, ClientMessage, ErrorCode, Manifest, PROTOCOL_VERSION};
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

/// A few names, so that what a call names and what a manifest lists
/// often meet.
fn name() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("chat-small".to_string()),
        Just("files".to_string()),
        Just("web".to_string()),
        Just("notes".to_string()),
        "[a-z_]{1,6}",
    ]
}

fn names() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(name(), 0..4)
}

fn capabilities() -> impl Strategy<Value = Capabilities> {
    let sql = prop::option::of(names().prop_map(|schemas| SqlAccess { schemas }));
    let models = prop::option::of((any::<bool>(), names(), any::<bool>()))
        .prop_map(|m| m.map(|(any, ids, remote)| ModelAccess { any, ids, remote }));
    let limit = prop_oneof![Just(None), (0u64..200).prop_map(Some)];
    let blobs = prop::option::of(limit).prop_map(|b| b.map(|max_bytes| BlobAccess { max_bytes }));
    let agents = prop::option::of(names().prop_map(|mut kits| {
        kits.sort();
        kits.dedup();
        AgentsAccess { kits }
    }));
    (sql, models, blobs, agents).prop_map(|(sql, models, blobs, agents)| Capabilities {
        sql,
        models,
        blobs,
        agents,
        ..Capabilities::default()
    })
}

fn union(a: &[String], b: &[String]) -> Vec<String> {
    let mut all = a.to_vec();
    for name in b {
        if !all.contains(name) {
            all.push(name.clone());
        }
    }
    all
}

/// Everything either manifest asks for.
fn both(a: &Capabilities, b: &Capabilities) -> Capabilities {
    Capabilities {
        sql: match (&a.sql, &b.sql) {
            (Some(a), Some(b)) => Some(SqlAccess {
                schemas: union(&a.schemas, &b.schemas),
            }),
            (a, b) => a.clone().or_else(|| b.clone()),
        },
        models: match (&a.models, &b.models) {
            (Some(a), Some(b)) => Some(ModelAccess {
                any: a.any || b.any,
                ids: union(&a.ids, &b.ids),
                remote: a.remote || b.remote,
            }),
            (a, b) => a.clone().or_else(|| b.clone()),
        },
        blobs: match (&a.blobs, &b.blobs) {
            // No limit is more than any limit.
            (Some(a), Some(b)) => Some(BlobAccess {
                max_bytes: a.max_bytes.zip(b.max_bytes).map(|(a, b)| a.max(b)),
            }),
            (a, b) => a.clone().or_else(|| b.clone()),
        },
        agents: match (&a.agents, &b.agents) {
            (Some(a), Some(b)) => Some(AgentsAccess {
                kits: union(&a.kits, &b.kits),
            }),
            (a, b) => a.clone().or_else(|| b.clone()),
        },
        ..Capabilities::default()
    }
}

/// Calls whose answer turns on a name or a size.
fn naming_calls(name: &str, other: &str, size: u64) -> Vec<Call> {
    let call = |value: serde_json::Value| -> Call { serde_json::from_value(value).unwrap() };
    vec![
        call(json!({"method": "models.info", "params": {"model": name}})),
        call(json!({"method": "models.stream", "params": {"model": name, "messages": []}})),
        call(json!({"method": "models.embed", "params": {"model": name, "input": ["x"]}})),
        call(json!({"method": "sessions.create", "params": {"preset": "chat", "model": name}})),
        call(json!({"method": "sessions.create", "params": {"preset": "chat", "model": other}})),
        call(json!({"method": "blobs.create", "params": {"content_type": "x", "size": size}})),
        call(json!({"method": "permissions.request", "params": {"ask": {"kit": name}}})),
        call(json!({"method": "permissions.request", "params": {"ask": "folder"}})),
        call(json!({"method": "permissions.list", "params": {}})),
        call(json!({"method": "permissions.list", "params": {"app": APP}})),
        call(json!({"method": "events.publish", "params": {"topic": "t", "data": 1, "app": APP}})),
        call(json!({"method": "approvals.list", "params": {"app": APP}})),
    ]
}

fn allowed(capabilities: &Capabilities, call: &Call) -> bool {
    let caller = Caller::App {
        id: APP,
        capabilities,
    };
    authorize(caller, call).is_ok()
}

proptest! {
    /// With everything two manifests ask for, an app keeps every call
    /// either manifest alone allowed.
    #[test]
    fn a_manifest_that_asks_for_more_never_loses_a_call(
        a in capabilities(),
        b in capabilities(),
        named in name(),
        other in name(),
        size in 0u64..300,
        remote in any::<bool>(),
        write in any::<bool>(),
        own in names(),
    ) {
        let wide = both(&a, &b);
        let mut calls = fixture_calls();
        calls.extend(naming_calls(&named, &other, size));
        let mut opened = 0;
        for call in &calls {
            for narrow in [&a, &b] {
                if allowed(narrow, call) {
                    opened += 1;
                    prop_assert!(allowed(&wide, call), "{call:?} lost with {wide:?}");
                }
            }
        }
        // An app's own events need nothing, so something is always open.
        prop_assert!(opened > 0);

        // The same for the two checks an engine makes once it knows more:
        // whether the model is remote, and which schema a statement names.
        let app = |capabilities: &Capabilities| Manifest {
            id: APP.into(),
            name: "Subject".into(),
            version: "0.1.0".into(),
            icon: "sparkle".into(),
            capabilities: capabilities.clone(),
            schemas: own.iter().map(|name| Schema { name: name.clone() }).collect(),
        };
        for narrow in [&a, &b] {
            let caller = |capabilities| Caller::App { id: APP, capabilities };
            if authorize_model(caller(narrow), &named, remote).is_ok() {
                prop_assert!(authorize_model(caller(&wide), &named, remote).is_ok());
            }
            for schema in [None, Some(named.as_str()), Some(other.as_str())] {
                if let Ok(chosen) = authorize_schema(Some(&app(narrow)), schema, write) {
                    let wider = authorize_schema(Some(&app(&wide)), schema, write);
                    prop_assert_eq!(wider.ok(), Some(chosen));
                }
            }
        }
    }

    /// A model name is taken exactly when it is 1 to 128 characters and at
    /// most 200 bytes once trimmed, with no control character; what is
    /// taken reads the same again, and a refusal never quotes the name.
    #[test]
    fn a_model_name_is_taken_trimmed_once_and_for_all(
        pad_left in "[ \\t\\n\u{a0}\u{2003}]{0,3}",
        core in prop_oneof![
            "[a-zA-Z0-9._:/-]{0,140}",
            "\\PC{0,140}",
            "[a-z\u{0}-\u{1f}\u{7f}\u{85}]{1,20}",
            "[\u{4e00}-\u{4e80}]{50,90}",
            "[\u{1f600}-\u{1f640}]{40,70}",
        ],
        pad_right in "[ \\t\\n\u{a0}\u{2003}]{0,3}",
    ) {
        let given = format!("{pad_left}{core}{pad_right}");
        let trimmed = given.trim();
        let fits = !trimmed.is_empty()
            && trimmed.chars().count() <= MAX_MODEL_NAME
            && trimmed.len() <= MAX_MODEL_NAME_BYTES
            && !trimmed.chars().any(char::is_control);
        match model_name(&given) {
            Ok(name) => {
                prop_assert!(fits, "{given:?} was taken");
                prop_assert_eq!(name, trimmed);
                prop_assert_eq!(model_name(name).ok(), Some(name));
            }
            Err(error) => {
                prop_assert!(!fits, "{given:?} was refused: {}", error.message);
                prop_assert_eq!(error.code, ErrorCode::BadRequest);
                prop_assert!(error.message.len() < 80);
                if trimmed.chars().count() >= 4 {
                    prop_assert!(!error.message.contains(trimmed));
                }
            }
        }
        // The check on `sessions.create` reads the same name: with every
        // model allowed, the call is refused exactly when the name is.
        let any_model = Capabilities {
            models: Some(ModelAccess { any: true, ..ModelAccess::default() }),
            agents: Some(AgentsAccess::default()),
            ..Capabilities::default()
        };
        let create: Call = serde_json::from_value(
            json!({"method": "sessions.create", "params": {"preset": "chat", "model": given}}),
        ).unwrap();
        prop_assert_eq!(allowed(&any_model, &create), fits);
    }
}
