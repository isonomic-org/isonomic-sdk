// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Only the window's connection speaks for the shell: a call without a token
//! on a connection opened for an app is refused, so an app cannot pass its
//! tests by leaving its token off.

use std::sync::{Arc, Mutex};

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::agents::{MintUserAction, PurgeSessions};
use isonomic_proto::io::read_frame;
use isonomic_proto::manifest::ModelAccess;
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest, Reply};
use isonomic_testkit::TestEngine;
use tokio::io::AsyncWriteExt;

const HELLO: &str = "com.isonomic.hello";

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Hello".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            models: Some(ModelAccess {
                any: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn code(result: Result<Reply, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

/// What only the shell may do, each a call without a token.
fn shell_calls() -> Vec<Call> {
    vec![
        Call::SystemStatus,
        Call::SystemShutdown,
        Call::AppsGrant {
            manifest: Box::new(manifest("com.isonomic.other")),
        },
        Call::SessionsPurge(PurgeSessions {
            app: Some(HELLO.into()),
        }),
        Call::ApprovalsUserAction(MintUserAction {
            session: "s-1".into(),
            approval: "a-1".into(),
            app: Some(HELLO.into()),
        }),
        Call::ModelsList,
    ]
}

/// A raw client on a connection opened the way an app opens one.
fn on_app_connection(engine: &TestEngine) -> Client {
    let runtime = tokio::runtime::Handle::current();
    Client::start(&runtime, engine.app_connector(), Options::for_app("app"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_without_a_token_on_an_apps_connection_is_refused() {
    let engine = TestEngine::new();
    engine.grant(&manifest(HELLO));
    let raw = on_app_connection(&engine);
    for call in shell_calls() {
        let method = call.method().to_string();
        assert_eq!(
            code(raw.call(call).await),
            ErrorCode::CapabilityDenied,
            "{method} without a token on an app's connection"
        );
    }
    assert!(
        !engine.shutdown_requested(),
        "nothing was done for the shell"
    );
    let grant = raw.grant(manifest("com.isonomic.notes")).await;
    assert!(grant.is_err(), "no app is granted from an app's connection");
    assert!(
        engine.calls().is_empty(),
        "a refused call is nobody's, so none is recorded"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_apps_connection_still_carries_its_token() {
    let engine = TestEngine::new();
    let token = engine.grant(&manifest(HELLO));
    let app = on_app_connection(&engine).scoped(token);
    assert!(app.call(Call::ModelsList).await.is_ok());
    let app = engine.app_client(&manifest(HELLO));
    assert!(app.call(Call::ModelsList).await.is_ok());
    let shell_only = app.call(Call::SystemStatus).await;
    assert_eq!(code(shell_only), ErrorCode::CapabilityDenied);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_windows_connection_speaks_for_the_shell_and_its_apps() {
    let engine = TestEngine::new();
    let window = engine.client();
    assert!(window.call(Call::SystemStatus).await.is_ok());
    let token = window.grant(manifest(HELLO)).await.unwrap();
    // Apps linked into the window share its connection, under their tokens.
    let app = window.scoped(token);
    assert!(app.call(Call::ModelsList).await.is_ok());
    let shell_only = app.call(Call::SystemShutdown).await;
    assert_eq!(code(shell_only), ErrorCode::CapabilityDenied);
    assert!(!engine.shutdown_requested());
}

/// Every request a client sends, as the engine reads it, through a proxy in
/// front of `inner`.
fn watched(inner: Connector, seen: Arc<Mutex<Vec<serde_json::Value>>>) -> Connector {
    Arc::new(move || {
        let (inner, seen) = (inner.clone(), Arc::clone(&seen));
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 20);
            let (mut from_client, mut to_client) = tokio::io::split(proxy);
            let (mut from_engine, mut to_engine) = tokio::io::split(upstream);
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut from_engine, &mut to_client).await;
            });
            tokio::spawn(async move {
                while let Ok(Some(body)) = read_frame(&mut from_client).await {
                    if let Ok(message) = serde_json::from_slice(&body) {
                        seen.lock().unwrap().push(message);
                    }
                    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
                    frame.extend_from_slice(&body);
                    if to_engine.write_all(&frame).await.is_err() {
                        return;
                    }
                }
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_client_sends_nothing_without_its_token() {
    let engine = TestEngine::new();
    let token = engine.grant(&manifest(HELLO));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let runtime = tokio::runtime::Handle::current();
    let connector = watched(engine.app_connector(), Arc::clone(&seen));
    let client = Client::start(&runtime, connector, Options::for_app("app"));
    let app = client.scoped(token);
    assert!(app.call(Call::ModelsList).await.is_ok());
    assert!(client.live().borrow().system.is_none());
    let requests: Vec<_> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|m| m["type"] == "request")
        .cloned()
        .collect();
    assert_eq!(requests.len(), 1, "only the app's call: {requests:?}");
    assert!(requests[0]["token"].is_string(), "{requests:?}");
}

#[test]
fn an_app_client_starts_on_a_runtime_of_its_own() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let engine = TestEngine::new();
    // Outside any runtime, as a UI test's own executor is.
    let app = engine.app_client_on(runtime.handle(), &manifest(HELLO));
    let listed = runtime.block_on(app.call(Call::ModelsList));
    assert!(listed.is_ok(), "{listed:?}");
}
