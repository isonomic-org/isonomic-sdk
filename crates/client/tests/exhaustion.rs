// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The client where something runs out: a blob that ends early, backoff
//! limits at the ends of `Duration`, hundreds of streams dropped in one
//! go, and an engine that floods frames meant for nobody. In memory only:
//! each connection is a duplex stream whose engine end a script drives.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    AppEvent, BlobInfo, Bytes, Call, ClientMessage, Event, Json, Outcome, Reply, ServerMessage,
    PROTOCOL_VERSION,
};
use tokio::io::DuplexStream;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

type Script = Arc<dyn Fn(DuplexStream) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// A connector whose every connection is served by `script`.
fn scripted(script: Script) -> Connector {
    Arc::new(move || {
        let script = script.clone();
        Box::pin(async move {
            let (client, engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(script(engine));
            Ok(Box::new(client) as BoxedStream)
        })
    })
}

/// A connector no engine answers, counting the attempts, with a handle
/// that lives only as long as the client's background task holds it.
fn unreachable() -> (Connector, Arc<AtomicUsize>, std::sync::Weak<()>) {
    let attempts = Arc::new(AtomicUsize::new(0));
    let held = Arc::new(());
    let alive = Arc::downgrade(&held);
    let count = attempts.clone();
    let connector: Connector = Arc::new(move || {
        let _held = &held;
        count.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(std::io::Error::other("nobody there")) })
    });
    (connector, attempts, alive)
}

fn start(connector: Connector, min: Duration, max: Duration) -> Client {
    let mut options = Options::new("exhaustion-test");
    options.reconnect_min = min;
    options.reconnect_max = max;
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

/// The next call a caller made (never the client's own status subscription).
async fn next_request(engine: &mut DuplexStream) -> Option<(u64, Call)> {
    loop {
        let body = read_frame(engine).await.ok()??;
        match decode_client(&body) {
            FromClient::Message(ClientMessage::Request { id: 0, .. }) => continue,
            FromClient::Message(ClientMessage::Request { id, call, .. }) => {
                return Some((id, call))
            }
            _ => continue,
        }
    }
}

fn result(id: u64, reply: Reply) -> ServerMessage {
    ServerMessage::Response {
        id,
        outcome: Outcome::Result(reply),
    }
}

async fn connected(client: &Client) {
    let mut live = client.live();
    timeout(LIMIT, live.wait_for(|l| l.connected))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blob_whose_chunks_stop_before_its_size_is_refused_not_returned_short() {
    // Ten bytes promised: four arrive, then chunks with nothing in them.
    let connector = scripted(Arc::new(|mut engine| {
        Box::pin(async move {
            greet(&mut engine).await;
            while let Some((id, call)) = next_request(&mut engine).await {
                let Call::BlobsGet { handle, offset, .. } = call else {
                    panic!("unexpected call {call:?}");
                };
                let info = BlobInfo {
                    handle,
                    content_type: "x".into(),
                    size: 10,
                    written: 10,
                };
                let data = match offset {
                    0 => Bytes(b"0123".to_vec()),
                    _ => Bytes(Vec::new()),
                };
                let reply = Reply::BlobData { info, offset, data };
                let _ = write_message(&mut engine, &result(id, reply)).await;
            }
        })
    }));
    let client = start(
        connector,
        Duration::from_millis(1),
        Duration::from_millis(5),
    );
    connected(&client).await;
    let got = timeout(LIMIT, client.blobs().get("blob-1")).await.unwrap();
    assert!(
        matches!(got, Err(ClientError::UnexpectedReply)),
        "a ten-byte blob came back as {got:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn backoff_limits_at_the_end_of_duration_do_not_stop_the_client() {
    // "Never try again" written as the largest wait there is.
    for (min, max) in [
        (Duration::MAX, Duration::MAX),
        (Duration::from_secs(u64::MAX / 2 + 1), Duration::MAX),
    ] {
        let (connector, attempts, alive) = unreachable();
        let client = start(connector, min, max);
        while attempts.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        // Long enough for the task to reach its wait, or to die on the way.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            alive.upgrade().is_some(),
            "the client's task ended after one failed attempt ({min:?}, {max:?})"
        );
        let status = timeout(LIMIT, client.status()).await.unwrap();
        assert!(
            matches!(status, Err(ClientError::Disconnected)),
            "{status:?}"
        );
        assert!(alive.upgrade().is_some());
    }
}

#[test]
fn no_backoff_at_all_does_not_starve_the_runtime_it_runs_on() {
    // One thread: a task that never yields would stop everything else, so
    // the verdict comes from outside the runtime.
    let (done, verdict) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (connector, attempts, _alive) = unreachable();
            let client = start(connector, Duration::ZERO, Duration::ZERO);
            // Another task makes progress while the client tries again
            // and again, and a call is still refused at once.
            while attempts.load(Ordering::SeqCst) < 50 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            let status = client.status().await;
            let _ = done.send((status.is_err(), attempts.load(Ordering::SeqCst)));
        });
    });
    let (refused, attempts) = verdict
        .recv_timeout(LIMIT)
        .expect("the client's task never let the runtime run anything else");
    assert!(refused && attempts >= 50, "{refused} {attempts}");
}

#[tokio::test(flavor = "current_thread")]
async fn hundreds_of_streams_dropped_at_once_are_each_closed_at_the_engine() {
    const STREAMS: usize = 300;
    let closed = Arc::new(AtomicUsize::new(0));
    let count = closed.clone();
    let connector = scripted(Arc::new(move |mut engine| {
        let count = count.clone();
        Box::pin(async move {
            greet(&mut engine).await;
            let mut next = 1;
            while let Some((id, call)) = next_request(&mut engine).await {
                let reply = match call {
                    Call::EventsSubscribe { .. } => {
                        next += 1;
                        Reply::Listening { subscription: next }
                    }
                    Call::EventsUnsubscribe { .. } => {
                        count.fetch_add(1, Ordering::SeqCst);
                        Reply::Unsubscribed {}
                    }
                    other => panic!("unexpected call {other:?}"),
                };
                let _ = write_message(&mut engine, &result(id, reply)).await;
            }
        })
    }));
    let client = start(
        connector,
        Duration::from_millis(1),
        Duration::from_millis(5),
    );
    connected(&client).await;
    let mut streams = Vec::new();
    for _ in 0..STREAMS {
        streams.push(client.events().subscribe(&[]).await.unwrap());
    }
    // One thread and no await: the client's task cannot take a single
    // close before the last stream is gone.
    drop(streams);
    let all = async {
        while closed.load(Ordering::SeqCst) < STREAMS {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let waited = timeout(Duration::from_secs(3), all).await;
    let closed = closed.load(Ordering::SeqCst);
    assert!(
        waited.is_ok(),
        "{closed} of {STREAMS} dropped streams were closed at the engine; the rest run on"
    );
    // The connection is the one the streams were opened on.
    assert!(client.live().borrow().connected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_of_frames_for_nobody_does_not_delay_or_change_an_answer() {
    const FLOOD: u64 = 30_000;
    let connector = scripted(Arc::new(|mut engine| {
        Box::pin(async move {
            greet(&mut engine).await;
            let Some((id, _)) = next_request(&mut engine).await else {
                return;
            };
            for n in 0..FLOOD {
                let stray = match n % 3 {
                    0 => result(1_000_000 + n, Reply::Unsubscribed {}),
                    1 => ServerMessage::Event {
                        subscription: 500 + n,
                        event: Event::AppEvent(AppEvent {
                            topic: "nobody".into(),
                            data: Json::default(),
                            sender: None,
                        }),
                    },
                    _ => ServerMessage::Welcome {
                        version: PROTOCOL_VERSION + 1,
                        engine: "someone-else".into(),
                        schema: None,
                    },
                };
                if write_message(&mut engine, &stray).await.is_err() {
                    return;
                }
            }
            let reply = Reply::Logs {
                service: "postgres".into(),
                lines: vec!["after the flood".into()],
            };
            let _ = write_message(&mut engine, &result(id, reply)).await;
            while read_frame(&mut engine).await.ok().flatten().is_some() {}
        })
    }));
    let client = start(
        connector,
        Duration::from_millis(1),
        Duration::from_millis(5),
    );
    connected(&client).await;
    let lines = timeout(LIMIT, client.logs("postgres", None))
        .await
        .expect("the answer never came through the flood")
        .unwrap();
    assert_eq!(lines, ["after the flood"]);
    let live = client.live().borrow().clone();
    assert!(live.connected && live.system.is_none(), "{live:?}");
    assert_eq!(live.engine.as_deref(), Some("scripted"));
}
