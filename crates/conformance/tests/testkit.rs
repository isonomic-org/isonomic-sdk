// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The testkit passes every check, and an engine that breaks the contract
//! does not: the checks are not vacuous.

use std::collections::HashSet;
use std::sync::Arc;

use isonomic_client::{BoxedStream, Connector};
use isonomic_conformance::{run, run_endpoints, run_only, CHECKS, ENDPOINT_CHECKS};
use isonomic_proto::io::read_frame;
use isonomic_proto::models::Maker;
use isonomic_testkit::{CatalogueFacts, TestEngine};
use tokio::io::AsyncWriteExt;

#[tokio::test(flavor = "multi_thread")]
async fn the_testkit_passes_every_check() {
    let engine = TestEngine::new();
    let report = run(engine.connector()).await;
    println!("{report}");
    report.assert_passed();
    assert_eq!(report.results.len(), CHECKS.len());
    assert!(!engine.shutdown_requested(), "an app shut the engine down");
}

#[test]
fn check_names_are_unique_and_namespaced() {
    let mut seen = HashSet::new();
    for check in CHECKS {
        assert!(seen.insert(check.name), "{} twice", check.name);
        assert!(check.name.contains('.'), "{} has no group", check.name);
    }
    assert_eq!(CHECKS.last().unwrap().name, "tokens.shutdown_refused");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_filter_runs_only_its_checks() {
    let engine = TestEngine::new();
    let report = run_only(engine.connector(), |name| name.starts_with("blobs.")).await;
    report.assert_passed();
    let names: Vec<&str> = report.results.iter().map(|(n, _)| *n).collect();
    assert_eq!(
        names,
        [
            "blobs.round_trip",
            "blobs.chunked",
            "blobs.private",
            "blobs.max_bytes",
            "blobs.wrong_offset",
            "blobs.resume",
            "blobs.incomplete"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_catalogue_check_passes_with_a_model_the_gate_refuses() {
    let engine = TestEngine::new();
    engine
        .models()
        .refuse("chat-small", 24 << 30, 16 << 30, "not enough memory");
    let report = run_only(engine.connector(), |name| name == "models.catalogue_local").await;
    report.assert_passed();
    assert_eq!(report.results.len(), 1);
}

/// An engine that ignores tokens: a proxy in front of the testkit that
/// strips the token from every request, so each app call runs as the shell.
fn ignores_tokens(engine: &TestEngine) -> Connector {
    let inner = engine.connector();
    Arc::new(move || {
        let inner = inner.clone();
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 20);
            let (mut from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, mut to_engine) = tokio::io::split(upstream);
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut from_engine, &mut to_client).await;
            });
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_client).await {
                    let body = match serde_json::from_slice::<serde_json::Value>(&body) {
                        Ok(mut message) => {
                            if let Some(map) = message.as_object_mut() {
                                map.remove("token");
                            }
                            serde_json::to_vec(&message).unwrap()
                        }
                        Err(_) => body,
                    };
                    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
                    frame.extend_from_slice(&body);
                    if to_engine.write_all(&frame).await.is_err() {
                        return;
                    }
                }
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_ignores_tokens_fails() {
    let engine = TestEngine::new();
    let report = run(ignores_tokens(&engine)).await;
    println!("{report}");
    let failed: HashSet<&str> = report.failures().into_iter().map(|(n, _)| n).collect();
    for name in [
        "tokens.unknown_token",
        "tokens.shell_only",
        "tokens.every_interface",
        "tokens.named_model",
        "tokens.other_scope",
        "blobs.private",
        "blobs.max_bytes",
        "events.scoped",
        "sql.schemas",
        "agents.isolated",
        "agents.purge_shell_only",
        "agents.rename_archive",
        "agents.fork",
        "agents.presets_put",
        "models.embed",
        "permissions.shell_only",
        "permissions.scoped",
        "permissions.request_needs_person",
        "memory.scoped",
        "memory.needs_person",
        "skills.shell_only",
        "skills.approve_needs_person",
        "skills.scoped",
        "skills.round_trip",
        "files.scoped",
        "tokens.shutdown_refused",
    ] {
        assert!(failed.contains(name), "{name} passed:\n{report}");
    }
    for name in [
        "wire.welcome",
        "wire.unknown_method",
        "wire.oversize_reply",
        "wire.in_flight",
        "blobs.round_trip",
        "blobs.resume",
        "memory.round_trip",
        "memory.subscribe",
        "memory.never_store",
    ] {
        assert!(!failed.contains(name), "{name} failed:\n{report}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_testkit_passes_the_endpoint_checks() {
    let engine = TestEngine::new();
    let report = run_endpoints(engine.connector(), engine.app_connector()).await;
    println!("{report}");
    report.assert_passed();
    assert_eq!(report.results.len(), CHECKS.len() + ENDPOINT_CHECKS.len());
}

/// An engine that takes a call without a token as the shell's wherever it
/// arrives: both endpoints are the window's.
#[tokio::test(flavor = "multi_thread")]
async fn an_engine_whose_endpoints_both_speak_for_the_shell_fails() {
    let engine = TestEngine::new();
    let report = run_endpoints(engine.connector(), engine.connector()).await;
    let failed: HashSet<&str> = report.failures().into_iter().map(|(n, _)| n).collect();
    assert!(failed.contains("endpoints.tokenless_refused"), "{report}");
    assert!(!failed.contains("endpoints.token_carried"), "{report}");
    assert_eq!(failed.len(), 1, "{report}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_testkit_passes_the_remote_group_with_and_without_a_role() {
    use isonomic_conformance::run_remote;
    use isonomic_proto::remote::Role;
    use isonomic_testkit::RemotePeer;
    for roles in [vec![], vec![Role::Control]] {
        let engine = TestEngine::new();
        let peer = RemotePeer {
            device: "laptop-91c7".into(),
            roles: roles.clone(),
            app: Some("com.isonomic.chat".into()),
        };
        let report = run_remote(engine.remote_connector(peer), &roles).await;
        println!("{report}");
        report.assert_passed();
        assert!(
            !engine.shutdown_requested(),
            "a device shut the engine down"
        );
    }
}

/// An engine that serves a device as the shell fails the remote group.
#[tokio::test(flavor = "multi_thread")]
async fn the_remote_group_catches_a_device_served_as_the_shell() {
    use isonomic_conformance::run_remote;
    let engine = TestEngine::new();
    let report = run_remote(engine.connector(), &[]).await;
    assert!(!report.passed(), "{report}");
    let failed: Vec<&str> = report.failures().iter().map(|(n, _)| *n).collect();
    assert!(failed.contains(&"remote.allow_list"), "{failed:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_catalogue_check_asks_for_every_maker_named() {
    let only = |name: &str| name == "models.catalogue_local";
    let engine = TestEngine::new();
    let facts = CatalogueFacts {
        maker: Some("test-lab".into()),
        ..Default::default()
    };
    engine.models().catalogue_facts("chat-small", facts);
    let report = run_only(engine.connector(), only).await;
    assert!(!report.passed(), "a maker models.maker does not know");
    engine
        .models()
        .add_maker(Maker::new("test-lab", "Test Lab"));
    run_only(engine.connector(), only).await.assert_passed();
}
