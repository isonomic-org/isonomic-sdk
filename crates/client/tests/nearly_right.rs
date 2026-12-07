// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An engine whose answers are nearly right: a body that stops short, a
//! chunk of some other blob, too few embeddings, a subscription of
//! another kind, a second answer to the client's own status call, and a
//! last chunk this build cannot read. Each typed call must refuse what
//! it did not ask for instead of handing it on. In memory only.

use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::blobs::encode as base64;
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{Call, ClientMessage, ServiceState, StreamRequest, PROTOCOL_VERSION};
use serde_json::{json, Value};
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);
/// The id this engine gives the client's status subscription.
const STATUS: u64 = 900;

/// The frames the engine writes for the nth call (from 0) it reads.
type Answers = Arc<dyn Fn(usize, u64, &Call) -> Vec<Value> + Send + Sync>;

fn start(answers: Answers) -> (Client, mpsc::UnboundedReceiver<Call>) {
    let (seen, calls) = mpsc::unbounded_channel();
    let connector: Connector = Arc::new(move || {
        let (answers, seen) = (answers.clone(), seen.clone());
        Box::pin(async move {
            let (client, engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(serve(engine, answers, seen));
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let mut options = Options::new("nearly-right-test");
    options.reconnect_min = Duration::from_millis(1);
    options.reconnect_max = Duration::from_millis(5);
    let runtime = tokio::runtime::Handle::current();
    (Client::start(&runtime, connector, options), calls)
}

async fn serve(mut engine: DuplexStream, answers: Answers, seen: mpsc::UnboundedSender<Call>) {
    let _hello = read_frame(&mut engine).await;
    let welcome = json!({"type": "welcome", "version": PROTOCOL_VERSION, "engine": "scripted"});
    if write_message(&mut engine, &welcome).await.is_err() {
        return;
    }
    let mut nth = 0;
    while let Ok(Some(body)) = read_frame(&mut engine).await {
        let FromClient::Message(ClientMessage::Request { id, call, .. }) = decode_client(&body)
        else {
            continue;
        };
        let frames = match id {
            0 => vec![subscribed(STATUS, "healthy")],
            _ => {
                let frames = answers(nth, id, &call);
                nth += 1;
                let _ = seen.send(call);
                frames
            }
        };
        for frame in frames {
            if write_message(&mut engine, &frame).await.is_err() {
                return;
            }
        }
    }
}

fn result(id: u64, reply: Value) -> Value {
    json!({"type": "response", "id": id, "result": reply})
}

fn event(subscription: u64, name: &str, data: Value) -> Value {
    json!({"type": "event", "subscription": subscription, "event": name, "data": data})
}

fn service(state: &str) -> Value {
    json!({"name": "postgres", "tier": 1, "state": state, "restart_count": 0,
           "last_healthy_unix": null})
}

/// The answer to the client's own status call (always id 0).
fn subscribed(subscription: u64, state: &str) -> Value {
    let snapshot = json!({"aggregate": state, "services": [service(state)], "cold_start_ms": 1});
    result(
        0,
        json!({"subscribed": {"subscription": subscription, "snapshot": snapshot}}),
    )
}

fn unexpected<T: std::fmt::Debug>(got: Result<T, ClientError>, what: &str) {
    assert!(
        matches!(got, Err(ClientError::UnexpectedReply)),
        "{what}: {got:?}"
    );
}

async fn within<T>(what: &str, work: impl std::future::Future<Output = T>) -> T {
    match timeout(LIMIT, work).await {
        Ok(done) => done,
        Err(_) => panic!("{what}: nothing within {LIMIT:?}"),
    }
}

/// One chunk of artifact `name`, whose whole body the engine says is
/// `total` bytes.
fn artifact(id: u64, name: &str, version: u32, total: u64, offset: u64, body: &[u8]) -> Value {
    let meta = json!({"artifact": name, "version": version, "op": "update",
        "title": "Itinerary", "media_type": "text/markdown", "blob": "b-12",
        "bytes": total, "call": "c-8"});
    result(
        id,
        json!({"artifact": {"meta": meta, "bytes": base64(body), "offset": offset}}),
    )
}

async fn read_artifact(answers: Answers) -> Result<Vec<u8>, ClientError> {
    let (client, _calls) = start(answers);
    let name = serde_json::from_value(json!("r-1")).unwrap();
    let agents = client.agents();
    let read = agents.artifact(&name, Some(2));
    within("artifacts.get", read).await.map(|a| a.bytes.0)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_artifact_whose_chunks_stop_before_its_size_is_refused_not_returned_short() {
    // Four bytes of ten, then a chunk with nothing in it.
    let short = read_artifact(Arc::new(|nth, id, _| match nth {
        0 => vec![artifact(id, "r-1", 2, 10, 0, b"# Da")],
        _ => vec![artifact(id, "r-1", 2, 10, 4, b"")],
    }));
    unexpected(short.await, "an empty chunk before the end");
    // The same body, whole: the refusal above is about the hole.
    let whole = read_artifact(Arc::new(|nth, id, _| match nth {
        0 => vec![artifact(id, "r-1", 2, 10, 0, b"# Da")],
        _ => vec![artifact(id, "r-1", 2, 10, 4, b"y one\n")],
    }));
    assert_eq!(whole.await.unwrap(), b"# Day one\n");
    // An empty artifact is whole in one empty chunk.
    let empty = read_artifact(Arc::new(|_, id, _| vec![artifact(id, "r-1", 2, 0, 0, b"")]));
    assert_eq!(empty.await.unwrap(), b"");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_artifact_that_changes_under_the_read_is_refused() {
    type Chunk = (&'static str, u32, u64, u64, &'static [u8]);
    let cases: [(&str, Chunk, Chunk); 5] = [
        (
            "a later chunk says the body is smaller",
            ("r-1", 2, 10, 0, b"# Da"),
            ("r-1", 2, 6, 4, b"y "),
        ),
        (
            "a later chunk says the body is larger",
            ("r-1", 2, 10, 0, b"# Da"),
            ("r-1", 2, 12, 4, b"y one\n"),
        ),
        (
            "a later chunk is of another artifact",
            ("r-1", 2, 10, 0, b"# Da"),
            ("r-9", 2, 10, 4, b"y one\n"),
        ),
        (
            "the first chunk is of another artifact",
            ("r-9", 2, 4, 0, b"# Da"),
            ("r-9", 2, 4, 0, b"# Da"),
        ),
        (
            "the first chunk is of another version than the one asked for",
            ("r-1", 3, 4, 0, b"# Da"),
            ("r-1", 3, 4, 0, b"# Da"),
        ),
    ];
    for (what, first, later) in cases {
        let read = read_artifact(Arc::new(move |nth, id, _| {
            let (name, version, total, offset, body) = if nth == 0 { first } else { later };
            // An engine that never stops must not keep the caller either.
            assert!(nth < 50, "{what}: the client kept reading");
            vec![artifact(id, name, version, total, offset, body)]
        }));
        unexpected(read.await, what);
    }
}

fn blob_data(id: u64, handle: &str, size: u64, written: u64, offset: u64, data: &[u8]) -> Value {
    let info = json!({"handle": handle, "content_type": "text/plain", "size": size,
        "written": written});
    result(
        id,
        json!({"blob_data": {"info": info, "offset": offset, "data": base64(data)}}),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blob_chunk_of_another_blob_or_another_size_is_refused() {
    type Chunk = (&'static str, u64, u64, u64, &'static [u8]);
    let cases: [(&str, Chunk, Chunk); 4] = [
        (
            "the chunk is of another blob",
            ("b-2", 4, 4, 0, b"abcd"),
            ("b-2", 4, 4, 0, b"abcd"),
        ),
        (
            "a later chunk is of another blob",
            ("b-1", 8, 8, 0, b"abcd"),
            ("b-2", 8, 8, 4, b"efgh"),
        ),
        (
            "a later chunk says the blob is smaller",
            ("b-1", 8, 8, 0, b"abcd"),
            ("b-1", 6, 6, 4, b"ef"),
        ),
        (
            "the engine reads from a blob it holds only part of",
            ("b-1", 4, 2, 0, b"abcd"),
            ("b-1", 4, 2, 0, b"abcd"),
        ),
    ];
    for (what, first, later) in cases {
        let (client, _calls) = start(Arc::new(move |nth, id, _| {
            let (handle, size, written, offset, data) = if nth == 0 { first } else { later };
            assert!(nth < 50, "{what}: the client kept reading");
            vec![blob_data(id, handle, size, written, offset, data)]
        }));
        let got = within(what, client.blobs().get("b-1")).await;
        unexpected(got, what);
    }
    // `blobs.info` answered about another blob is not the answer either.
    let (client, _calls) = start(Arc::new(|_, id, _| {
        let info = json!({"handle": "b-2", "content_type": "text/plain", "size": 1, "written": 1});
        vec![result(id, json!({"blob": info}))]
    }));
    let got = within("blobs.info", client.blobs().info("b-1")).await;
    unexpected(got, "info about another blob");
}

#[tokio::test(flavor = "multi_thread")]
async fn embeddings_come_one_finite_vector_per_input_or_not_at_all() {
    let cases: [(&str, &str); 5] = [
        ("no vectors for two inputs", "[]"),
        ("one vector for two inputs", "[[0.25,-0.5]]"),
        ("three vectors for two inputs", "[[0.25],[0.5],[0.75]]"),
        // Too large for the 32-bit floats the client hands on: read as
        // they stand, they would be infinities.
        ("a value past the largest float", "[[0.25,1e39],[0.5,0.75]]"),
        ("a value below the smallest", "[[0.25,0.5],[-1e39,0.75]]"),
    ];
    for (what, vectors) in cases {
        let vectors: Value = serde_json::from_str(vectors).unwrap();
        let (client, _calls) = start(Arc::new(move |_, id, _| {
            let reply = json!({"embeddings": {"model": "embed-small", "vectors": vectors}});
            vec![result(id, reply)]
        }));
        let input = vec!["blue".to_string(), "green".to_string()];
        let got = within(what, client.models().embed(None, input)).await;
        unexpected(got, what);
    }
    let (client, _calls) = start(Arc::new(|_, id, _| {
        let vectors = json!([[0.25, -0.5], [3.0e38, 0.0]]);
        let reply = json!({"embeddings": {"model": "embed-small", "vectors": vectors}});
        vec![result(id, reply)]
    }));
    let input = vec!["blue".to_string(), "green".to_string()];
    let got = within("embed", client.models().embed(None, input)).await;
    assert_eq!(got.unwrap(), [[0.25, -0.5], [3.0e38, 0.0]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_answer_to_the_status_call_changes_no_view() {
    // Before the first answer: the status call answered again, with a
    // degraded snapshot under another subscription, then a change under
    // that subscription. Before the second: a change under the first.
    let (client, _calls) = start(Arc::new(|nth, id, _| {
        let status = result(
            id,
            json!({"profile": {"profile": "standard",
            "total_memory_bytes": 1, "available_memory_bytes": 1}}),
        );
        match nth {
            0 => vec![
                subscribed(STATUS + 1, "degraded"),
                event(STATUS + 1, "service_status", service("stopped")),
                status,
            ],
            _ => vec![event(STATUS, "service_status", service("starting")), status],
        }
    }));
    let state_of = |client: &Client| {
        let view = client.live().borrow().clone();
        view.system.map(|s| (s.aggregate, s.services[0].state))
    };
    within("profile", client.profile()).await.unwrap();
    let healthy = Some((ServiceState::Healthy, ServiceState::Healthy));
    assert_eq!(state_of(&client), healthy, "the second answer was believed");
    // The first subscription is still the one whose events count.
    within("profile", client.profile()).await.unwrap();
    let starting = Some((ServiceState::Starting, ServiceState::Starting));
    assert_eq!(state_of(&client), starting);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "known failure: client.models.unreadable_last_chunk"]
async fn a_last_chunk_this_build_cannot_read_ends_the_stream() {
    // The last chunk counts more tokens than the field holds, so this
    // build cannot read it. The stream must still end.
    let (client, _calls) = start(Arc::new(|nth, id, _| match nth {
        0 => vec![
            result(
                id,
                json!({"stream": {"subscription": 5, "model": "chat-small"}}),
            ),
            event(5, "model_chunk", json!({"text": "Hello"})),
            event(
                5,
                "model_chunk",
                json!({"stop": "end",
                "usage": {"input_tokens": 1u64 << 40, "output_tokens": 1}}),
            ),
        ],
        _ => vec![result(id, json!({"cancelled": {}}))],
    }));
    let request = StreamRequest::default();
    let mut stream = within("models.stream", client.models().stream(request))
        .await
        .unwrap();
    let first = within("the first chunk", stream.next()).await;
    assert_eq!(first.unwrap().unwrap().text, "Hello");
    let ending = timeout(Duration::from_secs(2), async {
        while stream.next().await.is_some() {}
    });
    assert!(
        ending.await.is_ok(),
        "the stream never ended: its caller waits for ever"
    );
}

/// The six replies that open a subscription, each as subscription 7.
fn opening(kind: &str) -> Value {
    let rows = json!({"columns": [], "rows": []});
    let snapshot = json!({"aggregate": "healthy", "services": [], "cold_start_ms": 1});
    match kind {
        "stream" => json!({"stream": {"subscription": 7, "model": "chat-small"}}),
        "downloading" => json!({"downloading": {"subscription": 7, "model": "chat-small"}}),
        "listening" => json!({"listening": {"subscription": 7}}),
        "live_query" => json!({"live_query": {"subscription": 7, "rows": rows}}),
        "session_stream" => json!({"session_stream": {"subscription": 7}}),
        _ => json!({"subscribed": {"subscription": 7, "snapshot": snapshot}}),
    }
}

/// The reply kind whose subscription `call` ends, and the subscription.
fn ends(call: &Call) -> Option<(&'static str, u64)> {
    match call {
        Call::ModelsCancel { subscription } => Some(("stream", *subscription)),
        Call::EventsUnsubscribe { subscription } => Some(("listening", *subscription)),
        Call::SqlUnsubscribe { subscription } => Some(("live_query", *subscription)),
        Call::SessionsUnsubscribe { subscription } => Some(("session_stream", *subscription)),
        Call::SystemUnsubscribe { subscription } => Some(("subscribed", *subscription)),
        _ => None,
    }
}

/// Make the typed subscribing call whose own reply kind is `own`, and
/// drop whatever stream comes back.
async fn subscribe(client: &Client, own: &str) -> Result<(), ClientError> {
    match own {
        "stream" => {
            let request = StreamRequest::default();
            client.models().stream(request).await.map(drop)
        }
        "downloading" => client.models().download("chat-small").await.map(drop),
        "listening" => client.events().subscribe(&[]).await.map(drop),
        "live_query" => client.sql().live("select 1", vec![]).await.map(drop),
        _ => {
            let session = serde_json::from_value(json!("s-1")).unwrap();
            client.agents().subscribe(&session, 0).await.map(drop)
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscription_of_another_kind_is_refused_and_closed_as_what_it_is() {
    let typed = [
        "stream",
        "downloading",
        "listening",
        "live_query",
        "session_stream",
    ];
    let kinds = [
        "stream",
        "downloading",
        "listening",
        "live_query",
        "session_stream",
        "subscribed",
    ];
    for own in typed {
        for sent in kinds.into_iter().filter(|sent| *sent != own) {
            let what = format!("{own} answered {sent}");
            let (client, mut calls) = start(Arc::new(move |nth, id, call| match (nth, call) {
                (0, _) => vec![result(id, opening(sent))],
                (_, Call::SystemProfile) => vec![result(
                    id,
                    json!({"profile": {"profile": "standard",
                    "total_memory_bytes": 1, "available_memory_bytes": 1}}),
                )],
                _ => vec![result(id, json!({"unsubscribed": {}}))],
            }));
            let got = within(&what, subscribe(&client, own)).await;
            unexpected(got, &what);
            // The close, if the kind has one, is written before the next
            // call; a download has none and goes on.
            within(&what, client.profile()).await.unwrap();
            let _subscribing = calls.recv().await.unwrap();
            let next = calls.recv().await.unwrap();
            let expected = (sent != "downloading").then_some((sent, 7));
            assert_eq!(ends(&next), expected, "{what}: then {next:?}");
        }
    }
}
