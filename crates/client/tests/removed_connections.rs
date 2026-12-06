// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The folded connection states around a removal, against a scripted
//! engine. No event says a connection is gone, so the view drops it when
//! the removal is answered; a change the engine made just before can
//! still arrive after that answer, and must not bring it back. A new
//! engine connection starts afresh. In memory only.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::connections::{ConnectionState, RemoveConnection};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{Call, ClientMessage, PROTOCOL_VERSION};
use serde_json::{json, Value};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);
const STATUS: u64 = 40;

fn result(id: u64, reply: Value) -> Value {
    json!({"type": "response", "id": id, "result": reply})
}

fn change(id: &str, state: &str) -> Value {
    let server = json!({"kind": "remote", "url": "https://tools.example.com/api"});
    let data = json!({"id": id, "name": "Design files", "server": server, "state": state});
    json!({"type": "event", "subscription": STATUS, "event": "connection", "data": data})
}

fn profile(id: u64) -> Value {
    let profile = json!({"profile": "standard", "total_memory_bytes": 1,
        "available_memory_bytes": 1});
    result(id, json!({"profile": profile}))
}

/// What the engine writes for the nth call it has read on any connection;
/// `None` drops the connection instead.
fn script(nth: usize, id: u64, call: &Call) -> Option<Vec<Value>> {
    let done = result(id, json!({"done": {}}));
    Some(match (nth, call) {
        // Two connections are announced.
        (0, _) => vec![
            change("conn-1", "ready"),
            change("conn-2", "ready"),
            profile(id),
        ],
        // The first is removed; a change made just before the removal
        // arrives behind its answer, and more of them later.
        (1, Call::ConnectionsRemove(_)) => vec![done, change("conn-1", "failed")],
        (2, _) => vec![
            change("conn-1", "connecting"),
            change("conn-2", "failed"),
            profile(id),
        ],
        // Removing what the engine does not hold is refused: nothing
        // leaves the view, and later changes still count.
        (3, Call::ConnectionsRemove(_)) => {
            let error = json!({"code": "connection_not_found", "message": "no connection"});
            vec![json!({"type": "response", "id": id, "error": error})]
        }
        (4, _) => vec![change("conn-2", "ready"), profile(id)],
        // An engine that answers a removal with something else removed
        // nothing either.
        (5, Call::ConnectionsRemove(_)) => vec![profile(id)],
        (6, _) => vec![change("conn-2", "connecting"), profile(id)],
        (7, _) => return None,
        // Another connection to the engine: it may be another engine,
        // and `conn-1` there another connection.
        _ => vec![change("conn-1", "needs_sign_in"), profile(id)],
    })
}

fn start() -> Client {
    let calls = Arc::new(AtomicUsize::new(0));
    let connector: Connector = Arc::new(move || {
        let calls = Arc::clone(&calls);
        Box::pin(async move {
            let (client, mut engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(async move {
                let _hello = read_frame(&mut engine).await;
                let welcome =
                    json!({"type": "welcome", "version": PROTOCOL_VERSION, "engine": "scripted"});
                let _ = write_message(&mut engine, &welcome).await;
                while let Ok(Some(body)) = read_frame(&mut engine).await {
                    let FromClient::Message(ClientMessage::Request { id, call, .. }) =
                        decode_client(&body)
                    else {
                        continue;
                    };
                    let frames = match id {
                        0 => {
                            let snapshot = json!({"aggregate": "healthy", "services": [],
                                "cold_start_ms": 1});
                            let reply = json!({"subscription": STATUS, "snapshot": snapshot});
                            Some(vec![result(0, json!({"subscribed": reply}))])
                        }
                        _ => script(calls.fetch_add(1, Ordering::SeqCst), id, &call),
                    };
                    let Some(frames) = frames else {
                        return;
                    };
                    for frame in frames {
                        let _ = write_message(&mut engine, &frame).await;
                    }
                }
            });
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let mut options = Options::new("removed-connections-test");
    options.reconnect_min = Duration::from_millis(1);
    options.reconnect_max = Duration::from_millis(5);
    Client::start(&tokio::runtime::Handle::current(), connector, options)
}

/// The view after one more call was answered: every event the engine
/// wrote before that answer has been folded by then.
async fn view_after_a_call(client: &Client) -> Vec<(String, ConnectionState)> {
    timeout(LIMIT, client.profile()).await.unwrap().unwrap();
    let states = client.connections().changes().borrow().clone();
    states.into_iter().map(|(id, c)| (id, c.state)).collect()
}

fn view(states: &[(&str, ConnectionState)]) -> Vec<(String, ConnectionState)> {
    let owned = |(id, state): &(&str, ConnectionState)| (id.to_string(), *state);
    states.iter().map(owned).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_connection_stays_out_of_the_view_until_the_engine_connection_is_new() {
    use ConnectionState::{Connecting, Failed, NeedsSignIn, Ready};
    let client = start();
    let connections = client.connections();
    let both = view(&[("conn-1", Ready), ("conn-2", Ready)]);
    assert_eq!(view_after_a_call(&client).await, both);

    // Gone as soon as the removal is answered, before any later call.
    timeout(LIMIT, connections.remove("conn-1"))
        .await
        .unwrap()
        .unwrap();
    let now = connections.changes().borrow().clone();
    assert_eq!(now.keys().collect::<Vec<_>>(), ["conn-2"]);
    // Late words about it change nothing; the other connection's count.
    assert_eq!(
        view_after_a_call(&client).await,
        view(&[("conn-2", Failed)])
    );

    // A removal the engine refused, or answered with something else,
    // removed nothing.
    let refused = timeout(LIMIT, connections.remove("conn-2")).await.unwrap();
    assert!(
        matches!(refused, Err(ClientError::Engine(_))),
        "{refused:?}"
    );
    assert_eq!(view_after_a_call(&client).await, view(&[("conn-2", Ready)]));
    // The same call made raw, as the window may: the view follows the
    // engine's answer, not the caller's wish.
    let raw = Call::ConnectionsRemove(RemoveConnection {
        id: "conn-2".into(),
    });
    let odd = timeout(LIMIT, client.call(raw)).await.unwrap();
    assert!(odd.is_ok(), "{odd:?}");
    assert_eq!(
        view_after_a_call(&client).await,
        view(&[("conn-2", Connecting)])
    );

    // The engine drops the connection: the view empties, and on the next
    // connection `conn-1` is whatever that engine says it is.
    let dropped = timeout(LIMIT, client.profile()).await.unwrap();
    assert!(
        matches!(dropped, Err(ClientError::Disconnected)),
        "{dropped:?}"
    );
    let mut live = client.live();
    let back = live.wait_for(|view| view.system.is_some());
    timeout(LIMIT, back).await.unwrap().unwrap();
    let mut after = Vec::new();
    for _ in 0..50 {
        match timeout(LIMIT, client.profile()).await.unwrap() {
            Ok(_) => {
                let states = connections.changes().borrow().clone();
                after = states.into_iter().map(|(id, c)| (id, c.state)).collect();
                break;
            }
            // Calls made while the client reconnects fail fast.
            Err(_) => tokio::task::yield_now().await,
        }
    }
    assert_eq!(after, view(&[("conn-1", NeedsSignIn)]));
}
