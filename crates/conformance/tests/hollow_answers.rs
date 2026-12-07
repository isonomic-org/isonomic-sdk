// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The conformance checks against engines that say yes and do nothing.
//! A proxy in front of the testkit keeps one call from the engine and
//! answers it as done: a blob deleted that is still there, a
//! subscription ended that goes on delivering, a connection, a provider
//! or a model removed that is still listed, sessions purged that
//! remain. Every refusal and every shape is right, so only a check that
//! looks again after the call can notice.

use std::collections::BTreeSet;
use std::sync::Arc;

use isonomic_client::{BoxedStream, Connector};
use isonomic_conformance::run_only;
use isonomic_proto::io::read_frame;
use isonomic_testkit::TestEngine;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

fn framed(body: &[u8]) -> Vec<u8> {
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(body);
    frame
}

/// Pass the client's frames to the engine, but for requests of
/// `method`: those are answered here with `result`, and never sent.
async fn requests<R, W>(
    mut from: R,
    mut to: W,
    answers: mpsc::UnboundedSender<Vec<u8>>,
    (method, result): (&'static str, Value),
) where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    while let Ok(Some(body)) = read_frame(&mut from).await {
        let message = serde_json::from_slice::<Value>(&body).unwrap_or_default();
        if message["type"] == "request" && message["method"] == method {
            let answer = json!({"type": "response", "id": message["id"], "result": result});
            if answers.send(serde_json::to_vec(&answer).unwrap()).is_err() {
                return;
            }
        } else if to.write_all(&framed(&body)).await.is_err() {
            return;
        }
    }
}

/// The testkit behind a proxy that answers `method` itself.
fn hollow(engine: &TestEngine, method: &'static str, result: Value) -> Connector {
    let inner = engine.connector();
    Arc::new(move || {
        let (inner, result) = (inner.clone(), result.clone());
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 21);
            let (from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, to_engine) = tokio::io::split(upstream);
            let (answers, mut outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
            tokio::spawn(requests(
                from_client,
                to_engine,
                answers.clone(),
                (method, result),
            ));
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_engine).await {
                    if answers.send(body).is_err() {
                        return;
                    }
                }
            });
            tokio::spawn(async move {
                while let Some(body) = outgoing.recv().await {
                    if to_client.write_all(&framed(&body)).await.is_err() {
                        return;
                    }
                }
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

/// The checks that fail when the engine only says it did `method`, but
/// for the checks of refusals: the proxy answers for everyone, so those
/// fail whatever the call does, and say nothing about its effect.
fn failing(method: &'static str, result: Value) -> BTreeSet<&'static str> {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    let runtime = runtime.worker_threads(1).enable_all().build().unwrap();
    let report = runtime.block_on(async {
        let engine = TestEngine::new();
        run_only(hollow(&engine, method, result), |_| true).await
    });
    let refusal = |name: &str| {
        name.starts_with("tokens.") || name.contains("unknown") || name.ends_with(".shell_only")
    };
    let failures = report.failures().into_iter();
    let failures = failures.filter(|(name, _)| !refusal(name));
    failures.map(|(name, _)| name).collect()
}

/// The calls answered and not done, with what each is answered: those
/// a check looks behind, or those none does yet.
fn calls(noticed: bool) -> Vec<(&'static str, Value)> {
    let done = json!({"done": {}});
    let ended = json!({"unsubscribed": {}});
    let purged = json!({"purged": {"sessions": 1, "events": 2, "blobs": 0}});
    let all = [
        ("blobs.delete", json!({"deleted": {}}), true),
        ("events.unsubscribe", ended.clone(), true),
        ("connections.remove", done.clone(), true),
        ("sessions.purge", purged, true),
        ("sessions.archive", done.clone(), true),
        ("permissions.revoke", done.clone(), true),
        ("sessions.unsubscribe", ended.clone(), false),
        ("sql.unsubscribe", ended, false),
        ("models.provider_remove", done.clone(), false),
        ("models.remove", done, false),
        ("models.cancel", json!({"cancelled": {}}), false),
    ];
    let wanted = all.into_iter().filter(|(_, _, seen)| *seen == noticed);
    wanted.map(|(method, result, _)| (method, result)).collect()
}

/// The methods no check of an effect fails on, each run on its own
/// thread.
fn unnoticed(noticed: bool) -> Vec<&'static str> {
    let runs: Vec<_> = calls(noticed)
        .into_iter()
        .map(|(method, result)| (method, std::thread::spawn(move || failing(method, result))))
        .collect();
    let mut unnoticed = Vec::new();
    for (method, run) in runs {
        if run.join().unwrap().is_empty() {
            unnoticed.push(method);
        }
    }
    unnoticed
}

#[test]
fn an_engine_that_answers_done_and_does_nothing_fails_a_check_of_the_effect() {
    assert_eq!(unnoticed(true), Vec::<&str>::new());
}

#[test]
#[ignore = "known failure conformance.defects.hollow_unchecked: tests/catalog/test-failures.md"]
fn an_engine_that_only_says_it_cancelled_unsubscribed_or_removed_fails_a_check() {
    assert_eq!(unnoticed(false), Vec::<&str>::new());
}
