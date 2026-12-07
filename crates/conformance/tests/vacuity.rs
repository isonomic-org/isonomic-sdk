// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! No conformance check passes whatever the engine does. Two engines that
//! get everything wrong in one direction stand in front of the testkit:
//! one never refuses (every refusal becomes `done`), one never agrees
//! (every result becomes a refusal). Each check on a response must fail
//! against at least one of them, and a check about refusals against the
//! first; and `wire.pipelined` must fail when answers swap ids.

use std::collections::HashSet;
use std::sync::Arc;

use isonomic_client::{BoxedStream, Connector};
use isonomic_conformance::{run, run_only, CHECKS};
use isonomic_proto::io::read_frame;
use isonomic_testkit::TestEngine;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

/// The testkit behind a proxy that rewrites each response with `rewrite`.
fn rewriting(engine: &TestEngine, rewrite: fn(&mut Value)) -> Connector {
    let inner = engine.connector();
    Arc::new(move || {
        let inner = inner.clone();
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 21);
            let (mut from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, mut to_engine) = tokio::io::split(upstream);
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut from_client, &mut to_engine).await;
            });
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_engine).await {
                    let mut message: Value = serde_json::from_slice(&body).unwrap();
                    if message["type"] == "response" {
                        rewrite(&mut message);
                    }
                    let body = serde_json::to_vec(&message).unwrap();
                    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
                    frame.extend_from_slice(&body);
                    if to_client.write_all(&frame).await.is_err() {
                        return;
                    }
                }
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

/// Every refusal becomes `done`.
fn never_refuses(message: &mut Value) {
    if let Some(object) = message.as_object_mut() {
        if object.remove("error").is_some() {
            object.insert("result".into(), json!({"done": {}}));
        }
    }
}

/// Every result becomes a refusal.
fn never_agrees(message: &mut Value) {
    if let Some(object) = message.as_object_mut() {
        if object.remove("result").is_some() {
            let error = json!({"code": "internal", "message": "no"});
            object.insert("error".into(), error);
        }
    }
}

async fn passed(engine: &TestEngine, rewrite: fn(&mut Value)) -> HashSet<&'static str> {
    let report = run(rewriting(engine, rewrite)).await;
    println!("{report}\n");
    let failed: HashSet<&str> = report.failures().into_iter().map(|(n, _)| n).collect();
    let ran = report.results.iter().map(|(name, _)| *name);
    ran.filter(|name| !failed.contains(name)).collect()
}

/// The checks whose whole point is that the engine refuses something.
const REFUSALS: [&str; 20] = [
    "wire.unsupported_version",
    "wire.hello_required",
    "wire.unknown_method",
    "wire.bad_frame",
    "wire.token_type",
    "wire.float_range",
    "identity.kit_apps_refused",
    "identity.kit_export_needs_person",
    "connections.unknown_id",
    "models.remove_unknown",
    "tokens.unknown_token",
    "tokens.shell_only",
    "tokens.every_interface",
    "tokens.named_model",
    "tokens.other_scope",
    "blobs.private",
    "blobs.max_bytes",
    "subscriptions.owner_only",
    "permissions.shell_only",
    "tokens.shutdown_refused",
];

/// Each answer goes out under the id of the request before or after it:
/// every id is answered once, none with its own answer.
fn crosses_answers(message: &mut Value) {
    if let Some(id) = message["id"].as_u64().filter(|id| *id >= 100) {
        message["id"] = Value::from(id ^ 1);
    }
}

/// `wire.pipelined` is not passed by answering every id: an engine that
/// gives each of two requests the other's answer fails it, as does one
/// that refuses them all.
#[tokio::test(flavor = "multi_thread")]
async fn answers_under_each_others_ids_fail_the_pipelined_check() {
    for rewrite in [crosses_answers as fn(&mut Value), never_agrees] {
        let engine = TestEngine::new();
        let only = |name: &str| name == "wire.pipelined";
        let report = run_only(rewriting(&engine, rewrite), only).await;
        println!("{report}");
        assert_eq!(report.failures().len(), 1, "{report}");
    }
    let engine = TestEngine::new();
    let report = run_only(engine.connector(), |name| name == "wire.pipelined").await;
    report.assert_passed();
}

#[tokio::test(flavor = "multi_thread")]
async fn every_check_fails_against_an_engine_that_never_refuses_or_one_that_never_agrees() {
    let lax = passed(&TestEngine::new(), never_refuses).await;
    let dour = passed(&TestEngine::new(), never_agrees).await;
    for name in REFUSALS {
        assert!(CHECKS.iter().any(|c| c.name == name), "{name} is gone");
        assert!(!lax.contains(name), "{name} passes with nothing refused");
    }
    // The welcome is no response, so neither engine touches it.
    let both: Vec<&str> = lax.intersection(&dour).copied().collect();
    assert_eq!(both, ["wire.welcome"], "pass whatever the engine answers");
    assert!(lax.len() + dour.len() < CHECKS.len(), "{lax:?} {dour:?}");
}
