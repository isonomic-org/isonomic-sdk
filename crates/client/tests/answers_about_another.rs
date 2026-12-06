// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An engine whose answer is of the right kind and about something else:
//! a token for another app, another model, another app's permissions,
//! another session. A caller that took it
//! would show, or act as, what it never asked for. In memory only.

use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::agents::SessionId;
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::permissions::{GrantPermission, Grantable};
use isonomic_proto::{Call, ClientMessage, Manifest, PROTOCOL_VERSION};
use serde_json::{json, Value};
use tokio::io::DuplexStream;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

/// What the engine answers a call with: the `result` of its response.
type Answers = Arc<dyn Fn(&Call) -> Value + Send + Sync>;

fn start(answers: Answers) -> Client {
    let connector: Connector = Arc::new(move || {
        let answers = answers.clone();
        Box::pin(async move {
            let (client, engine) = tokio::io::duplex(1 << 16);
            tokio::spawn(serve(engine, answers));
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let mut options = Options::new("another-test");
    options.reconnect_min = Duration::from_millis(1);
    options.reconnect_max = Duration::from_millis(5);
    Client::start(&tokio::runtime::Handle::current(), connector, options)
}

async fn serve(mut engine: DuplexStream, answers: Answers) {
    let _hello = read_frame(&mut engine).await;
    let welcome = json!({"type": "welcome", "version": PROTOCOL_VERSION, "engine": "scripted"});
    if write_message(&mut engine, &welcome).await.is_err() {
        return;
    }
    while let Ok(Some(body)) = read_frame(&mut engine).await {
        let FromClient::Message(ClientMessage::Request { id, call, .. }) = decode_client(&body)
        else {
            continue;
        };
        let reply = match id {
            0 => {
                let snapshot = json!({"aggregate": "healthy", "services": [], "cold_start_ms": 1});
                json!({"subscribed": {"subscription": 900, "snapshot": snapshot}})
            }
            _ => answers(&call),
        };
        let frame = json!({"type": "response", "id": id, "result": reply});
        if write_message(&mut engine, &frame).await.is_err() {
            return;
        }
    }
}

fn model(id: &str) -> Value {
    json!({"model": {"id": id, "name": "Chat", "context_length": 8192,
        "capabilities": ["chat"], "size_bytes": 1, "state": "stopped"}})
}

fn session(id: &str) -> Value {
    let summary = json!({"id": id, "app": "com.isonomic.chat", "class": "interactive",
        "preset": {"id": "chat", "version": 1}, "title": "Trip", "status": "active",
        "created_at": 1, "updated_at": 2, "last_seq": 3});
    json!({"session_snapshot": {"summary": summary}})
}

/// The engine's answer, about `named` where the call named something
/// else: `shift` turns what was asked for into what is answered.
fn answering(shift: fn(&str) -> String) -> Answers {
    Arc::new(move |call| match call {
        Call::AppsGrant { manifest } => {
            json!({"granted": {"app": shift(&manifest.id), "token": "tok-1"}})
        }
        Call::ModelsInfo { model: asked } => model(&shift(asked)),
        Call::ModelsDownload(download) => {
            json!({"downloading": {"subscription": 30, "model": shift(&download.model)}})
        }
        Call::PermissionsList(list) => {
            let app = list.app.as_ref().map(|a| shift(a.as_str()));
            json!({"permissions": {"app": app.unwrap_or_default()}})
        }
        Call::PermissionsGrant(grant) => {
            json!({"permissions": {"app": shift(grant.app.as_str())}})
        }
        Call::SessionsOpen(open) => session(&shift(&open.session.to_string())),
        _ => json!({"done": {}}),
    })
}

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Default::default(),
        schemas: vec![],
    }
}

/// Every typed call that names what it asks about, with the outcome as
/// `Ok(())` or the error.
async fn ask_each(client: &Client) -> Vec<(&'static str, Result<(), ClientError>)> {
    let chat = "com.isonomic.chat";
    let grant = GrantPermission {
        app: chat.into(),
        grant: Grantable::Kit("web".into()),
        session: None,
        expires_at: None,
    };
    macro_rules! outcome {
        ($what:literal, $call:expr) => {
            match timeout(LIMIT, $call).await {
                Ok(answered) => ($what, answered.map(|_| ())),
                Err(_) => panic!("{}: nothing within {LIMIT:?}", $what),
            }
        };
    }
    vec![
        outcome!("apps.grant", client.grant(manifest(chat))),
        outcome!("models.info", client.models().info("chat-small")),
        outcome!("models.download", client.models().download("chat-small")),
        outcome!("permissions.list", client.permissions().list(Some(chat))),
        outcome!("permissions.grant", client.permissions().grant(grant)),
        outcome!(
            "sessions.open",
            client.agents().open(&SessionId::from("s-1"))
        ),
    ]
}

/// Six typed calls each name what they ask about: an app, a model, a
/// session. The engine answers each with the right kind of reply about
/// a neighbour: another app's token, another model's detail or
/// download, another app's permissions, another session.
/// Each call is refused as an unexpected reply, so no caller shows or
/// uses the neighbour's; the same answers about what was asked are taken.
#[tokio::test]
async fn an_answer_about_another_app_model_or_session_is_refused() {
    let honest = start(answering(|asked| asked.to_string()));
    for (what, outcome) in ask_each(&honest).await {
        assert!(outcome.is_ok(), "{what} about what was asked: {outcome:?}");
    }
    let shifts: [fn(&str) -> String; 4] = [
        |asked| format!("{asked}-2"),
        |asked| asked.to_uppercase(),
        |asked| format!(" {asked}"),
        |_| String::new(),
    ];
    for shift in shifts {
        let client = start(answering(shift));
        for (what, outcome) in ask_each(&client).await {
            let refused = matches!(outcome, Err(ClientError::UnexpectedReply));
            assert!(refused, "{what} about {:?}: {outcome:?}", shift("asked"));
        }
    }
}
