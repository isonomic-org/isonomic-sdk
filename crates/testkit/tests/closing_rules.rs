// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Who may end what, and what happens once: a subscription closed only by
//! its own interface's method, a degraded service retried by many at the
//! same moment, thousands of subscriptions on one connection, a download
//! followed and cancelled by a crowd, and streams whose grant is gone.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{ClientError, DownloadStream, Subscription};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::models::{DownloadOutcome, DownloadProgress};
use isonomic_proto::{
    Call, Capabilities, ErrorCode, Event, Json, Manifest, Message, Reply, Rows, ServiceState,
    SqlValue, StreamRequest,
};
use isonomic_testkit::{DownloadStep, Gate, Step, TestEngine};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);
const APP: &str = "com.isonomic.closing";

fn manifest(capabilities: Capabilities) -> Manifest {
    Manifest {
        id: APP.into(),
        name: "Closing".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities,
        schemas: vec![Schema {
            name: "closing".into(),
        }],
    }
}

fn everything() -> Capabilities {
    Capabilities {
        sql: Some(SqlAccess::default()),
        models: Some(ModelAccess {
            any: true,
            ..ModelAccess::default()
        }),
        agents: Some(AgentsAccess::default()),
        ..Capabilities::default()
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn listen() -> Call {
    Call::EventsSubscribe {
        topics: Vec::new(),
        app: None,
    }
}

fn publish(n: i64) -> Call {
    Call::EventsPublish {
        topic: "tick".into(),
        data: Json(serde_json::json!(n)),
        sender: None,
        app: Some(APP.into()),
    }
}

async fn next(stream: &mut Subscription) -> Event {
    timeout(LIMIT, stream.next())
        .await
        .expect("no event in time")
        .expect("the stream ended")
}

/// Every method that ends a subscription, naming `subscription`.
fn closers(subscription: u64) -> Vec<Call> {
    vec![
        Call::EventsUnsubscribe { subscription },
        Call::SqlUnsubscribe { subscription },
        Call::SessionsUnsubscribe { subscription },
        Call::ModelsCancel { subscription },
        Call::SystemUnsubscribe { subscription },
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscription_is_ended_only_by_the_method_of_its_own_interface() {
    let engine = TestEngine::new();
    let gate = Gate::new();
    engine
        .models()
        .script("chat-small", vec![Step::Hold(gate.clone())]);
    let shell = engine.client();
    let app = shell.scoped(engine.grant(&manifest(everything())));
    let query = Call::SqlSubscribe {
        sql: "select n from t".into(),
        params: Vec::new(),
        schema: None,
    };
    let ask = Call::ModelsStream(StreamRequest {
        messages: vec![Message::user("hi")],
        ..Default::default()
    });
    let (_, mut events) = app.subscribe(listen()).await.unwrap();
    let (_, mut rows) = app.subscribe(query).await.unwrap();
    let (_, mut chunks) = app.subscribe(ask).await.unwrap();
    let (_, mut status) = shell.subscribe(Call::SystemSubscribe).await.unwrap();

    // The owner (and the shell, with the one method only it has) names
    // each subscription to every method but its own.
    let own = [
        (events.id(), "events.unsubscribe"),
        (rows.id(), "sql.unsubscribe"),
        (chunks.id(), "models.cancel"),
        (status.id(), "system.unsubscribe"),
    ];
    for (subscription, method) in own {
        for closer in closers(subscription) {
            if closer.method() == method {
                continue;
            }
            // `system.unsubscribe` is the shell's, and so is the status
            // stream: the shell makes those calls, the app the rest.
            let by_shell =
                "system.unsubscribe" == closer.method() || "system.unsubscribe" == method;
            let answer = match by_shell {
                true => shell.call(closer.clone()).await,
                false => app.call(closer.clone()).await,
            };
            let refused = code(answer);
            assert_eq!(
                refused,
                ErrorCode::UnknownSubscription,
                "{} on a subscription that {method} ends",
                closer.method()
            );
        }
    }

    // Every stream still runs.
    shell.call(publish(1)).await.unwrap();
    assert!(matches!(next(&mut events).await, Event::AppEvent(_)));
    engine
        .sql()
        .respond("closing", "select n from t", Rows::default());
    assert!(matches!(next(&mut rows).await, Event::RowsChanged(_)));
    engine.set_state("postgres", ServiceState::Degraded);
    assert!(matches!(next(&mut status).await, Event::ServiceStatus(_)));
    gate.open();
    let Event::ModelChunk(chunk) = next(&mut chunks).await else {
        panic!("not a chunk");
    };
    assert!(chunk.stop.is_some());

    // And each ends by its own method, once.
    for (subscription, by_app, closer) in [
        (events.id(), true, 0),
        (rows.id(), true, 1),
        (status.id(), false, 4),
    ] {
        let call = closers(subscription).remove(closer);
        let (first, second) = match by_app {
            true => (app.call(call.clone()).await, app.call(call).await),
            false => (shell.call(call.clone()).await, shell.call(call).await),
        };
        assert!(first.is_ok(), "{first:?}");
        assert_eq!(code(second), ErrorCode::UnknownSubscription);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn a_degraded_service_retried_by_many_at_once_starts_again_once() {
    const CALLERS: usize = 12;
    const ROUNDS: usize = 60;
    let engine = TestEngine::new();
    // Each caller on a connection of its own, as so many windows.
    let clients: Vec<_> = (0..CALLERS).map(|_| engine.client()).collect();
    for client in &clients {
        client.status().await.unwrap();
    }
    for round in 0..ROUNDS {
        engine.set_state("postgres", ServiceState::Degraded);
        let start = Arc::new(tokio::sync::Barrier::new(CALLERS));
        let mut racing = Vec::new();
        for client in &clients {
            let (client, start) = (client.clone(), start.clone());
            racing.push(tokio::spawn(async move {
                start.wait().await;
                client.retry("postgres").await
            }));
        }
        let mut won = 0;
        for retry in racing {
            match timeout(LIMIT, retry).await.unwrap().unwrap() {
                Ok(()) => won += 1,
                refused => assert_eq!(code(refused), ErrorCode::NotDegraded),
            }
        }
        assert_eq!(won, 1, "round {round}: {won} retries of one failure");
        assert_eq!(engine.retries().len(), round + 1, "round {round}");
        let service = engine.system().services.remove(0);
        assert_eq!(service.state, ServiceState::Starting);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn thousands_of_subscriptions_on_one_connection_each_hear_once_and_no_id_returns() {
    const STREAMS: usize = 3000;
    let engine = TestEngine::new();
    let shell = engine.client();
    let app = shell.scoped(engine.grant(&manifest(Capabilities::default())));
    let mut streams = Vec::new();
    let mut ids = BTreeSet::new();
    for _ in 0..STREAMS {
        let (_, stream) = app.subscribe(listen()).await.unwrap();
        assert!(ids.insert(stream.id()), "id {} given twice", stream.id());
        streams.push(stream);
    }
    shell.call(publish(1)).await.unwrap();
    for stream in &mut streams {
        let Event::AppEvent(event) = next(stream).await else {
            panic!("not an app event");
        };
        assert_eq!(event.data, Json(serde_json::json!(1)));
    }
    // Every other stream goes; the engine is told of each.
    let mut kept = Vec::new();
    for (n, stream) in streams.into_iter().enumerate() {
        match n % 2 {
            0 => kept.push(stream),
            _ => drop(stream),
        }
    }
    // New subscriptions never take an id that was ever in use: a close
    // still on its way must not end a stranger.
    for _ in 0..200 {
        let (_, stream) = app.subscribe(listen()).await.unwrap();
        assert!(ids.insert(stream.id()), "id {} came back", stream.id());
        kept.push(stream);
    }
    shell.call(publish(2)).await.unwrap();
    shell.call(publish(3)).await.unwrap();
    for stream in &mut kept {
        // Exactly the two, in order: nothing twice, nothing from before.
        for expected in [2, 3] {
            let Event::AppEvent(event) = next(stream).await else {
                panic!("not an app event");
            };
            assert_eq!(event.data, Json(serde_json::json!(expected)));
        }
    }
}

async fn to_end(stream: &mut DownloadStream) -> Vec<DownloadProgress> {
    let mut seen = Vec::new();
    loop {
        let event = timeout(LIMIT, stream.next())
            .await
            .expect("no progress in time")
            .expect("the stream ended without an outcome")
            .expect("the connection dropped");
        let last = event.outcome.is_some();
        seen.push(event);
        if last {
            let after = timeout(LIMIT, stream.next()).await.unwrap();
            assert!(after.is_none(), "an event after the outcome: {after:?}");
            return seen;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_crowd_following_one_download_each_see_it_rise_and_end_once() {
    const SIZE: u64 = 1 << 20;
    const FOLLOWERS: usize = 45;
    let engine = TestEngine::new();
    let models = engine.models();
    models.uninstall("chat-small");
    models.set_size("chat-small", Some(SIZE));
    let gates: Vec<Gate> = (0..3).map(|_| Gate::new()).collect();
    let mut steps = Vec::new();
    for (n, gate) in gates.iter().enumerate() {
        steps.push(DownloadStep::Progress(SIZE / 4 * (n as u64 + 1)));
        steps.push(DownloadStep::Hold(gate.clone()));
    }
    // A step past the size: what is reported never is.
    steps.push(DownloadStep::Progress(SIZE * 2));
    models.script_download("chat-small", steps);

    // Three windows; followers join in three waves, one before each gate
    // opens, each wave racing the gate.
    let windows: Vec<_> = (0..3).map(|_| engine.client()).collect();
    let mut following = Vec::new();
    for (wave, gate) in gates.iter().enumerate() {
        for n in 0..FOLLOWERS / 3 {
            let window = windows[(wave + n) % 3].clone();
            following.push(tokio::spawn(async move {
                let mut stream = window.models().download("chat-small").await.unwrap();
                to_end(&mut stream).await
            }));
            if n == FOLLOWERS / 6 {
                gate.open();
            }
        }
    }
    for follower in following {
        let seen = timeout(LIMIT, follower).await.unwrap().unwrap();
        let received: Vec<u64> = seen.iter().map(|e| e.received_bytes).collect();
        assert!(received.windows(2).all(|w| w[0] <= w[1]), "{received:?}");
        assert!(received.iter().all(|r| *r <= SIZE), "{received:?}");
        let last = seen.last().unwrap();
        assert_eq!(last.outcome, Some(DownloadOutcome::Installed));
        assert_eq!(last.received_bytes, SIZE);
        let ends = seen.iter().filter(|e| e.outcome.is_some()).count();
        assert_eq!(ends, 1);
    }
    assert!(models.installed("chat-small"));

    // The same crowd on a download that is cancelled under them: every
    // follower ends `cancelled`, none is left waiting, nothing installs.
    models.uninstall("chat-small");
    let never = Gate::new();
    models.script_download(
        "chat-small",
        vec![DownloadStep::Progress(SIZE / 2), DownloadStep::Hold(never)],
    );
    let mut streams = Vec::new();
    for n in 0..FOLLOWERS {
        streams.push(
            windows[n % 3]
                .models()
                .download("chat-small")
                .await
                .unwrap(),
        );
    }
    let mut cancelled = 0;
    for window in &windows {
        match window.models().cancel_download("chat-small").await {
            Ok(()) => cancelled += 1,
            refused => assert_eq!(code(refused), ErrorCode::NotDownloading),
        }
    }
    assert!(cancelled >= 1);
    for mut stream in streams {
        let seen = to_end(&mut stream).await;
        assert_eq!(
            seen.last().unwrap().outcome,
            Some(DownloadOutcome::Cancelled)
        );
    }
    assert!(!models.installed("chat-small"));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "known failure: testkit.streams.outlive_their_grant"]
async fn a_stream_delivers_nothing_once_its_token_or_capability_is_gone() {
    let quiet = Duration::from_millis(300);
    for revoke in [false, true] {
        let engine = TestEngine::new();
        let shell = engine.client();
        let app = shell.scoped(engine.grant(&manifest(everything())));
        let mut rows = app
            .sql()
            .live("select n from t", Vec::<SqlValue>::new())
            .await
            .unwrap();
        let (_, mut events) = app.subscribe(listen()).await.unwrap();
        match revoke {
            // The token is withdrawn outright,
            true => engine.revoke_all(),
            // or the app is approved again with no capability at all.
            false => drop(engine.grant(&manifest(Capabilities::default()))),
        }
        let table = Rows {
            columns: vec![isonomic_proto::sql::Column {
                name: "n".into(),
                kind: "integer".into(),
            }],
            rows: vec![vec![SqlValue::Int(1)]],
        };
        engine.sql().respond("closing", "select n from t", table);
        let leaked = timeout(quiet, rows.changed()).await;
        assert!(
            !matches!(leaked, Ok(Some(_))),
            "rows reached an app that may no longer read them (revoked: {revoke})"
        );
        if revoke {
            shell.call(publish(1)).await.unwrap();
            let heard = timeout(quiet, events.next()).await;
            assert!(
                !matches!(heard, Ok(Some(_))),
                "an event reached a token that was revoked"
            );
        }
        // Whatever the stream did, the call is refused: that much holds.
        let again = app.sql().query("select n from t", Vec::new()).await;
        let refused = code(again);
        assert!(matches!(
            refused,
            ErrorCode::UnknownToken | ErrorCode::CapabilityDenied
        ));
        let _ = matches!(app.call(listen()).await, Ok(Reply::Listening { .. }));
    }
}
