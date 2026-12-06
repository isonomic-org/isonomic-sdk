// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The client's routing against a reference model. Any run of streams
//! opened under ids the engine chooses (the smallest, the largest, one
//! past what a float holds, ids used again once free), events of every
//! kind sent under every id, and streams dropped in between: each stream
//! must see exactly the events sent under its id while it was open, in
//! order, up to its own kind's last event, and the engine must be asked
//! to close exactly the streams that were dropped while still open, by
//! their own method and under their own token. In memory only.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, Connector, Options, Subscription};
use isonomic_proto::agents::{SessionId, SubscribeSession};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::models::DownloadModel;
use isonomic_proto::{Call, ClientMessage, Event, SqlValue, Token, PROTOCOL_VERSION};
use proptest::prelude::*;
use serde_json::{json, Value};
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

/// Subscription ids the engine hands out. 900 is the status stream's.
const IDS: [u64; 8] = [0, 1, 2, 3, 4, 901, (1 << 53) + 1, u64::MAX];
const KINDS: usize = 6;
const TEMPLATES: usize = 8;

type Seen = (Option<Token>, Call);

/// What the test tells the engine end.
#[derive(Default)]
struct Orders {
    /// The id to open for each subscribing call to come, by kind.
    openings: VecDeque<(usize, u64)>,
    /// Event frames to write before the next answer.
    events: Vec<Value>,
}

fn snapshot() -> Value {
    json!({"aggregate": "healthy", "services": [], "cold_start_ms": 1})
}

fn opening(kind: usize, subscription: u64) -> Value {
    let rows = json!({"columns": [], "rows": []});
    match kind {
        0 => json!({"subscribed": {"subscription": subscription, "snapshot": snapshot()}}),
        1 => json!({"stream": {"subscription": subscription, "model": "chat-small"}}),
        2 => json!({"downloading": {"subscription": subscription, "model": "chat-medium"}}),
        3 => json!({"listening": {"subscription": subscription}}),
        4 => json!({"live_query": {"subscription": subscription, "rows": rows}}),
        _ => json!({"session_stream": {"subscription": subscription}}),
    }
}

fn subscribing(kind: usize) -> Call {
    match kind {
        0 => Call::SystemSubscribe,
        1 => Call::ModelsStream(serde_json::from_value(json!({"messages": []})).unwrap()),
        2 => Call::ModelsDownload(DownloadModel {
            model: "chat-medium".into(),
        }),
        3 => Call::EventsSubscribe {
            topics: Vec::new(),
            app: None,
        },
        4 => Call::SqlSubscribe {
            sql: "select 1".into(),
            params: Vec::<SqlValue>::new(),
            schema: Some("notes".into()),
        },
        _ => Call::SessionsSubscribe(SubscribeSession {
            session: SessionId::new("s-1"),
            from_seq: 0,
        }),
    }
}

/// The close of a stream of `kind`; a download has none.
fn close_of(kind: usize, subscription: u64) -> Option<Call> {
    match kind {
        0 => Some(Call::SystemUnsubscribe { subscription }),
        1 => Some(Call::ModelsCancel { subscription }),
        2 => None,
        3 => Some(Call::EventsUnsubscribe { subscription }),
        4 => Some(Call::SqlUnsubscribe { subscription }),
        _ => Some(Call::SessionsUnsubscribe { subscription }),
    }
}

/// The template that is the last event of a stream of `kind`.
fn last_of(kind: usize) -> Option<usize> {
    [None, Some(3), Some(5), None, None, Some(7)][kind]
}

/// Event `template` numbered `n`, as the engine writes it under an id.
fn event(subscription: u64, template: usize, n: u64) -> Value {
    let text = n.to_string();
    let (kind, data) = match template {
        0 => ("app_event", json!({"topic": "t", "data": n})),
        1 => (
            "rows_changed",
            json!({"columns": [{"name": "n", "type": "integer"}], "rows": [[n]]}),
        ),
        2 => ("model_chunk", json!({"text": text})),
        3 => ("model_chunk", json!({"text": text, "stop": "end"})),
        4 => (
            "download_progress",
            json!({"model": "m", "received_bytes": n}),
        ),
        5 => (
            "download_progress",
            json!({"model": "m", "received_bytes": n, "outcome": "installed"}),
        ),
        6 => (
            "live_delta",
            json!({"session": "s-1", "turn": "t-1", "step": "p-1", "after_seq": 0,
                   "block": 0, "kind": "text", "text": text}),
        ),
        _ => (
            "session_ended",
            json!({"session": text, "reason": "purged"}),
        ),
    };
    json!({"type": "event", "subscription": subscription, "event": kind, "data": data})
}

/// The template and number of an event a stream delivered.
fn read(event: &Event) -> (usize, u64) {
    let number = |text: &str| text.parse().expect("a numbered event");
    match event {
        Event::AppEvent(e) => (0, e.data.0.as_u64().unwrap()),
        Event::RowsChanged(rows) => match rows.rows[0][0] {
            SqlValue::Int(n) => (1, n as u64),
            _ => panic!("a row that was not sent"),
        },
        Event::ModelChunk(chunk) if chunk.stop.is_none() => (2, number(&chunk.text)),
        Event::ModelChunk(chunk) => (3, number(&chunk.text)),
        Event::DownloadProgress(p) if p.outcome.is_none() => (4, p.received_bytes),
        Event::DownloadProgress(p) => (5, p.received_bytes),
        Event::LiveDelta(delta) => (6, number(&delta.text)),
        Event::SessionEnded(end) => (7, number(end.session.as_str())),
        other => panic!("an event that was not sent: {other:?}"),
    }
}

async fn serve(
    mut engine: DuplexStream,
    orders: Arc<Mutex<Orders>>,
    seen: mpsc::UnboundedSender<Seen>,
) {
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
        let mut frames = Vec::new();
        let result = match (id, &call) {
            (0, _) => json!({"subscribed": {"subscription": 900, "snapshot": snapshot()}}),
            // The marker: everything ordered so far goes out before it.
            (_, Call::SystemStatus) => {
                frames = std::mem::take(&mut orders.lock().unwrap().events);
                json!({"status": snapshot()})
            }
            _ if subscribing_call(&call) => {
                let (kind, subscription) = orders.lock().unwrap().openings.pop_front().unwrap();
                opening(kind, subscription)
            }
            _ => json!({"unsubscribed": {}}),
        };
        if id != 0 {
            let _ = seen.send((token, call));
        }
        frames.push(json!({"type": "response", "id": id, "result": result}));
        for frame in frames {
            if write_message(&mut engine, &frame).await.is_err() {
                return;
            }
        }
    }
}

/// One step of a run.
#[derive(Debug, Clone)]
enum Step {
    /// Open a stream of this kind under this id, as this caller.
    Open {
        kind: usize,
        id: usize,
        caller: usize,
    },
    /// Send an event of this template under this id.
    Send { id: usize, template: usize },
    /// Drop the stream under this id, if one is held.
    Drop { id: usize },
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let id = 0..IDS.len();
    let step = prop_oneof![
        2 => (0..KINDS, id.clone(), 0..3usize)
            .prop_map(|(kind, id, caller)| Step::Open { kind, id, caller }),
        6 => (id.clone(), 0..TEMPLATES).prop_map(|(id, template)| Step::Send { id, template }),
        1 => id.prop_map(|id| Step::Drop { id }),
    ];
    proptest::collection::vec(step, 1..70)
}

/// A stream the test holds, and what the model says of it.
struct Held {
    stream: Subscription,
    kind: usize,
    token: Option<Token>,
    /// Still open at the engine: no last event of its kind was sent.
    open: bool,
    expected: Vec<(usize, u64)>,
}

/// Make the marker call, then check every held stream delivered exactly
/// what the model expects and the engine saw exactly `closes`.
async fn settle(
    client: &Client,
    held: &mut BTreeMap<u64, Held>,
    calls: &mut mpsc::UnboundedReceiver<Seen>,
    closes: &mut Vec<Seen>,
) -> Result<(), TestCaseError> {
    client.status().await.unwrap();
    let mut seen = Vec::new();
    loop {
        let next = timeout(LIMIT, calls.recv()).await.expect("no marker call");
        match next.expect("the engine is gone") {
            (None, Call::SystemStatus) => break,
            (_, call) if subscribing_call(&call) => {}
            other => seen.push(other),
        }
    }
    let key = |seen: &Seen| format!("{:?}", seen.1);
    seen.sort_by_key(key);
    closes.sort_by_key(key);
    prop_assert_eq!(&seen, &*closes, "the closes the engine saw");
    closes.clear();
    for (id, held) in held.iter_mut() {
        for expected in held.expected.drain(..) {
            let got = timeout(LIMIT, held.stream.next()).await;
            let got = got.expect("an event the model expects never came");
            prop_assert_eq!(got.as_ref().map(read), Some(expected), "stream {}", id);
        }
        // Nothing more: an ended stream says so, an open one is quiet.
        let more = tokio::task::unconstrained(held.stream.next());
        let more = timeout(Duration::ZERO, more).await;
        match held.open {
            true => prop_assert!(more.is_err(), "stream {} got {:?}", id, more),
            false => prop_assert!(matches!(more, Ok(None)), "stream {} got {:?}", id, more),
        }
    }
    Ok(())
}

fn subscribing_call(call: &Call) -> bool {
    (0..KINDS)
        .any(|kind| std::mem::discriminant(&subscribing(kind)) == std::mem::discriminant(call))
}

async fn run(steps: Vec<Step>) -> Result<(), TestCaseError> {
    let orders = Arc::new(Mutex::new(Orders::default()));
    let (seen, mut calls) = mpsc::unbounded_channel();
    let for_engine = orders.clone();
    let connector: Connector = Arc::new(move || {
        let (orders, seen) = (for_engine.clone(), seen.clone());
        Box::pin(async move {
            let (client, engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(serve(engine, orders, seen));
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let options = Options::new("routing-model-test");
    let client = Client::start(&tokio::runtime::Handle::current(), connector, options);
    let mut live = client.live();
    let connected = live.wait_for(|view| view.system.is_some());
    timeout(LIMIT, connected)
        .await
        .expect("never connected")
        .unwrap();
    let tokens = [
        None,
        Some(Token::new("token-a")),
        Some(Token::new("token-b")),
    ];

    let mut held: BTreeMap<u64, Held> = BTreeMap::new();
    let mut closes: Vec<Seen> = Vec::new();
    for (n, step) in steps.into_iter().enumerate() {
        match step {
            // The engine gives out an id only while no stream holds it.
            Step::Open { kind, id, caller } if !held.get(&IDS[id]).is_some_and(|h| h.open) => {
                settle(&client, &mut held, &mut calls, &mut closes).await?;
                let id = IDS[id];
                held.remove(&id);
                orders.lock().unwrap().openings.push_back((kind, id));
                let token = tokens[caller].clone();
                let (reply, stream) = match &token {
                    Some(token) => {
                        client
                            .scoped(token.clone())
                            .subscribe(subscribing(kind))
                            .await
                    }
                    None => client.subscribe(subscribing(kind)).await,
                }
                .unwrap();
                prop_assert_eq!(reply.opened_subscription(), Some(id));
                prop_assert_eq!(stream.id(), id);
                let (open, expected) = (true, Vec::new());
                held.insert(
                    id,
                    Held {
                        stream,
                        kind,
                        token,
                        open,
                        expected,
                    },
                );
            }
            Step::Open { .. } => {}
            Step::Send { id, template } => {
                let id = IDS[id];
                orders
                    .lock()
                    .unwrap()
                    .events
                    .push(event(id, template, n as u64));
                if let Some(stream) = held.get_mut(&id).filter(|h| h.open) {
                    stream.expected.push((template, n as u64));
                    stream.open = last_of(stream.kind) != Some(template);
                }
            }
            Step::Drop { id } => {
                settle(&client, &mut held, &mut calls, &mut closes).await?;
                if let Some(stream) = held.remove(&IDS[id]) {
                    let close = close_of(stream.kind, IDS[id]).filter(|_| stream.open);
                    closes.extend(close.map(|call| (stream.token.clone(), call)));
                }
            }
        }
    }
    settle(&client, &mut held, &mut calls, &mut closes).await?;
    // Whatever is still held is dropped at once, and closed if open.
    for (id, stream) in std::mem::take(&mut held) {
        let close = close_of(stream.kind, id).filter(|_| stream.open);
        closes.extend(close.map(|call| (stream.token.clone(), call)));
    }
    settle(&client, &mut held, &mut calls, &mut closes).await
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_run_of_streams_events_and_drops_matches_the_routing_model(steps in steps()) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        runtime.block_on(run(steps))?;
    }
}
