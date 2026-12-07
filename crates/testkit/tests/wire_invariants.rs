// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Invariants of the test engine over every frozen request shape, and
//! under concurrent and interrupted use: what the engine guarantees for
//! any request, not one interface's behaviour.

use std::path::PathBuf;
use std::time::Duration;

use isonomic_client::{BoxedStream, ClientError};
use isonomic_proto::io::{read_message, write_message};
use isonomic_proto::{
    Call, Capabilities, ClientMessage, ErrorCode, Manifest, Outcome, ServerMessage, Token,
    PROTOCOL_VERSION,
};
use isonomic_testkit::TestEngine;

const LIMIT: Duration = Duration::from_secs(5);

/// Every request line of the frozen fixtures, decoded.
fn fixture_requests() -> Vec<ClientMessage> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../proto/fixtures")
        .join(format!("v{PROTOCOL_VERSION}"));
    let mut requests = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        for line in text.lines() {
            if let Ok(message @ ClientMessage::Request { .. }) = serde_json::from_str(line) {
                requests.push(message);
            }
        }
    }
    assert!(
        requests.len() > 50,
        "only {} fixture requests",
        requests.len()
    );
    requests
}

fn with(message: ClientMessage, new_id: u64, new_token: Option<Token>) -> ClientMessage {
    match message {
        ClientMessage::Request { call, .. } => ClientMessage::Request {
            id: new_id,
            token: new_token,
            call,
        },
        hello => hello,
    }
}

async fn raw(engine: &TestEngine) -> BoxedStream {
    (engine.connector())().await.unwrap()
}

/// The next response, skipping events.
async fn response(stream: &mut BoxedStream) -> (u64, Outcome) {
    loop {
        let message = tokio::time::timeout(LIMIT, read_message(stream))
            .await
            .expect("no answer within the limit")
            .unwrap()
            .expect("the engine closed the connection");
        if let ServerMessage::Response { id, outcome } = message {
            return (id, outcome);
        }
    }
}

fn error_code(outcome: &Outcome) -> Option<ErrorCode> {
    match outcome {
        Outcome::Error(error) => Some(error.code),
        Outcome::Result(_) => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_request_shape_before_hello_is_refused_with_its_id() {
    let engine = TestEngine::new();
    let mut stream = raw(&engine).await;
    for (n, request) in fixture_requests().into_iter().enumerate() {
        let id = 1_000 + n as u64;
        write_message(&mut stream, &with(request, id, None))
            .await
            .unwrap();
        let (got, outcome) = response(&mut stream).await;
        assert_eq!(got, id);
        assert_eq!(error_code(&outcome), Some(ErrorCode::HelloRequired));
    }
    assert!(engine.calls().is_empty(), "a request ran before hello");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_request_shape_with_a_token_never_issued_is_refused_and_not_run() {
    let engine = TestEngine::new();
    let mut stream = raw(&engine).await;
    let hello = ClientMessage::Hello {
        versions: vec![PROTOCOL_VERSION],
        client: "invariants".into(),
    };
    write_message(&mut stream, &hello).await.unwrap();
    let welcome = read_message::<_, ServerMessage>(&mut stream).await.unwrap();
    assert!(matches!(welcome, Some(ServerMessage::Welcome { .. })));
    let forged = Token::new("tok-com.isonomic.forged-1");
    for (n, request) in fixture_requests().into_iter().enumerate() {
        let id = 5_000 + n as u64;
        let message = with(request, id, Some(forged.clone()));
        write_message(&mut stream, &message).await.unwrap();
        let (got, outcome) = response(&mut stream).await;
        assert_eq!(got, id);
        assert_eq!(
            error_code(&outcome),
            Some(ErrorCode::UnknownToken),
            "{message:?}"
        );
    }
    assert!(
        engine.calls().is_empty(),
        "a forged token's call was recorded"
    );
}

fn manifest(n: usize) -> Manifest {
    Manifest {
        id: format!("com.isonomic.concurrent-{n}"),
        name: format!("Concurrent {n}"),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities::default(),
        schemas: vec![],
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_apps_on_one_connection_are_each_recorded_as_themselves() {
    const APPS: usize = 8;
    const CALLS: usize = 25;
    let engine = TestEngine::new();
    let shell = engine.client();
    let mut tasks = Vec::new();
    for n in 0..APPS {
        let app = shell.scoped(shell.grant(manifest(n)).await.unwrap());
        for _ in 0..CALLS {
            let app = app.clone();
            // Allowed or refused, each call is answered and recorded.
            tasks.push(tokio::spawn(
                async move { app.call(Call::SystemStatus).await },
            ));
        }
    }
    for task in tasks {
        match tokio::time::timeout(LIMIT, task).await.unwrap().unwrap() {
            Ok(_) | Err(ClientError::Engine(_)) => {}
            Err(other) => panic!("{other:?}"),
        }
    }
    let calls = engine.calls();
    for n in 0..APPS {
        let id = format!("com.isonomic.concurrent-{n}");
        let made = calls
            .iter()
            .filter(|c| c.app.as_deref() == Some(id.as_str()) && c.method == "system.status")
            .count();
        assert_eq!(made, CALLS, "{id}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_call_hangs_while_the_engine_flaps() {
    let engine = TestEngine::new();
    let client = engine.client();
    let mut live = client.live();
    tokio::time::timeout(LIMIT, live.wait_for(|l| l.connected))
        .await
        .unwrap()
        .unwrap();
    drop(live);
    let mut tasks = Vec::new();
    for _ in 0..50 {
        let client = client.clone();
        tasks.push(tokio::spawn(async move { client.status().await }));
    }
    for round in 0..10 {
        if round % 2 == 0 {
            engine.go_offline();
        } else {
            engine.go_online();
        }
        tokio::task::yield_now().await;
    }
    engine.go_online();
    for task in tasks {
        match tokio::time::timeout(LIMIT, task).await.unwrap().unwrap() {
            Ok(_) | Err(ClientError::Disconnected) => {}
            Err(other) => panic!("{other:?}"),
        }
    }
    let mut live = client.live();
    tokio::time::timeout(LIMIT, live.wait_for(|l| l.connected))
        .await
        .unwrap()
        .unwrap();
    drop(live);
    client.status().await.unwrap();
}
