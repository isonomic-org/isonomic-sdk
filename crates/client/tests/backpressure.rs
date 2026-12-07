// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The client under load and neglect, against a scripted engine in
//! memory: an engine that answers a backlog while a large call is still
//! being written, callers that stop waiting, an engine that accepts and
//! never greets, and blob chunks that are not the ones asked for.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    BlobInfo, Bytes, Call, ClientMessage, Outcome, Reply, Rows, ServerMessage, PROTOCOL_VERSION,
};
use tokio::io::{AsyncReadExt, DuplexStream};
use tokio::sync::{mpsc, watch, Notify};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(5);

type Script =
    Arc<dyn Fn(usize, DuplexStream) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// A connector whose `n`th connection (from 1) is served by `script(n, _)`
/// over a stream holding `buffer` bytes each way, and the attempts so far.
fn scripted(buffer: usize, script: Script) -> (Connector, watch::Receiver<usize>) {
    let (count, attempts) = watch::channel(0usize);
    let count = Arc::new(count);
    let connector: Connector = Arc::new(move || {
        let script = script.clone();
        let count = count.clone();
        Box::pin(async move {
            count.send_modify(|n| *n += 1);
            let n = *count.borrow();
            let (client, engine) = tokio::io::duplex(buffer);
            tokio::spawn(script(n, engine));
            Ok(Box::new(client) as BoxedStream)
        })
    });
    (connector, attempts)
}

fn start(connector: Connector) -> Client {
    let mut options = Options::new("backpressure-test");
    options.reconnect_min = Duration::from_millis(1);
    options.reconnect_max = Duration::from_millis(5);
    options.connect_timeout = Duration::from_millis(50);
    Client::start(&tokio::runtime::Handle::current(), connector, options)
}

async fn greet(engine: &mut DuplexStream) {
    let _hello = read_frame(engine).await.unwrap().unwrap();
    let welcome = ServerMessage::Welcome {
        version: PROTOCOL_VERSION,
        engine: "scripted".into(),
        schema: None,
    };
    write_message(engine, &welcome).await.unwrap();
}

fn request(body: &[u8]) -> Option<(u64, Call)> {
    match decode_client(body) {
        // The client's own status subscription: never answered here.
        FromClient::Message(ClientMessage::Request { id: 0, .. }) => None,
        FromClient::Message(ClientMessage::Request { id, call, .. }) => Some((id, call)),
        _ => None,
    }
}

async fn next_request(engine: &mut DuplexStream) -> Option<(u64, Call)> {
    loop {
        let body = read_frame(engine).await.ok()??;
        if let Some(found) = request(&body) {
            return Some(found);
        }
    }
}

fn answer(id: u64, reply: Reply) -> ServerMessage {
    ServerMessage::Response {
        id,
        outcome: Outcome::Result(reply),
    }
}

fn logs(id: u64, call: &Call) -> ServerMessage {
    let Call::SystemLogs { service, .. } = call else {
        panic!("unexpected call {call:?}");
    };
    // The name's start, then filler: a backlog of these fills the stream.
    let name: String = service.chars().take(16).collect();
    let lines = vec![format!("for {name}"), "x".repeat(1024)];
    // Under the service asked for: the client refuses another's lines.
    let service = service.clone();
    answer(id, Reply::Logs { service, lines })
}

async fn connected(client: &Client) {
    let mut live = client.live();
    timeout(LIMIT, live.wait_for(|l| l.connected))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_call_is_written_while_the_engine_answers_a_backlog() {
    const HELD: usize = 200;
    let all_read = Arc::new(Notify::new());
    let read = all_read.clone();
    // An engine that reads a batch, then answers it before it reads on.
    // The answers are more than the stream holds, and the next call is
    // larger than the stream too, so each side is writing at once.
    let (connector, _) = scripted(
        1 << 14,
        Arc::new(move |_, mut engine| {
            let read = read.clone();
            Box::pin(async move {
                greet(&mut engine).await;
                let mut held = Vec::new();
                while held.len() < HELD {
                    held.push(next_request(&mut engine).await.unwrap());
                }
                read.notify_one();
                // The large call has begun once its length is here.
                let mut prefix = [0u8; 4];
                engine.read_exact(&mut prefix).await.unwrap();
                for (id, call) in &held {
                    write_message(&mut engine, &logs(*id, call)).await.unwrap();
                }
                let mut body = vec![0u8; u32::from_be_bytes(prefix) as usize];
                engine.read_exact(&mut body).await.unwrap();
                let (id, call) = request(&body).unwrap();
                write_message(&mut engine, &logs(id, &call)).await.unwrap();
                while read_frame(&mut engine).await.ok().flatten().is_some() {}
            })
        }),
    );
    let client = start(connector);
    connected(&client).await;
    let small: Vec<_> = (0..HELD)
        .map(|i| {
            let client = client.clone();
            tokio::spawn(async move { (i, client.logs(&format!("s{i}"), None).await) })
        })
        .collect();
    timeout(LIMIT, all_read.notified()).await.unwrap();
    let large = format!("large{}", "L".repeat(256 * 1024));
    let lines = timeout(LIMIT, client.logs(&large, None))
        .await
        .expect("the client and the engine each wait for the other to read");
    assert_eq!(lines.unwrap()[0], "for largeLLLLLLLLLLL");
    for call in small {
        let (i, lines) = timeout(LIMIT, call).await.unwrap().unwrap();
        assert_eq!(lines.unwrap()[0], format!("for s{i}"));
    }
}

fn call_of(json: serde_json::Value) -> Call {
    serde_json::from_value(json).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscription_opened_for_a_caller_that_left_is_closed_at_the_engine() {
    let seen = Arc::new(Notify::new());
    let go = Arc::new(Notify::new());
    let (calls_tx, mut calls) = mpsc::unbounded_channel::<Call>();
    let (seen_tx, go_rx) = (seen.clone(), go.clone());
    // An engine that holds each opening call until told, answers it with
    // subscription 40 + its id, and reports every other call it gets.
    let (connector, _) = scripted(
        1 << 16,
        Arc::new(move |_, mut engine| {
            let (seen, go, calls) = (seen_tx.clone(), go_rx.clone(), calls_tx.clone());
            Box::pin(async move {
                greet(&mut engine).await;
                while let Some((id, call)) = next_request(&mut engine).await {
                    let subscription = 40 + id;
                    let reply = match call {
                        Call::EventsSubscribe { .. } => Reply::Listening { subscription },
                        Call::SqlSubscribe { .. } => Reply::LiveQuery {
                            subscription,
                            rows: Rows::default(),
                        },
                        Call::ModelsStream(_) => Reply::Stream {
                            subscription,
                            model: "m".into(),
                        },
                        Call::SessionsSubscribe(_) => Reply::SessionStream { subscription },
                        other => {
                            let _ = calls.send(other);
                            continue;
                        }
                    };
                    seen.notify_one();
                    go.notified().await;
                    write_message(&mut engine, &answer(id, reply))
                        .await
                        .unwrap();
                }
            })
        }),
    );
    let client = start(connector);
    connected(&client).await;
    let openings = [
        serde_json::json!({"method": "events.subscribe", "params": {}}),
        serde_json::json!({"method": "sql.subscribe", "params": {"sql": "select 1", "schema": "s"}}),
        serde_json::json!({"method": "models.stream", "params": {"messages": []}}),
        serde_json::json!({"method": "sessions.subscribe", "params": {"session": "s-1"}}),
    ];
    for (n, opening) in openings.into_iter().enumerate() {
        let subscription = 41 + 2 * n as u64;
        let caller = client.clone();
        let call = call_of(opening);
        let waiting = tokio::spawn(async move { caller.subscribe(call).await });
        timeout(LIMIT, seen.notified()).await.unwrap();
        // The caller stops waiting: a view closed, a timeout fired.
        waiting.abort();
        assert!(waiting.await.unwrap_err().is_cancelled());
        go.notify_one();
        let closing = timeout(LIMIT, calls.recv())
            .await
            .expect("the subscription was left open with nobody listening")
            .unwrap();
        let expected = match n {
            0 => Call::EventsUnsubscribe { subscription },
            1 => Call::SqlUnsubscribe { subscription },
            2 => Call::ModelsCancel { subscription },
            _ => Call::SessionsUnsubscribe { subscription },
        };
        assert_eq!(closing, expected);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_accepts_and_never_greets_does_not_hold_calls_for_ever() {
    let (connector, mut attempts) = scripted(
        1 << 16,
        Arc::new(|n, mut engine| {
            Box::pin(async move {
                if n < 3 {
                    // Reads the hello and says nothing, like a hung engine.
                    while read_frame(&mut engine).await.ok().flatten().is_some() {}
                    return;
                }
                greet(&mut engine).await;
                while let Some((id, call)) = next_request(&mut engine).await {
                    let _ = write_message(&mut engine, &logs(id, &call)).await;
                }
            })
        }),
    );
    let client = start(connector);
    let first = timeout(LIMIT, client.logs("a", None))
        .await
        .expect("the call waited on a handshake that never ends");
    assert!(matches!(first, Err(ClientError::Disconnected)), "{first:?}");
    timeout(LIMIT, attempts.wait_for(|n| *n >= 3))
        .await
        .unwrap()
        .unwrap();
    connected(&client).await;
    assert_eq!(client.logs("b", None).await.unwrap()[0], "for b");
}

/// An engine holding one blob of `size` bytes (byte `i` is `i as u8`),
/// which answers each `blobs.get` with what `chunk` makes of the offset
/// asked for: the offset it says and the range it sends.
fn blob_engine(size: u64, chunk: fn(u64) -> (u64, std::ops::Range<u64>)) -> Script {
    Arc::new(move |_, mut engine| {
        Box::pin(async move {
            greet(&mut engine).await;
            while let Some((id, call)) = next_request(&mut engine).await {
                let Call::BlobsGet { handle, offset, .. } = call else {
                    panic!("unexpected call {call:?}");
                };
                let (said, range) = chunk(offset);
                let info = BlobInfo {
                    handle,
                    content_type: "application/octet-stream".into(),
                    size,
                    written: size,
                };
                let reply = Reply::BlobData {
                    info,
                    offset: said,
                    data: Bytes(range.map(|i| i as u8).collect()),
                };
                let _ = write_message(&mut engine, &answer(id, reply)).await;
            }
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blob_chunk_from_another_offset_is_refused_not_joined() {
    // Honest: four bytes from the offset asked for.
    let honest = blob_engine(10, |offset| (offset, offset..(offset + 4).min(10)));
    let client = start(scripted(1 << 16, honest).0);
    let (info, bytes) = client.blobs().get("blob-1").await.unwrap();
    assert_eq!((info.size, bytes), (10, (0..10).collect::<Vec<u8>>()));
    // Ignores the offset: always the first four bytes, said to be at 0.
    let stuck = blob_engine(10, |_| (0, 0..4));
    let client = start(scripted(1 << 16, stuck).0);
    let result = timeout(LIMIT, client.blobs().get("blob-1")).await.unwrap();
    assert!(
        matches!(result, Err(ClientError::UnexpectedReply)),
        "{result:?}"
    );
    // The same bytes, but claiming to be where they were asked for.
    let lying = blob_engine(10, |offset| (offset + 1, offset..(offset + 4).min(10)));
    let client = start(scripted(1 << 16, lying).0);
    let result = timeout(LIMIT, client.blobs().get("blob-1")).await.unwrap();
    assert!(
        matches!(result, Err(ClientError::UnexpectedReply)),
        "{result:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn blob_chunks_that_overrun_the_size_are_refused() {
    // Eight bytes each time, for a blob of ten.
    let overrun = blob_engine(10, |offset| (offset, offset..offset + 8));
    let client = start(scripted(1 << 16, overrun).0);
    let result = timeout(LIMIT, client.blobs().get("blob-1")).await.unwrap();
    assert!(
        matches!(result, Err(ClientError::UnexpectedReply)),
        "{result:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_that_fails_as_the_connection_drops_finds_the_view_disconnected() {
    // The first 19 connections drop with a call unanswered, and each
    // next one is held back until the test has looked at the view.
    let again = Arc::new(Notify::new());
    let (count, attempts) = watch::channel(0usize);
    let gate = again.clone();
    let connector: Connector = Arc::new(move || {
        count.send_modify(|n| *n += 1);
        let (n, gate) = (*count.borrow(), gate.clone());
        Box::pin(async move {
            if n > 1 {
                gate.notified().await;
            }
            let (client, mut engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(async move {
                greet(&mut engine).await;
                while let Some((id, call)) = next_request(&mut engine).await {
                    if n < 20 {
                        return;
                    }
                    let _ = write_message(&mut engine, &logs(id, &call)).await;
                }
            });
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let client = start(connector);
    for _ in 1..20 {
        connected(&client).await;
        // Many callers at once: the first to hear back look at the view
        // while the client is still failing the others.
        let callers: Vec<_> = (0..48)
            .map(|_| {
                let client = client.clone();
                tokio::spawn(async move {
                    let failed = client.logs("a", None).await;
                    // No waiting: the view must already say so, or a
                    // caller that waits for `connected` before it tries
                    // again goes at once and fails again.
                    (failed, client.live().borrow().clone())
                })
            })
            .collect();
        for caller in callers {
            let (failed, live) = timeout(LIMIT, caller).await.unwrap().unwrap();
            assert!(
                matches!(failed, Err(ClientError::Disconnected)),
                "{failed:?}"
            );
            assert!(!live.connected && live.system.is_none(), "{live:?}");
        }
        again.notify_one();
    }
    connected(&client).await;
    assert_eq!(client.logs("b", None).await.unwrap()[0], "for b");
    assert_eq!(*attempts.borrow(), 20);
}
