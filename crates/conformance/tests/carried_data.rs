// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The conformance checks against engines that damage what they carry.
//! A proxy in front of the testkit obeys every rule of tokens and
//! refusals and gets the data wrong: a byte of a blob, the payload or
//! the topic of an event, an event sent twice or not at all, the
//! person's ID, the number of a session event, the rows of a query. An app built on such an
//! engine loses data without one refusal, so the checks must notice
//! each: a defect none fails on is data the checks never look at.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use isonomic_client::{BoxedStream, Connector};
use isonomic_conformance::run_only;
use isonomic_proto::io::read_frame;
use isonomic_testkit::TestEngine;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

/// Changes one message from the engine and says how often it is sent
/// on: not at all, once, or twice.
type Damage = Arc<dyn Fn(&mut Value) -> usize + Send + Sync>;

async fn pump<R, W>(mut from: R, mut to: W, damage: Option<Damage>)
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    while let Ok(Some(body)) = read_frame(&mut from).await {
        // What is not JSON, and what the defect leaves alone, goes on
        // byte for byte.
        let (body, copies) = match (&damage, serde_json::from_slice::<Value>(&body)) {
            (Some(damage), Ok(message)) => {
                let mut changed = message.clone();
                let copies = damage(&mut changed);
                match changed == message {
                    true => (body, copies),
                    false => (serde_json::to_vec(&changed).unwrap(), copies),
                }
            }
            _ => (body, 1),
        };
        let mut frame = (body.len() as u32).to_be_bytes().to_vec();
        frame.extend_from_slice(&body);
        for _ in 0..copies {
            if to.write_all(&frame).await.is_err() {
                return;
            }
        }
    }
}

/// The testkit behind a proxy that damages what the engine sends.
fn damaging(engine: &TestEngine, damage: Damage) -> Connector {
    let inner = engine.connector();
    Arc::new(move || {
        let (inner, damage) = (inner.clone(), damage.clone());
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 21);
            let (from_client, to_client) = tokio::io::split(proxy);
            let (from_engine, to_engine) = tokio::io::split(upstream);
            tokio::spawn(pump(from_client, to_engine, None));
            tokio::spawn(pump(from_engine, to_client, Some(damage)));
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

/// The checks that fail against the testkit with this damage.
fn failing(damage: Damage) -> BTreeSet<&'static str> {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    let runtime = runtime.worker_threads(1).enable_all().build().unwrap();
    let report = runtime.block_on(async {
        let engine = TestEngine::new();
        run_only(damaging(&engine, damage), |_| true).await
    });
    let failures = report.failures();
    failures.into_iter().map(|(name, _)| name).collect()
}

fn is_event(message: &Value, kind: &str) -> bool {
    message["type"] == "event" && message["event"] == kind
}

/// Each defect by name, with the interfaces whose checks may fail on it.
fn defects() -> Vec<(&'static str, &'static [&'static str], Damage)> {
    let counted = || Arc::new(AtomicU64::new(0));
    let (ids, dropped) = (counted(), counted());
    vec![
        (
            "one character of a blob's bytes is another",
            &["blobs."],
            Arc::new(|message: &mut Value| {
                if let Some(data) = message["result"]["blob_data"]["data"].as_str() {
                    let swapped = match data.chars().next() {
                        Some('A') => Some('B'),
                        Some(_) => Some('A'),
                        None => None,
                    };
                    if let Some(first) = swapped {
                        let rest: String = data.chars().skip(1).collect();
                        message["result"]["blob_data"]["data"] = json!(format!("{first}{rest}"));
                    }
                }
                1
            }),
        ),
        (
            "a blob is reported one byte longer than it is",
            &["blobs."],
            Arc::new(|message: &mut Value| {
                for info in ["/result/blob", "/result/blob_data/info"] {
                    if let Some(size) = message.pointer_mut(&format!("{info}/size")) {
                        *size = json!(size.as_u64().unwrap_or(0) + 1);
                    }
                }
                1
            }),
        ),
        (
            "an app event arrives without its payload",
            &["events."],
            Arc::new(|message: &mut Value| {
                if is_event(message, "app_event") {
                    message["data"]["data"] = Value::Null;
                }
                1
            }),
        ),
        (
            "an app event arrives under another topic",
            &["events."],
            Arc::new(|message: &mut Value| {
                if is_event(message, "app_event") {
                    message["data"]["topic"] = json!("conformance.other");
                }
                1
            }),
        ),
        (
            "an app event arrives without its sender",
            &["events."],
            Arc::new(|message: &mut Value| {
                if is_event(message, "app_event") {
                    if let Some(event) = message["data"].as_object_mut() {
                        event.remove("sender");
                    }
                }
                1
            }),
        ),
        (
            "every app event arrives twice",
            &["events."],
            Arc::new(|message: &mut Value| 1 + is_event(message, "app_event") as usize),
        ),
        (
            "every second app event is lost",
            &["events."],
            Arc::new(
                move |message: &mut Value| match is_event(message, "app_event") {
                    true => (dropped.fetch_add(1, Ordering::SeqCst) % 2 == 0) as usize,
                    false => 1,
                },
            ),
        ),
        (
            "the person's id differs from one answer to the next",
            &["identity."],
            Arc::new(move |message: &mut Value| {
                if let Some(id) = message["result"]["identity"]["id"].as_str() {
                    let n = ids.fetch_add(1, Ordering::SeqCst);
                    message["result"]["identity"]["id"] = json!(format!("{id}-{n}"));
                }
                1
            }),
        ),
        (
            "the id is reported as made by every call",
            &["identity."],
            Arc::new(|message: &mut Value| {
                if message["result"]["identity"]["created"] == false {
                    message["result"]["identity"]["created"] = json!(true);
                }
                1
            }),
        ),
        (
            "a session event is numbered one too high",
            &["agents."],
            Arc::new(|message: &mut Value| {
                if is_event(message, "session_event") {
                    if let Some(seq) = message["data"]["seq"].as_u64() {
                        message["data"]["seq"] = json!(seq + 1);
                    }
                }
                1
            }),
        ),
        (
            "a query answers its rows in reverse with one more",
            &["sql."],
            Arc::new(|message: &mut Value| {
                let rows = message.pointer_mut("/result/rows/rows");
                if let Some(rows) = rows.and_then(Value::as_array_mut) {
                    rows.reverse();
                    let extra = rows.first().cloned().unwrap_or(json!([]));
                    rows.push(extra);
                }
                1
            }),
        ),
        (
            "a statement reports one more row than it changed",
            &["sql."],
            Arc::new(|message: &mut Value| {
                if let Some(rows) = message.pointer_mut("/result/executed/rows_affected") {
                    *rows = json!(rows.as_u64().unwrap_or(0) + 1);
                }
                1
            }),
        ),
    ]
}

/// The failing checks under each defect of these interfaces, each run on
/// its own thread.
fn outcomes(
    sql: bool,
) -> Vec<(
    &'static str,
    &'static [&'static str],
    BTreeSet<&'static str>,
)> {
    let wanted = defects().into_iter();
    let wanted = wanted.filter(|(_, interfaces, _)| (*interfaces == ["sql."]) == sql);
    let runs: Vec<_> = wanted
        .map(|(name, interfaces, damage)| {
            let run = std::thread::spawn(move || failing(damage));
            (name, interfaces, run)
        })
        .collect();
    let joined = runs.into_iter();
    let joined = joined.map(|(name, interfaces, run)| (name, interfaces, run.join().unwrap()));
    joined.collect()
}

/// Every defect fails a check, and only checks of its own interface.
fn each_is_noticed(sql: bool) {
    let mut unnoticed = Vec::new();
    for (name, interfaces, failed) in outcomes(sql) {
        if failed.is_empty() {
            unnoticed.push(name);
        }
        // Data damaged on one interface fails that interface's checks
        // (or the one check of subscriptions, which listens for events),
        // and leaves the others passing.
        for check in &failed {
            let own = interfaces.iter().any(|prefix| check.starts_with(prefix));
            let listens = *check == "subscriptions.owner_only" && interfaces == ["events."];
            assert!(
                own || listens,
                "{name}: {check} failed, outside {interfaces:?}"
            );
        }
    }
    assert!(unnoticed.is_empty(), "no check fails when {unnoticed:#?}");
}

#[test]
fn an_engine_that_damages_what_it_carries_fails_a_check_of_that_interface() {
    // The proxy alone changes nothing: every check passes through it.
    let untouched = failing(Arc::new(|_| 1));
    assert!(untouched.is_empty(), "{untouched:?}");
    each_is_noticed(false);
}

#[test]
#[ignore = "known failure conformance.defects.sql_data_unchecked: tests/catalog/test-failures.md"]
fn an_engine_that_damages_the_rows_it_answers_fails_a_sql_check() {
    each_is_noticed(true);
}
