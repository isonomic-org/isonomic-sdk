// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The client's handshake and status routing, against scripted engines over
//! in-memory streams: an engine that never greets or greets in another
//! version is away, and only the status subscription feeds the live view.

use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::io::{read_message, write_message};
use isonomic_proto::{
    ClientMessage, Event, Outcome, Reply, ServerMessage, ServiceState, ServiceStatus, SystemStatus,
    PROTOCOL_VERSION,
};
use tokio::io::DuplexStream;

/// A connector whose every connection is served by `engine`.
fn scripted<F, Fut>(engine: F) -> Connector
where
    F: Fn(DuplexStream) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let engine = Arc::new(engine);
    Arc::new(move || {
        let engine = Arc::clone(&engine);
        Box::pin(async move {
            let (client_side, engine_side) = tokio::io::duplex(64 * 1024);
            tokio::spawn(engine(engine_side));
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

fn options() -> Options {
    let mut options = Options::new("test");
    options.handshake_timeout = Duration::from_millis(100);
    options
}

fn status(services: Vec<ServiceStatus>) -> SystemStatus {
    SystemStatus {
        aggregate: ServiceState::Healthy,
        services,
        cold_start_ms: None,
    }
}

fn service(name: &str, state: ServiceState) -> ServiceStatus {
    ServiceStatus {
        name: name.into(),
        tier: 0,
        state,
        restart_count: 0,
        last_healthy_unix: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_never_greets_is_away_and_calls_fail_fast() {
    let silent = scripted(|mut engine| async move {
        let _hello: Option<ClientMessage> = read_message(&mut engine).await.unwrap();
        // Hold the connection open and say nothing.
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
    let client = Client::start(&tokio::runtime::Handle::current(), silent, options());
    let answer = tokio::time::timeout(Duration::from_secs(5), client.status()).await;
    assert!(matches!(answer, Ok(Err(ClientError::Disconnected))));
    assert!(!client.live().borrow().connected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_welcome_in_a_version_not_offered_is_refused() {
    let other = scripted(|mut engine| async move {
        let _hello: Option<ClientMessage> = read_message(&mut engine).await.unwrap();
        let welcome = ServerMessage::Welcome {
            version: PROTOCOL_VERSION + 1,
            engine: "future".into(),
            schema: None,
        };
        write_message(&mut engine, &welcome).await.unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
    let client = Client::start(&tokio::runtime::Handle::current(), other, options());
    let answer = tokio::time::timeout(Duration::from_secs(5), client.status()).await;
    assert!(matches!(answer, Ok(Err(ClientError::Disconnected))));
    assert_eq!(client.live().borrow().engine, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_status_subscription_feeds_the_live_view() {
    // The engine names its own subscription ids: status is 7. A stray
    // `service_status` for `db` on id 9, which this client never opened, is
    // dropped; the one for `net` on 7 is applied.
    let engine = scripted(|mut engine| async move {
        let _hello: Option<ClientMessage> = read_message(&mut engine).await.unwrap();
        let welcome = ServerMessage::Welcome {
            version: PROTOCOL_VERSION,
            engine: "e".into(),
            schema: None,
        };
        write_message(&mut engine, &welcome).await.unwrap();
        while let Ok(Some(ClientMessage::Request { id, call, .. })) =
            read_message::<_, ClientMessage>(&mut engine).await
        {
            if call.method() != "system.subscribe" {
                continue;
            }
            let snapshot = status(vec![service("db", ServiceState::Starting)]);
            let reply = ServerMessage::Response {
                id,
                outcome: Outcome::Result(Reply::Subscribed {
                    subscription: 7,
                    snapshot,
                }),
            };
            write_message(&mut engine, &reply).await.unwrap();
            let stray = (9, service("db", ServiceState::Degraded));
            let ours = (7, service("net", ServiceState::Healthy));
            for (subscription, change) in [stray, ours] {
                let event = ServerMessage::Event {
                    subscription,
                    event: Event::ServiceStatus(change),
                };
                write_message(&mut engine, &event).await.unwrap();
            }
        }
    });
    let client = Client::start(&tokio::runtime::Handle::current(), engine, options());
    let mut live = client.live();
    let seen = tokio::time::timeout(
        Duration::from_secs(5),
        live.wait_for(|view| view.system.as_ref().is_some_and(|s| s.services.len() == 2)),
    )
    .await
    .unwrap()
    .unwrap()
    .clone();
    let system = seen.system.unwrap();
    assert_eq!(system.services[0].state, ServiceState::Starting);
    assert_eq!(system.services[1].state, ServiceState::Healthy);
}
