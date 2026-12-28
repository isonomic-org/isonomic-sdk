// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Messages over the frame limit: a reply that does not fit is answered
//! with `too_large`, a model chunk that does not fit ends its stream, a
//! session event that does not fit shows the reader a gap and the stream
//! goes on past it, a session list is paged to fit, and the connection goes on working
//! after each.

use std::time::Duration;

use isonomic_client::{AppClient, ClientError, SessionStream, SessionUpdate};
use isonomic_proto::agents::ListSessions;
use isonomic_proto::manifest::{AgentsAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::sql::Column;
use isonomic_proto::{
    Capabilities, ErrorCode, Manifest, Message, ModelChunk, Rows, StopReason, StreamRequest,
    MAX_FRAME_BYTES,
};
use isonomic_testkit::{varied_text, Step, TestEngine, Unsent};

fn manifest() -> Manifest {
    Manifest {
        id: "com.isonomic.chat".into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            sql: Some(SqlAccess::default()),
            models: Some(ModelAccess {
                any: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![Schema {
            name: "chat".into(),
        }],
    }
}

fn app(engine: &TestEngine) -> AppClient {
    engine.client().scoped(engine.grant(&manifest()))
}

async fn within<T>(what: &str, future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), future)
        .await
        .unwrap_or_else(|_| panic!("{what}: no answer within 10 s"))
}

/// Every update up to and including `turn.end`: the event types seen, and
/// each gap as `(after, next)`.
async fn to_turn_end(stream: &mut SessionStream) -> (Vec<String>, Vec<(u64, u64)>) {
    let (mut seen, mut gaps) = (Vec::new(), Vec::new());
    loop {
        match within("the session stream", stream.next()).await {
            Some(SessionUpdate::Event(event)) => {
                let kind = event.event.type_name().to_string();
                seen.push(kind.clone());
                if kind == "turn.end" {
                    return (seen, gaps);
                }
            }
            Some(SessionUpdate::Delta(_)) => {}
            Some(SessionUpdate::Gap { after, next }) => gaps.push((after, next)),
            other => panic!("expected turn.end, got {other:?} after {seen:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_over_the_frame_limit_does_not_take_the_connection_with_it() {
    let engine = TestEngine::new();
    let agents = app(&engine).agents();
    engine.agents().reply(&varied_text(1_100_000));
    let session = agents.create("test").await.unwrap();
    let mut stream = agents.subscribe(&session, 0).await.unwrap();
    agents.send_text(&session, "Hi").await.unwrap();

    // The assistant event is left out: one gap where it was, then the
    // stream goes on to the end of the turn.
    let (seen, gaps) = to_turn_end(&mut stream).await;
    assert!(!seen.contains(&"assistant".to_string()), "{seen:?}");
    let log = engine.agents().log(&session);
    let assistant = log
        .iter()
        .find(|e| e.event.type_name() == "assistant")
        .expect("the engine kept the reply");
    let gap = (assistant.seq - 1, assistant.seq + 1);
    assert_eq!(gaps, vec![gap]);
    let end = log
        .iter()
        .find(|e| e.event.type_name() == "turn.end")
        .unwrap();
    assert_eq!(seen.len() as u64, end.seq - 1, "every other event arrived");
    assert_eq!(stream.last_seq(), end.seq);
    let left_out = engine.unsent().into_iter().any(|unsent| {
        matches!(unsent, Unsent::Event { kind: "session_event", bytes, .. } if bytes > MAX_FRAME_BYTES)
    });
    assert!(left_out, "{:?}", engine.unsent());

    // Every call after it is answered.
    let listed = within("sessions.list", agents.list(Default::default())).await;
    assert_eq!(listed.unwrap().0.len(), 1);
    let snapshot = within("sessions.open", agents.open(&session))
        .await
        .unwrap();
    assert_eq!(snapshot.turn_open, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn subscribing_again_meets_the_same_gap_and_still_reaches_the_end() {
    let engine = TestEngine::new();
    let agents = app(&engine).agents();
    engine.agents().reply(&varied_text(1_100_000));
    let session = agents.create("test").await.unwrap();
    let mut stream = agents.subscribe(&session, 0).await.unwrap();
    agents.send_text(&session, "Hi").await.unwrap();
    let (_, gaps) = to_turn_end(&mut stream).await;
    let (after, _) = gaps[0];
    drop(stream);

    // As the gap's doc says: try again from `after`. The same gap comes
    // back, and the stream still reaches the end of the turn.
    let mut again = agents.subscribe(&session, after).await.unwrap();
    let (seen, again_gaps) = to_turn_end(&mut again).await;
    assert_eq!(again_gaps, gaps);
    assert!(!seen.is_empty());
    within("presets.list", agents.presets()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_chunk_over_the_frame_limit_ends_its_stream_as_too_large() {
    let engine = TestEngine::new();
    let models = engine.app_client(&manifest()).models();
    let chunks = vec![
        Step::Chunk(ModelChunk::text("start ")),
        Step::Chunk(ModelChunk::text("c".repeat(1_100_000))),
        Step::Chunk(ModelChunk::text(" never seen")),
        Step::Chunk(ModelChunk {
            stop: Some(StopReason::End),
            ..Default::default()
        }),
    ];
    engine.models().script("chat-small", chunks);
    let ask = StreamRequest {
        messages: vec![Message::user("hi")],
        ..Default::default()
    };
    let stream = models.stream(ask.clone()).await.unwrap();
    match within("the model stream", stream.text()).await {
        Err(ClientError::Engine(error)) => assert_eq!(error.code, ErrorCode::TooLarge),
        other => panic!("expected too_large, got {other:?}"),
    }
    let unsent = engine.unsent();
    assert!(
        matches!(
            unsent.as_slice(),
            [Unsent::Event {
                kind: "model_chunk",
                ..
            }]
        ),
        "{unsent:?}"
    );
    // The next stream on the same connection runs as usual.
    let done = ModelChunk {
        stop: Some(StopReason::End),
        ..Default::default()
    };
    let steps = vec![Step::Chunk(ModelChunk::text("fine")), Step::Chunk(done)];
    engine.models().script("chat-small", steps);
    let next = models.stream(ask).await.unwrap();
    let text = within("the next stream", next.text()).await.unwrap();
    assert_eq!(text, "fine");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_over_the_frame_limit_is_refused_as_too_large() {
    let engine = TestEngine::new();
    let client = app(&engine);
    let big = "select body from notes";
    let rows = Rows {
        columns: vec![Column {
            name: "body".into(),
            kind: "text".into(),
        }],
        rows: (0..3).map(|_| vec!["n".repeat(400_000).into()]).collect(),
    };
    engine.sql().respond("chat", big, rows);
    let sql = client.sql();
    match within("the large query", sql.query(big, vec![])).await {
        Err(ClientError::Engine(error)) => {
            assert_eq!(error.code, ErrorCode::TooLarge);
            assert!(error.message.contains("frame limit"), "{}", error.message);
        }
        other => panic!("expected too_large, got {other:?}"),
    }
    assert!(matches!(
        engine.unsent().as_slice(),
        [Unsent::Reply { bytes, .. }] if *bytes > MAX_FRAME_BYTES
    ));
    let small = within("the next query", sql.query("select 1", vec![])).await;
    assert_eq!(small.unwrap(), Rows::default());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_list_is_paged_to_fit_one_frame() {
    let engine = TestEngine::new();
    let agents = app(&engine).agents();
    // Titles are at most 200 bytes, so a page over the limit takes some
    // thousands of sessions.
    let title = "t".repeat(200);
    let total = 3_000;
    for _ in 0..total {
        let session = agents.create("test").await.unwrap();
        agents.rename(&session, &title).await.unwrap();
    }
    let mut cursor = None;
    let mut seen = 0;
    let mut pages = 0;
    loop {
        let filter = ListSessions {
            cursor: cursor.take(),
            limit: total,
            ..Default::default()
        };
        let (items, next) = within("sessions.list", agents.list(filter)).await.unwrap();
        assert!(!items.is_empty());
        seen += items.len();
        pages += 1;
        match next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(seen, total as usize, "every session, each once");
    assert!(pages > 1, "a page over the limit is split");
    assert!(engine.unsent().is_empty(), "{:?}", engine.unsent());
}
