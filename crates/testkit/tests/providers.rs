// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote model providers against the in-memory engine: the shell connects
//! one with a key, its models are listed as remote to apps that may use
//! them, and removing it takes them away. Apps never reach the calls.

use isonomic_client::ClientError;
use isonomic_proto::connections::ConnectionSecret;
use isonomic_proto::manifest::ModelAccess;
use isonomic_proto::models::{Message, StreamRequest};
use isonomic_proto::providers::{AddProvider, ProviderFormat, ProviderState, RemoveProvider};
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

const KEY: &str = "test-key-0001";

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn add(name: &str, key: Option<&str>) -> AddProvider {
    AddProvider {
        name: name.into(),
        key: key.map(str::to_string),
        format: ProviderFormat::Chat,
        url: "https://models.example.com/v1".into(),
        secret: ConnectionSecret::new(KEY),
    }
}

fn manifest(remote: bool) -> Manifest {
    Manifest {
        id: format!("com.isonomic.hello{}", if remote { "" } else { "local" }),
        name: "Hello".into(),
        version: "0.0.1".into(),
        icon: "hand".into(),
        capabilities: Capabilities {
            models: Some(ModelAccess {
                any: true,
                remote,
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

#[tokio::test]
async fn a_provider_is_added_listed_used_and_removed() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    assert!(models.providers().await.unwrap().is_empty());

    let added = models
        .add_provider(add("Example Models", Some("example")))
        .await
        .unwrap();
    assert_eq!(added.id, "example");
    assert_eq!(added.state, ProviderState::Ready);
    assert_eq!(added.models, 1);
    assert_eq!(models.providers().await.unwrap(), vec![added.clone()]);
    // Nothing the engine answers carries the key.
    let shown = serde_json::to_string(&added).unwrap();
    assert!(!shown.contains(KEY), "{shown}");

    // A second one with the same key gets its own id.
    let second = models
        .add_provider(add("Example Models", Some("example")))
        .await
        .unwrap();
    assert_eq!(second.id, "example-2");

    // The shell and an app that may use remote models see its model; an
    // app that may not does not.
    let listed = models.list().await.unwrap();
    let remote = listed.iter().find(|m| m.id == "example/chat-remote");
    assert!(remote.is_some_and(|m| m.remote), "{listed:?}");
    let may = engine.app_client(&manifest(true)).models();
    assert!(may.list().await.unwrap().iter().any(|m| m.remote));
    let may_not = engine.app_client(&manifest(false)).models();
    assert!(may_not.list().await.unwrap().iter().all(|m| !m.remote));

    // Connecting a provider is the opt-in: its model streams.
    let request = StreamRequest {
        model: Some("example/chat-remote".into()),
        messages: vec![Message::user("hi")],
        tools: Vec::new(),
        temperature: None,
        max_tokens: None,
        reasoning: None,
        project: None,
    };
    assert!(may.stream(request.clone()).await.is_ok());
    assert_eq!(
        code(may_not.stream(request).await.map(|_| ())),
        ErrorCode::CapabilityDenied
    );

    models.remove_provider("example").await.unwrap();
    let left = models.list().await.unwrap();
    assert!(left.iter().all(|m| m.id != "example/chat-remote"));
    assert!(left.iter().any(|m| m.id == "example-2/chat-remote"));
    assert_eq!(
        code(models.remove_provider("example").await),
        ErrorCode::ProviderNotFound
    );
}

#[tokio::test]
async fn a_bad_provider_is_refused_and_nothing_is_kept() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    for url in [
        "http://models.example.com/v1",
        "https://someone@models.example.com/v1",
        "https://models.example.com/v1?to=elsewhere",
    ] {
        let mut bad = add("Bad", None);
        bad.url = url.into();
        assert_eq!(
            code(models.add_provider(bad).await),
            ErrorCode::ProviderRefused,
            "{url}"
        );
    }
    let mut keyless = add("Keyless", None);
    keyless.secret = ConnectionSecret::new(" ");
    assert_eq!(
        code(models.add_provider(keyless).await),
        ErrorCode::ProviderRefused
    );
    assert_eq!(
        code(models.add_provider(add(" ", None)).await),
        ErrorCode::BadRequest
    );
    let mut unknown = add("Unknown", None);
    unknown.format = ProviderFormat::Unrecognized;
    assert_eq!(
        code(models.add_provider(unknown).await),
        ErrorCode::ProviderRefused
    );
    assert!(models.providers().await.unwrap().is_empty());
}

#[tokio::test]
async fn plain_http_is_for_this_computer_alone() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    for url in [
        "http://[::1].example.com/v1",
        "http://localhost.example.com/v1",
        "http://127.0.0.1.example.com/v1",
        "http://[::2]:8080/v1",
    ] {
        let mut bad = add("Bad", None);
        bad.url = url.into();
        assert_eq!(
            code(models.add_provider(bad).await),
            ErrorCode::ProviderRefused,
            "{url}"
        );
    }
    assert!(models.providers().await.unwrap().is_empty());
    for url in [
        "http://127.0.0.1:8080/v1",
        "http://localhost:8080/v1",
        "http://[::1]:8080/v1",
    ] {
        let mut own = add("Own", None);
        own.url = url.into();
        assert!(models.add_provider(own).await.is_ok(), "{url}");
    }
    assert_eq!(models.providers().await.unwrap().len(), 3);
}

#[tokio::test]
async fn an_empty_catalogue_key_falls_back_to_the_name() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    let added = models
        .add_provider(add("Example Models", Some("")))
        .await
        .unwrap();
    assert_eq!(added.id, "example-models");
    // The key is kept as given.
    assert_eq!(added.key.as_deref(), Some(""));
    let listed = models.list().await.unwrap();
    assert!(
        listed.iter().any(|m| m.id == "example-models/chat-remote"),
        "{listed:?}"
    );
}

#[tokio::test]
async fn apps_never_reach_the_provider_calls() {
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest(true));
    let calls = [
        Call::ModelsProviders(Default::default()),
        Call::ModelsProviderAdd(add("Example", None)),
        Call::ModelsProviderRemove(RemoveProvider {
            id: "example".into(),
        }),
    ];
    for call in calls {
        let method = call.method();
        assert_eq!(
            code(app.call(call).await),
            ErrorCode::CapabilityDenied,
            "{method}"
        );
    }
    assert!(engine
        .client()
        .models()
        .providers()
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn adding_a_provider_ends_only_this_device_and_says_so() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let mut live = shell.live();
    live.wait_for(|l| l.system.is_some()).await.unwrap();
    let mut remote = shell.remote_state();
    shell
        .models()
        .add_provider(add("Example Models", Some("example")))
        .await
        .unwrap();
    remote.wait_for(|on| *on == Some(true)).await.unwrap();
}
