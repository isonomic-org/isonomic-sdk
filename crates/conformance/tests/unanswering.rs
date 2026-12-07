// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The conformance checks against engines that stop answering. One
//! welcomes every connection and then says nothing; one answers the
//! first calls and then goes quiet; one welcomes and hangs up. A run
//! must end, with a result for every check (or the one failure to
//! connect), each within its limit, and no check may pass on silence. The clock is stopped, so the minutes
//! such a run waits cost nothing here.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use isonomic_client::{BoxedStream, Connector};
use isonomic_conformance::{run, CHECKS, CHECK_LIMIT};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::{ServerMessage, PROTOCOL_VERSION};
use isonomic_testkit::TestEngine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;

/// An engine that welcomes, then reads on and never answers, or hangs
/// up at once.
fn welcoming_only(hang_up: bool) -> Connector {
    Arc::new(move || {
        Box::pin(async move {
            let (client, mut served) = tokio::io::duplex(1 << 16);
            tokio::spawn(async move {
                let _hello = read_frame(&mut served).await;
                let welcome = ServerMessage::Welcome {
                    version: PROTOCOL_VERSION,
                    engine: "silent".into(),
                    schema: None,
                };
                if write_message(&mut served, &welcome).await.is_err() || hang_up {
                    return;
                }
                while let Ok(Some(_)) = read_frame(&mut served).await {}
            });
            Ok(Box::new(client) as BoxedStream)
        })
    })
}

/// The testkit, until `frames` frames have come from it over all
/// connections; from then on nothing more is sent, on any connection.
fn going_quiet(engine: &TestEngine, frames: usize) -> Connector {
    let inner = engine.connector();
    let sent = Arc::new(AtomicUsize::new(0));
    Arc::new(move || {
        let (inner, sent) = (inner.clone(), sent.clone());
        Box::pin(async move {
            let upstream = inner().await?;
            let (client, proxy) = tokio::io::duplex(1 << 21);
            let (mut from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, mut to_engine) = tokio::io::split(upstream);
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 1 << 16];
                while let Ok(read @ 1..) = from_client.read(&mut buffer).await {
                    if to_engine.write_all(&buffer[..read]).await.is_err() {
                        return;
                    }
                }
            });
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_engine).await {
                    if sent.fetch_add(1, Ordering::SeqCst) >= frames {
                        // Read on, so the engine is never held up; send
                        // nothing.
                        continue;
                    }
                    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
                    frame.extend_from_slice(&body);
                    if to_client.write_all(&frame).await.is_err() {
                        return;
                    }
                }
            });
            Ok(Box::new(client) as BoxedStream)
        })
    })
}

/// Run every check; the names of those that passed.
async fn passing(connector: Connector) -> Vec<&'static str> {
    let started = Instant::now();
    let report = run(connector).await;
    let took = started.elapsed();
    let names: Vec<&str> = report.results.iter().map(|(name, _)| *name).collect();
    let wanted: Vec<&str> = CHECKS.iter().map(|check| check.name).collect();
    // An engine that cannot be reached at all is one failure, `connect`.
    if names == ["connect"] {
        assert!(!report.passed() && took <= CHECK_LIMIT * 2, "{took:?}");
        return Vec::new();
    }
    assert_eq!(names, wanted, "a result for every check, in order");
    // Each check within its limit, and a little for the run itself.
    let allowed = CHECK_LIMIT * (CHECKS.len() as u32 + 1);
    assert!(took <= allowed, "the run took {took:?}");
    let passed = report.results.iter().filter(|(_, outcome)| outcome.is_ok());
    passed.map(|(name, _)| *name).collect()
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_welcomes_and_then_says_nothing_passes_no_check_but_the_welcome() {
    for hang_up in [false, true] {
        let passed = passing(welcoming_only(hang_up)).await;
        let beyond: Vec<_> = passed
            .iter()
            .filter(|name| **name != "wire.welcome")
            .collect();
        assert!(beyond.is_empty(), "hang up {hang_up}: {beyond:?} passed");
    }
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_goes_quiet_part_way_fails_every_check_after_that() {
    let whole = passing(TestEngine::new().connector()).await;
    assert_eq!(whole.len(), CHECKS.len(), "the testkit passes them all");
    for frames in [3, 40, 150, 400] {
        let engine = TestEngine::new();
        let passed = passing(going_quiet(&engine, frames)).await;
        // What passed is a run of the first checks: once the engine is
        // quiet, nothing passes any more.
        let first: Vec<&str> = CHECKS.iter().map(|c| c.name).take(passed.len()).collect();
        let welcome_only = passed.iter().all(|name| *name == "wire.welcome");
        assert!(
            passed == first || welcome_only,
            "after {frames} frames these passed: {passed:?}"
        );
        assert!(passed.len() < CHECKS.len(), "after {frames} frames");
    }
}
