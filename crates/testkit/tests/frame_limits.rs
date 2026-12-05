// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine at the frame limit from its own side: an answer or an
//! event that would not fit a frame must not silence the connection it
//! was meant for. Raw frames only, so nothing the client adds is in play.

use std::time::Duration;

use isonomic_client::BoxedStream;
use isonomic_proto::io::{read_message, write_message};
use isonomic_proto::manifest::{AgentsAccess, BlobAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::permissions::{Asked, RequestPermission};
use isonomic_proto::{
    Call, Capabilities, ClientMessage, Event, Json, Manifest, Outcome, Reply, ServerMessage, Token,
    MAX_FRAME_BYTES, PROTOCOL_VERSION,
};
use isonomic_testkit::TestEngine;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

/// No refusal needs more than this to say what it refuses.
const SMALL: usize = 1024;

async fn greeted(engine: &TestEngine) -> BoxedStream {
    let mut stream = (engine.connector())().await.unwrap();
    let hello = ClientMessage::Hello {
        versions: vec![PROTOCOL_VERSION],
        client: "frame-limits".into(),
    };
    write_message(&mut stream, &hello).await.unwrap();
    let welcome = read_message::<_, ServerMessage>(&mut stream).await.unwrap();
    assert!(matches!(welcome, Some(ServerMessage::Welcome { .. })));
    stream
}

async fn message(stream: &mut BoxedStream) -> ServerMessage {
    timeout(LIMIT, read_message(stream))
        .await
        .expect("no answer within the limit: the connection went silent")
        .unwrap()
        .expect("the engine closed the connection")
}

async fn send(stream: &mut BoxedStream, id: u64, token: Option<&Token>, call: Call) {
    let token = token.cloned();
    let request = ClientMessage::Request { id, token, call };
    write_message(stream, &request).await.unwrap();
}

fn manifest() -> Manifest {
    Manifest {
        id: "com.isonomic.frame-limits".into(),
        name: "Frame limits".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess::default()),
            models: Some(ModelAccess::default()),
            blobs: Some(BlobAccess::default()),
            agents: Some(AgentsAccess::default()),
            ..Capabilities::default()
        },
        schemas: vec![Schema {
            name: "limits".into(),
        }],
    }
}

/// A name that nearly fills a frame: any answer quoting it cannot fit.
fn huge() -> String {
    "n".repeat(MAX_FRAME_BYTES - 512)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_that_would_quote_a_name_as_large_as_a_frame_is_still_answered() {
    let engine = TestEngine::new();
    let token = engine.grant(&manifest());
    let mut stream = greeted(&engine).await;
    let app = Some(&token);
    let calls: Vec<(Option<&Token>, Call)> = vec![
        (None, Call::BlobsInfo { handle: huge() }),
        (app, Call::BlobsDelete { handle: huge() }),
        (
            None,
            Call::SystemLogs {
                service: huge(),
                limit: None,
            },
        ),
        (None, Call::SystemRetry { service: huge() }),
        (app, Call::ModelsInfo { model: huge() }),
        (
            app,
            Call::EventsPublish {
                topic: huge(),
                data: Json::default(),
                sender: None,
                app: None,
            },
        ),
        (
            app,
            Call::EventsSubscribe {
                topics: vec![],
                app: Some(huge()),
            },
        ),
        (
            app,
            Call::SqlQuery {
                sql: "select 1".into(),
                params: vec![],
                schema: Some(huge()),
            },
        ),
        (
            app,
            Call::PermissionsRequest(RequestPermission {
                ask: Asked::Kit(huge()),
                user_action: None,
            }),
        ),
    ];
    for (n, (token, call)) in calls.into_iter().enumerate() {
        let (id, method) = (100 + n as u64, call.method());
        send(&mut stream, id, token, call).await;
        match message(&mut stream).await {
            ServerMessage::Response {
                id: answered,
                outcome: Outcome::Error(error),
            } => {
                assert_eq!(answered, id, "{method}");
                let size = error.message.len();
                assert!(size <= SMALL, "{method}: a {size}-byte refusal");
            }
            other => panic!("{method}: {other:?}"),
        }
    }
    send(&mut stream, 999, None, Call::SystemStatus).await;
    let last = message(&mut stream).await;
    assert!(
        matches!(
            &last,
            ServerMessage::Response {
                id: 999,
                outcome: Outcome::Result(Reply::Status(_))
            }
        ),
        "{last:?}"
    );
}

/// `events.publish` with a payload sized so the request is exactly
/// `frame` bytes long.
fn publish_of(id: u64, frame: usize) -> ClientMessage {
    let call = |text: String| ClientMessage::Request {
        id,
        token: None,
        call: Call::EventsPublish {
            topic: "t".into(),
            data: Json(serde_json::Value::String(text)),
            sender: None,
            app: None,
        },
    };
    let empty = serde_json::to_vec(&call(String::new())).unwrap().len();
    let request = call("p".repeat(frame - empty));
    assert_eq!(serde_json::to_vec(&request).unwrap().len(), frame);
    request
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_too_large_for_a_frame_does_not_silence_its_subscribers() {
    let engine = TestEngine::new();
    let mut listener = greeted(&engine).await;
    // Subscription ids grow, so the event's envelope outgrows the request's.
    for id in 1..=12 {
        let topics = vec![format!("unused-{id}")];
        send(
            &mut listener,
            id,
            None,
            Call::EventsSubscribe { topics, app: None },
        )
        .await;
        message(&mut listener).await;
    }
    let all = Call::EventsSubscribe {
        topics: vec![],
        app: None,
    };
    send(&mut listener, 20, None, all).await;
    let subscription = match message(&mut listener).await {
        ServerMessage::Response {
            id: 20,
            outcome: Outcome::Result(Reply::Listening { subscription }),
        } => subscription,
        other => panic!("{other:?}"),
    };
    assert!(subscription >= 10, "{subscription}");

    // The largest publish a frame carries: as an event it is over the limit.
    let mut publisher = greeted(&engine).await;
    write_message(&mut publisher, &publish_of(1, MAX_FRAME_BYTES))
        .await
        .unwrap();
    let answer = message(&mut publisher).await;
    assert!(
        matches!(answer, ServerMessage::Response { id: 1, .. }),
        "{answer:?}"
    );
    write_message(&mut publisher, &publish_of(2, 256))
        .await
        .unwrap();
    message(&mut publisher).await;

    // The listener still hears what fits, and is still answered.
    send(&mut listener, 30, None, Call::SystemStatus).await;
    let (mut heard, mut answered) = (false, false);
    while !(heard && answered) {
        match message(&mut listener).await {
            ServerMessage::Event {
                subscription: on,
                event: Event::AppEvent(event),
            } => {
                assert_eq!(on, subscription);
                let size = serde_json::to_vec(&event.data).unwrap().len();
                assert!(
                    size < 512,
                    "the oversized event arrived whole: {size} bytes"
                );
                heard = true;
            }
            ServerMessage::Response { id: 30, .. } => answered = true,
            other => panic!("{other:?}"),
        }
    }
}
