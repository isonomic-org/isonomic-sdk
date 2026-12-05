// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine under load from its connections: floods of garbage,
//! a connection that stops reading, hundreds dropped mid-frame, `hello`
//! sent again, and a burst of status changes.

use std::time::Duration;

use isonomic_client::BoxedStream;
use isonomic_proto::io::{read_message, write_message};
use isonomic_proto::{
    Call, ClientMessage, ErrorCode, Json, Outcome, Reply, ServerMessage, ServiceState,
    PROTOCOL_VERSION,
};
use isonomic_testkit::TestEngine;
use tokio::io::AsyncWriteExt;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

async fn raw(engine: &TestEngine) -> BoxedStream {
    (engine.connector())().await.unwrap()
}

async fn greeted(engine: &TestEngine) -> BoxedStream {
    let mut stream = raw(engine).await;
    let hello = ClientMessage::Hello {
        versions: vec![PROTOCOL_VERSION],
        client: "attacks".into(),
    };
    write_message(&mut stream, &hello).await.unwrap();
    let welcome = read_message::<_, ServerMessage>(&mut stream).await.unwrap();
    assert!(matches!(welcome, Some(ServerMessage::Welcome { .. })));
    stream
}

fn request(id: u64, call: Call) -> ClientMessage {
    let token = None;
    ClientMessage::Request { id, token, call }
}

async fn message(stream: &mut BoxedStream) -> ServerMessage {
    timeout(LIMIT, read_message(stream))
        .await
        .expect("no answer within the limit")
        .unwrap()
        .expect("the engine closed the connection")
}

fn framed(body: &[u8]) -> Vec<u8> {
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(body);
    frame
}

#[tokio::test(flavor = "multi_thread")]
async fn thousands_of_garbage_frames_are_each_answered_and_the_connection_goes_on() {
    const FRAMES: usize = 5_000;
    let engine = TestEngine::new();
    let stream = greeted(&engine).await;
    let (mut reader, mut writer) = tokio::io::split(stream);
    let writing = tokio::spawn(async move {
        let kinds: [&[u8]; 6] = [
            b"",
            b"\xff\xff\xff\xff",
            b"{",
            b"[[[[[[[[[[[[[[[[",
            br#"{"type":"request","id":"7","method":"system.shutdown"}"#,
            br#"{"type":"request","id":1,"id":1,"method":"system.shutdown"}"#,
        ];
        for n in 0..FRAMES {
            writer
                .write_all(&framed(kinds[n % kinds.len()]))
                .await
                .unwrap();
        }
        let status = request(77, Call::SystemStatus);
        write_message(&mut writer, &status).await.unwrap();
        writer
    });
    let mut refused = 0;
    loop {
        let next = timeout(LIMIT, read_message::<_, ServerMessage>(&mut reader));
        match next.await.unwrap().unwrap().unwrap() {
            ServerMessage::Response {
                id: 0,
                outcome: Outcome::Error(error),
            } => {
                assert_eq!(error.code, ErrorCode::BadRequest);
                refused += 1;
            }
            ServerMessage::Response {
                id: 77,
                outcome: Outcome::Result(Reply::Status(_)),
            } => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(refused, FRAMES);
    assert!(!engine.shutdown_requested());
    assert_eq!(engine.calls().len(), 1, "{:?}", engine.calls());
    drop(writing.await.unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_stops_reading_does_not_stall_the_others() {
    let engine = TestEngine::new();
    // Subscribes to everything the shell publishes, then never reads.
    let mut deaf = greeted(&engine).await;
    let subscribe = Call::EventsSubscribe {
        topics: vec![],
        app: None,
    };
    write_message(&mut deaf, &request(1, subscribe))
        .await
        .unwrap();
    assert!(matches!(
        message(&mut deaf).await,
        ServerMessage::Response { id: 1, .. }
    ));
    let publisher = engine.client();
    let listener = engine.client();
    let mut heard = listener.events().subscribe(&["done"]).await.unwrap();
    // Far more than the deaf connection's stream and queue hold.
    let filler = Json("f".repeat(2048).into());
    for _ in 0..2_000 {
        let events = publisher.events();
        let sent = events.publish("flood", filler.clone(), None);
        timeout(LIMIT, sent)
            .await
            .expect("publishing stalled")
            .unwrap();
    }
    publisher
        .events()
        .publish("done", Json(1.into()), None)
        .await
        .unwrap();
    let event = timeout(LIMIT, heard.next())
        .await
        .expect("the listener stalled");
    assert_eq!(event.unwrap().topic, "done");
    timeout(LIMIT, listener.status()).await.unwrap().unwrap();
    drop(deaf);
}

#[tokio::test(flavor = "multi_thread")]
async fn hundreds_of_connections_dropped_mid_frame_leave_the_engine_serving() {
    let engine = TestEngine::new();
    let mut idle = Vec::new();
    for n in 0..300u32 {
        let mut stream = if n % 2 == 0 {
            greeted(&engine).await
        } else {
            raw(&engine).await
        };
        let partial: &[u8] = match n % 5 {
            0 => &[0, 0],
            1 => &[0, 0, 0, 100, b'{', b'"'],
            2 => &[0xff, 0xff, 0xff, 0xff],
            3 => &[0, 0, 0, 0],
            _ => &[],
        };
        stream.write_all(partial).await.unwrap();
        if n % 3 == 0 {
            idle.push(stream);
        }
    }
    assert_eq!(idle.len(), 100);
    let client = engine.client();
    timeout(LIMIT, client.status()).await.unwrap().unwrap();
    let mut fresh = greeted(&engine).await;
    write_message(&mut fresh, &request(5, Call::SystemProfile))
        .await
        .unwrap();
    assert!(matches!(
        message(&mut fresh).await,
        ServerMessage::Response { id: 5, .. }
    ));
    assert!(engine.calls().iter().all(|c| c.app.is_none()));
    drop(idle);
    timeout(LIMIT, client.status()).await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_hello_or_one_with_no_common_version_is_answered_and_the_connection_goes_on() {
    let engine = TestEngine::new();
    let mut stream = greeted(&engine).await;
    let hello = |versions| ClientMessage::Hello {
        versions,
        client: "again".into(),
    };
    write_message(&mut stream, &hello(vec![PROTOCOL_VERSION]))
        .await
        .unwrap();
    assert!(
        matches!(message(&mut stream).await, ServerMessage::Welcome { version, .. } if version == PROTOCOL_VERSION)
    );
    for versions in [vec![], vec![PROTOCOL_VERSION + 1], vec![u32::MAX; 1000]] {
        write_message(&mut stream, &hello(versions)).await.unwrap();
        match message(&mut stream).await {
            ServerMessage::Response {
                id: 0,
                outcome: Outcome::Error(error),
            } => assert_eq!(error.code, ErrorCode::UnsupportedVersion),
            other => panic!("{other:?}"),
        }
    }
    let many: Vec<u32> = (0..100_000).rev().collect();
    write_message(&mut stream, &hello(many)).await.unwrap();
    assert!(
        matches!(message(&mut stream).await, ServerMessage::Welcome { version, .. } if version == PROTOCOL_VERSION)
    );
    // Whatever a refused hello means for the greeting, a request is
    // answered under its id and the connection stays.
    write_message(&mut stream, &request(9, Call::SystemStatus))
        .await
        .unwrap();
    assert!(matches!(
        message(&mut stream).await,
        ServerMessage::Response { id: 9, .. }
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_of_status_changes_leaves_the_live_view_equal_to_the_engine() {
    let engine = TestEngine::new();
    let client = engine.client();
    let mut live = client.live();
    timeout(LIMIT, live.wait_for(|l| l.system.is_some()))
        .await
        .unwrap()
        .unwrap();
    for name in ["cache", "model-server", "gateway"] {
        engine.set_service(isonomic_testkit::healthy(name, 2));
    }
    let states = [
        ServiceState::Degraded,
        ServiceState::Starting,
        ServiceState::Healthy,
        ServiceState::Stopped,
    ];
    // Far more changes than the engine's status stream holds at once.
    for n in 0..2_000usize {
        let name = ["postgres", "cache", "model-server", "gateway"][n % 4];
        engine.set_state(name, states[(n / 4 + n % 3) % 4]);
        if n % 97 == 0 {
            tokio::task::yield_now().await;
        }
    }
    // One last change per service, so each one's newest state was sent
    // after the burst that may have been skipped.
    for (name, state) in [
        ("postgres", ServiceState::Healthy),
        ("cache", ServiceState::Degraded),
        ("model-server", ServiceState::Starting),
        ("gateway", ServiceState::Healthy),
    ] {
        engine.set_state(name, state);
    }
    // By name: a view that missed a service's first change lists it
    // later than the engine does, and is no less current for that.
    let by_name = |mut status: isonomic_proto::SystemStatus| {
        status.services.sort_by(|a, b| a.name.cmp(&b.name));
        status
    };
    let expected = by_name(engine.system());
    let settled = live.wait_for(|l| l.system.clone().map(by_name).as_ref() == Some(&expected));
    timeout(LIMIT, settled)
        .await
        .expect("the live view never caught up with the engine")
        .unwrap();
}
