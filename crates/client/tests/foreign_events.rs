// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Subscriptions the engine and the client could come to disagree about:
//! a last event of another kind sent under a stream's id, and a
//! subscription opened in answer to a call that asked for none. Either
//! way the client must not end up with a subscription that runs on at the
//! engine with no stream to close it. In memory only.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::agents::SessionId;
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{Call, ClientMessage, Event, Reply, StreamRequest, Token, PROTOCOL_VERSION};
use serde_json::{json, Value};
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

/// A call the engine saw: its id, the token it came under, the call.
type Seen = (u64, Option<Token>, Call);
/// What the engine writes for a call with this id: the `result` of its
/// response, then events as `(subscription, kind, data)`.
type Script = Arc<dyn Fn(u64, &Call) -> (Value, Vec<(u64, &'static str, Value)>) + Send + Sync>;

fn start(script: Script) -> (Client, mpsc::UnboundedReceiver<Seen>) {
    let (seen, calls) = mpsc::unbounded_channel();
    let connector: Connector = Arc::new(move || {
        let (script, seen) = (script.clone(), seen.clone());
        Box::pin(async move {
            let (client, engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(serve(engine, script, seen));
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let options = Options::new("foreign-events-test");
    let client = Client::start(&tokio::runtime::Handle::current(), connector, options);
    (client, calls)
}

fn snapshot() -> Value {
    json!({"aggregate": "healthy", "services": [], "cold_start_ms": 1})
}

async fn serve(mut engine: DuplexStream, script: Script, seen: mpsc::UnboundedSender<Seen>) {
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
        let (result, events) = match id {
            0 => (
                json!({"subscribed": {"subscription": 900, "snapshot": snapshot()}}),
                Vec::new(),
            ),
            _ => {
                let _ = seen.send((id, token, call.clone()));
                script(id, &call)
            }
        };
        let mut frames = vec![json!({"type": "response", "id": id, "result": result})];
        frames.extend(events.into_iter().map(|(subscription, kind, data)| {
            json!({"type": "event", "subscription": subscription, "event": kind, "data": data})
        }));
        for frame in frames {
            if write_message(&mut engine, &frame).await.is_err() {
                return;
            }
        }
    }
}

async fn connected(client: &Client) {
    let mut live = client.live();
    timeout(LIMIT, live.wait_for(|view| view.system.is_some()))
        .await
        .expect("the client never connected")
        .unwrap();
}

/// The reply that opens subscription `subscription` as `kind`.
fn opening(kind: &str, subscription: u64) -> Value {
    match kind {
        "subscribed" => {
            json!({"subscribed": {"subscription": subscription, "snapshot": snapshot()}})
        }
        "stream" => json!({"stream": {"subscription": subscription, "model": "chat-small"}}),
        "downloading" => {
            json!({"downloading": {"subscription": subscription, "model": "chat-medium"}})
        }
        "listening" => json!({"listening": {"subscription": subscription}}),
        "live_query" => {
            json!({"live_query": {"subscription": subscription, "rows": {"columns": [], "rows": []}}})
        }
        "session_stream" => json!({"session_stream": {"subscription": subscription}}),
        other => panic!("no opening reply called {other}"),
    }
}

/// The call that closes subscription `subscription` of `kind`; a download
/// has none.
fn close_of(kind: &str, subscription: u64) -> Option<Call> {
    match kind {
        "subscribed" => Some(Call::SystemUnsubscribe { subscription }),
        "stream" => Some(Call::ModelsCancel { subscription }),
        "listening" => Some(Call::EventsUnsubscribe { subscription }),
        "live_query" => Some(Call::SqlUnsubscribe { subscription }),
        "session_stream" => Some(Call::SessionsUnsubscribe { subscription }),
        _ => None,
    }
}

/// The last event of each kind of stream that has one.
fn last_events() -> Vec<(&'static str, Value)> {
    vec![
        ("model_chunk", json!({"stop": "end"})),
        (
            "download_progress",
            json!({"model": "chat-medium", "received_bytes": 1, "outcome": "installed"}),
        ),
        (
            "session_ended",
            json!({"session": "s-1", "reason": "purged"}),
        ),
    ]
}

/// An event of the stream's own kind that is not its last.
fn own_event(kind: &str) -> (&'static str, Value) {
    match kind {
        "stream" => ("model_chunk", json!({"text": "own"})),
        "downloading" => (
            "download_progress",
            json!({"model": "chat-medium", "received_bytes": 7}),
        ),
        "listening" => ("app_event", json!({"topic": "own", "data": 1})),
        "live_query" => (
            "rows_changed",
            json!({"columns": [{"name": "n", "type": "integer"}], "rows": [[8]]}),
        ),
        "session_stream" => (
            "live_delta",
            json!({"session": "s-1", "turn": "t-3", "step": "p-1", "after_seq": 0,
                   "block": 0, "kind": "text", "text": "own"}),
        ),
        _ => (
            "service_status",
            json!({"name": "db", "tier": 1, "state": "healthy", "restart_count": 0}),
        ),
    }
}

/// The kind of stream each subscribing call opens, and its own last event.
fn kind_of(call: &Call) -> Option<(&'static str, Option<&'static str>)> {
    Some(match call {
        Call::SystemSubscribe => ("subscribed", None),
        Call::ModelsStream(_) => ("stream", Some("model_chunk")),
        Call::ModelsDownload(_) => ("downloading", Some("download_progress")),
        Call::EventsSubscribe { .. } => ("listening", None),
        Call::SqlSubscribe { .. } => ("live_query", None),
        Call::SessionsSubscribe(_) => ("session_stream", Some("session_ended")),
        _ => return None,
    })
}

/// An engine that opens `id + 1000` for a subscribing call and at once
/// sends, under that id, the last event of every other kind of stream
/// and then one event of the stream's own kind.
fn foreign_endings() -> Script {
    Arc::new(|id, call| {
        let Some((kind, own_last)) = kind_of(call) else {
            return (json!({"status": snapshot()}), Vec::new());
        };
        let subscription = id + 1000;
        let foreign = last_events()
            .into_iter()
            .filter(|(k, _)| Some(*k) != own_last);
        let own = std::iter::once(own_event(kind));
        let events = foreign.chain(own).map(|(k, data)| (subscription, k, data));
        (opening(kind, subscription), events.collect())
    })
}

/// The calls the engine saw since the last look, up to a status call the
/// test makes as a marker: a close asked for before it is written first.
async fn seen_until_marker(
    client: &Client,
    calls: &mut mpsc::UnboundedReceiver<Seen>,
) -> Vec<Seen> {
    client.status().await.unwrap();
    let mut seen = Vec::new();
    loop {
        let next = timeout(LIMIT, calls.recv()).await.expect("no marker call");
        match next.expect("the engine is gone") {
            (_, None, Call::SystemStatus) => return seen,
            other => seen.push(other),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_event_of_another_kind_of_stream_ends_no_stream() {
    let (client, mut calls) = start(foreign_endings());
    connected(&client).await;
    let token = Token::new("app-token-1");
    let app = client.scoped(token.clone());
    let session = SessionId::new("s-1");
    let request = || -> StreamRequest { serde_json::from_value(json!({"messages": []})).unwrap() };
    let opened = |seen: Vec<Seen>| seen.len();
    let last = |seen: &[Seen]| seen.last().map(|(_, by, call)| (by.clone(), call.clone()));

    // Each typed stream goes on to its own next event, and its drop is
    // still a close at the engine: it was not ended behind its back.
    let mut events = app.events().subscribe(&[]).await.unwrap();
    let got = timeout(LIMIT, events.next()).await.unwrap();
    assert_eq!(got.map(|e| e.topic), Some("own".into()), "event stream");
    let id = events.subscription();
    drop(events);
    let seen = seen_until_marker(&client, &mut calls).await;
    let close = (Some(token.clone()), close_of("listening", id).unwrap());
    assert_eq!(last(&seen), Some(close), "event stream");
    assert_eq!(opened(seen), 2);

    let mut query = app.sql().live("select n from t", Vec::new()).await.unwrap();
    let got = timeout(LIMIT, query.changed()).await.unwrap();
    assert_eq!(got.map(|rows| rows.rows.len()), Some(1), "live query");
    let id = query.subscription();
    drop(query);
    let seen = seen_until_marker(&client, &mut calls).await;
    let close = (Some(token.clone()), close_of("live_query", id).unwrap());
    assert_eq!(last(&seen), Some(close), "live query");

    let mut stream = app.models().stream(request()).await.unwrap();
    let got = timeout(LIMIT, stream.next()).await.unwrap();
    let text = got.map(|chunk| chunk.map(|c| c.text).map_err(|e| e.to_string()));
    assert_eq!(text, Some(Ok("own".into())), "model stream");
    let id = stream.subscription();
    drop(stream);
    let seen = seen_until_marker(&client, &mut calls).await;
    let close = (Some(token.clone()), close_of("stream", id).unwrap());
    assert_eq!(last(&seen), Some(close), "model stream");

    let mut updates = client.agents().subscribe(&session, 0).await.unwrap();
    let got = timeout(LIMIT, updates.next()).await.unwrap();
    let delta = matches!(got, Some(isonomic_client::SessionUpdate::Delta(_)));
    assert!(delta, "session stream: {got:?}");
    let id = updates.subscription();
    drop(updates);
    let seen = seen_until_marker(&client, &mut calls).await;
    let close = (None, close_of("session_stream", id).unwrap());
    assert_eq!(last(&seen), Some(close), "session stream");

    // A download has no close; it must still reach its own progress.
    let mut download = client.models().download("chat-medium").await.unwrap();
    let got = timeout(LIMIT, download.next()).await.unwrap();
    let received = got.map(|p| p.map(|p| p.received_bytes).map_err(|e| e.to_string()));
    assert_eq!(received, Some(Ok(7)), "download");
    drop(download);
    assert_eq!(opened(seen_until_marker(&client, &mut calls).await), 1);

    // A raw subscription carries what was sent under its id, all of it.
    let (_, mut raw) = app.subscribe(Call::SystemSubscribe).await.unwrap();
    let mut kinds = Vec::new();
    for _ in 0..4 {
        let event = timeout(LIMIT, raw.next()).await.unwrap();
        kinds.push(match event.expect("the raw subscription ended early") {
            Event::ModelChunk(_) => "model_chunk",
            Event::DownloadProgress(_) => "download_progress",
            Event::SessionEnded(_) => "session_ended",
            Event::ServiceStatus(_) => "service_status",
            _ => "other",
        });
    }
    let sent = [
        "model_chunk",
        "download_progress",
        "session_ended",
        "service_status",
    ];
    assert_eq!(kinds, sent);
    let id = raw.id();
    drop(raw);
    let seen = seen_until_marker(&client, &mut calls).await;
    let close = (Some(token), close_of("subscribed", id).unwrap());
    assert_eq!(last(&seen), Some(close), "raw subscription");
}

const OPENINGS: [&str; 6] = [
    "subscribed",
    "stream",
    "downloading",
    "listening",
    "live_query",
    "session_stream",
];

#[tokio::test(flavor = "multi_thread")]
async fn a_subscription_opened_for_a_call_that_asked_for_none_is_closed() {
    // The engine answers every call but the marker with the opening
    // reply the test last chose, under subscription `id + 1000`.
    let chosen = Arc::new(Mutex::new("subscribed"));
    let answers = chosen.clone();
    let (client, mut calls) = start(Arc::new(move |id, call| {
        let closing = matches!(
            call,
            Call::SystemUnsubscribe { .. }
                | Call::ModelsCancel { .. }
                | Call::EventsUnsubscribe { .. }
                | Call::SqlUnsubscribe { .. }
                | Call::SessionsUnsubscribe { .. }
        );
        let result = match call {
            Call::SystemStatus => json!({"status": snapshot()}),
            _ if closing => json!({"unsubscribed": {}}),
            _ => opening(*answers.lock().unwrap(), id + 1000),
        };
        (result, Vec::new())
    }));
    connected(&client).await;
    let token = Token::new("app-token-2");
    let app = client.scoped(token.clone());

    for kind in OPENINGS {
        *chosen.lock().unwrap() = kind;
        // Six calls that ask for no subscription, as the shell and as an
        // app, and one made raw, which is given the reply as it came.
        let unexpected = |result: Result<(), ClientError>, what: &str| {
            let refused = matches!(result, Err(ClientError::UnexpectedReply));
            assert!(refused, "{what} answered {kind}: {result:?}");
        };
        unexpected(client.profile().await.map(drop), "profile");
        unexpected(client.connections().list().await.map(drop), "connections");
        unexpected(app.models().list().await.map(drop), "models.list");
        unexpected(
            app.sql().query("select 1", Vec::new()).await.map(drop),
            "sql",
        );
        unexpected(app.blobs().delete("b-1").await, "blobs.delete");
        unexpected(app.agents().presets().await.map(drop), "presets");
        let raw = app.call(Call::ModelsList).await.unwrap();
        let raw_opened = raw.opened_subscription();
        assert!(matches!(
            (&raw, kind),
            (Reply::Subscribed { .. }, "subscribed")
                | (Reply::Stream { .. }, "stream")
                | (Reply::Downloading { .. }, "downloading")
                | (Reply::Listening { .. }, "listening")
                | (Reply::LiveQuery { .. }, "live_query")
                | (Reply::SessionStream { .. }, "session_stream")
        ));

        // Before the next call, each subscription is closed by its own
        // kind's method under the token of the call that opened it.
        let seen = seen_until_marker(&client, &mut calls).await;
        let closes = |seen: &[Seen], closing: bool| -> Vec<(Option<Token>, Call)> {
            let wanted = seen.iter().filter(|(_, _, call)| is_close(call) == closing);
            let mut calls: Vec<_> = wanted
                .filter_map(|(id, by, call)| match closing {
                    true => Some((by.clone(), call.clone())),
                    false => close_of(kind, id + 1000).map(|close| (by.clone(), close)),
                })
                .collect();
            calls.sort_by_key(|(_, call)| format!("{call:?}"));
            calls
        };
        let (sent, owed) = (closes(&seen, true), closes(&seen, false));
        assert_eq!(seen.len() - sent.len(), 7, "{kind}: the calls made");
        assert_eq!(sent, owed, "closes after answers of kind {kind}");
        let by_app = sent.iter().filter(|(by, _)| by.as_ref() == Some(&token));
        let expected = if kind == "downloading" { 0 } else { 5 };
        assert_eq!(
            by_app.count(),
            expected,
            "{kind}: closes under the app's token"
        );
        assert!(raw_opened.is_some());
        // Each close went out before the call made after it.
        let ids = |closing: bool| {
            seen.iter()
                .filter(move |s| is_close(&s.2) == closing)
                .map(|s| s.0)
        };
        for (close, call) in ids(true).zip(ids(false).skip(1)) {
            assert!(
                close < call,
                "{kind}: close {close} was sent after call {call}"
            );
        }
    }
}

fn is_close(call: &Call) -> bool {
    OPENINGS.iter().any(|kind| match (close_of(kind, 0), call) {
        (Some(close), call) => std::mem::discriminant(&close) == std::mem::discriminant(call),
        (None, _) => false,
    })
}
