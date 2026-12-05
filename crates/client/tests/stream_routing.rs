// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Subscriptions against a scripted engine that is fast, noisy or wrong:
//! a reply and its events in one write, frames no client can read between
//! the answers, events after a stream's last, and events for a
//! subscription nobody opened.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, Connector, Options};
use isonomic_proto::frame::encode;
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::models::StopReason;
use isonomic_proto::{
    AppEvent, Call, ClientMessage, Event, Json, ModelChunk, Outcome, Reply, ServerMessage,
    PROTOCOL_VERSION,
};
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::sync::watch;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(5);

type Script = Arc<dyn Fn(DuplexStream) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// A client whose every connection is served by `script`, and how many
/// connections it has opened.
fn client_of(script: Script) -> (Client, watch::Receiver<usize>) {
    let (count, attempts) = watch::channel(0usize);
    let connector: Connector = Arc::new(move || {
        let script = script.clone();
        count.send_modify(|n| *n += 1);
        Box::pin(async move {
            let (client, engine) = tokio::io::duplex(1 << 12);
            tokio::spawn(script(engine));
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let mut options = Options::new("stream-routing-test");
    options.reconnect_min = Duration::from_millis(1);
    options.reconnect_max = Duration::from_millis(5);
    let client = Client::start(&tokio::runtime::Handle::current(), connector, options);
    (client, attempts)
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

async fn next_request(engine: &mut DuplexStream) -> Option<(u64, Call)> {
    loop {
        let body = read_frame(engine).await.ok()??;
        match decode_client(&body) {
            // The client's own status subscription: never answered here.
            FromClient::Message(ClientMessage::Request { id: 0, .. }) => continue,
            FromClient::Message(ClientMessage::Request { id, call, .. }) => {
                return Some((id, call))
            }
            _ => continue,
        }
    }
}

fn answer(id: u64, reply: Reply) -> Vec<u8> {
    let outcome = Outcome::Result(reply);
    encode(&ServerMessage::Response { id, outcome }).unwrap()
}

fn event(subscription: u64, event: Event) -> Vec<u8> {
    encode(&ServerMessage::Event {
        subscription,
        event,
    })
    .unwrap()
}

fn app_event(subscription: u64, n: u64) -> Vec<u8> {
    let event = AppEvent {
        topic: "t".into(),
        data: Json(n.into()),
        sender: None,
    };
    self::event(subscription, Event::AppEvent(event))
}

fn raw(body: &[u8]) -> Vec<u8> {
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(body);
    frame
}

async fn connected(client: &Client) {
    let mut live = client.live();
    timeout(LIMIT, live.wait_for(|l| l.connected))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_and_its_events_in_one_write_all_arrive_in_order() {
    const EVENTS: u64 = 500;
    let (client, _) = client_of(Arc::new(|mut engine| {
        Box::pin(async move {
            greet(&mut engine).await;
            while let Some((id, _)) = next_request(&mut engine).await {
                // No gap between the reply and the first event for the
                // client to register the subscription in.
                let mut burst = answer(id, Reply::Listening { subscription: 9 });
                for n in 0..EVENTS {
                    burst.extend(app_event(9, n));
                }
                let _ = engine.write_all(&burst).await;
            }
        })
    }));
    connected(&client).await;
    let mut stream = client.events().subscribe(&[]).await.unwrap();
    for n in 0..EVENTS {
        let event = timeout(LIMIT, stream.next()).await.unwrap().unwrap();
        assert_eq!(event.data.0, serde_json::json!(n));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn frames_no_client_can_read_between_answers_are_skipped() {
    let (client, attempts) = client_of(Arc::new(|mut engine| {
        Box::pin(async move {
            greet(&mut engine).await;
            while let Some((id, call)) = next_request(&mut engine).await {
                let Call::SystemLogs { service, .. } = call else {
                    panic!("unexpected call {call:?}");
                };
                let noise: [&[u8]; 7] = [
                    b"",
                    b"\xff\xfe\x00",
                    b"[]",
                    b"{}",
                    br#"{"type":"event","subscription":1,"event":"weather","data":{}}"#,
                    br#"{"type":"response","result":{"logs":{"service":"x","lines":[]}}}"#,
                    br#"{"type":"response","id":"1","result":{"deleted":{}}}"#,
                ];
                let mut burst: Vec<u8> = noise.iter().flat_map(|body| raw(body)).collect();
                let lines = vec![format!("for {service}")];
                burst.extend(answer(id, Reply::Logs { service, lines }));
                let _ = engine.write_all(&burst).await;
            }
        })
    }));
    connected(&client).await;
    for name in ["a", "b", "c"] {
        let lines = timeout(LIMIT, client.logs(name, None)).await.unwrap();
        assert_eq!(lines.unwrap(), [format!("for {name}")]);
    }
    assert_eq!(*attempts.borrow(), 1, "the noise ended the connection");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_sent_after_a_streams_last_chunk_reaches_the_caller() {
    let (client, _) = client_of(Arc::new(|mut engine| {
        Box::pin(async move {
            greet(&mut engine).await;
            while let Some((id, call)) = next_request(&mut engine).await {
                let Call::ModelsStream(_) = call else {
                    continue;
                };
                let subscription = 3;
                let model = "m".to_string();
                let mut burst = answer(
                    id,
                    Reply::Stream {
                        subscription,
                        model,
                    },
                );
                let mut last = ModelChunk::text("b");
                last.stop = Some(StopReason::End);
                for chunk in [ModelChunk::text("a"), last, ModelChunk::text("zombie")] {
                    burst.extend(event(subscription, Event::ModelChunk(chunk)));
                }
                burst.extend(app_event(subscription, 1));
                let _ = engine.write_all(&burst).await;
            }
        })
    }));
    connected(&client).await;
    let request = serde_json::from_value(serde_json::json!({"messages": []})).unwrap();
    let mut stream = client.models().stream(request).await.unwrap();
    let mut texts = Vec::new();
    while let Some(chunk) = timeout(LIMIT, stream.next()).await.unwrap() {
        texts.push(chunk.unwrap().text);
    }
    assert_eq!(texts, ["a", "b"]);
    assert!(stream.next().await.is_none());
    // A second stream on the same subscription id starts clean.
    let request = serde_json::from_value(serde_json::json!({"messages": []})).unwrap();
    let text = timeout(LIMIT, client.models().stream(request).await.unwrap().text());
    assert_eq!(text.await.unwrap().unwrap(), "ab");
}

#[tokio::test(flavor = "multi_thread")]
async fn events_for_a_subscription_nobody_opened_reach_no_stream() {
    let (client, _) = client_of(Arc::new(|mut engine| {
        Box::pin(async move {
            greet(&mut engine).await;
            while let Some((id, _)) = next_request(&mut engine).await {
                let mut burst = answer(id, Reply::Listening { subscription: 5 });
                burst.extend(app_event(99, 666));
                burst.extend(app_event(u64::MAX, 666));
                burst.extend(app_event(0, 666));
                burst.extend(app_event(5, 1));
                burst.extend(app_event(4, 666));
                burst.extend(app_event(5, 2));
                let _ = engine.write_all(&burst).await;
            }
        })
    }));
    connected(&client).await;
    let before = client.live().borrow().clone();
    let mut stream = client.events().subscribe(&[]).await.unwrap();
    for n in [1, 2] {
        let event = timeout(LIMIT, stream.next()).await.unwrap().unwrap();
        assert_eq!(event.data.0, serde_json::json!(n));
    }
    let more = timeout(Duration::from_millis(50), stream.next()).await;
    assert!(more.is_err(), "a stray event was delivered: {more:?}");
    assert_eq!(*client.live().borrow(), before);
}
