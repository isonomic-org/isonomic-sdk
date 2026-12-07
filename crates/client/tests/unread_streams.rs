// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a stream nobody reads costs. A tab in the background keeps its
//! live query and its event stream and reads neither until it is shown
//! again; the engine goes on sending. The client's task reads the
//! connection for everyone, so the engine never sees a slow reader:
//! whatever the tab has not read is held in the client. This binary
//! counts its own allocations; it holds one test, so nothing else
//! allocates beside it. In memory only.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, Connector, Options};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    AppEvent, Call, ClientMessage, Event, Outcome, Reply, ServerMessage, ServiceState,
    SystemStatus, PROTOCOL_VERSION,
};
use tokio::io::DuplexStream;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(60);
/// Events the engine sends on the one subscription, and the bytes of
/// payload in each.
const EVENTS: usize = 40_000;
const PAYLOAD: usize = 400;

/// Bytes allocated and not yet freed, by the whole test binary.
static LIVE: AtomicIsize = AtomicIsize::new(0);

struct Counting;

// SAFETY: every call is passed to the system allocator unchanged; only a
// counter is kept beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as isize, Ordering::Relaxed);
        // SAFETY: the caller's contract is the system allocator's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        // SAFETY: the caller's contract is the system allocator's.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn empty_status() -> SystemStatus {
    SystemStatus {
        aggregate: ServiceState::Healthy,
        services: Vec::new(),
        cold_start_ms: None,
    }
}

/// An engine that answers `events.subscribe` and then sends [`EVENTS`]
/// events on it, as a busy app's other tabs would cause.
async fn engine(mut stream: DuplexStream) {
    let _hello = read_frame(&mut stream).await;
    let welcome = ServerMessage::Welcome {
        version: PROTOCOL_VERSION,
        engine: "scripted".into(),
        schema: None,
    };
    if write_message(&mut stream, &welcome).await.is_err() {
        return;
    }
    while let Ok(Some(body)) = read_frame(&mut stream).await {
        let FromClient::Message(ClientMessage::Request { id, call, .. }) = decode_client(&body)
        else {
            continue;
        };
        let subscription = id + 1000;
        let (reply, flood) = match call {
            Call::EventsSubscribe { .. } => (Reply::Listening { subscription }, true),
            Call::SystemSubscribe => (
                Reply::Subscribed {
                    subscription,
                    snapshot: empty_status(),
                },
                false,
            ),
            Call::SystemStatus => (Reply::Status(empty_status()), false),
            _ => (Reply::Unsubscribed {}, false),
        };
        let response = ServerMessage::Response {
            id,
            outcome: Outcome::Result(reply),
        };
        if write_message(&mut stream, &response).await.is_err() {
            return;
        }
        for n in 0..EVENTS * flood as usize {
            let data = serde_json::json!({ "n": n, "text": "x".repeat(PAYLOAD) });
            let event = ServerMessage::Event {
                subscription,
                event: Event::AppEvent(AppEvent {
                    topic: "notes.changed".into(),
                    data: serde_json::from_value(data).unwrap(),
                    sender: None,
                }),
            };
            if write_message(&mut stream, &event).await.is_err() {
                return;
            }
        }
    }
}

#[test]
#[ignore = "known failure client.streams.unread_flood_held: tests/catalog/test-failures.md"]
fn a_stream_nobody_reads_holds_a_bounded_amount_however_much_is_sent() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let connector: Connector = Arc::new(|| {
            Box::pin(async {
                let (client, served) = tokio::io::duplex(1 << 16);
                tokio::spawn(engine(served));
                Ok(Box::new(client) as BoxedStream)
            })
        });
        let client = Client::start(
            &tokio::runtime::Handle::current(),
            connector,
            Options::new("unread-test"),
        );
        let mut live = client.live();
        timeout(LIMIT, live.wait_for(|view| view.system.is_some()))
            .await
            .expect("the client never connected")
            .unwrap();
        drop(live);
        client.status().await.unwrap();

        let before = LIVE.load(Ordering::Relaxed);
        let mut stream = client.events().subscribe(&[]).await.unwrap();
        // The engine answers this after it sent every event, so when it
        // returns the client has taken them all off the connection.
        timeout(LIMIT, client.status())
            .await
            .expect("the flood held the connection")
            .unwrap();
        let held = LIVE.load(Ordering::Relaxed) - before;
        let sent = (EVENTS * PAYLOAD) as isize;
        // The stream is still usable: what it gives is in order.
        let first = timeout(LIMIT, stream.next()).await.unwrap().unwrap();
        assert_eq!(first.topic, "notes.changed");
        assert!(
            held < 2 << 20,
            "{held} bytes held for a stream nobody read, of {sent} sent"
        );
    });
}
