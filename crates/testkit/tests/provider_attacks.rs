// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote providers under attack, against the in-memory engine: the
//! person's key must come back in no frame to anyone, an id belongs to
//! one provider for ever, a provider's models are remote models in every
//! call that takes a model, a reply outlives the provider it streams
//! from and nothing else does, and what the window sends as a name is
//! not kept when nobody could read it or list it again.

use std::time::Duration;

use isonomic_client::{BoxedStream, ClientError};
use isonomic_proto::agents::CreateSession;
use isonomic_proto::connections::ConnectionSecret;
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::models::{Message, ModelState, StopReason, StreamRequest};
use isonomic_proto::providers::{AddProvider, ProviderFormat};
use isonomic_proto::{
    Call, Capabilities, ClientMessage, ErrorCode, Manifest, ModelChunk, Token, MAX_FRAME_BYTES,
    PROTOCOL_VERSION,
};
use isonomic_testkit::{Gate, Step, TestEngine};
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::time::timeout;

/// The person's key. No word of the suite and no id holds it.
const KEY: &str = "zqxprovidersecret";
const LIMIT: Duration = Duration::from_secs(10);

fn add(name: &str, url: &str) -> AddProvider {
    AddProvider {
        name: name.into(),
        key: None,
        format: ProviderFormat::Chat,
        url: url.into(),
        secret: ConnectionSecret::new(KEY),
    }
}

const URL: &str = "https://models.example.com/v1";

fn manifest(id: &str, access: ModelAccess) -> Manifest {
    Manifest {
        id: format!("com.isonomic.{id}"),
        name: "Providers".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            models: Some(access),
            agents: Some(AgentsAccess::default()),
            ..Capabilities::default()
        },
        schemas: Vec::new(),
    }
}

fn any_remote() -> ModelAccess {
    ModelAccess {
        any: true,
        remote: true,
        ..ModelAccess::default()
    }
}

fn code<T>(result: Result<T, ClientError>) -> ErrorCode {
    match result.map(|_| ()) {
        Err(ClientError::Engine(error)) => {
            assert!(error.message.len() <= 512, "a long refusal");
            assert!(!error.message.contains(KEY), "{}", error.message);
            error.code
        }
        other => panic!("expected a refusal from the engine, got {other:?}"),
    }
}

fn call(method: &str, params: Value) -> Call {
    // A method without params is written without them.
    let with = serde_json::from_value(json!({"method": method, "params": params}));
    with.unwrap_or_else(|error| {
        serde_json::from_value(json!({"method": method})).unwrap_or_else(|_| panic!("{error}"))
    })
}

fn session_on(model: &str) -> CreateSession {
    let params = json!({"preset": "chat", "model": model});
    serde_json::from_value(params).unwrap()
}

fn ask(model: &str) -> StreamRequest {
    StreamRequest {
        model: Some(model.into()),
        messages: vec![Message::user("hello there")],
        ..StreamRequest::default()
    }
}

async fn greeted(engine: &TestEngine) -> BoxedStream {
    let mut stream = (engine.connector())().await.unwrap();
    let hello = ClientMessage::Hello {
        versions: vec![PROTOCOL_VERSION],
        client: "provider-attacks".into(),
    };
    write_message(&mut stream, &hello).await.unwrap();
    assert!(read_frame(&mut stream).await.unwrap().is_some());
    stream
}

/// Send one request and read frames until its answer: every frame read,
/// events included, as the bytes the engine wrote.
async fn exchange(
    stream: &mut BoxedStream,
    id: u64,
    token: Option<&Token>,
    call: Call,
    seen: &mut Vec<Vec<u8>>,
) -> Value {
    let request = ClientMessage::Request {
        id,
        token: token.cloned(),
        call,
    };
    write_message(stream, &request).await.unwrap();
    loop {
        let frame = timeout(LIMIT, read_frame(stream))
            .await
            .expect("no answer within the limit")
            .unwrap()
            .expect("the engine closed the connection");
        let value: Value = serde_json::from_slice(&frame).unwrap();
        seen.push(frame);
        if value["type"] == "response" && value["id"] == id {
            return value;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_frame_and_no_record_holds_a_providers_key() {
    let engine = TestEngine::new();
    engine.set_logs("engine", &["started", "a provider was connected"]);
    let app = engine.grant(&manifest("looker", any_remote()));
    let mut shell = greeted(&engine).await;
    let mut seen = Vec::new();
    let mut id = 0;
    let mut next = || {
        id += 1;
        id
    };

    // The shell listens to everything it can before the key arrives.
    for (method, params) in [
        ("system.subscribe", json!({})),
        ("events.subscribe", json!({"topics": []})),
    ] {
        exchange(&mut shell, next(), None, call(method, params), &mut seen).await;
    }

    // The key arrives in adds that are kept and in adds that are refused
    // for every reason, and as the only text of every other field.
    let sound = json!({"name": "Example", "key": "example", "format": "chat", "url": URL,
        "secret": KEY});
    let with = |field: &str, value: Value| {
        let mut params = sound.clone();
        params[field] = value;
        params
    };
    let adds = [
        sound.clone(),
        sound.clone(),
        with("format", json!("messages")),
        with("format", json!("responses")),
        with("url", json!("http://models.example.com/v1")),
        with("url", json!(format!("https://{KEY}@models.example.com/v1"))),
        with(
            "url",
            json!(format!("https://models.example.com/v1?key={KEY}")),
        ),
        with("url", json!(format!("https://models.example.com/v1#{KEY}"))),
        with(
            "url",
            json!(format!("https://models.example.com/v1\n{KEY}")),
        ),
        with("url", json!(KEY)),
        with("name", json!(" ")),
        with("secret", json!(format!(" {KEY} "))),
        with("secret", json!(KEY.repeat(MAX_FRAME_BYTES / KEY.len() / 2))),
    ];
    let mut kept = 0;
    for params in adds {
        let add = call("models.provider_add", params);
        let answer = exchange(&mut shell, next(), None, add, &mut seen).await;
        kept += usize::from(answer.get("result").is_some());
    }
    assert_eq!(
        kept, 5,
        "three sound adds and two keys with padding or size"
    );

    // Frames the decoder refuses, with the key where the secret goes.
    for secret in [json!([KEY]), json!({KEY: KEY}), json!(null), json!(7)] {
        let frame = json!({"type": "request", "id": next(), "method": "models.provider_add",
            "params": with("secret", secret)});
        let body = serde_json::to_vec(&frame).unwrap();
        let mut bytes = (body.len() as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(&body);
        shell.write_all(&bytes).await.unwrap();
        let answer = read_frame(&mut shell).await.unwrap().unwrap();
        let value: Value = serde_json::from_slice(&answer).unwrap();
        assert_eq!(value["error"]["code"], "bad_request", "{value}");
        seen.push(answer);
    }

    // Then everyone asks for everything that could show a provider.
    let remote = "example/chat-remote";
    let stream = json!({"model": remote, "messages": [{"role": "user", "content": "say it"}]});
    let questions = [
        ("models.providers", json!({})),
        ("models.list", json!({})),
        ("models.info", json!({"model": remote})),
        ("models.catalogue", json!({})),
        ("models.recommended", json!({})),
        ("models.stream", stream),
        (
            "models.embed",
            json!({"model": remote, "input": ["say it"]}),
        ),
        ("models.download", json!({"model": remote})),
        ("models.remove", json!({"id": remote})),
        ("system.status", json!({})),
        ("system.profile", json!({})),
        ("system.logs", json!({"service": "engine"})),
        ("connections.list", json!({})),
        ("models.provider_remove", json!({"id": KEY})),
        ("models.provider_remove", json!({"id": "example"})),
        ("models.providers", json!({})),
    ];
    let mut looker = greeted(&engine).await;
    for (method, params) in questions {
        for (stream, token) in [(&mut shell, None), (&mut looker, Some(&app))] {
            let question = call(method, params.clone());
            exchange(stream, next(), token, question, &mut seen).await;
        }
    }
    // What the stream still had to say.
    while let Ok(Ok(Some(frame))) =
        timeout(Duration::from_millis(300), read_frame(&mut shell)).await
    {
        seen.push(frame);
    }

    assert!(seen.len() > 50, "the frames were read");
    for frame in &seen {
        let text = String::from_utf8_lossy(frame);
        assert!(!text.contains(KEY), "a frame holds the key: {text:.300}");
    }
    // What the engine keeps for a test to read holds no key either.
    let kept = format!("{:?} {:?}", engine.calls(), engine.models().requests());
    assert!(!kept.contains(KEY), "{kept:.300}");
}

#[tokio::test]
async fn a_removed_providers_id_is_never_given_to_another() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    let first = models.add_provider(add("Example", URL)).await.unwrap();
    assert_eq!(first.id, "example");
    // An app the person allowed this provider's model, and no other.
    let named = ModelAccess {
        ids: vec!["example/chat-remote".into()],
        remote: true,
        ..ModelAccess::default()
    };
    let app = engine.app_client(&manifest("named", named));
    assert_eq!(app.models().list().await.unwrap().len(), 1);
    assert!(app
        .models()
        .stream(ask("example/chat-remote"))
        .await
        .is_ok());

    // The provider goes, and another is connected under the same name,
    // at another address with another account.
    models.remove_provider("example").await.unwrap();
    let mut ids = vec![first.id];
    for round in 0..40 {
        let url = format!("https://other{round}.example.com/v1");
        let next = models.add_provider(add("Example", &url)).await.unwrap();
        assert!(!ids.contains(&next.id), "{} was given twice", next.id);
        // What named the first provider's model reaches nothing now.
        assert!(app.models().list().await.unwrap().is_empty());
        assert_eq!(
            code(app.models().stream(ask("example/chat-remote")).await),
            ErrorCode::UnknownModel
        );
        if round % 2 == 0 {
            models.remove_provider(&next.id).await.unwrap();
        }
        ids.push(next.id);
    }
    // A catalogue key that spells an id already given gets another.
    let mut spelled = add("Other", URL);
    spelled.key = Some("example-3".into());
    let other = models.add_provider(spelled).await.unwrap();
    assert!(!ids.contains(&other.id), "{} was given twice", other.id);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_outlives_its_provider_and_nothing_else_does() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    let provider = models.add_provider(add("Example", URL)).await.unwrap();
    let remote = format!("{}/chat-remote", provider.id);
    let gate = Gate::new();
    engine.models().script(
        &remote,
        vec![
            Step::Chunk(ModelChunk::text("before ")),
            Step::Hold(gate.clone()),
            Step::Chunk(ModelChunk::text("after")),
        ],
    );
    let app = engine.app_client(&manifest("talker", any_remote()));
    let mut streams = Vec::new();
    for _ in 0..6 {
        let mut stream = app.models().stream(ask(&remote)).await.unwrap();
        let first = timeout(LIMIT, stream.next()).await.unwrap().unwrap();
        assert_eq!(first.unwrap().text, "before ");
        streams.push(stream);
    }

    models.remove_provider(&provider.id).await.unwrap();
    // Gone for every caller and every call that names a model.
    for caller in [&models, &app.models()] {
        assert!(caller.list().await.unwrap().iter().all(|m| !m.remote));
        assert_eq!(code(caller.info(&remote).await), ErrorCode::UnknownModel);
        assert_eq!(
            code(caller.stream(ask(&remote)).await),
            ErrorCode::UnknownModel
        );
    }
    assert_eq!(
        code(app.agents().create_with(session_on(&remote)).await),
        ErrorCode::UnknownModel
    );

    // The replies under way run to their end.
    gate.open();
    for mut stream in streams {
        let chunk = timeout(LIMIT, stream.next()).await.unwrap().unwrap();
        assert_eq!(chunk.unwrap().text, "after");
        let last = timeout(LIMIT, stream.next()).await.unwrap().unwrap();
        assert_eq!(last.unwrap().stop, Some(StopReason::End));
        assert!(timeout(LIMIT, stream.next()).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn a_providers_model_is_a_remote_model_in_every_call() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    // A local model whose name starts like the provider's id.
    engine.models().add(isonomic_proto::ModelInfo {
        id: "example-local".into(),
        name: "Local".into(),
        context_length: None,
        capabilities: vec!["chat".into()],
        remote: false,
        recommended: false,
    });
    let before = models.catalogue().await.unwrap();
    let provider = models.add_provider(add("Example", URL)).await.unwrap();
    let remote = format!("{}/chat-remote", provider.id);

    // Ready, with no file: nothing to size, license, fetch or remove.
    let detail = models.info(&remote).await.unwrap();
    assert_eq!(detail.state, ModelState::Ready);
    assert_eq!((detail.size_bytes, detail.license), (None, None));
    assert!(detail.info.remote);
    assert_eq!(models.catalogue().await.unwrap(), before);
    assert!(models.download(&remote).await.is_err());
    assert!(models.remove(&remote).await.is_err());
    assert!(
        models.info(&remote).await.is_ok(),
        "a refused remove took it"
    );
    assert_eq!(
        code(models.embed(Some(&remote), vec!["text".into()]).await),
        ErrorCode::Unsupported
    );
    // Never the default: a caller that names no model gets a local one.
    let unnamed = StreamRequest {
        model: None,
        ..ask("x")
    };
    assert_eq!(
        models.stream(unnamed.clone()).await.unwrap().model(),
        "chat-small"
    );
    engine.models().set_default_chat(None);
    assert_eq!(code(models.stream(unnamed).await), ErrorCode::UnknownModel);

    // Apps: seen and used with `remote`, and never without, whatever
    // else the manifest names.
    let near = ModelAccess {
        any: true,
        ids: vec![remote.clone()],
        remote: false,
    };
    let near = engine.app_client(&manifest("near", near));
    assert!(near
        .models()
        .list()
        .await
        .unwrap()
        .iter()
        .all(|m| !m.remote));
    for answer in [
        code(near.models().info(&remote).await),
        code(near.models().stream(ask(&remote)).await),
        code(near.agents().create_with(session_on(&remote)).await),
    ] {
        assert_eq!(answer, ErrorCode::CapabilityDenied);
    }
    let far = engine.app_client(&manifest("far", any_remote()));
    assert!(far.models().info(&remote).await.is_ok());
    assert!(far.agents().create_with(session_on(&remote)).await.is_ok());

    // Removing the provider takes its models and no model beside them.
    models.remove_provider(&provider.id).await.unwrap();
    let left: Vec<String> = models
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(left, ["chat-small", "embed-small", "example-local"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "testkit.providers.unreadable_name_kept: a provider's name and key are kept whatever they hold"]
async fn a_name_nobody_can_read_or_list_again_is_not_kept() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    // Names and catalogue keys of nothing a person sees.
    for unreadable in ["\u{200b}", "\u{202e}elpmaxE", "Exam\nple", "\u{0}"] {
        assert!(
            models.add_provider(add(unreadable, URL)).await.is_err(),
            "kept the name {unreadable:?}"
        );
    }
    // And of a size that makes the list too large for a frame: three of
    // them, each well within one.
    let long = "n".repeat(MAX_FRAME_BYTES / 3);
    for field in 0..3 {
        let mut large = add("Large", URL);
        match field {
            0 => large.name = long.clone(),
            1 => large.key = Some(long.clone()),
            _ => large.url = format!("{URL}/{long}"),
        }
        let _ = models.add_provider(large).await;
    }
    let listed = models.providers().await;
    assert!(listed.is_ok(), "the providers can no longer be listed");
    for provider in listed.unwrap() {
        models.remove_provider(&provider.id).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "testkit.providers.session_outlives_provider: a session goes on answering on a removed provider's model"]
async fn a_session_on_a_removed_providers_model_takes_no_new_turn() {
    let engine = TestEngine::new();
    let models = engine.client().models();
    let provider = models.add_provider(add("Example", URL)).await.unwrap();
    let remote = format!("{}/chat-remote", provider.id);
    let app = engine.app_client(&manifest("talker", any_remote()));
    let session = app.agents().create_with(session_on(&remote)).await.unwrap();
    app.agents().send_text(&session, "hello").await.unwrap();
    let before = app.agents().open(&session).await.unwrap().summary.last_seq;

    // The key is forgotten: nothing can answer on this model any more.
    models.remove_provider(&provider.id).await.unwrap();
    let sent = app.agents().send_text(&session, "and again").await;
    assert!(sent.is_err(), "a turn was taken on a model that is gone");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let after = app.agents().open(&session).await.unwrap().summary.last_seq;
    assert_eq!(after, before, "the session went on without its model");
}
