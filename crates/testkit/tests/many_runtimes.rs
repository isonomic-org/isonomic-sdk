// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! One client used from many runtimes. The client's task runs on the
//! runtime it was started on; a window hands clones of it to views that
//! may run on other threads with runtimes of their own, and drops
//! futures half-way whenever a view goes away.

use std::sync::Arc;
use std::time::Duration;

use isonomic_proto::manifest::BlobAccess;
use isonomic_proto::{Capabilities, Manifest};
use isonomic_testkit::TestEngine;

const THREADS: usize = 6;
const ROUNDS: usize = 80;

fn manifest(n: usize) -> Manifest {
    Manifest {
        id: format!("com.isonomic.thread{n}"),
        name: "Thread".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            blobs: Some(BlobAccess::default()),
            ..Default::default()
        },
        schemas: Vec::new(),
    }
}

/// The client's task runs on one multi-threaded runtime. Six operating
/// system threads, each with a single-threaded runtime of its own and a
/// token of its own app, use clones of that one client at once: eighty
/// rounds each of storing a blob only that thread and round could have
/// written, reading it back and deleting it, opening an event stream,
/// hearing its own event on it and dropping it, and starting a
/// subscription that is abandoned before it is answered. Every thread
/// reads back its own bytes and hears its own event, nothing hangs, and
/// when the threads and their runtimes are gone every subscription the
/// engine opened has been closed again.
#[test]
fn clones_used_from_many_runtimes_get_their_own_answers_and_close_their_streams() {
    let home = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let engine = Arc::new(TestEngine::new());
    let client = engine.client_on(home.handle());

    let threads: Vec<_> = (0..THREADS)
        .map(|n| {
            let app = client.scoped(engine.grant(&manifest(n)));
            std::thread::spawn(move || {
                let own = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                own.block_on(async move {
                    let limit = Duration::from_secs(20);
                    for round in 0..ROUNDS {
                        let bytes = format!("thread {n} round {round}").into_bytes();
                        let work = async {
                            let blobs = app.blobs();
                            let info = blobs.put("text/plain", &bytes).await.unwrap();
                            let (_, read) = blobs.get(&info.handle).await.unwrap();
                            assert_eq!(read, bytes, "thread {n} round {round}");
                            blobs.delete(&info.handle).await.unwrap();

                            let events = app.events();
                            let mut stream = events.subscribe(&["round"]).await.unwrap();
                            let data = serde_json::json!({"thread": n, "round": round});
                            let sent = isonomic_proto::Json(data.clone());
                            events.publish("round", sent, None).await.unwrap();
                            let heard = stream.next().await.expect("the stream is open");
                            assert_eq!(heard.data.0, data, "thread {n} round {round}");
                            drop(stream);

                            // A view that goes away before its answer.
                            let abandoned = events.subscribe(&["never"]);
                            let _ = tokio::time::timeout(Duration::ZERO, abandoned).await;
                        };
                        let done = tokio::time::timeout(limit, work).await;
                        done.unwrap_or_else(|_| panic!("thread {n} round {round} hung"));
                    }
                });
            })
        })
        .collect();
    for thread in threads {
        thread.join().expect("a thread failed");
    }

    // Every runtime that opened a stream is gone. What the engine opened
    // it is asked to close, by the client's own task.
    let count = |method: &str| {
        let calls = engine.calls();
        calls.iter().filter(|call| call.method == method).count()
    };
    let settled = home.block_on(async {
        for _ in 0..200 {
            if count("events.subscribe") == count("events.unsubscribe") {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        false
    });
    let (opened, closed) = (count("events.subscribe"), count("events.unsubscribe"));
    assert!(opened >= THREADS * ROUNDS, "only {opened} subscriptions");
    assert!(settled, "{opened} opened and {closed} closed");
    drop(client);
}
