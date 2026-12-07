// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Many callers at once on one engine: batches that must stay whole,
//! capabilities withdrawn while calls are in flight, model streams that
//! must not cross, and logs too large to answer in one frame.

use std::collections::HashMap;
use std::time::Duration;

use isonomic_client::ClientError;
use isonomic_proto::manifest::{BlobAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::sql::Statement;
use isonomic_proto::{
    Capabilities, ErrorCode, Manifest, Message, SqlValue, StopReason, StreamRequest,
    MAX_FRAME_BYTES,
};
use isonomic_testkit::TestEngine;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);

fn manifest(name: &str, capabilities: Capabilities) -> Manifest {
    Manifest {
        id: format!("com.isonomic.{name}"),
        name: name.into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities,
        schemas: vec![Schema {
            name: name.replace('-', "_"),
        }],
    }
}

fn everything() -> Capabilities {
    Capabilities {
        sql: Some(SqlAccess::default()),
        models: Some(ModelAccess {
            any: true,
            ..ModelAccess::default()
        }),
        blobs: Some(BlobAccess::default()),
        ..Capabilities::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_batches_are_each_whole_or_absent_and_never_interleaved() {
    const WRITERS: i64 = 8;
    const BATCHES: i64 = 40;
    const SIZE: i64 = 5;
    let engine = TestEngine::new();
    engine
        .sql()
        .fail("insert into broken values ($1, $2)", "no such table");
    let token = engine.grant(&manifest("batches", everything()));
    let mut writers = Vec::new();
    for writer in 0..WRITERS {
        // Half share a window's connection, half have their own.
        let app = engine.client().scoped(token.clone());
        writers.push(tokio::spawn(async move {
            let mut failed = Vec::new();
            for batch in 0..BATCHES {
                let breaks = (writer + batch) % 3 == 0;
                let statements = (0..SIZE)
                    .map(|n| Statement {
                        sql: match breaks && n == SIZE - 1 {
                            true => "insert into broken values ($1, $2)".into(),
                            false => "insert into t values ($1, $2)".into(),
                        },
                        params: vec![SqlValue::Int(writer * 1000 + batch), SqlValue::Int(n)],
                    })
                    .collect();
                match app.sql().batch(statements).await {
                    Ok(affected) => assert_eq!(affected.len(), SIZE as usize),
                    Err(ClientError::Engine(error)) => {
                        assert!(breaks && error.code == ErrorCode::SqlError, "{error:?}");
                        failed.push(writer * 1000 + batch);
                    }
                    Err(other) => panic!("{other:?}"),
                }
            }
            failed
        }));
    }
    let mut failed = Vec::new();
    for writer in writers {
        failed.extend(timeout(LIMIT, writer).await.unwrap().unwrap());
    }
    let ran = engine.sql().statements();
    let tag = |params: &[SqlValue]| match params {
        [SqlValue::Int(batch), SqlValue::Int(n)] => (*batch, *n),
        other => panic!("{other:?}"),
    };
    // Every batch that ran is five statements side by side, in order.
    assert_eq!(ran.len() % SIZE as usize, 0);
    for whole in ran.chunks(SIZE as usize) {
        let (batch, _) = tag(&whole[0].params);
        for (n, statement) in whole.iter().enumerate() {
            assert_eq!(tag(&statement.params), (batch, n as i64));
            assert_eq!(statement.app.as_deref(), Some("com.isonomic.batches"));
        }
        assert!(!failed.contains(&batch), "a failed batch left statements");
    }
    let all = (WRITERS * BATCHES) as usize;
    assert_eq!(ran.len() / SIZE as usize + failed.len(), all);
    assert!(!failed.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn capabilities_withdrawn_mid_flight_hold_for_every_token_at_once() {
    let engine = TestEngine::new();
    let wide = manifest("narrowed", everything());
    let narrow = manifest("narrowed", Capabilities::default());
    for round in 0..20 {
        // Tokens from three earlier approvals of the wide manifest.
        let tokens = [
            engine.grant(&wide),
            engine.grant(&wide),
            engine.grant(&wide),
        ];
        let mut callers = Vec::new();
        for token in &tokens {
            let app = engine.client().scoped(token.clone());
            callers.push(tokio::spawn(async move {
                // Allowed calls, then refused ones: never allowed again
                // once one was refused.
                let mut refused = false;
                for n in 0..60 {
                    let done = match n % 2 {
                        0 => app.sql().execute("select 1", vec![]).await.map(|_| ()),
                        _ => app.blobs().put("x", b"y").await.map(|_| ()),
                    };
                    match done {
                        Ok(()) => assert!(!refused, "allowed after a refusal"),
                        Err(ClientError::Engine(e)) => {
                            assert_eq!(e.code, ErrorCode::CapabilityDenied);
                            refused = true;
                        }
                        Err(other) => panic!("{other:?}"),
                    }
                }
            }));
        }
        tokio::task::yield_now().await;
        let newest = engine.grant(&narrow);
        // From here on no token of the app reaches sql or blobs.
        for token in tokens.iter().chain([&newest]) {
            let app = engine.client().scoped(token.clone());
            let denied = app.sql().query("select 1", vec![]).await;
            match denied {
                Err(ClientError::Engine(e)) if e.code == ErrorCode::CapabilityDenied => {}
                other => panic!("round {round}: {other:?}"),
            }
        }
        for caller in callers {
            timeout(LIMIT, caller).await.unwrap().unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_model_streams_at_once_each_carry_their_own_answer() {
    const STREAMS: usize = 60;
    let engine = TestEngine::new();
    let token = engine.grant(&manifest("streams", everything()));
    let windows = [engine.client(), engine.client(), engine.client()];
    let mut asking = Vec::new();
    for n in 0..STREAMS {
        let app = windows[n % windows.len()].scoped(token.clone());
        asking.push(tokio::spawn(async move {
            let request = StreamRequest {
                messages: vec![Message::user(format!("question number {n} of many"))],
                ..Default::default()
            };
            let mut stream = app.models().stream(request).await.unwrap();
            let (mut text, mut stops) = (String::new(), Vec::new());
            // Every third caller walks away after the first chunk.
            let leaves = n % 3 == 0;
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.unwrap();
                text.push_str(&chunk.text);
                stops.extend(chunk.stop);
                if leaves {
                    return (n, None);
                }
            }
            assert_eq!(stops, [StopReason::End], "stream {n}");
            (n, Some(text))
        }));
    }
    let mut answers = HashMap::new();
    for asked in asking {
        let (n, text) = timeout(LIMIT, asked).await.unwrap().unwrap();
        answers.insert(n, text);
    }
    assert_eq!(answers.len(), STREAMS);
    for (n, text) in answers {
        if let Some(text) = text {
            assert_eq!(text, format!("You said: question number {n} of many"));
        }
    }
    // A stream a caller left is cancelled at most once: one that had
    // already ended has nothing to cancel.
    let left = (0..STREAMS).filter(|n| n % 3 == 0).count() as u32;
    assert!(engine.models().cancels() <= left);
    // The engine still answers on every window.
    for window in &windows {
        timeout(LIMIT, window.status()).await.unwrap().unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_too_large_for_a_frame_are_refused_and_a_smaller_ask_is_answered() {
    let engine = TestEngine::new();
    let line = "x".repeat(1024);
    let lines: Vec<&str> = std::iter::repeat_n(line.as_str(), 2 * MAX_FRAME_BYTES / 1024).collect();
    engine.set_logs("postgres", &lines);
    let shell = engine.client();
    let all = timeout(LIMIT, shell.logs("postgres", Some(u32::MAX))).await;
    match all.expect("the answer never came") {
        Err(ClientError::Engine(error)) => assert_eq!(error.code, ErrorCode::TooLarge),
        other => panic!("{:?}", other.map(|lines| lines.len())),
    }
    // The connection is the same one, and what fits is answered.
    assert!(shell.live().borrow().connected);
    let some = timeout(LIMIT, shell.logs("postgres", Some(100)))
        .await
        .unwrap();
    assert_eq!(some.unwrap().len(), 100);
    let none = timeout(LIMIT, shell.logs("postgres", Some(0)))
        .await
        .unwrap();
    assert_eq!(none.unwrap().len(), 0);
}
