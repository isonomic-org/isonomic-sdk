// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Only the window's connection speaks for the shell: a call without a token
//! on a connection opened for an app is refused, so an app cannot pass its
//! tests by leaving its token off.

use isonomic_client::{Client, ClientError, Options};
use isonomic_proto::agents::{MintUserAction, PurgeSessions};
use isonomic_proto::manifest::ModelAccess;
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest, Reply};
use isonomic_testkit::TestEngine;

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
    Client::start(&runtime, engine.app_connector(), Options::new("app"))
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
