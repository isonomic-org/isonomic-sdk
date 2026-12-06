// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a long-lived connection keeps of the streams it has closed. A
//! window stays connected for weeks and opens and drops a stream for
//! every view, so anything kept per closed stream grows without end.
//! This binary counts its own allocations; it holds one test, so nothing
//! else allocates beside it. In memory only.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, Connector, Options};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    Call, ClientMessage, Outcome, Reply, Rows, ServerMessage, ServiceState, StreamRequest,
    SystemStatus, PROTOCOL_VERSION,
};
use tokio::io::DuplexStream;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);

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

/// An engine that opens subscription `id + 1000` for a subscribing call
/// and never sends an event on it: nothing but the close ends it.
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
        let reply = match call {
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
            Call::ModelsCancel { .. } => Reply::Cancelled {},
            Call::SystemStatus => Reply::Status(empty_status()),
            _ => Reply::Unsubscribed {},
        };
        let response = ServerMessage::Response {
            id,
            outcome: Outcome::Result(reply),
        };
        if write_message(&mut stream, &response).await.is_err() {
            return;
        }
    }
}

/// Open one stream of each kind, drop it, and make a call: the close is
/// written before that call, so when it returns the stream is closed.
async fn open_and_drop_each_kind(client: &Client) {
    let session = isonomic_proto::agents::SessionId::new("s1");
    let request: StreamRequest = serde_json::from_value(serde_json::json!({"messages": []}))
        .expect("a stream request with no messages");
    drop(client.events().subscribe(&[]).await.unwrap());
    drop(
        client
            .sql()
            .in_schema("notes")
            .live("select 1", Vec::new())
            .await
            .unwrap(),
    );
    drop(client.models().stream(request).await.unwrap());
    drop(client.agents().subscribe(&session, 0).await.unwrap());
    let raw = client.subscribe(Call::EventsSubscribe {
        topics: Vec::new(),
        app: None,
    });
    drop(raw.await.unwrap());
    client.status().await.unwrap();
}

#[test]
fn a_closed_stream_leaves_nothing_behind_on_a_long_lived_connection() {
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
            Options::new("leaks-test"),
        );
        let mut live = client.live();
        timeout(LIMIT, live.wait_for(|view| view.system.is_some()))
            .await
            .expect("the client never connected")
            .unwrap();
        drop(live);

        // Let every table reach its working size first.
        for _ in 0..300 {
            open_and_drop_each_kind(&client).await;
        }
        let before = LIVE.load(Ordering::Relaxed);
        const ROUNDS: isize = 1500;
        for _ in 0..ROUNDS {
            timeout(LIMIT, open_and_drop_each_kind(&client))
                .await
                .expect("a round of streams did not finish");
        }
        let grown = LIVE.load(Ordering::Relaxed) - before;
        // Five streams a round. A table may double once; a route kept
        // per closed stream is kilobytes each, megabytes in all.
        let per_stream = grown / (ROUNDS * 5);
        assert!(
            grown < 256 * 1024,
            "{grown} bytes kept after {} closed streams ({per_stream} each)",
            ROUNDS * 5
        );
    });
}
