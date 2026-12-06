// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Connections that go wrong under the client: a transport that takes
//! and gives a byte or two at a time and makes every other poll wait, a
//! write that fails in the middle of a frame, and a connection cut while
//! a stream of every kind is open on it. In memory only.

use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options, SessionUpdate};
use isonomic_proto::agents::SessionId;
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{Call, ClientMessage, Token, PROTOCOL_VERSION};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);

/// The client's end of a connection, made awkward: at most three bytes
/// move per call, every fourth call waits, and once `fail_after` bytes
/// are written every write fails.
struct Awkward {
    inner: DuplexStream,
    turn: usize,
    written: usize,
    fail_after: Option<usize>,
}

impl Awkward {
    /// How many bytes this call may move; `None` to make the caller wait.
    fn allowance(&mut self, cx: &mut Context<'_>) -> Option<usize> {
        self.turn += 1;
        if self.turn.is_multiple_of(4) {
            cx.waker().wake_by_ref();
            return None;
        }
        Some(1 + self.turn % 3)
    }
}

impl AsyncRead for Awkward {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let Some(most) = self.allowance(cx) else {
            return Poll::Pending;
        };
        let mut few = [0u8; 3];
        let mut part = ReadBuf::new(&mut few[..most.min(buf.remaining())]);
        match Pin::new(&mut self.inner).poll_read(cx, &mut part) {
            Poll::Ready(Ok(())) => {
                buf.put_slice(part.filled());
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl AsyncWrite for Awkward {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let left = self
            .fail_after
            .map(|limit| limit.saturating_sub(self.written));
        if left == Some(0) {
            return Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
        let Some(most) = self.allowance(cx) else {
            return Poll::Pending;
        };
        let most = most.min(buf.len()).min(left.unwrap_or(usize::MAX));
        let wrote = Pin::new(&mut self.inner).poll_write(cx, &buf[..most]);
        if let Poll::Ready(Ok(wrote)) = &wrote {
            self.written += wrote;
        }
        wrote
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// What the engine end of connection number `connection` does with a
/// call: the frames it writes, and whether it then cuts the connection.
type Script = Arc<dyn Fn(usize, u64, &Call) -> (Vec<Value>, bool) + Send + Sync>;
/// Per connection: the calls the engine read whole, with their tokens.
type Read = Arc<Mutex<Vec<Vec<(Option<Token>, Call)>>>>;

fn snapshot() -> Value {
    json!({"aggregate": "healthy", "services": [], "cold_start_ms": 1})
}

fn response(id: u64, result: Value) -> Value {
    json!({"type": "response", "id": id, "result": result})
}

fn event(subscription: u64, kind: &str, data: Value) -> Value {
    json!({"type": "event", "subscription": subscription, "event": kind, "data": data})
}

async fn serve(mut engine: DuplexStream, connection: usize, script: Script, read: Read) {
    let _hello = read_frame(&mut engine).await;
    let welcome = json!({"type": "welcome", "version": PROTOCOL_VERSION, "engine": "scripted"});
    if write_message(&mut engine, &welcome).await.is_err() {
        return;
    }
    while let Ok(Some(body)) = read_frame(&mut engine).await {
        let FromClient::Message(ClientMessage::Request { id, token, call }) = decode_client(&body)
        else {
            continue;
        };
        let (frames, cut) = match id {
            0 => {
                let opened = json!({"subscribed": {"subscription": 900, "snapshot": snapshot()}});
                (vec![response(0, opened)], false)
            }
            _ => {
                read.lock().unwrap()[connection].push((token, call.clone()));
                script(connection, id, &call)
            }
        };
        for frame in frames {
            if write_message(&mut engine, &frame).await.is_err() {
                return;
            }
        }
        if cut {
            return;
        }
    }
}

/// A client whose connection number `n` fails its writes after
/// `fail_after(n)` bytes, and is awkward throughout when `awkward`.
fn start(script: Script, awkward: bool, fail_after: fn(usize) -> Option<usize>) -> (Client, Read) {
    let read: Read = Arc::new(Mutex::new(Vec::new()));
    let (count, calls) = (Arc::new(AtomicUsize::new(0)), read.clone());
    let connector: Connector = Arc::new(move || {
        let (script, calls) = (script.clone(), calls.clone());
        let connection = count.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            calls.lock().unwrap().push(Vec::new());
            let (client, engine) = tokio::io::duplex(1 << 12);
            tokio::spawn(serve(engine, connection, script, calls));
            let fail_after = fail_after(connection);
            Ok(match awkward || fail_after.is_some() {
                true => Box::new(Awkward {
                    inner: client,
                    turn: 0,
                    written: 0,
                    fail_after,
                }),
                false => Box::new(client) as BoxedStream,
            })
        })
    });
    let mut options = Options::new("broken-streams-test");
    options.reconnect_min = Duration::from_millis(1);
    options.reconnect_max = Duration::from_millis(5);
    let client = Client::start(&tokio::runtime::Handle::current(), connector, options);
    (client, read)
}

async fn connected(client: &Client) {
    let mut live = client.live();
    let up = live.wait_for(|view| view.connected && view.system.is_some());
    timeout(LIMIT, up)
        .await
        .expect("the client never connected")
        .unwrap();
}

/// Logs answered with the service's own name as the one line, and an
/// event stream opened with three numbered events behind its reply.
fn echoing() -> Script {
    Arc::new(|_, id, call| {
        let frames = match call {
            Call::SystemLogs { service, .. } => {
                vec![response(
                    id,
                    json!({"logs": {"service": service, "lines": [service]}}),
                )]
            }
            Call::EventsSubscribe { .. } => {
                let subscription = id + 1000;
                let mut frames = vec![response(
                    id,
                    json!({"listening": {"subscription": subscription}}),
                )];
                let numbered =
                    |n| event(subscription, "app_event", json!({"topic": "t", "data": n}));
                frames.extend((0..3).map(numbered));
                frames
            }
            _ => vec![response(id, json!({"unsubscribed": {}}))],
        };
        (frames, false)
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transport_that_moves_a_few_bytes_at_a_time_loses_and_mixes_nothing() {
    let (client, _) = start(echoing(), true, |_| None);
    connected(&client).await;
    let mut tasks = Vec::new();
    for n in 0..60usize {
        let client = client.clone();
        tasks.push(tokio::spawn(async move {
            // Names of every length up to a few kilobytes: frames end
            // at every place in the transport's rhythm.
            let service = format!("service-{n}-{}", "x".repeat(n * 53));
            let lines = client.logs(&service, None).await.unwrap();
            assert_eq!(lines, [service]);
            if n % 12 == 0 {
                let mut events = client.events().subscribe(&[]).await.unwrap();
                for expected in 0..3 {
                    let event = events.next().await.expect("the stream ended early");
                    assert_eq!(event.data.0, json!(expected));
                }
            }
        }));
    }
    for task in tasks {
        timeout(LIMIT, task)
            .await
            .expect("a call never returned")
            .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_that_fails_inside_a_frame_ends_that_connection_and_only_it() {
    // The first connection takes the greeting and the status call whole,
    // then fails part way into the next frame.
    let (client, read) = start(echoing(), false, |n| (n == 0).then_some(400));
    connected(&client).await;
    let long = "y".repeat(3000);
    let failed = timeout(LIMIT, client.logs(&long, None)).await.unwrap();
    assert!(
        matches!(failed, Err(ClientError::Disconnected)),
        "{failed:?}"
    );
    // The view said so before the call failed, and the client comes back
    // on a new connection, where the same call is whole.
    connected(&client).await;
    let mut answered = None;
    for _ in 0..50 {
        match timeout(LIMIT, client.logs(&long, None)).await.unwrap() {
            Err(ClientError::Disconnected) => connected(&client).await,
            other => {
                answered = Some(other.unwrap());
                break;
            }
        }
    }
    assert_eq!(answered, Some(vec![long]));
    // Nothing of the broken frame, and nothing after it, was read as a
    // call on the connection that broke.
    let read = read.lock().unwrap();
    assert!(
        read[0].is_empty(),
        "the broken connection carried {:?}",
        read[0]
    );
    assert!(read.len() >= 2);
}

/// On the first connection, a stream of each kind with one event of its
/// own behind the reply; `system.logs` cuts that connection. Later
/// connections open the same ids and send the events on `system.logs`.
fn cut_with_streams_open() -> Script {
    Arc::new(|connection, id, call| {
        let (name, own, data) = match call {
            Call::EventsSubscribe { .. } => (
                "listening",
                "app_event",
                json!({"topic": "own", "data": connection}),
            ),
            Call::SqlSubscribe { .. } => (
                "live_query",
                "rows_changed",
                json!({"columns": [{"name": "n", "type": "integer"}], "rows": [[connection]]}),
            ),
            Call::ModelsStream(_) => ("stream", "model_chunk", json!({"text": "own"})),
            Call::ModelsDownload(_) => (
                "downloading",
                "download_progress",
                json!({"model": "chat-medium", "received_bytes": 7}),
            ),
            Call::SessionsSubscribe(_) => (
                "session_stream",
                "live_delta",
                json!({"session": "s-1", "turn": "t-1", "step": "p-1", "after_seq": 0,
                       "block": 0, "kind": "text", "text": "own"}),
            ),
            Call::SystemLogs { .. } if connection == 0 => return (Vec::new(), true),
            Call::SystemLogs { service, .. } => {
                let logs = json!({"logs": {"service": service, "lines": []}});
                let late = event(
                    11,
                    "app_event",
                    json!({"topic": "late", "data": connection}),
                );
                return (vec![late, response(id, logs)], false);
            }
            _ => return (vec![response(id, json!({"unsubscribed": {}}))], false),
        };
        // The same five ids on every connection.
        let subscription = 10
            + [
                "listening",
                "live_query",
                "stream",
                "downloading",
                "session_stream",
            ]
            .iter()
            .position(|kind| *kind == name)
            .unwrap() as u64
            + 1;
        let mut opened = json!({"subscription": subscription});
        match name {
            "live_query" => opened["rows"] = json!({"columns": [], "rows": []}),
            "stream" => opened["model"] = json!("chat-small"),
            "downloading" => opened["model"] = json!("chat-medium"),
            _ => {}
        }
        let frames = vec![
            response(id, json!({name: opened})),
            event(subscription, own, data),
        ];
        (frames, false)
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_connection_ends_each_open_stream_once_after_what_it_had_and_closes_none_later() {
    let (client, read) = start(cut_with_streams_open(), false, |_| None);
    connected(&client).await;
    let app = client.scoped(Token::new("app-token-3"));
    let session = SessionId::new("s-1");
    let request = || serde_json::from_value(json!({"messages": []})).unwrap();

    let mut events = app.events().subscribe(&[]).await.unwrap();
    let mut query = app.sql().live("select n from t", Vec::new()).await.unwrap();
    let mut stream = app.models().stream(request()).await.unwrap();
    let mut download = client.models().download("chat-medium").await.unwrap();
    let mut updates = app.agents().subscribe(&session, 0).await.unwrap();

    // The engine cuts the connection with one event unread on each.
    let cut = timeout(LIMIT, client.logs("db", None)).await.unwrap();
    assert!(matches!(cut, Err(ClientError::Disconnected)), "{cut:?}");

    // Each stream gives what it had, then its own end, then nothing.
    assert_eq!(events.next().await.map(|e| e.topic), Some("own".into()));
    assert!(events.next().await.is_none());
    assert_eq!(query.changed().await.map(|rows| rows.rows.len()), Some(1));
    assert!(query.changed().await.is_none());
    assert_eq!(query.rows().rows.len(), 1, "the last result is kept");
    assert!(matches!(stream.next().await, Some(Ok(chunk)) if chunk.text == "own"));
    assert!(matches!(
        stream.next().await,
        Some(Err(ClientError::Disconnected))
    ));
    assert!(stream.next().await.is_none());
    assert!(matches!(download.next().await, Some(Ok(progress)) if progress.received_bytes == 7));
    assert!(matches!(
        download.next().await,
        Some(Err(ClientError::Disconnected))
    ));
    assert!(download.next().await.is_none());
    assert!(matches!(
        updates.next().await,
        Some(SessionUpdate::Delta(_))
    ));
    assert!(updates.next().await.is_none());

    // On the next connection new streams take the same ids. Dropping the
    // old ones there closes nothing: those ids are other streams' now.
    connected(&client).await;
    let mut events_again = loop {
        match app.events().subscribe(&[]).await {
            Err(ClientError::Disconnected) => connected(&client).await,
            other => break other.unwrap(),
        }
    };
    assert_eq!(events_again.subscription(), events.subscription());
    let mut query_again = app.sql().live("select n from t", Vec::new()).await.unwrap();
    let stream_again = app.models().stream(request()).await.unwrap();
    let updates_again = app.agents().subscribe(&session, 0).await.unwrap();
    drop((events, query, stream, download, updates));
    assert_eq!(client.logs("db", None).await.unwrap(), Vec::<String>::new());
    let closes = |calls: &[(Option<Token>, Call)]| {
        let close = |call: &&(Option<Token>, Call)| {
            matches!(
                call.1,
                Call::EventsUnsubscribe { .. }
                    | Call::SqlUnsubscribe { .. }
                    | Call::ModelsCancel { .. }
                    | Call::SessionsUnsubscribe { .. }
            )
        };
        calls.iter().filter(close).count()
    };
    let later = read.lock().unwrap().last().unwrap().clone();
    assert_eq!(
        closes(&later),
        0,
        "closed on the later connection: {later:?}"
    );
    // The new streams are whole: their own event, then the late one.
    assert_eq!(
        events_again.next().await.map(|e| e.topic),
        Some("own".into())
    );
    assert_eq!(
        events_again.next().await.map(|e| e.topic),
        Some("late".into())
    );
    assert_eq!(
        query_again.changed().await.map(|rows| rows.rows.len()),
        Some(1)
    );
    // Dropped while their own connection lives, they are closed on it.
    drop((events_again, query_again, stream_again, updates_again));
    assert_eq!(client.logs("db", None).await.unwrap(), Vec::<String>::new());
    let later = read.lock().unwrap().last().unwrap().clone();
    assert_eq!(closes(&later), 4, "{later:?}");
}
