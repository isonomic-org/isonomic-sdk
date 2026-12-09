// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Input too large for a model: `models.stream` and `models.embed` answer
//! `too_large`, and a stream can end with it part way.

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

async fn hello(engine: &TestEngine) -> AppClient {
    engine.app_client(&app())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_over_the_model_limit_is_too_large_and_one_under_it_runs() {
    let engine = TestEngine::new();
    // "Be brief." is 9 characters, so 11 more fit in 20.
    engine.models().limit_input("chat-small", Some(20));
    let models = hello(&engine).await.models();

    let refused = models.stream(ask("this message is too long")).await;
    assert_eq!(code(refused.map(|_| ())), ErrorCode::TooLarge);
    assert!(engine.models().requests().is_empty(), "nothing was run");

    let text = within(models.stream(ask("short one")).await.unwrap().text()).await;
    assert!(text.unwrap().ends_with("short one"));

    engine.models().limit_input("chat-small", None);
    assert!(models.stream(ask("this message is too long")).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_embedding_input_over_the_limit_is_too_large() {
    let engine = TestEngine::new();
    engine.models().limit_input("embed-small", Some(5));
    let models = hello(&engine).await.models();
    let ok = models
        .embed(None, vec!["blue".into(), "green".into()])
        .await;
    assert_eq!(ok.unwrap().len(), 2);
    let refused = models
        .embed(None, vec!["blue".into(), "purple".into()])
        .await;
    assert_eq!(code(refused), ErrorCode::TooLarge);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_can_end_too_large_part_way() {
    let engine = TestEngine::new();
    let over = WireError::new(ErrorCode::TooLarge, "the reply is over the model's context");
    engine.models().script(
        "chat-small",
        vec![Step::Chunk(ModelChunk::text("par")), Step::Fail(over)],
    );
    let models = hello(&engine).await.models();
    let mut stream = models.stream(ask("hi")).await.unwrap();
    let mut last = None;
    while let Some(chunk) = within(stream.next()).await {
        last = Some(chunk.unwrap());
    }
    let last = last.unwrap();
    assert_eq!(last.stop, Some(StopReason::Error));
    assert_eq!(last.error.unwrap().code, ErrorCode::TooLarge);
    // `text()` turns it into the call's error.
    let stream = models.stream(ask("hi")).await.unwrap();
    assert_eq!(code(within(stream.text()).await), ErrorCode::TooLarge);
}

/// The code is the one blobs already use, so a client that knows blobs
/// decodes the model case as `TooLarge`, not `unrecognized`.
#[test]
fn the_model_case_decodes_as_the_existing_code() {
    let reply = r#"{"type":"response","id":218,"error":{"code":"too_large","message":"9120 tokens is over the context of 8192 for model chat-small"}}"#;
    let ServerMessage::Response {
        outcome: Outcome::Error(error),
        ..
    } = serde_json::from_str(reply).unwrap()
    else {
        panic!("not an error response");
    };
    assert_eq!(error.code, ErrorCode::TooLarge);
    let chunk = r#"{"type":"event","subscription":34,"event":"model_chunk","data":{"stop":"error","error":{"code":"too_large","message":"the reply is over the context of 8192 for model chat-small"}}}"#;
    let ServerMessage::Event { event, .. } = serde_json::from_str(chunk).unwrap() else {
        panic!("not an event");
    };
    let Event::ModelChunk(chunk) = event else {
        panic!("not a chunk");
    };
    assert_eq!(chunk.error.unwrap().code, ErrorCode::TooLarge);
}
