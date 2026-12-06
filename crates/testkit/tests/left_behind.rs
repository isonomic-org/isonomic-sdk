// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Whatever a connection held when it went away, the engine lets go of:
//! every kind of subscription, a model stream held at a gate, a call
//! waiting out a slow interface, a frame half sent. Counted by the
//! tasks left alive on the runtime, which must return to what they were
//! before the connections came, however the connections ended.

use std::time::Duration;

use isonomic_client::BoxedStream;
use isonomic_proto::io::read_frame;
use isonomic_proto::manifest::{AgentsAccess, BlobAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::{Capabilities, Manifest, PROTOCOL_VERSION};
use isonomic_testkit::{DownloadStep, Gate, Interface, Step, TestEngine};
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

fn manifest() -> Manifest {
    Manifest {
        id: "com.isonomic.leaver".into(),
        name: "Leaver".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess::default()),
            models: Some(ModelAccess {
                any: true,
                ..ModelAccess::default()
            }),
            blobs: Some(BlobAccess::default()),
            agents: Some(AgentsAccess::default()),
            ..Capabilities::default()
        },
        schemas: vec![Schema {
            name: "leaver".into(),
        }],
    }
}

async fn write(stream: &mut BoxedStream, message: &Value) {
    let body = serde_json::to_vec(message).unwrap();
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(&body);
    stream.write_all(&frame).await.unwrap();
}

/// Make one call and read up to its answer; `true` when it was a result.
async fn ask(stream: &mut BoxedStream, id: u64, token: Option<&str>, call: Value) -> bool {
    let mut request = call;
    request["type"] = json!("request");
    request["id"] = json!(id);
    if let Some(token) = token {
        request["token"] = json!(token);
    }
    write(stream, &request).await;
    loop {
        let body = timeout(LIMIT, read_frame(stream)).await.expect("an answer");
        let message: Value = serde_json::from_slice(&body.unwrap().expect("open")).unwrap();
        if message["type"] == "response" && message["id"] == id {
            return message.get("result").is_some();
        }
    }
}

fn alive() -> usize {
    tokio::runtime::Handle::current()
        .metrics()
        .num_alive_tasks()
}

/// Wait for the count of live tasks to come down to `baseline`.
async fn settles(baseline: usize, what: &str) {
    let settled = async {
        while alive() > baseline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let left = timeout(LIMIT, settled).await;
    assert!(
        left.is_ok(),
        "{what}: {} tasks alive, {baseline} before",
        alive()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_goes_away_leaves_no_task_behind() {
    let engine = TestEngine::new();
    let token = engine.grant(&manifest());
    let token = token.as_str();
    let session = {
        let app = engine.client().scoped(engine.grant(&manifest()));
        app.agents().create("chat").await.unwrap().to_string()
    };
    // Streams that never end by themselves: a model held at a gate, and
    // a download held at one, which is the engine's own and is cancelled
    // at the end.
    let gate = Gate::new();
    engine
        .models()
        .script("chat-small", vec![Step::Hold(gate.clone())]);
    engine.models().add(isonomic_proto::ModelInfo {
        id: "chat-far".into(),
        name: "Far".into(),
        context_length: None,
        capabilities: vec!["chat".into()],
        remote: false,
        recommended: false,
    });
    engine.models().uninstall("chat-far");
    let held = vec![DownloadStep::Progress(1), DownloadStep::Hold(gate.clone())];
    engine.models().script_download("chat-far", held);
    settles(0, "the client that made the session is gone").await;
    let baseline = alive();

    let mut open = Vec::new();
    for n in 0..120u64 {
        let mut stream = (engine.connector())().await.unwrap();
        let hello = json!({"type": "hello", "versions": [PROTOCOL_VERSION], "client": "leaver"});
        write(&mut stream, &hello).await;
        let welcome = timeout(LIMIT, read_frame(&mut stream)).await.unwrap();
        assert!(welcome.unwrap().is_some());
        let opens = [
            (None, json!({"method": "system.subscribe"})),
            (
                Some(token),
                json!({"method": "events.subscribe", "params": {}}),
            ),
            (
                None,
                json!({"method": "events.subscribe", "params": {"app": "com.isonomic.leaver"}}),
            ),
            (
                Some(token),
                json!({"method": "sql.subscribe", "params": {"sql": "select 1"}}),
            ),
            (
                Some(token),
                json!({"method": "sessions.subscribe", "params": {"session": session, "from_seq": 0}}),
            ),
            (
                Some(token),
                json!({"method": "models.stream", "params": {"messages": [{"role": "user", "content": "hold"}]}}),
            ),
            (
                None,
                json!({"method": "models.download", "params": {"model": "chat-far"}}),
            ),
        ];
        for (at, (token, call)) in opens.into_iter().enumerate() {
            assert!(
                ask(&mut stream, at as u64 + 1, token, call).await,
                "open {at} of {n}"
            );
        }
        // Every third leaves a call waiting out a slow interface; every
        // third other ends in the middle of a frame.
        match n % 3 {
            0 => {
                engine.slow(Interface::Blobs, Duration::from_secs(600));
                let put = json!({"type": "request", "id": 50, "token": token, "method": "blobs.put",
                    "params": {"content_type": "text/plain", "data": "eA=="}});
                write(&mut stream, &put).await;
                let reached = async {
                    let waiting = |c: &isonomic_testkit::CallRecord| c.method == "blobs.put";
                    while engine.calls().iter().filter(|c| waiting(c)).count() <= (n / 3) as usize {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                };
                timeout(LIMIT, reached)
                    .await
                    .expect("the slow call arrives");
                engine.recover(Interface::Blobs);
            }
            1 => stream.write_all(&[0, 0, 4, 0, b'{', b'"']).await.unwrap(),
            _ => {}
        }
        open.push(stream);
    }
    let full = alive();
    assert!(
        full >= baseline + 120 * 7,
        "the streams run: {} tasks",
        alive()
    );

    // Two thirds hang up, and what they held goes with them: a third of
    // the tasks is left, and the one download. The rest are dropped by
    // the engine going offline.
    let rest = open.split_off(80);
    drop(open);
    settles(
        baseline + (full - baseline - 1) / 3 + 1,
        "after eighty connections hung up",
    )
    .await;
    engine.go_offline();
    // What is left is the download, which belongs to the engine.
    settles(baseline + 1, "after the engine went offline").await;
    drop(rest);
    engine.go_online();
    let shell = engine.client();
    shell.models().cancel_download("chat-far").await.unwrap();
    drop(shell);
    settles(baseline, "after the download was cancelled").await;
    assert_eq!(engine.blobs().count(), 0, "no held call ran");
    drop(gate);
}
