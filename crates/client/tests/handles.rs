// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the client owes the engine when its handles go away: a stream
//! that held the last handle, a raw subscription dropped by its caller,
//! callers abandoned in their hundreds, and the runtime itself taken from
//! under the task. In memory only: a script drives each engine end.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    Call, ClientMessage, Outcome, Reply, Rows, ServerMessage, ServiceState, StreamRequest,
    SystemStatus, Token, PROTOCOL_VERSION,
};
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

/// What the engine end saw: a call and its token, or the connection's end.
#[derive(Debug)]
enum Seen {
    Call(Option<Token>, Call),
    End,
}

type Script = Arc<dyn Fn(DuplexStream) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

fn connector(script: Script) -> Connector {
    Arc::new(move || {
        let script = script.clone();
        Box::pin(async move {
            let (client, engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(script(engine));
            Ok(Box::new(client) as BoxedStream)
        })
    })
}

fn start(connector: Connector, runtime: &tokio::runtime::Handle) -> Client {
    let mut options = Options::new("handles-test");
    options.reconnect_min = Duration::from_millis(1);
    options.reconnect_max = Duration::from_millis(5);
    Client::start(runtime, connector, options)
}

fn empty_status() -> SystemStatus {
    SystemStatus {
        aggregate: ServiceState::Healthy,
        services: Vec::new(),
        cold_start_ms: None,
    }
}

/// The reply that opens subscription `id + 1000` for a subscribing call,
/// `Unsubscribed` for a closing one, and the status for anything else.
fn reply_to(id: u64, call: &Call) -> Reply {
    let subscription = id + 1000;
    match call {
        Call::EventsSubscribe { .. } => Reply::Listening { subscription },
        Call::SqlSubscribe { .. } => Reply::LiveQuery {
            subscription,
            rows: Rows::default(),
        },
        Call::ModelsStream(_) => Reply::Stream {
            subscription,
            model: "chat-small".into(),
        },
        Call::SessionsSubscribe(_) => Reply::SessionStream { subscription },
        Call::SystemSubscribe => Reply::Subscribed {
            subscription,
            snapshot: empty_status(),
        },
        Call::ModelsDownload(download) => Reply::Downloading {
            subscription,
            model: download.model.clone(),
            total_bytes: None,
        },
        Call::EventsUnsubscribe { .. }
        | Call::SqlUnsubscribe { .. }
        | Call::SessionsUnsubscribe { .. }
        | Call::SystemUnsubscribe { .. } => Reply::Unsubscribed {},
        Call::ModelsCancel { .. } => Reply::Cancelled {},
        _ => Reply::Status(empty_status()),
    }
}

/// An engine that greets, answers every call with [`reply_to`] and tells
/// `seen` each call and each connection's end.
fn recording(seen: mpsc::UnboundedSender<Seen>) -> Script {
    Arc::new(move |mut engine| {
        let seen = seen.clone();
        Box::pin(async move {
            let _hello = read_frame(&mut engine).await.unwrap().unwrap();
            let welcome = ServerMessage::Welcome {
                version: PROTOCOL_VERSION,
                engine: "scripted".into(),
                schema: None,
            };
            write_message(&mut engine, &welcome).await.unwrap();
            while let Ok(Some(body)) = read_frame(&mut engine).await {
                let FromClient::Message(ClientMessage::Request { id, token, call }) =
                    decode_client(&body)
                else {
                    continue;
                };
                let reply = ServerMessage::Response {
                    id,
                    outcome: Outcome::Result(reply_to(id, &call)),
                };
                if id != 0 {
                    let _ = seen.send(Seen::Call(token, call));
                }
                if write_message(&mut engine, &reply).await.is_err() {
                    break;
                }
            }
            let _ = seen.send(Seen::End);
        })
    })
}

async fn next(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Seen {
    timeout(LIMIT, seen.recv())
        .await
        .expect("the engine saw nothing more")
        .expect("the engine script ended")
}

async fn connected(client: &Client) {
    let mut live = client.live();
    timeout(LIMIT, live.wait_for(|l| l.connected))
        .await
        .unwrap()
        .unwrap();
}

/// The subscription a closing call names.
fn closed(call: &Call) -> Option<u64> {
    match call {
        Call::EventsUnsubscribe { subscription }
        | Call::SqlUnsubscribe { subscription }
        | Call::SessionsUnsubscribe { subscription }
        | Call::SystemUnsubscribe { subscription }
        | Call::ModelsCancel { subscription } => Some(*subscription),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_that_held_the_last_handle_is_closed_before_the_connection_ends() {
    // Every other handle goes first, so dropping the stream both asks for
    // the close and ends the client. The close must still go out, every
    // time: here, 150 times over.
    for round in 0..150 {
        let (tell, mut seen) = mpsc::unbounded_channel();
        let client = start(
            connector(recording(tell)),
            &tokio::runtime::Handle::current(),
        );
        connected(&client).await;
        let stream = client.events().subscribe(&[]).await.unwrap();
        let id = stream.subscription();
        assert!(matches!(next(&mut seen).await, Seen::Call(None, _)));
        drop(client);
        drop(stream);
        match next(&mut seen).await {
            Seen::Call(None, Call::EventsUnsubscribe { subscription }) => {
                assert_eq!(subscription, id)
            }
            other => panic!("round {round}: the stream was not closed: {other:?}"),
        }
        assert!(matches!(next(&mut seen).await, Seen::End));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_dropped_before_a_call_is_closed_before_that_call_is_sent() {
    // A caller that drops a stream and then calls may count on the
    // subscription being gone by the time its call is answered: the close
    // was asked for first, so it is written first. 400 times on one
    // connection, with a second caller keeping the queue busy.
    let (tell, mut seen) = mpsc::unbounded_channel();
    let client = start(
        connector(recording(tell)),
        &tokio::runtime::Handle::current(),
    );
    connected(&client).await;
    let busy = {
        let client = client.clone();
        tokio::spawn(async move {
            while client.profile().await.is_err() {
                tokio::task::yield_now().await;
            }
        })
    };
    for round in 0..400 {
        let stream = client.events().subscribe(&[]).await.unwrap();
        let id = stream.subscription();
        drop(stream);
        client.logs("postgres", Some(round)).await.ok();
        // What the engine saw since: the close, then the call.
        let mut order = Vec::new();
        loop {
            match next(&mut seen).await {
                Seen::Call(_, Call::EventsUnsubscribe { subscription }) => {
                    assert_eq!(subscription, id);
                    order.push("close");
                }
                Seen::Call(_, Call::SystemLogs { .. }) => {
                    order.push("call");
                    break;
                }
                Seen::Call(..) => {}
                Seen::End => panic!("the connection ended"),
            }
        }
        assert_eq!(order, ["close", "call"], "round {round}");
    }
    busy.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_raw_subscription_dropped_by_its_caller_is_closed_with_its_own_method_and_token() {
    let (tell, mut seen) = mpsc::unbounded_channel();
    let client = start(
        connector(recording(tell)),
        &tokio::runtime::Handle::current(),
    );
    connected(&client).await;
    let token = Token::new("tok-raw-1");
    let app = client.scoped(token.clone());
    let session: Call = serde_json::from_value(serde_json::json!({
        "method": "sessions.subscribe", "params": {"session": "s-1"}
    }))
    .unwrap();
    let opening = [
        Call::EventsSubscribe {
            topics: Vec::new(),
            app: None,
        },
        Call::SqlSubscribe {
            sql: "select 1".into(),
            params: Vec::new(),
            schema: None,
        },
        Call::ModelsStream(StreamRequest::default()),
        session,
        Call::SystemSubscribe,
    ];
    for (round, call) in opening.into_iter().enumerate() {
        // Once as the shell, once under an app's token.
        let as_app = round % 2 == 0;
        let (reply, subscription) = match as_app {
            true => app.subscribe(call.clone()).await.unwrap(),
            false => client.subscribe(call.clone()).await.unwrap(),
        };
        let expected = reply_to(subscription.id() - 1000, &call);
        assert_eq!(reply, expected);
        assert!(matches!(next(&mut seen).await, Seen::Call(_, c) if c == call));
        let id = subscription.id();
        drop(subscription);
        let Seen::Call(by, closing) = next(&mut seen).await else {
            panic!("the connection ended instead of closing {call:?}");
        };
        assert_eq!(closed(&closing), Some(id), "{call:?} closed by {closing:?}");
        assert_eq!(by, as_app.then(|| token.clone()), "{closing:?}");
        // Each kind by its own interface's method.
        let same_interface = closing.interface() == call.interface();
        assert!(same_interface, "{call:?} closed by {closing:?}");
    }
    // A download belongs to the engine: dropping its follower closes
    // nothing, and the next thing the engine hears is the next call.
    let download: Call = serde_json::from_value(serde_json::json!({
        "method": "models.download", "params": {"model": "chat-small"}
    }))
    .unwrap();
    let (_, following) = client.subscribe(download.clone()).await.unwrap();
    assert!(matches!(next(&mut seen).await, Seen::Call(None, c) if c == download));
    drop(following);
    client.status().await.unwrap();
    assert!(matches!(
        next(&mut seen).await,
        Seen::Call(None, Call::SystemStatus)
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hundreds_of_subscribers_abandoned_mid_call_leave_no_subscription_open() {
    const CALLERS: usize = 400;
    let (tell, mut seen) = mpsc::unbounded_channel();
    let client = start(
        connector(recording(tell)),
        &tokio::runtime::Handle::current(),
    );
    connected(&client).await;
    // Each caller subscribes and is abandoned after a different short
    // wait: some before the call is sent, some before the reply, some
    // with the stream in hand (kept or dropped).
    let mut callers = Vec::new();
    for n in 0..CALLERS {
        let client = client.clone();
        callers.push(tokio::spawn(async move {
            let patience = Duration::from_micros((n as u64 * 37) % 900);
            let events = client.events();
            match timeout(patience, events.subscribe(&[])).await {
                Ok(Ok(stream)) if n % 3 == 0 => Some(stream),
                _ => None,
            }
        }));
    }
    let mut kept = Vec::new();
    for caller in callers {
        kept.extend(caller.await.unwrap());
    }
    // A last call marks the end of what the callers caused: closes are
    // written before the next call is read.
    client.profile().await.ok();
    client.status().await.unwrap();
    let mut open = std::collections::BTreeSet::new();
    let mut opened = 0usize;
    loop {
        match next(&mut seen).await {
            Seen::Call(_, Call::EventsSubscribe { .. }) => opened += 1,
            Seen::Call(_, Call::SystemStatus) => break,
            Seen::Call(_, call) => {
                if let Some(subscription) = closed(&call) {
                    open.insert(subscription);
                }
            }
            Seen::End => panic!("the connection ended"),
        }
    }
    // `open` holds what was closed; what the engine opened and nobody
    // closed must be exactly the streams still in hand.
    let held: std::collections::BTreeSet<u64> = kept.iter().map(|s| s.subscription()).collect();
    assert_eq!(held.len(), kept.len());
    assert!(held.is_disjoint(&open), "a stream in hand was closed");
    assert_eq!(
        opened,
        held.len() + open.len(),
        "{opened} opened, {} held, {} closed",
        held.len(),
        open.len()
    );
}

#[test]
fn a_client_whose_runtime_is_gone_says_disconnected_and_fails_its_calls() {
    // The engine answers the handshake and nothing else, so a call stays
    // pending until the runtime under the client's task is taken away.
    let quiet: Script = Arc::new(|mut engine| {
        Box::pin(async move {
            let _hello = read_frame(&mut engine).await.unwrap().unwrap();
            let welcome = ServerMessage::Welcome {
                version: PROTOCOL_VERSION,
                engine: "scripted".into(),
                schema: None,
            };
            write_message(&mut engine, &welcome).await.unwrap();
            while let Ok(Some(_)) = read_frame(&mut engine).await {}
        })
    });
    let background = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let callers = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let client = start(connector(quiet), background.handle());
    callers.block_on(connected(&client));
    let pending = {
        let client = client.clone();
        callers.spawn(async move { client.status().await })
    };
    callers.block_on(async { tokio::time::sleep(Duration::from_millis(20)).await });
    background.shutdown_timeout(Duration::from_secs(5));
    let answer = callers.block_on(async { timeout(LIMIT, pending).await });
    let answer = answer.unwrap().unwrap();
    assert!(
        matches!(answer, Err(ClientError::Disconnected)),
        "{answer:?}"
    );
    let view = client.live().borrow().clone();
    assert!(!view.connected, "the view still says connected: {view:?}");
    assert_eq!(view.system, None);
    let later = callers.block_on(async { timeout(LIMIT, client.status()).await });
    let later = later.unwrap();
    assert!(matches!(later, Err(ClientError::Disconnected)), "{later:?}");
    // A stream opened before the runtime went ends instead of waiting.
    let events = client.events();
    let stream = callers.block_on(async { timeout(LIMIT, events.subscribe(&[])).await });
    assert!(matches!(stream, Ok(Err(ClientError::Disconnected))));
}
