// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Connectors that break in the caller's own code. A connector is a
//! closure the window supplies; one that panics, or whose future is
//! dropped half way, must not leave a caller waiting for an answer that
//! can no longer come, nor a view that says connected. In memory only.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    ClientMessage, Outcome, Reply, ServerMessage, ServiceState, SystemStatus, PROTOCOL_VERSION,
};
use tokio::io::DuplexStream;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);

fn empty_status() -> SystemStatus {
    SystemStatus {
        aggregate: ServiceState::Healthy,
        services: Vec::new(),
        cold_start_ms: None,
    }
}

/// An engine that answers every call with the status.
async fn engine(mut stream: DuplexStream) {
    let _hello = read_frame(&mut stream).await;
    let welcome = ServerMessage::Welcome {
        version: PROTOCOL_VERSION,
        engine: "scripted".into(),
        schema: None,
    };
    if write_message(&mut stream, &welcome).await.is_err() {
        return;
    }
    while let Ok(Some(body)) = read_frame(&mut stream).await {
        let FromClient::Message(ClientMessage::Request { id, call, .. }) = decode_client(&body)
        else {
            continue;
        };
        let reply = match call {
            isonomic_proto::Call::SystemSubscribe => Reply::Subscribed {
                subscription: 1,
                snapshot: empty_status(),
            },
            _ => Reply::Status(empty_status()),
        };
        let response = ServerMessage::Response {
            id,
            outcome: Outcome::Result(reply),
        };
        if write_message(&mut stream, &response).await.is_err() {
            return;
        }
    }
}

fn served() -> BoxedStream {
    let (client, served) = tokio::io::duplex(1 << 16);
    tokio::spawn(engine(served));
    Box::new(client)
}

fn options() -> Options {
    let mut options = Options::new("broken-connector-test");
    options.reconnect_min = Duration::from_millis(5);
    options.reconnect_max = Duration::from_millis(20);
    options
}

/// Every call made on `client` now ends, within the limit.
async fn calls_end(client: &Client, count: usize) -> Vec<Result<SystemStatus, ClientError>> {
    let mut calls = Vec::new();
    for _ in 0..count {
        let client = client.clone();
        calls.push(tokio::spawn(async move { client.status().await }));
    }
    let mut answers = Vec::new();
    for call in calls {
        let answer = timeout(LIMIT, call).await;
        answers.push(answer.expect("a call was left waiting").unwrap());
    }
    answers
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connector_that_panics_leaves_no_call_waiting_and_no_view_connected() {
    // It panics when called, or inside its future, at the first attempt
    // or after a connection that worked was lost.
    for (inside, after) in [(false, 0), (true, 0), (false, 1), (true, 1)] {
        let attempts = Arc::new(AtomicUsize::new(0));
        let counted = attempts.clone();
        let (cut, lost) = tokio::sync::watch::channel(false);
        let connector: Connector = Arc::new(move || {
            let attempt = counted.fetch_add(1, Ordering::SeqCst);
            if attempt >= after && !inside {
                panic!("the connector broke");
            }
            let mut lost = lost.clone();
            Box::pin(async move {
                if attempt >= after {
                    panic!("the connector's future broke");
                }
                let (client, served) = tokio::io::duplex(1 << 16);
                let serving = tokio::spawn(engine(served));
                tokio::spawn(async move {
                    let _ = lost.wait_for(|cut| *cut).await;
                    serving.abort();
                });
                Ok(Box::new(client) as BoxedStream)
            })
        });
        let client = Client::start(&tokio::runtime::Handle::current(), connector, options());
        let mut live = client.live();
        if after == 1 {
            let connected = timeout(LIMIT, live.wait_for(|view| view.connected));
            connected.await.expect("never connected").unwrap();
            assert!(calls_end(&client, 4).await.iter().all(Result::is_ok));
            cut.send(true).unwrap();
        }
        // Calls made before, while and after the connector breaks.
        for round in 0..3 {
            for answer in calls_end(&client, 24).await {
                let disconnected = matches!(answer, Err(ClientError::Disconnected));
                // A call may still be answered on the connection that is
                // being lost; none after it is gone.
                assert!(
                    disconnected || (after == 1 && round == 0 && answer.is_ok()),
                    "inside {inside}, after {after}, round {round}: {answer:?}"
                );
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        let gone = timeout(
            LIMIT,
            live.wait_for(|view| !view.connected && view.system.is_none()),
        );
        gone.await
            .expect("the view went on saying connected")
            .unwrap();
        assert!(attempts.load(Ordering::SeqCst) > after);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connector_that_fails_in_every_way_but_panicking_is_tried_again() {
    // In turn: an error, a future that never finishes, a stream closed
    // at once, a stream that says nothing; then one that works.
    let attempts = Arc::new(AtomicUsize::new(0));
    let counted = attempts.clone();
    let connector: Connector = Arc::new(move || {
        let attempt = counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            match attempt % 5 {
                0 => Err(std::io::Error::other("refused")),
                1 => std::future::pending().await,
                2 => {
                    let (client, served) = tokio::io::duplex(64);
                    drop(served);
                    Ok(Box::new(client) as BoxedStream)
                }
                3 => {
                    let (client, served) = tokio::io::duplex(64);
                    tokio::spawn(async move {
                        let _held = served;
                        std::future::pending::<()>().await;
                    });
                    Ok(Box::new(client) as BoxedStream)
                }
                _ => Ok(served()),
            }
        })
    });
    let mut options = options();
    options.connect_timeout = Duration::from_millis(60);
    let client = Client::start(&tokio::runtime::Handle::current(), connector, options);
    let mut live = client.live();
    // Calls made while it fails end, each with an answer or disconnected.
    while attempts.load(Ordering::SeqCst) < 4 {
        for answer in calls_end(&client, 8).await {
            assert!(
                matches!(answer, Ok(_) | Err(ClientError::Disconnected)),
                "{answer:?}"
            );
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let connected = timeout(LIMIT, live.wait_for(|view| view.system.is_some()));
    connected.await.expect("never connected").unwrap();
    assert!(calls_end(&client, 24).await.iter().all(Result::is_ok));
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        5,
        "no attempt beyond the one that worked"
    );
}
