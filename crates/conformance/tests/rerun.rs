// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The checks as an engine's own test suite meets them: run again on an
//! engine that already ran them, run over
//! a connection that keeps dropping, and listed in the document an
//! engine's author reads. In memory only.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use isonomic_client::{BoxedStream, Connector};
use isonomic_conformance::{run, CHECKS};
use isonomic_proto::io::read_frame;
use isonomic_testkit::TestEngine;
use tokio::io::AsyncWriteExt;

/// The checks leave an engine as they need to find it. One test engine
/// takes every check four times in a row and passes each time: no check
/// depends on an id, a folder, a connection, a preset or a session that
/// an earlier run made, kept or removed.
#[tokio::test(flavor = "multi_thread")]
async fn the_checks_pass_again_on_an_engine_that_already_ran_them() {
    let engine = TestEngine::new();
    for round in 0..4 {
        let report = run(engine.connector()).await;
        assert!(report.passed(), "round {round}:\n{report}");
        assert_eq!(report.results.len(), CHECKS.len());
    }
}

/// The testkit behind a proxy that ends each connection after it has
/// carried `every` frames from the engine, counted over all connections.
fn dropping(engine: &TestEngine, every: usize) -> Connector {
    let inner = engine.connector();
    let carried = Arc::new(AtomicUsize::new(0));
    Arc::new(move || {
        let inner = inner.clone();
        let carried = carried.clone();
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 21);
            let (mut from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, mut to_engine) = tokio::io::split(upstream);
            let up = tokio::spawn(async move {
                let _ = tokio::io::copy(&mut from_client, &mut to_engine).await;
            });
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_engine).await {
                    if carried.fetch_add(1, Ordering::SeqCst) % every == every - 1 {
                        // Half of the frame, then nothing: a cut mid-frame.
                        let prefix = (body.len() as u32).to_be_bytes();
                        let _ = to_client.write_all(&prefix).await;
                        let _ = to_client.write_all(&body[..body.len() / 2]).await;
                        break;
                    }
                    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
                    frame.extend_from_slice(&body);
                    if to_client.write_all(&frame).await.is_err() {
                        break;
                    }
                }
                up.abort();
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

/// An engine under test can die and come back mid-run. Every connection
/// to the test engine is cut, mid-frame, after a few frames (every 3rd,
/// 17th and 150th the engine sends). The run still ends, well inside
/// the time its checks are allowed, without a panic, and reports either
/// one result for every check or that it could not connect; a run cut
/// that often does not pass. Afterwards the same engine, reached
/// without the cuts, passes every check: nothing a half-run check left
/// behind makes a later run fail.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_over_a_connection_that_keeps_dropping_ends_and_leaves_the_engine_usable() {
    let engine = TestEngine::new();
    for every in [3, 17, 150] {
        let started = Instant::now();
        let report = run(dropping(&engine, every)).await;
        let took = started.elapsed();
        println!("cut every {every}: {took:?}\n{report}\n");
        assert!(
            took < Duration::from_secs(120),
            "cut every {every}: {took:?}"
        );
        let names: Vec<&str> = report.results.iter().map(|(name, _)| *name).collect();
        let every_check: Vec<&str> = CHECKS.iter().map(|check| check.name).collect();
        assert!(names == every_check || names == ["connect"], "{names:?}");
        assert!(!report.passed(), "cut every {every}, and yet:\n{report}");
        for (name, why) in report.failures() {
            assert!(!why.is_empty() && why.len() < 2000, "{name}: {why}");
        }
    }
    let report = run(engine.connector()).await;
    assert!(report.passed(), "after the cuts:\n{report}");
}

/// `docs/conformance.md` is what an engine's author reads. Its table of
/// checks lists exactly the checks `run` takes, each once and in the
/// order they run, so no check is undocumented and none is described
/// that does not exist; and no two checks share a name.
#[test]
fn the_document_lists_exactly_the_checks_in_the_order_they_run() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/conformance.md");
    let text = std::fs::read_to_string(path).unwrap();
    let section = text.split("## The checks").nth(1).expect("the section");
    let section = section.split("\n## ").next().unwrap();
    let rows = section.lines().filter_map(|line| {
        let cell = line.strip_prefix("| `")?;
        cell.split('`').next()
    });
    let listed: Vec<&str> = rows.collect();
    let run: Vec<&str> = CHECKS.iter().map(|check| check.name).collect();
    assert_eq!(listed, run);
    let mut unique = run.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), run.len(), "two checks share a name");
}
