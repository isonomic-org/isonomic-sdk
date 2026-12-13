// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Another of the person's devices on this engine: the allow-list, the
//! token refusal and the session scope, as the engine serves a `wire`
//! stream of the device link.

use isonomic_client::{Client, ClientError, Options};
use isonomic_proto::agents::{ApprovalId, MintUserAction, SessionId};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::remote::Role;
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest};
use isonomic_testkit::{RemotePeer, TestEngine};

const CHAT: &str = "com.isonomic.chat";
const LAPTOP: &str = "4f2a91c7e0b3d5a8";

fn chat() -> Manifest {
    Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn device(engine: &TestEngine, peer: RemotePeer) -> Client {
    let runtime = tokio::runtime::Handle::current();
    Client::start(
        &runtime,
        engine.remote_connector(peer),
        Options::new("laptop"),
    )
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

#[tokio::test]
async fn a_device_with_control_drives_the_sessions_of_its_app() {
    let engine = TestEngine::new();
    let token = engine.grant(&chat());
    let window = engine.client().scoped(token).agents();
    let at_home = window.create("test").await.unwrap();
    let laptop = device(&engine, RemotePeer::control(LAPTOP, CHAT));
    assert!(laptop.status().await.is_ok());
    let agents = laptop.agents();
    let (seen, _) = agents.list(Default::default()).await.unwrap();
    assert!(seen.iter().any(|s| s.id == at_home), "{seen:?}");
    engine.agents().reply("From the desktop.");
    let created = agents.create("test").await.unwrap();
    agents.send_text(&created, "Hi").await.unwrap();
    let snapshot = window.open(&created).await.unwrap();
    assert_eq!(
        snapshot.summary.app.to_string(),
        CHAT,
        "it shows in the window as the app's own session"
    );
}

#[tokio::test]
async fn shell_and_app_calls_are_refused_to_a_device() {
    let engine = TestEngine::new();
    let laptop = device(&engine, RemotePeer::control(LAPTOP, CHAT));
    assert_eq!(code(laptop.identity().await), ErrorCode::DeviceNotAllowed);
    assert_eq!(
        code(laptop.grant(chat()).await),
        ErrorCode::DeviceNotAllowed
    );
    assert_eq!(code(laptop.shutdown().await), ErrorCode::DeviceNotAllowed);
    assert!(!engine.shutdown_requested());
    let mint = MintUserAction {
        session: SessionId::new("s-1"),
        approval: ApprovalId::new("a-1"),
        app: None,
    };
    let user_action = laptop.call(Call::ApprovalsUserAction(mint)).await;
    assert_eq!(code(user_action), ErrorCode::DeviceNotAllowed);
    let purge = laptop.agents().purge(Some(CHAT)).await;
    assert_eq!(code(purge), ErrorCode::DeviceNotAllowed);
}

#[tokio::test]
async fn a_device_cannot_borrow_an_app_token() {
    let engine = TestEngine::new();
    let token = engine.grant(&chat());
    let laptop = device(&engine, RemotePeer::control(LAPTOP, CHAT));
    let borrowed = laptop.scoped(token).agents();
    let refused = borrowed.list(Default::default()).await;
    assert_eq!(code(refused), ErrorCode::DeviceNotAllowed);
    let unknown = laptop
        .scoped(isonomic_proto::Token::new("tok-none"))
        .agents();
    assert_eq!(
        code(unknown.list(Default::default()).await),
        ErrorCode::DeviceNotAllowed,
        "a live token and a dead one answer alike"
    );
}

#[tokio::test]
async fn a_device_with_no_role_only_reads_the_status() {
    let engine = TestEngine::new();
    let peer = RemotePeer {
        device: LAPTOP.into(),
        roles: vec![],
        app: Some(CHAT.into()),
    };
    let laptop = device(&engine, peer);
    assert!(laptop.status().await.is_ok());
    let listed = laptop.agents().list(Default::default()).await;
    assert_eq!(code(listed), ErrorCode::DeviceNotAllowed);
    assert_eq!(
        code(laptop.models().list().await),
        ErrorCode::DeviceNotAllowed
    );
}

#[tokio::test]
async fn with_no_app_in_scope_a_device_has_no_sessions() {
    let engine = TestEngine::new();
    let peer = RemotePeer {
        device: LAPTOP.into(),
        roles: vec![Role::Control],
        app: None,
    };
    let laptop = device(&engine, peer);
    let created = laptop.agents().create("test").await;
    assert_eq!(code(created), ErrorCode::DeviceNotAllowed);
}

#[tokio::test]
async fn a_device_reaches_only_the_blobs_of_its_app() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let private = shell
        .blobs()
        .put("text/plain", b"the shell's")
        .await
        .unwrap();
    let laptop = device(&engine, RemotePeer::control(LAPTOP, CHAT));
    let read = laptop.blobs().get(&private.handle).await;
    assert_eq!(code(read), ErrorCode::UnknownBlob);
    let attached = laptop.blobs().put("text/plain", b"attached").await.unwrap();
    assert!(laptop.blobs().get(&attached.handle).await.is_ok());
    let none = RemotePeer {
        app: None,
        ..RemotePeer::control("phone-33aa", CHAT)
    };
    let phone = device(&engine, none);
    assert_eq!(
        code(phone.blobs().get(&attached.handle).await),
        ErrorCode::DeviceNotAllowed
    );
}

#[tokio::test]
async fn two_connections_from_one_device_each_keep_their_own_app() {
    const NOTES: &str = "com.isonomic.notes";
    let engine = TestEngine::new();
    let notes = Manifest {
        id: NOTES.into(),
        name: "Notes".into(),
        ..chat()
    };
    let window = engine.client().scoped(engine.grant(&chat())).agents();
    engine.grant(&notes);
    let first = device(&engine, RemotePeer::control(LAPTOP, CHAT));
    assert!(first.status().await.is_ok());
    let second = device(&engine, RemotePeer::control(LAPTOP, NOTES));
    assert!(second.status().await.is_ok());
    let created = first.agents().create("test").await.unwrap();
    let snapshot = window.open(&created).await.unwrap();
    assert_eq!(
        snapshot.summary.app.to_string(),
        CHAT,
        "the first connection still acts as its own app"
    );
    let other = second.agents().create("test").await.unwrap();
    let (seen, _) = first.agents().list(Default::default()).await.unwrap();
    assert!(!seen.iter().any(|s| s.id == other), "{seen:?}");
}

#[tokio::test]
async fn a_device_cannot_reach_a_remote_model_through_its_apps_own_preset() {
    let engine = TestEngine::new();
    engine.models().add(isonomic_proto::ModelInfo {
        id: "chat-cloud".into(),
        name: "Chat Cloud".into(),
        context_length: Some(32768),
        capabilities: vec!["chat".into()],
        remote: true,
        recommended: false,
    });
    let mut manifest = chat();
    manifest.capabilities.models = Some(isonomic_proto::manifest::ModelAccess {
        ids: vec!["chat-small".into(), "chat-cloud".into()],
        remote: true,
        ..Default::default()
    });
    let window = engine.client().scoped(engine.grant(&manifest)).agents();
    let preset = |id: &str, model: &str| {
        format!(
            "id = \"{id}\"\nversion = 1\nname = \"Own\"\nclass = \"interactive\"\n\n[persona]\nprompt = \"Plain words.\"\n\n[model]\nid = \"{model}\"\n\n[limits]\ntokens = 20000\nsteps = 8\nwall_ms = 60000\n"
        )
    };
    let cloud = window
        .put_preset(&preset("cloud", "chat-cloud"))
        .await
        .unwrap();
    let local = window
        .put_preset(&preset("local", "chat-small"))
        .await
        .unwrap();
    let laptop = device(&engine, RemotePeer::control(LAPTOP, CHAT)).agents();
    let refused = laptop.create(&cloud.id.to_string()).await;
    assert_eq!(code(refused), ErrorCode::ModelNotLocal);
    laptop.create(&local.id.to_string()).await.unwrap();
    // The app itself may still run its own preset on the remote model.
    window.create(&cloud.id.to_string()).await.unwrap();
}
