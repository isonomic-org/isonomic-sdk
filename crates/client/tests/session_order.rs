// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A session stream fed by an engine that repeats, skips, reorders and
//! mixes in what does not belong: the caller still sees each durable
//! event once, in sequence, is told of every hole, and hears nothing
//! after the end. In memory only.

use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, Connector, Options, SessionUpdate};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{Call, ClientMessage, Event, Outcome, Reply, ServerMessage, PROTOCOL_VERSION};
use proptest::prelude::*;
use serde_json::json;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);
const SUBSCRIPTION: u64 = 5;

/// What the engine sends on the session's subscription.
#[derive(Debug, Clone)]
enum Sent {
    /// A durable event with this sequence number.
    Durable(u64),
    Delta,
    /// An event of another kind under the session's subscription id.
    Stray,
    Ended,
}

fn event(sent: &Sent) -> Event {
    let value = match sent {
        Sent::Durable(seq) => json!({"event": "session_event", "data": {
            "session": "s-1", "seq": seq, "at": 1, "turn": "t-1", "type": "user",
            "content": [{"type": "text", "text": "hello"}]}}),
        Sent::Delta => json!({"event": "live_delta", "data": {
            "session": "s-1", "turn": "t-1", "step": "p-1", "after_seq": 1, "block": 0,
            "kind": "text", "text": "x"}}),
        Sent::Stray => json!({"event": "app_event", "data": {"topic": "t", "data": 1}}),
        Sent::Ended => {
            json!({"event": "session_ended", "data": {"session": "s-1", "reason": "purged"}})
        }
    };
    serde_json::from_value(value).unwrap()
}

/// What the caller must see, in order.
#[derive(Debug, PartialEq)]
enum Seen {
    Durable(u64),
    Delta,
    Gap(u64, u64),
    Ended,
}

/// The contract, said plainly: a durable event at or below the last one
/// delivered is a repeat; the next number is delivered; any other shows a
/// hole and is not delivered; the end is said once and is the last thing.
fn expected(from: u64, sent: &[Sent]) -> (Vec<Seen>, u64) {
    let mut last = from;
    let mut seen = Vec::new();
    for sent in sent {
        match sent {
            Sent::Durable(seq) if *seq <= last => {}
            Sent::Durable(seq) if last.checked_add(1) == Some(*seq) => {
                last = *seq;
                seen.push(Seen::Durable(*seq));
            }
            Sent::Durable(seq) => seen.push(Seen::Gap(last, *seq)),
            Sent::Delta => seen.push(Seen::Delta),
            Sent::Stray => {}
            Sent::Ended => {
                seen.push(Seen::Ended);
                break;
            }
        }
    }
    (seen, last)
}

async fn serve(mut engine: tokio::io::DuplexStream, sent: Vec<Sent>) {
    let _hello = read_frame(&mut engine).await.unwrap().unwrap();
    let welcome = ServerMessage::Welcome {
        version: PROTOCOL_VERSION,
        engine: "scripted".into(),
        schema: None,
    };
    write_message(&mut engine, &welcome).await.unwrap();
    while let Ok(Some(body)) = read_frame(&mut engine).await {
        let FromClient::Message(ClientMessage::Request { id, call, .. }) = decode_client(&body)
        else {
            continue;
        };
        if !matches!(call, Call::SessionsSubscribe(_)) {
            continue;
        }
        let reply = Reply::SessionStream {
            subscription: SUBSCRIPTION,
        };
        let opened = ServerMessage::Response {
            id,
            outcome: Outcome::Result(reply),
        };
        write_message(&mut engine, &opened).await.unwrap();
        for sent in &sent {
            let message = ServerMessage::Event {
                subscription: SUBSCRIPTION,
                event: event(sent),
            };
            if write_message(&mut engine, &message).await.is_err() {
                return;
            }
        }
        // The connection drops here: a stream that was not ended ends
        // with it.
        return;
    }
}

async fn run(from: u64, sent: Vec<Sent>) {
    let script = sent.clone();
    let once = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let connector: Connector = Arc::new(move || {
        let script = script.clone();
        let first = !once.swap(true, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            if !first {
                return Err(std::io::Error::other("one connection only"));
            }
            let (client, engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(serve(engine, script));
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let client = Client::start(
        &tokio::runtime::Handle::current(),
        connector,
        Options::new("session-order-test"),
    );
    let session = serde_json::from_value(json!("s-1")).unwrap();
    let agents = client.agents();
    let subscribing = timeout(LIMIT, agents.subscribe(&session, from));
    let mut stream = subscribing.await.unwrap().unwrap();
    let mut seen = Vec::new();
    while let Some(update) = timeout(LIMIT, stream.next()).await.unwrap() {
        seen.push(match update {
            SessionUpdate::Event(event) => Seen::Durable(event.seq),
            SessionUpdate::Delta(_) => Seen::Delta,
            SessionUpdate::Gap { after, next } => Seen::Gap(after, next),
            SessionUpdate::Ended(_) => Seen::Ended,
        });
    }
    let (expected, last) = expected(from, &sent);
    assert_eq!(seen, expected, "from {from}, sent {sent:?}");
    assert_eq!(stream.last_seq(), last);
    // Once it has said `None` it says nothing else.
    assert!(timeout(LIMIT, stream.next()).await.unwrap().is_none());
}

fn sent(from: u64) -> impl Strategy<Value = Vec<Sent>> {
    // Numbers around where the stream starts, so repeats, the next one
    // and holes all come up; and the far end of the range.
    let near =
        (0u64..12).prop_map(move |n| Sent::Durable(from.saturating_add(n).saturating_sub(2)));
    let step = prop_oneof![
        12 => near,
        1 => Just(Sent::Durable(u64::MAX)),
        1 => Just(Sent::Durable(0)),
        3 => Just(Sent::Delta),
        2 => Just(Sent::Stray),
        1 => Just(Sent::Ended),
    ];
    prop::collection::vec(step, 0..40)
}

fn plan() -> impl Strategy<Value = (u64, Vec<Sent>)> {
    prop_oneof![Just(0u64), 1u64..50, Just(u64::MAX - 3), Just(u64::MAX)]
        .prop_flat_map(|from| (Just(from), sent(from)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn a_session_stream_delivers_each_durable_event_once_in_order_and_names_every_hole(
        (from, sent) in plan(),
    ) {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(run(from, sent));
    }
}
