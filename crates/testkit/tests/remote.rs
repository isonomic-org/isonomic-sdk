// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Checking and changing a provider, the project a reply is counted to,
//! what remote models used, and the person's switch for remote models,
//! against the in-memory engine. Apps never reach the shell's calls.

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::agents::CreateSession;
use isonomic_proto::connections::ConnectionSecret;
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::models::{Message, StreamRequest, Usage};
use isonomic_proto::providers::{
    AddProvider, EditProvider, ProviderFormat, ProviderState, TestProvider,
};
use isonomic_proto::usage::{GetRemoteState, GetUsage, ModelUsage, SetRemote, MAX_PROJECT_BYTES};
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest, ModelChunk, StopReason, WireError};
use isonomic_testkit::{Gate, Step, TestEngine};

const KEY: &str = "test-key-0001";
const NEW_KEY: &str = "test-key-0002";
const REMOTE: &str = "example/chat-remote";

fn refusal<T: std::fmt::Debug>(result: Result<T, ClientError>) -> WireError {
    match result {
        Err(ClientError::Engine(error)) => error,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    refusal(result).code
}

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Hello".into(),
        version: "0.0.1".into(),
        icon: "hand".into(),
        capabilities: Capabilities {
            models: Some(ModelAccess {
                any: true,
                remote: true,
                ..Default::default()
            }),
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

/// An engine with the provider `example` connected, and an app that may
/// use remote models.
async fn connected() -> (TestEngine, AppClient) {
    let engine = TestEngine::new();
    let add = AddProvider {
        name: "Example Models".into(),
        key: Some("example".into()),
        format: ProviderFormat::Chat,
        url: "https://models.example.com/v1".into(),
        secret: ConnectionSecret::new(KEY),
    };
    engine.client().models().add_provider(add).await.unwrap();
    let app = engine.app_client(&manifest("com.isonomic.hello"));
    (engine, app)
}

fn edit(id: &str) -> EditProvider {
    EditProvider {
        id: id.into(),
        name: None,
        url: None,
        secret: None,
    }
}

fn ask(model: &str, project: Option<&str>) -> StreamRequest {
    StreamRequest {
        model: Some(model.into()),
        messages: vec![Message::user("one two three")],
        project: project.map(str::to_string),
        ..Default::default()
    }
}

fn row(app: Option<&str>, project: Option<&str>, replies: u64) -> ModelUsage {
    // The echo: three words in, five out ("You said: one two three").
    ModelUsage {
        app: app.map(str::to_string),
        project: project.map(str::to_string),
        model: REMOTE.into(),
        replies,
        input_tokens: 3 * replies,
        output_tokens: 5 * replies,
        reasoning_tokens: 0,
        cached_input_tokens: 0,
    }
}

#[tokio::test]
async fn a_test_says_where_a_provider_stands() {
    let (engine, _) = connected().await;
    let models = engine.client().models();
    let ready = models.test_provider("example").await.unwrap();
    assert_eq!(ready.state, ProviderState::Ready);
    assert_eq!((ready.error.as_deref(), ready.models), (None, 1));

    let words = "The provider could not be reached.";
    engine.models().fail_provider("example", words);
    let failed = models.test_provider("example").await.unwrap();
    assert_eq!(failed.state, ProviderState::Failed);
    assert_eq!(failed.error.as_deref(), Some(words));
    // Its models as last listed stay, and the list says the same.
    assert_eq!(failed.models, 1);
    assert_eq!(models.providers().await.unwrap(), vec![failed]);
    assert!(models.list().await.unwrap().iter().any(|m| m.id == REMOTE));

    engine.models().recover_provider("example");
    let again = models.test_provider("example").await.unwrap();
    assert_eq!(again, ready);
    assert_eq!(
        code(models.test_provider("other").await),
        ErrorCode::ProviderNotFound
    );
}

#[tokio::test]
async fn an_edit_changes_a_provider_in_place() {
    let (engine, _) = connected().await;
    let models = engine.client().models();
    let before = models.providers().await.unwrap().remove(0);

    let renamed = EditProvider {
        name: Some("Work".into()),
        ..edit("example")
    };
    let renamed = models.edit_provider(renamed).await.unwrap();
    assert_eq!(renamed.name, "Work");
    assert_eq!(
        engine.models().provider_key("example").as_deref(),
        Some(KEY)
    );

    let moved = EditProvider {
        url: Some("https://work.example.com/v1".into()),
        secret: Some(ConnectionSecret::new(NEW_KEY)),
        ..edit("example")
    };
    let moved = models.edit_provider(moved).await.unwrap();
    assert_eq!(moved.url, "https://work.example.com/v1");
    // The id, the catalogue key and the format never change, and the
    // provider's models keep their ids.
    assert_eq!(
        (&moved.id, &moved.key, moved.format),
        (&before.id, &before.key, before.format)
    );
    assert_eq!(moved.name, "Work");
    assert!(models.list().await.unwrap().iter().any(|m| m.id == REMOTE));
    // The new key replaced the kept one, and no answer carries either.
    let kept = engine.models().provider_key("example");
    assert_eq!(kept.as_deref(), Some(NEW_KEY));
    let shown = serde_json::to_string(&moved).unwrap();
    assert!(!shown.contains(NEW_KEY) && !shown.contains(KEY), "{shown}");
    assert_eq!(models.providers().await.unwrap(), vec![moved.clone()]);

    // Nothing to change is no change.
    assert_eq!(models.edit_provider(edit("example")).await.unwrap(), moved);
    assert_eq!(
        code(models.edit_provider(edit("other")).await),
        ErrorCode::ProviderNotFound
    );
}

#[tokio::test]
async fn a_refused_edit_changes_nothing_and_quotes_nothing() {
    let (engine, _) = connected().await;
    let models = engine.client().models();
    let before = models.providers().await.unwrap();
    let address = "http://plain.example.com/v1";
    let refused = [
        (
            EditProvider {
                name: Some("Work".into()),
                url: Some(address.into()),
                ..edit("example")
            },
            ErrorCode::ProviderRefused,
        ),
        (
            EditProvider {
                name: Some("Work".into()),
                secret: Some(ConnectionSecret::new("  ")),
                ..edit("example")
            },
            ErrorCode::ProviderRefused,
        ),
        (
            EditProvider {
                name: Some(" ".into()),
                secret: Some(ConnectionSecret::new(NEW_KEY)),
                ..edit("example")
            },
            ErrorCode::BadRequest,
        ),
    ];
    for (bad, expected) in refused {
        let error = refusal(models.edit_provider(bad).await);
        assert_eq!(error.code, expected, "{}", error.message);
        // The field and the rule only: never the address or a key.
        for value in [address, "plain.example.com", NEW_KEY, KEY] {
            assert!(!error.message.contains(value), "{}", error.message);
        }
    }

    // A provider that cannot be reached refuses a new address or key with
    // its own words, and still takes a new name.
    let words = "The provider did not accept this key.";
    engine.models().fail_provider("example", words);
    let rekey = EditProvider {
        name: Some("Work".into()),
        secret: Some(ConnectionSecret::new(NEW_KEY)),
        ..edit("example")
    };
    let error = refusal(models.edit_provider(rekey).await);
    assert_eq!(error.code, ErrorCode::ProviderRefused);
    assert_eq!(error.message, words);
    assert_eq!(models.providers().await.unwrap(), before);
    assert_eq!(
        engine.models().provider_key("example").as_deref(),
        Some(KEY)
    );

    let rename = EditProvider {
        name: Some("Work".into()),
        ..edit("example")
    };
    assert_eq!(models.edit_provider(rename).await.unwrap().name, "Work");
}

#[tokio::test]
async fn remote_replies_are_counted_per_app_project_and_model() {
    let (engine, app) = connected().await;
    let shell = engine.client().models();
    assert!(shell.usage(None).await.unwrap().is_empty());

    let hello = "com.isonomic.hello";
    for project in [Some("trip"), Some("trip"), None, Some("notes")] {
        let stream = app.models().stream(ask(REMOTE, project)).await.unwrap();
        stream.text().await.unwrap();
    }
    // Another app naming the same project is counted to itself, and the
    // window's own replies to no app.
    let other = engine.app_client(&manifest("com.isonomic.other"));
    let stream = other.models().stream(ask(REMOTE, Some("trip"))).await;
    stream.unwrap().text().await.unwrap();
    shell
        .stream(ask(REMOTE, None))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    // A local model counts nothing.
    let local = app.models().stream(ask("chat-small", Some("trip"))).await;
    local.unwrap().text().await.unwrap();

    let expected = vec![
        row(None, None, 1),
        row(Some(hello), None, 1),
        row(Some(hello), Some("notes"), 1),
        row(Some(hello), Some("trip"), 2),
        row(Some("com.isonomic.other"), Some("trip"), 1),
    ];
    assert_eq!(shell.usage(None).await.unwrap(), expected);
    assert_eq!(shell.usage(Some(hello)).await.unwrap(), expected[1..4]);
    assert!(shell
        .usage(Some("com.isonomic.none"))
        .await
        .unwrap()
        .is_empty());
    // The request reached the model with its project.
    let seen = engine.models().requests();
    assert_eq!(seen[0].project.as_deref(), Some("trip"));
}

#[tokio::test]
async fn usage_is_what_the_provider_reported() {
    let (engine, app) = connected().await;
    let reported = ModelChunk {
        usage: Some(Usage {
            input_tokens: 100,
            output_tokens: 40,
            reasoning_tokens: Some(15),
            cost_micros: None,
        }),
        stop: Some(StopReason::End),
        ..ModelChunk::default()
    };
    let steps = vec![Step::Chunk(ModelChunk::text("Hi")), Step::Chunk(reported)];
    engine.models().script(REMOTE, steps);
    let stream = app.models().stream(ask(REMOTE, Some("trip"))).await;
    stream.unwrap().text().await.unwrap();
    // A reply that reports no usage counts nothing.
    let silent = vec![Step::Chunk(ModelChunk::stop(StopReason::End))];
    engine.models().script(REMOTE, silent);
    let stream = app.models().stream(ask(REMOTE, Some("trip"))).await;
    stream.unwrap().text().await.unwrap();
    // A test adds what the fake cannot report itself.
    engine.models().add_usage(ModelUsage {
        cached_input_tokens: 60,
        ..row(Some("com.isonomic.hello"), Some("trip"), 0)
    });

    let rows = engine.client().models().usage(None).await.unwrap();
    let expected = ModelUsage {
        replies: 1,
        input_tokens: 100,
        output_tokens: 40,
        reasoning_tokens: 15,
        cached_input_tokens: 60,
        ..row(Some("com.isonomic.hello"), Some("trip"), 0)
    };
    assert_eq!(rows, vec![expected]);
}

#[tokio::test]
async fn a_project_is_short_plain_text() {
    let (engine, app) = connected().await;
    let long = "x".repeat(MAX_PROJECT_BYTES + 1);
    for bad in ["", " ", "a\nb", long.as_str()] {
        let stream = app.models().stream(ask(REMOTE, Some(bad))).await;
        assert_eq!(code(stream.map(|_| ())), ErrorCode::BadRequest, "{bad:?}");
        let create = CreateSession {
            preset: "test".into(),
            title: None,
            location_opt_in: false,
            model: None,
            project: Some(bad.into()),
            components: None,
            batch: false,
        };
        let created = app.agents().create_with(create).await;
        assert_eq!(code(created), ErrorCode::BadRequest, "{bad:?}");
    }
    assert!(engine.models().requests().is_empty());

    // An app may name a project for a session; one that names none has
    // none.
    let create = CreateSession {
        preset: "test".into(),
        title: None,
        location_opt_in: false,
        model: None,
        project: Some("trip".into()),
        components: None,
        batch: false,
    };
    let session = app.agents().create_with(create).await.unwrap();
    assert_eq!(engine.agents().project(&session).as_deref(), Some("trip"));
    let plain = app.agents().create("test").await.unwrap();
    assert_eq!(engine.agents().project(&plain), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_remote_off_cuts_remote_replies_and_refuses_new_ones() {
    let (engine, app) = connected().await;
    let shell = engine.client().models();
    // Connecting a provider turned remote models on.
    assert!(shell.remote().await.unwrap());

    let (remote_gate, local_gate) = (Gate::new(), Gate::new());
    let held = |gate: &Gate| {
        vec![
            Step::Chunk(ModelChunk::text("It is")),
            Step::Hold(gate.clone()),
            Step::Chunk(ModelChunk::text(" late")),
        ]
    };
    engine.models().script(REMOTE, held(&remote_gate));
    engine.models().script("chat-small", held(&local_gate));
    let mut remote = app.models().stream(ask(REMOTE, None)).await.unwrap();
    let mut window = shell.stream(ask(REMOTE, None)).await.unwrap();
    let mut local = app.models().stream(ask("chat-small", None)).await.unwrap();
    for stream in [&mut remote, &mut window, &mut local] {
        assert_eq!(stream.next().await.unwrap().unwrap().text, "It is");
    }

    shell.set_remote(false).await.unwrap();
    assert!(!shell.remote().await.unwrap());
    // Each remote reply ends with its last chunk, an app's and the
    // window's alike; nothing follows it.
    for stream in [&mut remote, &mut window] {
        let last = stream.next().await.unwrap().unwrap();
        assert_eq!(last.stop, Some(StopReason::Cancelled));
        assert!(stream.next().await.is_none());
    }
    // A cut reply reported no usage, and it was not the caller's cancel.
    assert!(shell.usage(None).await.unwrap().is_empty());
    assert_eq!(engine.models().cancels(), 0);
    // The local reply goes on to its own end.
    local_gate.open();
    assert_eq!(local.next().await.unwrap().unwrap().text, " late");
    assert_eq!(
        local.next().await.unwrap().unwrap().stop,
        Some(StopReason::End)
    );

    // Remote models stay listed, the provider stays connected, and using
    // one is refused until the switch is on again.
    assert!(app.models().list().await.unwrap().iter().any(|m| m.remote));
    assert_eq!(shell.providers().await.unwrap().len(), 1);
    let refused = app.models().stream(ask(REMOTE, None)).await;
    assert_eq!(code(refused.map(|_| ())), ErrorCode::RemoteDisabled);
    // Connecting another provider does not turn them back on.
    let second = AddProvider {
        name: "Second".into(),
        key: None,
        format: ProviderFormat::Messages,
        url: "https://second.example.com/v1".into(),
        secret: ConnectionSecret::new(KEY),
    };
    shell.add_provider(second).await.unwrap();
    assert!(!shell.remote().await.unwrap());

    shell.set_remote(true).await.unwrap();
    assert!(shell.remote().await.unwrap());
    remote_gate.open();
    let stream = app.models().stream(ask(REMOTE, None)).await.unwrap();
    assert_eq!(stream.text().await.unwrap(), "It is late");
}

#[tokio::test]
async fn the_switch_starts_off_in_the_test_engine() {
    let engine = TestEngine::new();
    let shell = engine.client().models();
    assert!(!shell.remote().await.unwrap());
    assert!(!engine.models().remote_enabled());
    // Turning it off again with nothing streaming is fine.
    shell.set_remote(false).await.unwrap();
    engine.models().set_remote_enabled(true);
    assert!(shell.remote().await.unwrap());
}

#[tokio::test]
async fn the_switch_is_announced_as_remote_state() {
    let engine = TestEngine::new();
    let client = engine.client();
    let mut announced = client.remote_state();
    client.models().set_remote(true).await.unwrap();
    let on = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        announced.wait_for(|on| *on == Some(true)),
    );
    on.await.expect("timed out").unwrap();
    client.models().set_remote(false).await.unwrap();
    let off = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        announced.wait_for(|on| *on == Some(false)),
    );
    off.await.expect("timed out").unwrap();
}

#[tokio::test]
async fn apps_never_reach_the_shells_calls() {
    let (engine, app) = connected().await;
    let calls = [
        Call::ModelsProviderTest(TestProvider {
            id: "example".into(),
        }),
        Call::ModelsProviderEdit(EditProvider {
            name: Some("Mine".into()),
            ..edit("example")
        }),
        Call::ModelsUsage(GetUsage::default()),
        Call::ModelsUsage(GetUsage {
            app: Some("com.isonomic.hello".into()),
        }),
        Call::ModelsRemote(SetRemote { on: false }),
        Call::ModelsRemoteState(GetRemoteState {}),
    ];
    for call in calls {
        let method = call.method();
        assert_eq!(
            code(app.call(call).await),
            ErrorCode::CapabilityDenied,
            "{method}"
        );
    }
    let shell = engine.client().models();
    assert!(shell.remote().await.unwrap());
    assert_eq!(shell.providers().await.unwrap()[0].name, "Example Models");
}
