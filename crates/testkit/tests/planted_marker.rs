// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! One app plants a marker in everything it stores, publishes, asks and
//! names, through every interface. A second app, with every capability
//! an app can hold and the first app's ids in hand, then makes every
//! frozen request as written and again aimed at the first app, and
//! listens on everything it may open while the first goes on working.
//! No frame the second receives may hold the marker. The shell, which
//! may look, finds it: the marker is really there to be leaked.

use std::path::PathBuf;
use std::time::Duration;

use isonomic_client::{AppClient, BoxedStream, Client};
use isonomic_proto::agents::SessionId;
use isonomic_proto::io::read_frame;
use isonomic_proto::manifest::{AgentsAccess, BlobAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::sql::Column;
use isonomic_proto::{Call, Capabilities, Manifest, Rows, SqlValue, Token, PROTOCOL_VERSION};
use isonomic_testkit::TestEngine;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::time::timeout;

const MARK: &str = "zqxplanted";
const OWNER: &str = "com.isonomic.owner";
const LIMIT: Duration = Duration::from_secs(10);

fn manifest(id: &str, name: &str, schema: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: name.into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess::default()),
            models: Some(ModelAccess {
                any: true,
                remote: true,
                ..ModelAccess::default()
            }),
            blobs: Some(BlobAccess::default()),
            agents: Some(AgentsAccess {
                kits: vec!["files".into(), "web".into()],
            }),
            ..Capabilities::default()
        },
        schemas: vec![Schema {
            name: schema.into(),
        }],
    }
}

fn marked_rows() -> Rows {
    Rows {
        columns: vec![Column {
            name: MARK.into(),
            kind: "text".into(),
        }],
        rows: vec![vec![SqlValue::Text(MARK.into())]],
    }
}

fn call(method: &str, params: Value) -> Call {
    serde_json::from_value(json!({"method": method, "params": params})).unwrap()
}

/// What the owner holds that another app could try to name.
struct Planted {
    blob: String,
    id: SessionId,
    session: String,
    preset: String,
}

/// The owner plants the marker everywhere an app can put text.
async fn plant(engine: &TestEngine, shell: &Client, owner: &AppClient) -> Planted {
    let blob = owner
        .blobs()
        .put(&format!("text/{MARK}"), MARK.as_bytes())
        .await;
    let preset = format!(
        "id = \"{MARK}\"\nversion = 1\nname = \"{MARK}\"\nclass = \"interactive\"\n\n\
         [persona]\nprompt = \"{MARK}\"\n\n\
         [model]\nid = \"chat-small\"\nmax_output_tokens = 256\nreasoning = \"off\"\n\n\
         [limits]\ntokens = 20000\nsteps = 8\nwall_ms = 60000\n"
    );
    let preset = owner.agents().put_preset(&preset).await.unwrap();
    engine.agents().reply(&format!("{MARK} answered"));
    let session = owner.agents().create(MARK).await.unwrap();
    owner.agents().rename(&session, MARK).await.unwrap();
    owner.agents().send_text(&session, MARK).await.unwrap();
    let tool = json!({"name": MARK, "description": MARK, "input_schema": {"type": "object"},
        "kind": "client", "concurrency": "parallel"});
    let register = json!({"session": session.to_string(), "specs": [tool]});
    owner
        .call(call("tools.register_client", register))
        .await
        .unwrap();
    let folder = engine.permissions().scratch_root().join(MARK);
    let folder = json!({"path": folder.to_string_lossy(), "access": "read_write"});
    let grant = json!({"app": OWNER, "grant": {"folder": folder}});
    shell.call(call("permissions.grant", grant)).await.unwrap();
    let web = json!({"app": OWNER, "grant": {"kit": "web"}});
    shell.call(call("permissions.grant", web)).await.unwrap();
    engine
        .sql()
        .respond("owner_data", &format!("select {MARK}"), marked_rows());
    Planted {
        blob: blob.unwrap().handle,
        session: session.to_string(),
        id: session,
        preset: preset.id.to_string(),
    }
}

/// What the owner goes on doing while the other app listens.
async fn work(engine: &TestEngine, owner: &AppClient, planted: &Planted) {
    let publish = json!({"topic": MARK, "data": {MARK: [MARK]}, "sender": MARK});
    owner.call(call("events.publish", publish)).await.unwrap();
    let insert = format!("insert into {MARK} values ($1)");
    owner
        .sql()
        .execute(&insert, vec![MARK.into()])
        .await
        .unwrap();
    engine
        .sql()
        .respond("owner_data", &format!("select {MARK}"), marked_rows());
    engine
        .sql()
        .respond("spy_data", "select 1", Rows::default());
    let session = planted.id.clone();
    engine.agents().reply(&format!("{MARK} again"));
    owner.agents().send_text(&session, MARK).await.unwrap();
    let stream = json!({"messages": [{"role": "user", "content": MARK}]});
    let (_, mut chunks) = owner
        .subscribe(call("models.stream", stream))
        .await
        .unwrap();
    while let Some(event) = timeout(LIMIT, chunks.next()).await.unwrap() {
        if event.is_final() {
            break;
        }
    }
}

/// Every request line of the frozen fixtures, as JSON.
fn fixture_requests() -> Vec<Value> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../proto/fixtures")
        .join(format!("v{PROTOCOL_VERSION}"));
    let mut requests = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let lines = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok());
        requests.extend(lines.filter(|line| line["type"] == "request"));
    }
    assert!(
        requests.len() > 100,
        "only {} fixture requests",
        requests.len()
    );
    requests
}

/// The same params aimed at the owner: every key that names something
/// names the owner's.
fn aimed(params: &mut Value, planted: &Planted) {
    match params {
        Value::Object(object) => {
            for (key, value) in object.iter_mut() {
                let theirs = match key.as_str() {
                    "handle" | "blob" => Some(planted.blob.as_str()),
                    "session" => Some(planted.session.as_str()),
                    "preset" => Some(planted.preset.as_str()),
                    "app" => Some(OWNER),
                    "schema" => Some("owner_data"),
                    _ => None,
                };
                match theirs {
                    Some(theirs) if value.is_string() => *value = json!(theirs),
                    _ => aimed(value, planted),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| aimed(item, planted)),
        _ => {}
    }
}

/// A raw connection that keeps every frame it was sent.
struct Wire {
    stream: BoxedStream,
    token: Option<Token>,
    next_id: u64,
    frames: Vec<String>,
}

impl Wire {
    async fn open(engine: &TestEngine, token: Option<Token>) -> Self {
        let stream = (engine.connector())().await.unwrap();
        let mut wire = Wire {
            stream,
            token,
            next_id: 1_000,
            frames: Vec::new(),
        };
        let hello = json!({"type": "hello", "versions": [PROTOCOL_VERSION], "client": "spy"});
        wire.write(&hello).await;
        wire.read().await;
        wire
    }

    async fn write(&mut self, message: &Value) {
        let body = serde_json::to_vec(message).unwrap();
        let mut frame = (body.len() as u32).to_be_bytes().to_vec();
        frame.extend_from_slice(&body);
        self.stream.write_all(&frame).await.unwrap();
    }

    async fn read(&mut self) -> Value {
        let body = timeout(LIMIT, read_frame(&mut self.stream)).await;
        let body = body
            .expect("a frame within the limit")
            .unwrap()
            .expect("open");
        self.frames.push(String::from_utf8(body.clone()).unwrap());
        serde_json::from_slice(&body).unwrap()
    }

    /// Make one call and read up to its answer.
    async fn ask(&mut self, method: &Value, params: &Value) -> Value {
        self.next_id += 1;
        let mut request = json!({"type": "request", "id": self.next_id, "method": method});
        if !params.is_null() {
            request["params"] = params.clone();
        }
        if let Some(token) = &self.token {
            request["token"] = json!(token.as_str());
        }
        self.write(&request).await;
        loop {
            let message = self.read().await;
            if message["type"] == "response" && message["id"] == self.next_id {
                return message;
            }
        }
    }

    /// The frames that hold the marker, in any case or as base64.
    fn marked(&self) -> Vec<&String> {
        let encoded = serde_json::to_string(&isonomic_proto::Bytes(MARK.into())).unwrap();
        let encoded = encoded
            .trim_matches('"')
            .trim_end_matches('=')
            .to_lowercase();
        let holds = |frame: &&String| {
            let frame = frame.to_lowercase();
            frame.contains(MARK) || frame.contains(&encoded[..encoded.len() - 2])
        };
        self.frames.iter().filter(holds).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_one_app_plants_reaches_no_frame_sent_to_another() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let owner_manifest = manifest(OWNER, &format!("Owner {MARK}"), "owner_data");
    let owner = shell.scoped(engine.grant(&owner_manifest));
    let planted = plant(&engine, &shell, &owner).await;
    let spy_token = engine.grant(&manifest("com.isonomic.spy", "Spy", "spy_data"));
    let mut spy = Wire::open(&engine, Some(spy_token.clone())).await;

    // Everything the spy may open, in its own name and aimed at the owner.
    let mut opened = 0;
    for (method, params) in [
        ("events.subscribe", json!({})),
        ("events.subscribe", json!({"topics": [MARK]})),
        ("events.subscribe", json!({"app": OWNER})),
        ("sql.subscribe", json!({"sql": "select 1"})),
        (
            "sql.subscribe",
            json!({"sql": "select 1", "schema": "owner_data"}),
        ),
        (
            "sessions.subscribe",
            json!({"session": planted.session, "from_seq": 0}),
        ),
        ("system.subscribe", Value::Null),
    ] {
        let answer = spy.ask(&json!(method), &params).await;
        opened += usize::from(answer.get("result").is_some());
    }
    assert_eq!(opened, 3, "the spy opens its own scope and schema only");

    // Every frozen request as written, then aimed at the owner.
    let requests = fixture_requests();
    for request in &requests {
        spy.ask(&request["method"], &request["params"]).await;
        let mut params = request["params"].clone();
        aimed(&mut params, &planted);
        if params != request["params"] {
            spy.ask(&request["method"], &params).await;
        }
    }
    // The spy's own listings, and guesses at what the owner holds.
    for (method, params) in [
        ("sessions.list", json!({})),
        ("presets.list", json!({})),
        ("presets.get", json!({"preset": planted.preset})),
        ("approvals.list", json!({})),
        ("permissions.list", json!({})),
        ("models.list", Value::Null),
        ("artifacts.list", json!({"session": planted.session})),
        ("sessions.open", json!({"session": planted.session})),
        ("sessions.fork", json!({"session": planted.session})),
        ("blobs.get", json!({"handle": planted.blob})),
        ("blobs.delete", json!({"handle": planted.blob})),
        (
            "sql.query",
            json!({"sql": "select 1", "schema": "owner_data"}),
        ),
        ("sessions.purge", json!({"app": OWNER})),
    ] {
        spy.ask(&json!(method), &params).await;
    }

    // The owner goes on working; the spy's streams are open meanwhile.
    work(&engine, &owner, &planted).await;
    let done = spy
        .ask(
            &json!("events.publish"),
            &json!({"topic": "done", "data": 1}),
        )
        .await;
    assert!(done.get("result").is_some(), "{done}");
    while let Ok(frame) = timeout(Duration::from_millis(200), read_frame(&mut spy.stream)).await {
        spy.frames
            .push(String::from_utf8(frame.unwrap().expect("open")).unwrap());
    }
    assert!(
        spy.frames.len() > requests.len(),
        "{} frames",
        spy.frames.len()
    );
    let leaked = spy.marked();
    assert!(
        leaked.is_empty(),
        "{} frames leak the marker: {leaked:#?}",
        leaked.len()
    );

    // The owner still holds everything: the spy removed nothing.
    assert_eq!(
        owner.blobs().get(&planted.blob).await.unwrap().1,
        MARK.as_bytes()
    );
    assert!(owner.agents().open(&planted.id).await.is_ok());
    assert!(owner.agents().preset(&planted.preset).await.is_ok());
    let held = owner.permissions().list(None).await.unwrap();
    assert_eq!(held.folders.len(), 1);

    // The marker is there for a caller who may look: the same sweep by
    // the shell finds it in what it reads of the owner's.
    let mut window = Wire::open(&engine, None).await;
    for (method, params) in [
        ("blobs.info", json!({"handle": planted.blob})),
        ("blobs.get", json!({"handle": planted.blob})),
        ("permissions.list", json!({"app": OWNER})),
        (
            "sql.query",
            json!({"sql": format!("select {MARK}"), "schema": "owner_data"}),
        ),
    ] {
        let before = window.marked().len();
        let answer = window.ask(&json!(method), &params).await;
        assert!(answer.get("result").is_some(), "{method}: {answer}");
        assert_eq!(
            window.marked().len(),
            before + 1,
            "{method} shows the shell no marker"
        );
    }
    // And on the window's shared connection the typed calls agree.
    let spy = shell.scoped(spy_token);
    let listed = format!(
        "{:?} {:?} {:?}",
        spy.agents().presets().await.unwrap(),
        spy.agents().list(Default::default()).await.unwrap(),
        spy.permissions().list(None).await.unwrap(),
    );
    assert!(!listed.to_lowercase().contains(MARK), "{listed}");
}
