// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An engine that says things in the wrong place: status and connection
//! events under an id that is not the status subscription's, a blob
//! acknowledged short or under another handle, and a welcome that comes
//! late with a queue of calls behind it. In memory only.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::blobs::CHUNK_BYTES;
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    BlobInfo, Call, ClientMessage, Event, Outcome, Reply, ServerMessage, ServiceState,
    ServiceStatus, SystemStatus, PROTOCOL_VERSION,
};
use tokio::io::DuplexStream;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);
/// The id this engine gives the client's status subscription.
const STATUS: u64 = 7;

type Script = Arc<dyn Fn(DuplexStream) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

fn start(script: Script) -> Client {
    let connector: Connector = Arc::new(move || {
        let script = script.clone();
        Box::pin(async move {
            let (client, engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(script(engine));
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let mut options = Options::new("misrouted-test");
    options.reconnect_min = Duration::from_millis(1);
    options.reconnect_max = Duration::from_millis(5);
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

fn result(id: u64, reply: Reply) -> ServerMessage {
    ServerMessage::Response {
        id,
        outcome: Outcome::Result(reply),
    }
}

fn service(state: ServiceState) -> ServiceStatus {
    ServiceStatus {
        name: "postgres".into(),
        tier: 1,
        state,
        restart_count: 0,
        last_healthy_unix: None,
    }
}

fn snapshot() -> SystemStatus {
    SystemStatus {
        aggregate: ServiceState::Healthy,
        services: vec![service(ServiceState::Healthy)],
        cold_start_ms: Some(1),
    }
}

/// The next request, with the status subscription answered on the way.
async fn next_request(engine: &mut DuplexStream) -> Option<(u64, Call)> {
    loop {
        let body = read_frame(engine).await.ok()??;
        match decode_client(&body) {
            FromClient::Message(ClientMessage::Request { id: 0, .. }) => {
                let subscribed = Reply::Subscribed {
                    subscription: STATUS,
                    snapshot: snapshot(),
                };
                write_message(engine, &result(0, subscribed)).await.ok()?;
            }
            FromClient::Message(ClientMessage::Request { id, call, .. }) => {
                return Some((id, call))
            }
            _ => continue,
        }
    }
}

fn event(subscription: u64, event: Event) -> ServerMessage {
    ServerMessage::Event {
        subscription,
        event,
    }
}

fn connection(id: &str) -> Event {
    serde_json::from_value(serde_json::json!({
        "event": "connection",
        "data": {"id": id, "name": "Design files",
                 "server": {"kind": "remote", "url": "https://tools.example.com/api"},
                 "state": "ready", "tools": 12}
    }))
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn status_and_connection_events_under_another_id_change_no_view() {
    // Before the first answer: a degraded service and a connection, each
    // under ids that are not the status subscription's (one above it, 0,
    // the request's own id, the largest). Before the second: the same
    // under the right id.
    let client = start(Arc::new(|mut engine| {
        Box::pin(async move {
            greet(&mut engine).await;
            let mut calls = 0;
            while let Some((id, _)) = next_request(&mut engine).await {
                calls += 1;
                let ids = match calls {
                    1 => vec![STATUS + 1, 0, id, u64::MAX],
                    _ => vec![STATUS],
                };
                for subscription in ids {
                    let degraded = Event::ServiceStatus(service(ServiceState::Degraded));
                    let _ = write_message(&mut engine, &event(subscription, degraded)).await;
                    let ghost = connection(&format!("conn-{subscription}"));
                    let _ = write_message(&mut engine, &event(subscription, ghost)).await;
                }
                let _ = write_message(&mut engine, &result(id, Reply::Status(snapshot()))).await;
            }
        })
    }));
    let mut live = client.live();
    timeout(LIMIT, live.wait_for(|l| l.system.is_some()))
        .await
        .unwrap()
        .unwrap();
    // Frames are routed in order, so once the answer is here the strays
    // before it have been routed too.
    timeout(LIMIT, client.status()).await.unwrap().unwrap();
    let view = client.live().borrow().clone();
    assert_eq!(view.system, Some(snapshot()), "a stray event was believed");
    let states = client.connections().changes().borrow().clone();
    assert!(states.is_empty(), "a stray connection appeared: {states:?}");

    // Not a client that hears nothing: the same events under the status
    // subscription's id are folded in.
    timeout(LIMIT, client.status()).await.unwrap().unwrap();
    let view = client.live().borrow().clone();
    let system = view.system.unwrap();
    assert_eq!(system.aggregate, ServiceState::Degraded);
    let states = client.connections().changes().borrow().clone();
    let ids: Vec<&String> = states.keys().collect();
    assert_eq!(ids, [&format!("conn-{STATUS}")]);
}

/// How the engine acknowledges what `blobs().put` sends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ack {
    Honest,
    /// One byte fewer than was sent, on every answer.
    Short,
    /// The right count, under another handle from the second write on.
    OtherHandle,
    /// The right count for a blob the engine thinks is larger.
    Larger,
}

fn acknowledging(ack: Ack) -> Script {
    Arc::new(move |mut engine| {
        Box::pin(async move {
            greet(&mut engine).await;
            let (mut size, mut written, mut writes) = (0u64, 0u64, 0u32);
            while let Some((id, call)) = next_request(&mut engine).await {
                match call {
                    Call::BlobsPut { data, .. } => {
                        size = data.0.len() as u64;
                        written = size;
                    }
                    Call::BlobsCreate { size: asked, .. } => {
                        size = asked;
                        written = 0;
                    }
                    Call::BlobsWrite { data, .. } => {
                        written += data.0.len() as u64;
                        writes += 1;
                    }
                    other => panic!("unexpected call {other:?}"),
                }
                let info = BlobInfo {
                    handle: match ack == Ack::OtherHandle && writes >= 2 {
                        true => "blob-2".into(),
                        false => "blob-1".into(),
                    },
                    content_type: "x".into(),
                    size: size + u64::from(ack == Ack::Larger),
                    written: written.saturating_sub(u64::from(ack == Ack::Short && written > 0)),
                };
                let _ = write_message(&mut engine, &result(id, Reply::Blob(info))).await;
            }
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blob_acknowledged_short_or_under_another_handle_is_not_reported_stored() {
    let small = vec![7u8; 100];
    let large = vec![9u8; CHUNK_BYTES as usize * 2 + 5];
    for bytes in [&small, &large] {
        let honest = start(acknowledging(Ack::Honest));
        let info = timeout(LIMIT, honest.blobs().put("x", bytes))
            .await
            .unwrap();
        let info = info.unwrap();
        assert_eq!(
            (info.size, info.written),
            (bytes.len() as u64, bytes.len() as u64)
        );
    }
    let cases = [
        (Ack::Short, &small),
        (Ack::Short, &large),
        (Ack::OtherHandle, &large),
        (Ack::Larger, &small),
        (Ack::Larger, &large),
    ];
    for (ack, bytes) in cases {
        let client = start(acknowledging(ack));
        let put = timeout(LIMIT, client.blobs().put("x", bytes))
            .await
            .unwrap();
        assert!(
            matches!(put, Err(ClientError::UnexpectedReply)),
            "{ack:?} with {} bytes was reported as {put:?}",
            bytes.len()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_queued_behind_a_late_welcome_are_each_answered_in_the_order_made() {
    // More callers than the client's call queue holds, all waiting while
    // the engine sits on its welcome.
    const CALLERS: u32 = 300;
    let (ready, go) = tokio::sync::watch::channel(false);
    let (order_tx, order) = std::sync::mpsc::channel::<u32>();
    let client = start(Arc::new(move |mut engine| {
        let mut go = go.clone();
        let order_tx = order_tx.clone();
        Box::pin(async move {
            let _hello = read_frame(&mut engine).await.unwrap().unwrap();
            let _ = go.wait_for(|go| *go).await;
            let welcome = ServerMessage::Welcome {
                version: PROTOCOL_VERSION,
                engine: "scripted".into(),
                schema: None,
            };
            write_message(&mut engine, &welcome).await.unwrap();
            while let Some((id, call)) = next_request(&mut engine).await {
                let Call::SystemLogs { service, limit } = call else {
                    panic!("unexpected call {call:?}");
                };
                let _ = order_tx.send(limit.unwrap());
                let lines = vec![format!("line for {}", limit.unwrap())];
                let reply = Reply::Logs { service, lines };
                let _ = write_message(&mut engine, &result(id, reply)).await;
            }
        })
    }));
    // One caller at a time enters the queue, so the order made is known.
    let mut callers = Vec::new();
    for n in 0..CALLERS {
        let client = client.clone();
        let (entered, wait) = tokio::sync::oneshot::channel();
        callers.push(tokio::spawn(async move {
            let call = client.logs("postgres", Some(n));
            tokio::pin!(call);
            // Poll once so the call is in (or waiting at) the queue.
            let first = poll_once(&mut call).await;
            let _ = entered.send(());
            match first {
                Some(answer) => answer,
                None => call.await,
            }
        }));
        let _ = timeout(LIMIT, wait).await.unwrap();
    }
    assert!(!client.live().borrow().connected);
    ready.send_replace(true);
    for (n, caller) in callers.into_iter().enumerate() {
        let lines = timeout(LIMIT, caller).await.unwrap().unwrap().unwrap();
        assert_eq!(lines, [format!("line for {n}")]);
    }
    let seen: Vec<u32> = order.try_iter().collect();
    // The queue's own callers arrive in order; the ones that had to wait
    // for room may follow in any order, but each exactly once.
    let mut sorted = seen.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..CALLERS).collect::<Vec<_>>());
    assert!(
        seen[..64].windows(2).all(|w| w[0] < w[1]),
        "{:?}",
        &seen[..64]
    );
}

/// Poll `future` once: its output if it was ready.
async fn poll_once<F: Future + Unpin>(future: &mut F) -> Option<F::Output> {
    std::future::poll_fn(|cx| match Pin::new(&mut *future).poll(cx) {
        std::task::Poll::Ready(output) => std::task::Poll::Ready(Some(output)),
        std::task::Poll::Pending => std::task::Poll::Ready(None),
    })
    .await
}
