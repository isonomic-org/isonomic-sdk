// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Settings kept through the engine: the window's own, each app's own,
//! the shell reaching an app's, and a live view of a scope.

use std::time::Duration;

use isonomic_client::ClientError;
use isonomic_proto::settings::{MAX_KEYS, MAX_VALUE_BYTES};
use isonomic_proto::{Capabilities, ErrorCode, Json, Manifest};
use isonomic_testkit::TestEngine;
use serde_json::json;

fn app(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Settings app".into(),
        version: "0.1.0".into(),
        icon: "gear".into(),
        capabilities: Capabilities::default(),
        schemas: vec![],
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

#[tokio::test]
async fn the_window_keeps_reads_and_removes_its_own() {
    let engine = TestEngine::new();
    let settings = engine.client().settings();
    assert_eq!(settings.get("general.confirm_quit").await.unwrap(), None);
    settings
        .set("general.confirm_quit", Json(json!(true)))
        .await
        .unwrap();
    settings
        .set("window.size", Json(json!({"width": 1280, "height": 800})))
        .await
        .unwrap();
    let value = settings.get("general.confirm_quit").await.unwrap();
    assert_eq!(value, Some(Json(json!(true))));
    let keys: Vec<String> = (settings.list().await.unwrap())
        .into_iter()
        .map(|s| s.key)
        .collect();
    assert_eq!(keys, ["general.confirm_quit", "window.size"], "key order");
    settings.remove("general.confirm_quit").await.unwrap();
    settings.remove("general.confirm_quit").await.unwrap();
    assert_eq!(settings.get("general.confirm_quit").await.unwrap(), None);
    assert_eq!(
        engine.settings().get(None, "window.size").unwrap().0["width"],
        1280
    );
}

#[tokio::test]
async fn an_app_reaches_only_its_own_and_the_shell_reaches_any() {
    let engine = TestEngine::new();
    let chat = engine.app_client(&app("com.isonomic.chat")).settings();
    let notes = engine.app_client(&app("com.isonomic.notes")).settings();
    chat.set("composer.send_on_enter", Json(json!(false)))
        .await
        .unwrap();
    assert_eq!(notes.get("composer.send_on_enter").await.unwrap(), None);
    assert!(notes.list().await.unwrap().is_empty(), "scopes are apart");
    let denied = ErrorCode::CapabilityDenied;
    assert_eq!(code(notes.of("com.isonomic.chat").list().await), denied);
    let own = notes.of("com.isonomic.notes").list().await.unwrap();
    assert!(own.is_empty(), "naming itself is its own scope");

    let shell = engine.client().settings();
    assert!(shell.list().await.unwrap().is_empty(), "the window's own");
    let of_chat = shell.of("com.isonomic.chat");
    assert_eq!(of_chat.list().await.unwrap().len(), 1);
    of_chat.remove("composer.send_on_enter").await.unwrap();
    assert_eq!(chat.get("composer.send_on_enter").await.unwrap(), None);
}

#[tokio::test]
async fn keys_values_and_their_limits() {
    let engine = TestEngine::new();
    let settings = engine.client().settings();
    let bad = ErrorCode::BadRequest;
    assert_eq!(code(settings.set("General", Json(json!(1))).await), bad);
    assert_eq!(code(settings.set("a", Json(json!(null))).await), bad);
    assert_eq!(code(settings.get("").await), bad);
    let big = Json(json!("x".repeat(MAX_VALUE_BYTES)));
    assert_eq!(code(settings.set("a", big).await), ErrorCode::TooLarge);
    assert!(settings.list().await.unwrap().is_empty(), "nothing kept");
}

#[tokio::test]
async fn a_live_scope_sees_every_change_whoever_makes_it() {
    let engine = TestEngine::new();
    let chat = engine.app_client(&app("com.isonomic.chat")).settings();
    chat.set("theme", Json(json!("dark"))).await.unwrap();
    let mut live = chat.subscribe().await.unwrap();
    assert_eq!(live.snapshot().len(), 1);
    let mut window_view = engine
        .client()
        .settings()
        .of("com.isonomic.chat")
        .subscribe()
        .await
        .unwrap();
    // The window changes the app's setting; the app sees it.
    let shell = engine.client().settings().of("com.isonomic.chat");
    shell.set("theme", Json(json!("light"))).await.unwrap();
    let change = live.next().await.unwrap();
    assert_eq!(
        (change.key.as_str(), change.value),
        ("theme", Some(Json(json!("light"))))
    );
    assert_eq!(change.app, None, "the app named no scope");
    let seen = window_view.next().await.unwrap();
    assert_eq!(
        seen.app.as_ref().map(|a| a.as_str()),
        Some("com.isonomic.chat")
    );
    // The same value again is no change; a removal is one.
    chat.set("theme", Json(json!("light"))).await.unwrap();
    chat.remove("theme").await.unwrap();
    let removed = live.next().await.unwrap();
    assert_eq!((removed.key.as_str(), removed.value), ("theme", None));
    // Another scope's change never reaches this stream.
    engine
        .client()
        .settings()
        .set("theme", Json(json!(1)))
        .await
        .unwrap();
    let quiet = tokio::time::timeout(Duration::from_millis(50), live.next()).await;
    assert!(quiet.is_err(), "another scope's change: {quiet:?}");
}

#[tokio::test]
async fn a_revoked_token_ends_its_live_scope() {
    let engine = TestEngine::new();
    let chat = engine.app_client(&app("com.isonomic.chat")).settings();
    let mut live = chat.subscribe().await.unwrap();
    engine.revoke_all();
    engine
        .settings()
        .set(Some("com.isonomic.chat"), "theme", Json(json!(1)));
    let next = tokio::time::timeout(Duration::from_millis(200), live.next()).await;
    assert!(
        matches!(next, Ok(None) | Err(_)),
        "no event after revoke: {next:?}"
    );
    let refused = chat.get("theme").await;
    assert_eq!(code(refused), ErrorCode::UnknownToken);
}

#[tokio::test]
async fn a_full_scope_refuses_a_new_key_but_keeps_its_own() {
    let engine = TestEngine::new();
    for n in 0..MAX_KEYS {
        engine
            .settings()
            .set(None, &format!("filled.key_{n}"), Json(json!(n)));
    }
    let settings = engine.client().settings();
    let over = settings.set("filled.one_more", Json(json!(true))).await;
    assert_eq!(code(over), ErrorCode::TooLarge);
    assert_eq!(settings.get("filled.one_more").await.unwrap(), None);
    // A key it holds can still change, and removing one makes room.
    settings
        .set("filled.key_0", Json(json!("again")))
        .await
        .unwrap();
    settings.remove("filled.key_1").await.unwrap();
    settings
        .set("filled.one_more", Json(json!(true)))
        .await
        .unwrap();
    assert_eq!(settings.list().await.unwrap().len(), MAX_KEYS);
    // Another scope has its own room.
    let app = engine.app_client(&app("com.isonomic.chat")).settings();
    app.set("filled.one_more", Json(json!(true))).await.unwrap();
}
