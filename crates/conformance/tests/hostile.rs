// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The hostile-traffic wire checks: the testkit passes them, and an engine
//! that mangles answers, reads frames more loosely than it should, or
//! goes silent on an answer it cannot frame, does not, so they are not
//! vacuous.

use std::collections::HashSet;
use std::sync::Arc;

use isonomic_client::{BoxedStream, Connector};
use isonomic_conformance::{run_only, CHECKS};
use isonomic_proto::io::read_frame;
use isonomic_testkit::TestEngine;
use serde_json::Value;
use tokio::io::AsyncWriteExt;

const HOSTILE: [&str; 5] = [
    "wire.large_id",
    "wire.pipelined",
    "wire.split_frame",
    "wire.deep_params",
    "wire.ambiguous_id",
];

#[tokio::test(flavor = "multi_thread")]
async fn the_testkit_passes_the_hostile_wire_checks() {
    let engine = TestEngine::new();
    let report = run_only(engine.connector(), |name| HOSTILE.contains(&name)).await;
    println!("{report}");
    report.assert_passed();
    assert_eq!(report.results.len(), HOSTILE.len());
    for name in HOSTILE {
        assert!(
            CHECKS.iter().any(|c| c.name == name),
            "{name} is not listed"
        );
    }
}

/// An engine that keeps only the low 32 bits of a response id and sends
/// every response twice: a proxy in front of the testkit.
fn mangles_answers(engine: &TestEngine) -> Connector {
    let inner = engine.connector();
    Arc::new(move || {
        let inner = inner.clone();
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 20);
            let (mut from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, mut to_engine) = tokio::io::split(upstream);
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut from_client, &mut to_engine).await;
            });
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_engine).await {
                    let mut copies = 1;
                    let mut message: Value = serde_json::from_slice(&body).unwrap();
                    if message["type"] == "response" {
                        let id = message["id"].as_u64().unwrap();
                        message["id"] = Value::from(id & 0xffff_ffff);
                        copies = 2;
                    }
                    let body = serde_json::to_vec(&message).unwrap();
                    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
                    frame.extend_from_slice(&body);
                    for _ in 0..copies {
                        if to_client.write_all(&frame).await.is_err() {
                            return;
                        }
                    }
                }
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_mangles_answers_fails_the_hostile_checks() {
    let engine = TestEngine::new();
    let report = run_only(mangles_answers(&engine), |name| {
        HOSTILE.contains(&name) || name == "wire.welcome"
    })
    .await;
    println!("{report}");
    let failed: HashSet<&str> = report.failures().into_iter().map(|(n, _)| n).collect();
    for name in ["wire.large_id", "wire.pipelined"] {
        assert!(failed.contains(name), "{name} passed:\n{report}");
    }
    assert!(!failed.contains("wire.welcome"), "{report}");
}

const ENVELOPE: [&str; 3] = ["wire.empty_frame", "wire.escaped_id", "wire.token_type"];

#[tokio::test(flavor = "multi_thread")]
async fn the_testkit_passes_the_envelope_checks() {
    let engine = TestEngine::new();
    let report = run_only(engine.connector(), |name| ENVELOPE.contains(&name)).await;
    println!("{report}");
    report.assert_passed();
    assert_eq!(report.results.len(), ENVELOPE.len());
    assert!(!engine.shutdown_requested());
}

fn framed(body: &[u8]) -> Vec<u8> {
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(body);
    frame
}

/// An engine that reads frames loosely, as a proxy in front of the
/// testkit: a token that is not text is dropped, so the request runs as
/// the shell's, and a bad frame is answered under id 1 instead of 0.
fn reads_loosely(engine: &TestEngine) -> Connector {
    let inner = engine.connector();
    Arc::new(move || {
        let inner = inner.clone();
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 20);
            let (mut from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, mut to_engine) = tokio::io::split(upstream);
            tokio::spawn(async move {
                while let Ok(Some(mut body)) = read_frame(&mut from_client).await {
                    if let Ok(Value::Object(mut message)) = serde_json::from_slice(&body) {
                        if message.get("token").is_some_and(|t| !t.is_string()) {
                            message.remove("token");
                            body = serde_json::to_vec(&message).unwrap();
                        }
                    }
                    if to_engine.write_all(&framed(&body)).await.is_err() {
                        return;
                    }
                }
            });
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_engine).await {
                    let mut message: Value = serde_json::from_slice(&body).unwrap();
                    if message["type"] == "response" && message["id"] == 0 {
                        message["id"] = Value::from(1);
                    }
                    let body = serde_json::to_vec(&message).unwrap();
                    if to_client.write_all(&framed(&body)).await.is_err() {
                        return;
                    }
                }
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_reads_frames_loosely_fails_the_envelope_checks() {
    let engine = TestEngine::new();
    let report = run_only(reads_loosely(&engine), |name| {
        ENVELOPE.contains(&name) || name == "wire.unknown_method"
    })
    .await;
    println!("{report}");
    let failed: HashSet<&str> = report.failures().into_iter().map(|(n, _)| n).collect();
    for name in ENVELOPE {
        assert!(failed.contains(name), "{name} passed:\n{report}");
    }
    assert!(!failed.contains("wire.unknown_method"), "{report}");
}

/// An engine that cannot frame the answer to a request as large as a
/// frame, and so says nothing, as a proxy in front of the testkit.
fn silent_on_large_requests(engine: &TestEngine) -> Connector {
    let inner = engine.connector();
    Arc::new(move || {
        let inner = inner.clone();
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 20);
            let (mut from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, mut to_engine) = tokio::io::split(upstream);
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_client).await {
                    let large = body.len() > isonomic_proto::MAX_FRAME_BYTES / 2;
                    if !large && to_engine.write_all(&framed(&body)).await.is_err() {
                        return;
                    }
                }
            });
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut from_engine, &mut to_client).await;
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_as_large_as_a_frame_is_answered_by_the_testkit_and_not_by_a_silent_engine() {
    let wanted = |name: &str| name == "wire.frame_sized_name" || name == "wire.unknown_method";
    let engine = TestEngine::new();
    let report = run_only(engine.connector(), wanted).await;
    println!("{report}");
    report.assert_passed();
    assert_eq!(report.results.len(), 2);

    let report = run_only(silent_on_large_requests(&engine), wanted).await;
    println!("{report}");
    let failed: HashSet<&str> = report.failures().into_iter().map(|(n, _)| n).collect();
    assert_eq!(failed, HashSet::from(["wire.frame_sized_name"]), "{report}");
}

/// An engine that reads a number too large for its field as some number
/// and runs the call: a proxy that writes a temperature the test engine
/// takes in place of the one sent.
fn runs_any_number(engine: &TestEngine) -> Connector {
    let inner = engine.connector();
    Arc::new(move || {
        let inner = inner.clone();
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 20);
            let (mut from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, mut to_engine) = tokio::io::split(upstream);
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_client).await {
                    let mut text = String::from_utf8_lossy(&body).into_owned();
                    for sent in ["1e39", "-3.5e38", "1e308"] {
                        let field = format!("\"temperature\":{sent}");
                        text = text.replace(&field, "\"temperature\":1.5");
                    }
                    if to_engine.write_all(&framed(text.as_bytes())).await.is_err() {
                        return;
                    }
                }
            });
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut from_engine, &mut to_client).await;
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_number_too_large_for_its_field_is_refused_by_the_testkit_and_run_by_a_loose_engine() {
    let wanted = |name: &str| name == "wire.float_range" || name == "wire.unknown_method";
    let engine = TestEngine::new();
    let report = run_only(engine.connector(), wanted).await;
    println!("{report}");
    report.assert_passed();
    assert_eq!(report.results.len(), 2);
    assert!(engine.models().requests().is_empty(), "a refused call ran");

    let report = run_only(runs_any_number(&engine), wanted).await;
    println!("{report}");
    let failed: HashSet<&str> = report.failures().into_iter().map(|(n, _)| n).collect();
    assert_eq!(failed, HashSet::from(["wire.float_range"]), "{report}");
}
