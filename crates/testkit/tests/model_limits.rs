// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Input over a model's context: `models.stream` and `models.embed` answer
//! `context_exceeded`, and a stream can end with it part way.

use std::time::Duration;

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::manifest::ModelAccess;
use isonomic_proto::{
    Capabilities, ErrorCode, Event, Manifest, Message, ModelChunk, Outcome, ServerMessage,
    StopReason, StreamRequest, WireError,
};
use isonomic_testkit::{Step, TestEngine};

fn app() -> Manifest {
    Manifest {
        id: "com.isonomic.hello".into(),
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

fn ask(text: &str) -> StreamRequest {
    StreamRequest {
        messages: vec![Message::system("Be brief."), Message::user(text)],
        ..Default::default()
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

async fn within<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("timed out")
}

fn hello(engine: &TestEngine) -> AppClient {
    engine.app_client(&app())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_over_the_model_limit_is_refused_and_one_under_it_runs() {
    let engine = TestEngine::new();
    // "Be brief." is 9 characters, so 11 more fit in 20.
    engine.models().limit_input("chat-small", Some(20));
    let models = hello(&engine).models();

    let refused = models.stream(ask("this message is too long")).await;
    assert_eq!(code(refused.map(|_| ())), ErrorCode::ContextExceeded);
    assert!(engine.models().requests().is_empty(), "nothing was run");

    let text = within(models.stream(ask("short one")).await.unwrap().text()).await;
    assert!(text.unwrap().ends_with("short one"));

    engine.models().limit_input("chat-small", None);
    assert!(models.stream(ask("this message is too long")).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_embedding_input_over_the_limit_is_refused() {
    let engine = TestEngine::new();
    engine.models().limit_input("embed-small", Some(5));
    let models = hello(&engine).models();
    let ok = models
        .embed(None, vec!["blue".into(), "green".into()])
        .await;
    assert_eq!(ok.unwrap().len(), 2);
    let refused = models
        .embed(None, vec!["blue".into(), "purple".into()])
        .await;
    assert_eq!(code(refused), ErrorCode::ContextExceeded);
}

/// The error message of the frozen fixture response with this id.
fn fixture_message(id: u64) -> String {
    let lines = include_str!("../../proto/fixtures/v0/models.jsonl");
    lines
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|line| line["type"] == "response" && line["id"] == id)
        .and_then(|line| line["error"]["message"].as_str().map(String::from))
        .unwrap_or_else(|| panic!("no fixture response {id}"))
}

fn message<T: std::fmt::Debug>(result: Result<T, ClientError>) -> String {
    match result {
        Err(ClientError::Engine(error)) => error.message,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_refusals_say_what_the_fixtures_say() {
    let engine = TestEngine::new();
    engine.models().limit_input("chat-small", Some(8192));
    engine.models().limit_input("embed-small", Some(512));
    let models = hello(&engine).models();

    let refused = models.stream(ask(&"a".repeat(9000))).await;
    assert_eq!(message(refused.map(|_| ())), fixture_message(240));

    let input = vec!["short".into(), "b".repeat(1210)];
    let refused = models.embed(None, input).await;
    assert_eq!(message(refused), fixture_message(241));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_can_end_with_the_context_exceeded_part_way() {
    let engine = TestEngine::new();
    let over = WireError::new(
        ErrorCode::ContextExceeded,
        "the reply is over the context of 8192 for model chat-small",
    );
    engine.models().script(
        "chat-small",
        vec![Step::Chunk(ModelChunk::text("par")), Step::Fail(over)],
    );
    let models = hello(&engine).models();
    let mut stream = models.stream(ask("hi")).await.unwrap();
    let mut last = None;
    while let Some(chunk) = within(stream.next()).await {
        last = Some(chunk.unwrap());
    }
    let last = last.unwrap();
    assert_eq!(last.stop, Some(StopReason::Error));
    assert_eq!(last.error.unwrap().code, ErrorCode::ContextExceeded);
    // `text()` turns it into the call's error.
    let stream = models.stream(ask("hi")).await.unwrap();
    assert_eq!(
        code(within(stream.text()).await),
        ErrorCode::ContextExceeded
    );
}

/// The error codes of a build from before `context_exceeded`, as it
/// decoded them: an unknown code falls to its catch-all.
#[derive(Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum OldCode {
    ModelUnavailable,
    TooLarge,
    #[serde(other)]
    Unrecognized,
}

#[derive(Debug, serde::Deserialize)]
struct OldError {
    code: OldCode,
}

#[test]
fn the_new_code_decodes_here_and_as_unrecognized_on_an_older_client() {
    let reply = r#"{"type":"response","id":240,"error":{"code":"context_exceeded","message":"the messages are over the context of 8192 for model chat-small"}}"#;
    let ServerMessage::Response {
        outcome: Outcome::Error(error),
        ..
    } = serde_json::from_str(reply).unwrap()
    else {
        panic!("not an error response");
    };
    assert_eq!(error.code, ErrorCode::ContextExceeded);
    let chunk = r#"{"type":"event","subscription":40,"event":"model_chunk","data":{"stop":"error","error":{"code":"context_exceeded","message":"the reply is over the context of 8192 for model chat-small"}}}"#;
    let ServerMessage::Event { event, .. } = serde_json::from_str(chunk).unwrap() else {
        panic!("not an event");
    };
    let Event::ModelChunk(chunk) = event else {
        panic!("not a chunk");
    };
    assert_eq!(chunk.error.unwrap().code, ErrorCode::ContextExceeded);

    let body: serde_json::Value = serde_json::from_str(reply).unwrap();
    let old: OldError = serde_json::from_value(body["error"].clone()).unwrap();
    assert_eq!(old.code, OldCode::Unrecognized);
    // A code this build does not know decodes the same way here.
    let newer = r#"{"code":"over_quota","message":"m"}"#;
    let newer: isonomic_proto::WireError = serde_json::from_str(newer).unwrap();
    assert_eq!(newer.code, ErrorCode::Unrecognized);
}
