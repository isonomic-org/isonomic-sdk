// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The client against a scripted engine that misbehaves: wrong versions,
//! stray and unreadable replies, replies out of order, truncated and
//! oversized frames, and connections that drop mid-call. In memory only:
//! each connection is a duplex stream whose engine end a script drives.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    Call, ClientMessage, ErrorCode, Outcome, Reply, ServerMessage, MAX_FRAME_BYTES,
    PROTOCOL_VERSION,
};
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::sync::watch;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(5);

type Script =
    Arc<dyn Fn(usize, DuplexStream) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// A connector whose `n`th connection (from 1) is served by `script(n, _)`,
/// and a watch counting the attempts.
fn scripted(script: Script) -> (Connector, watch::Receiver<usize>) {
    let (count, attempts) = watch::channel(0usize);
    let count = Arc::new(count);
    let connector: Connector = Arc::new(move || {
        let script = script.clone();
        let count = count.clone();
        Box::pin(async move {
            count.send_modify(|n| *n += 1);
            let n = *count.borrow();
            let (client, engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(script(n, engine));
            Ok(Box::new(client) as BoxedStream)
        })
    });
    (connector, attempts)
}

fn start(connector: Connector) -> Client {
    let mut options = Options::new("hostile-engine-test");
    options.reconnect_min = Duration::from_millis(1);
    options.reconnect_max = Duration::from_millis(5);
    Client::start(&tokio::runtime::Handle::current(), connector, options)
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

async fn greet(engine: &mut DuplexStream, version: u32) {
    let _hello = read_frame(engine).await.unwrap().unwrap();
    let welcome = ServerMessage::Welcome {
        version,
        engine: "scripted".into(),
        schema: None,
    };
    write_message(engine, &welcome).await.unwrap();
}

fn logs(id: u64, service: &str) -> ServerMessage {
    ServerMessage::Response {
        id,
        outcome: Outcome::Result(Reply::Logs {
            service: service.into(),
            lines: vec![format!("for {service}")],
        }),
    }
}

fn service_of(call: &Call) -> String {
    match call {
        Call::SystemLogs { service, .. } => service.clone(),
        other => panic!("unexpected call {other:?}"),
    }
}

/// An engine that greets and answers every `system.logs` with the service.
fn answers_logs() -> Script {
    Arc::new(|_, mut engine| {
        Box::pin(async move {
            greet(&mut engine, PROTOCOL_VERSION).await;
            while let Some((id, call)) = next_request(&mut engine).await {
                let _ = write_message(&mut engine, &logs(id, &service_of(&call))).await;
            }
        })
    })
}

async fn connected(client: &Client) {
    let mut live = client.live();
    timeout(LIMIT, live.wait_for(|l| l.connected))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_welcome_for_a_version_the_client_never_offered_is_refused() {
    let (connector, mut attempts) = scripted(Arc::new(|_, mut engine| {
        Box::pin(async move {
            greet(&mut engine, PROTOCOL_VERSION + 7).await;
            // Keep the connection open: only the client can refuse it.
            while read_frame(&mut engine).await.ok().flatten().is_some() {}
        })
    }));
    let client = start(connector);
    timeout(LIMIT, attempts.wait_for(|n| *n >= 3))
        .await
        .unwrap()
        .unwrap();
    let live = client.live().borrow().clone();
    assert!(!live.connected && live.engine.is_none(), "{live:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handshake_answered_with_garbage_is_retried_not_trusted() {
    let (connector, mut attempts) = scripted(Arc::new(|n, mut engine| {
        Box::pin(async move {
            if n < 3 {
                let _ = read_frame(&mut engine).await;
                let _ = engine.write_all(&[0, 0, 0, 3, b'?', b'?', b'?']).await;
                while read_frame(&mut engine).await.ok().flatten().is_some() {}
            } else {
                answers_logs()(n, engine).await;
            }
        })
    }));
    let client = start(connector);
    connected(&client).await;
    assert!(*attempts.borrow_and_update() >= 3);
    assert_eq!(client.logs("a", None).await.unwrap(), ["for a"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_for_an_id_nobody_asked_is_ignored() {
    let (connector, _) = scripted(Arc::new(|_, mut engine| {
        Box::pin(async move {
            greet(&mut engine, PROTOCOL_VERSION).await;
            while let Some((id, call)) = next_request(&mut engine).await {
                let _ = write_message(&mut engine, &logs(id + 1000, "stray")).await;
                let _ = write_message(&mut engine, &logs(id, &service_of(&call))).await;
                let _ = write_message(&mut engine, &logs(id, "again")).await;
            }
        })
    }));
    let client = start(connector);
    connected(&client).await;
    for name in ["a", "b", "c"] {
        let lines = timeout(LIMIT, client.logs(name, None))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(lines, [format!("for {name}")]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_reply_fails_only_its_own_call() {
    let (connector, _) = scripted(Arc::new(|_, mut engine| {
        Box::pin(async move {
            greet(&mut engine, PROTOCOL_VERSION).await;
            while let Some((id, call)) = next_request(&mut engine).await {
                if service_of(&call) == "bad" {
                    let body =
                        format!(r#"{{"type":"response","id":{id},"result":{{"weather":{{}}}}}}"#);
                    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
                    frame.extend_from_slice(body.as_bytes());
                    let _ = engine.write_all(&frame).await;
                } else {
                    let _ = write_message(&mut engine, &logs(id, &service_of(&call))).await;
                }
            }
        })
    }));
    let client = start(connector);
    connected(&client).await;
    let (bad, good) = tokio::join!(client.logs("bad", None), client.logs("good", None));
    assert!(matches!(bad, Err(ClientError::UnexpectedReply)), "{bad:?}");
    assert_eq!(good.unwrap(), ["for good"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn replies_in_reverse_order_reach_their_own_callers() {
    const CALLS: usize = 64;
    let (connector, _) = scripted(Arc::new(|_, mut engine| {
        Box::pin(async move {
            greet(&mut engine, PROTOCOL_VERSION).await;
            let mut held = Vec::new();
            while held.len() < CALLS {
                held.push(next_request(&mut engine).await.unwrap());
            }
            for (id, call) in held.into_iter().rev() {
                write_message(&mut engine, &logs(id, &service_of(&call)))
                    .await
                    .unwrap();
            }
            while read_frame(&mut engine).await.ok().flatten().is_some() {}
        })
    }));
    let client = start(connector);
    connected(&client).await;
    let calls: Vec<_> = (0..CALLS)
        .map(|i| {
            let client = client.clone();
            tokio::spawn(async move { (i, client.logs(&format!("s{i}"), None).await) })
        })
        .collect();
    for call in calls {
        let (i, lines) = timeout(LIMIT, call).await.unwrap().unwrap();
        assert_eq!(lines.unwrap(), [format!("for s{i}")]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_drops_mid_call_fails_the_call_and_is_reconnected() {
    let (connector, _) = scripted(Arc::new(|n, mut engine| {
        Box::pin(async move {
            if n == 1 {
                greet(&mut engine, PROTOCOL_VERSION).await;
                let _ = next_request(&mut engine).await;
                // Dropped here, with the call unanswered.
            } else {
                answers_logs()(n, engine).await;
            }
        })
    }));
    let client = start(connector);
    connected(&client).await;
    let first = timeout(LIMIT, client.logs("a", None)).await.unwrap();
    assert!(matches!(first, Err(ClientError::Disconnected)), "{first:?}");
    connected(&client).await;
    let again = timeout(LIMIT, client.logs("b", None)).await.unwrap();
    assert_eq!(again.unwrap(), ["for b"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_truncated_reply_fails_the_call_instead_of_hanging() {
    let (connector, _) = scripted(Arc::new(|_, mut engine| {
        Box::pin(async move {
            greet(&mut engine, PROTOCOL_VERSION).await;
            let _ = next_request(&mut engine).await;
            let _ = engine.write_all(&[0, 0, 0, 100, b'{', b'"']).await;
        })
    }));
    let client = start(connector);
    connected(&client).await;
    let result = timeout(LIMIT, client.logs("a", None)).await.unwrap();
    assert!(
        matches!(result, Err(ClientError::Disconnected)),
        "{result:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_oversized_frame_from_the_engine_ends_the_connection_at_once() {
    let (connector, _) = scripted(Arc::new(|_, mut engine| {
        Box::pin(async move {
            greet(&mut engine, PROTOCOL_VERSION).await;
            let _ = next_request(&mut engine).await;
            let _ = engine.write_all(&u32::MAX.to_be_bytes()).await;
            // Stay open: the client must not wait for 4 GiB.
            while read_frame(&mut engine).await.ok().flatten().is_some() {}
        })
    }));
    let client = start(connector);
    connected(&client).await;
    let result = timeout(LIMIT, client.logs("a", None)).await.unwrap();
    assert!(
        matches!(result, Err(ClientError::Disconnected)),
        "{result:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_too_large_to_frame_fails_alone_and_the_connection_stays() {
    let (connector, attempts) = scripted(answers_logs());
    let client = start(connector);
    connected(&client).await;
    let huge = "x".repeat(MAX_FRAME_BYTES);
    let result = timeout(LIMIT, client.logs(&huge, None)).await.unwrap();
    match result {
        Err(ClientError::Engine(error)) => assert_eq!(error.code, ErrorCode::TooLarge),
        other => panic!("{other:?}"),
    }
    assert_eq!(client.logs("after", None).await.unwrap(), ["for after"]);
    assert!(client.live().borrow().connected);
    assert_eq!(
        *attempts.borrow(),
        1,
        "the connection was dropped and opened again"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_fail_fast_while_the_engine_is_unreachable() {
    let connector: Connector = Arc::new(|| {
        Box::pin(async { Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused)) })
    });
    let client = start(connector);
    for _ in 0..3 {
        let result = timeout(LIMIT, client.logs("a", None)).await.unwrap();
        assert!(
            matches!(result, Err(ClientError::Disconnected)),
            "{result:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_every_handle_closes_the_connection() {
    let (closed_tx, mut closed) = watch::channel(false);
    let closed_tx = Arc::new(closed_tx);
    let (connector, _) = scripted(Arc::new(move |_, mut engine| {
        let closed_tx = closed_tx.clone();
        Box::pin(async move {
            greet(&mut engine, PROTOCOL_VERSION).await;
            while read_frame(&mut engine).await.ok().flatten().is_some() {}
            closed_tx.send_replace(true);
        })
    }));
    let client = start(connector);
    connected(&client).await;
    let other = client.clone();
    drop(client);
    assert!(!*closed.borrow_and_update());
    drop(other);
    timeout(LIMIT, closed.wait_for(|c| *c))
        .await
        .unwrap()
        .unwrap();
}
