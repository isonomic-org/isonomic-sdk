// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The scripted engine behind the window's settings cases: connections
//! that are added, signed in, refused, held, reconnected and removed, and
//! models that download, cancel, are removed or do not fit on the disk.
//! Each failure comes from the test, through `fail_next`, the sign-in
//! switches or the free disk, so the cases run without an engine.

use std::time::Duration;

use isonomic_client::{Client, ClientError, DownloadStream};
use isonomic_proto::connections::{
    AddConnection, Connection, ConnectionSecret, ConnectionState, Server,
};
use isonomic_proto::models::{DownloadOutcome, DownloadProgress, ModelState};
use isonomic_proto::{ErrorCode, WireError};
use isonomic_testkit::{DownloadStep, Gate, TestEngine, DISK_HEADROOM};

const SIZE: u64 = 2 << 30;

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn engine_error<T: std::fmt::Debug>(result: Result<T, ClientError>) -> WireError {
    match result {
        Err(ClientError::Engine(error)) => error,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn remote(name: &str, secret: Option<&str>) -> AddConnection {
    AddConnection {
        name: name.into(),
        key: Some("files".into()),
        server: Server::Remote {
            url: "https://tools.example.com/api".into(),
        },
        secret: secret.map(ConnectionSecret::new),
    }
}

async fn shell(engine: &TestEngine) -> Client {
    let client = engine.client();
    let mut live = client.live();
    let open = live.wait_for(|l| l.system.is_some());
    tokio::time::timeout(Duration::from_secs(5), open)
        .await
        .expect("no status within 5 s")
        .expect("the client stopped");
    client
}

async fn heard(client: &Client, id: &str, state: ConnectionState) -> Connection {
    let mut changes = client.connections().changes();
    let reached = changes.wait_for(|s| s.get(id).is_some_and(|c| c.state == state));
    let states = tokio::time::timeout(Duration::from_secs(5), reached)
        .await
        .unwrap_or_else(|_| panic!("{id} did not reach {state:?} within 5 s"))
        .expect("the client stopped");
    states[id].clone()
}

async fn next(stream: &mut DownloadStream) -> DownloadProgress {
    let next = tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
    next.expect("no event within 5 s")
        .expect("the stream ended")
        .expect("the connection dropped")
}

async fn to_end(stream: &mut DownloadStream) -> DownloadProgress {
    loop {
        let event = next(stream).await;
        if event.outcome.is_some() {
            return event;
        }
    }
}

#[tokio::test]
async fn an_add_refused_once_succeeds_when_tried_again() {
    let engine = TestEngine::new();
    let connections = shell(&engine).await.connections();
    let refused = WireError::new(ErrorCode::SignInFailed, "The key was not accepted.");
    engine.fail_next("connections.add", refused.clone());
    let first = connections.add(remote("Tracker", Some("wrong-key"))).await;
    assert_eq!(engine_error(first), refused);
    assert!(connections.list().await.unwrap().is_empty());
    let added = connections
        .add(remote("Tracker", Some("right-key")))
        .await
        .unwrap();
    assert_eq!(added.state, ConnectionState::Ready);
    assert_eq!(
        engine.connections().secret(&added.id).as_deref(),
        Some("right-key")
    );
}

#[tokio::test]
async fn a_sign_in_can_be_refused_failed_or_left_unfinished() {
    let engine = TestEngine::new();
    let shell = shell(&engine).await;
    let connections = shell.connections();
    let added = connections.add(remote("Files", None)).await.unwrap();
    // Refused before any page opens.
    let offline = WireError::new(ErrorCode::SignInFailed, "The server could not be reached.");
    engine.fail_next("connections.sign_in", offline.clone());
    assert_eq!(engine_error(connections.sign_in(&added.id).await), offline);
    // The person closes the page: it opens, and nothing more happens.
    engine.connections().hold_sign_ins(true);
    connections.sign_in(&added.id).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let listed = connections.list().await.unwrap();
    assert_eq!(listed[0].state, ConnectionState::NeedsSignIn);
    engine.connections().hold_sign_ins(false);
    // The server says no.
    engine
        .connections()
        .fail_sign_ins(Some("Access was denied."));
    connections.sign_in(&added.id).await.unwrap();
    let failed = heard(&shell, &added.id, ConnectionState::Failed).await;
    assert_eq!(failed.error.as_deref(), Some("Access was denied."));
    // Trying again after the person allows it.
    engine.connections().fail_sign_ins(None);
    connections.sign_in(&added.id).await.unwrap();
    let ready = heard(&shell, &added.id, ConnectionState::Ready).await;
    assert_eq!(ready.error, None);
}

#[tokio::test]
async fn an_expired_connection_reconnects_under_the_same_id() {
    let engine = TestEngine::new();
    let shell = shell(&engine).await;
    let connections = shell.connections();
    let id = engine
        .connections()
        .insert(remote("Mail", None), ConnectionState::Ready, None);
    assert_eq!(connections.list().await.unwrap()[0].id, id);
    engine
        .connections()
        .set_state(&id, ConnectionState::NeedsSignIn, None);
    heard(&shell, &id, ConnectionState::NeedsSignIn).await;
    connections.sign_in(&id).await.unwrap();
    heard(&shell, &id, ConnectionState::Ready).await;
    let listed = connections.list().await.unwrap();
    assert_eq!((listed.len(), listed[0].id.as_str()), (1, id.as_str()));
}

#[tokio::test]
async fn a_remove_can_be_refused_and_then_goes_through() {
    let engine = TestEngine::new();
    let shell = shell(&engine).await;
    let connections = shell.connections();
    let id = engine
        .connections()
        .insert(remote("Files", None), ConnectionState::Ready, None);
    let busy = WireError::new(ErrorCode::Unsupported, "A chat is using this connection.");
    engine.fail_next("connections.remove", busy.clone());
    assert_eq!(engine_error(connections.remove(&id).await), busy);
    assert_eq!(connections.list().await.unwrap().len(), 1);
    connections.remove(&id).await.unwrap();
    assert!(connections.list().await.unwrap().is_empty());
    assert_eq!(
        code(connections.remove(&id).await),
        ErrorCode::ConnectionNotFound
    );
}

#[tokio::test]
async fn fifty_seeded_connections_list_in_order() {
    let engine = TestEngine::new();
    let connections = shell(&engine).await.connections();
    let ids: Vec<String> = (0..50)
        .map(|n| {
            let state = match n % 3 {
                0 => ConnectionState::Ready,
                1 => ConnectionState::NeedsSignIn,
                _ => ConnectionState::Failed,
            };
            let error = (n % 3 == 2).then_some("The server stopped answering.");
            engine
                .connections()
                .insert(remote(&format!("Server {n}"), None), state, error)
        })
        .collect();
    let listed = connections.list().await.unwrap();
    let listed_ids: Vec<_> = listed.iter().map(|c| c.id.clone()).collect();
    assert_eq!(listed_ids, ids);
    assert_eq!(listed[2].state, ConnectionState::Failed);
    assert_eq!(
        listed[2].error.as_deref(),
        Some("The server stopped answering.")
    );
}

#[tokio::test]
async fn a_full_disk_refuses_the_download_and_says_how_much_is_needed() {
    let engine = TestEngine::new();
    engine.models().uninstall("chat-small");
    engine.models().set_size("chat-small", Some(SIZE));
    engine.models().set_free_disk(Some(SIZE));
    let models = engine.client().models();
    let refused = engine_error(models.download("chat-small").await);
    assert_eq!(refused.code, ErrorCode::TooLarge);
    assert!(refused.message.contains("not enough free disk space"));
    assert!(refused.message.contains("chat-small"));
    assert_eq!(
        models.info("chat-small").await.unwrap().state,
        ModelState::NotInstalled
    );
    // Room for the model and the headroom: it downloads.
    engine.models().set_free_disk(Some(SIZE + DISK_HEADROOM));
    let mut download = models.download("chat-small").await.unwrap();
    assert_eq!(
        to_end(&mut download).await.outcome,
        Some(DownloadOutcome::Installed)
    );
    // An installed model needs no room.
    engine.models().set_free_disk(Some(0));
    models.download("chat-small").await.unwrap();
}

#[tokio::test]
async fn a_disk_that_fills_mid_download_fails_it() {
    let engine = TestEngine::new();
    engine.models().uninstall("chat-small");
    let full = WireError::new(ErrorCode::TooLarge, "The disk is full.");
    let steps = vec![
        DownloadStep::Progress(SIZE / 2),
        DownloadStep::Fail(full.clone()),
    ];
    engine.models().script_download("chat-small", steps);
    let models = engine.client().models();
    let mut download = models.download("chat-small").await.unwrap();
    let last = to_end(&mut download).await;
    assert_eq!(last.outcome, Some(DownloadOutcome::Failed));
    assert_eq!(last.error, Some(full));
    assert!(!engine.models().installed("chat-small"));
}

#[tokio::test]
async fn cancel_and_remove_can_be_refused_once() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    let in_use = WireError::new(ErrorCode::ModelUnavailable, "A chat is using this model.");
    engine.fail_next("models.remove", in_use.clone());
    assert_eq!(engine_error(models.remove("chat-small").await), in_use);
    assert!(engine.models().installed("chat-small"));
    models.remove("chat-small").await.unwrap();
    assert!(!engine.models().installed("chat-small"));
    // A held download whose cancel is refused once keeps going.
    let gate = Gate::new();
    let steps = vec![DownloadStep::Progress(1024), DownloadStep::Hold(gate)];
    engine.models().script_download("chat-small", steps);
    let mut download = models.download("chat-small").await.unwrap();
    while next(&mut download).await.received_bytes < 1024 {}
    let stuck = WireError::new(ErrorCode::DownloadRunning, "The download is finishing.");
    engine.fail_next("models.download_cancel", stuck.clone());
    assert_eq!(
        engine_error(models.cancel_download("chat-small").await),
        stuck
    );
    models.cancel_download("chat-small").await.unwrap();
    assert_eq!(
        to_end(&mut download).await.outcome,
        Some(DownloadOutcome::Cancelled)
    );
}

#[test]
#[should_panic(expected = "no method")]
fn fail_next_refuses_a_method_that_does_not_exist() {
    TestEngine::new().fail_next("models.explode", WireError::new(ErrorCode::NotFound, "no"));
}
