// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Every typed call against every kind of answer the wire knows. An
//! engine answers each call of the client with each fixture reply in
//! turn: a typed call takes one kind of reply and refuses the rest as
//! unexpected, and one that names a service, a preset or an app refuses
//! an answer about another. In memory only.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::agents::{ArtifactId, DecisionInput, ForkPoint, SessionId};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::permissions::Revocable;
use isonomic_proto::{Call, ClientMessage, Manifest, Token, PROTOCOL_VERSION};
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
    let mut options = Options::new("kinds-test");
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

/// Every fixture line, as JSON.
fn fixture_lines() -> Vec<Value> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../proto/fixtures/v0");
    let mut lines = Vec::new();
    for file in std::fs::read_dir(folder).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        lines.extend(text.lines().map(|l| serde_json::from_str(l).unwrap()));
    }
    assert!(lines.len() > 300, "the fixtures were not found");
    lines
}

/// Every call the fixtures hold.
fn fixture_calls(lines: &[Value]) -> Vec<Call> {
    let requests = lines.iter().filter(|l| l["type"] == "request");
    let decoded =
        requests.filter_map(
            |line| match decode_client(&serde_json::to_vec(line).unwrap()) {
                FromClient::Message(ClientMessage::Request { call, .. }) => Some(call),
                _ => None,
            },
        );
    decoded.collect()
}

/// Every different result the fixtures hold.
fn fixture_results(lines: &[Value]) -> Vec<Value> {
    let mut results: Vec<Value> = Vec::new();
    for line in lines.iter().filter(|l| l["type"] == "response") {
        if let Some(result) = line.get("result") {
            if !results.contains(result) {
                results.push(result.clone());
            }
        }
    }
    results
}

/// A reply's kind: the one key of its object, or the word itself.
fn kind(result: &Value) -> String {
    match result {
        Value::Object(object) => object.keys().next().cloned().unwrap_or_default(),
        other => other.as_str().unwrap_or_default().to_string(),
    }
}

/// The first fixture call of a kind, its params taken out.
macro_rules! from_fixture {
    ($calls:expr, $pattern:pat => $value:expr) => {
        $calls
            .iter()
            .find_map(|call| match call {
                $pattern => Some($value.clone()),
                _ => None,
            })
            .expect("the fixtures hold such a call")
    };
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

/// Every typed call of the client, each made once: its name and whether
/// its answer was taken. Any failure but an unexpected reply panics.
async fn ask_every_call(client: &Client, calls: &[Call]) -> Vec<(&'static str, bool)> {
    let mut asked = Vec::new();
    macro_rules! ask {
        ($what:literal, $call:expr) => {
            match timeout(LIMIT, $call).await {
                Ok(Ok(_)) => asked.push(($what, true)),
                Ok(Err(ClientError::UnexpectedReply)) => asked.push(($what, false)),
                Ok(Err(other)) => panic!("{}: {other:?}", $what),
                Err(_) => panic!("{}: nothing within {LIMIT:?}", $what),
            }
        };
    }
    let app = client.scoped(Token::new("tok-chat-1"));
    let (agents, models, blobs) = (app.agents(), client.models(), app.blobs());
    let (connections, permissions) = (client.connections(), client.permissions());
    let session = SessionId::from("s-1");
    let chat = "com.isonomic.chat";

    ask!("system.status", client.status());
    ask!("system.profile", client.profile());
    ask!("system.logs", client.logs("postgres", None));
    ask!("system.retry", client.retry("postgres"));
    ask!("system.shutdown", client.shutdown());
    ask!("apps.grant", client.grant(manifest(chat)));
    ask!("identity.get", client.identity());
    ask!("identity.kit_export", client.kit_export(true));
    let restore = from_fixture!(calls, Call::IdentityKitRestore(restore) => restore);
    ask!("identity.kit_restore", client.kit_restore(restore));
    ask!("identity.kit_saved", client.kit_saved());
    ask!("identity.kit_status", client.kit_status());

    ask!("models.list", models.list());
    ask!("models.info", models.info("chat-small"));
    let request = from_fixture!(calls, Call::ModelsStream(request) => request);
    ask!("models.stream", models.stream(request));
    ask!(
        "models.embed",
        models.embed(None, vec!["a".into(), "b".into()])
    );
    ask!("models.download", models.download("chat-medium"));
    ask!(
        "models.download_cancel",
        models.cancel_download("chat-small")
    );
    ask!("models.recommended", models.recommended(None));
    ask!("models.catalogue", models.catalogue());
    ask!("models.remove", models.remove("chat-small"));
    ask!("models.providers", models.providers());
    let provider: isonomic_proto::providers::AddProvider = serde_json::from_value(json!({
        "name": "Example", "format": "chat", "url": "https://models.example.com/v1",
        "secret": "test-key-0001"
    }))
    .unwrap();
    ask!("models.provider_add", models.add_provider(provider));
    ask!("models.provider_remove", models.remove_provider("example"));

    ask!("blobs.put", blobs.put("text/plain", b"hello"));
    ask!("blobs.get", blobs.get("blob-1"));
    ask!("blobs.info", blobs.info("blob-1"));
    ask!("blobs.delete", blobs.delete("blob-1"));
    ask!(
        "events.publish",
        app.events().publish("a.b", json!({}).into(), None)
    );
    ask!("events.subscribe", app.events().subscribe(&["a.b"]));
    ask!("sql.query", app.sql().query("select 1", vec![]));
    ask!("sql.execute", app.sql().execute("delete from t", vec![]));
    ask!("sql.batch", app.sql().batch(vec![]));
    ask!("sql.subscribe", app.sql().live("select 1", vec![]));

    ask!("sessions.create", agents.create("chat"));
    ask!("sessions.list", agents.list(Default::default()));
    ask!("sessions.open", agents.open(&session));
    let at = from_fixture!(calls, Call::SessionsFork(fork) => fork.at);
    let at: ForkPoint = at;
    ask!("sessions.fork", agents.fork(&session, at, None));
    ask!("sessions.archive", agents.archive(&session, true));
    ask!("sessions.rename", agents.rename(&session, "Trip"));
    ask!("sessions.send", agents.send_text(&session, "hello"));
    ask!("sessions.continue", agents.continue_reply(&session));
    ask!("sessions.cancel", agents.cancel(&session));
    ask!("sessions.purge", agents.purge(None));
    ask!("sessions.subscribe", agents.subscribe(&session, 0));
    ask!("approvals.list", client.agents().approvals(Some(chat)));
    let approval = from_fixture!(calls, Call::ApprovalsDecide(decide) => decide.approval);
    let allow = DecisionInput::Allow;
    ask!(
        "approvals.decide",
        agents.decide(&session, &approval, allow, None)
    );
    ask!(
        "approvals.user_action",
        agents.user_action(&session, &approval, None)
    );
    let answer = from_fixture!(calls, Call::QuestionsAnswer(answer) => answer);
    ask!("questions.answer", agents.answer(answer));
    let specs = from_fixture!(calls, Call::ToolsRegisterClient(register) => register.specs);
    ask!(
        "tools.register_client",
        agents.register_client_tools(&session, specs)
    );
    let result = from_fixture!(calls, Call::ToolsResult(result) => result);
    ask!("tools.result", agents.tool_result(result));
    ask!("presets.list", agents.presets());
    ask!("presets.get", agents.preset("travel"));
    ask!("presets.put", agents.put_preset("name = \"Travel\"\n"));
    let artifact = from_fixture!(calls, Call::ArtifactsGet(get) => get.artifact);
    let artifact: ArtifactId = artifact;
    ask!("artifacts.get", agents.artifact(&artifact, None));
    ask!("artifacts.list", agents.artifacts(&session));

    ask!("connections.list", connections.list());
    let add = from_fixture!(calls, Call::ConnectionsAdd(add) => add);
    ask!("connections.add", connections.add(add));
    ask!("connections.sign_in", connections.sign_in("conn-1"));
    ask!("connections.remove", connections.remove("conn-1"));
    ask!("connections.tools", connections.tools("conn-1"));
    let grant = from_fixture!(calls, Call::PermissionsGrant(grant) => grant);
    ask!("permissions.grant", permissions.grant(grant));
    ask!("permissions.list", permissions.list(Some(chat)));
    let web = Revocable::Kit("web".into());
    ask!("permissions.revoke", permissions.revoke(chat, web));
    let ask = from_fixture!(calls, Call::PermissionsRequest(request) => request.ask);
    ask!("permissions.request", app.permissions().request(ask, None));
    asked
}

/// A typed call returns what one kind of reply carries. Here every typed
/// call of the client (64 of them) is answered with every different
/// result in the fixtures, one result for all calls at a time. No call
/// panics, hangs or fails in another way than as an unexpected reply; no
/// call takes replies of two kinds; and each takes at least one fixture
/// reply, so the rule is not empty.
#[tokio::test]
async fn a_typed_call_takes_one_kind_of_reply_whatever_the_engine_answers() {
    let lines = fixture_lines();
    let calls = fixture_calls(&lines);
    let results = fixture_results(&lines);
    let kinds: BTreeSet<String> = results.iter().map(kind).collect();
    assert!(kinds.len() >= 40, "only {} kinds of reply", kinds.len());

    let mut taken: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for result in results {
        let answer = result.clone();
        let client = start(Arc::new(move |_| answer.clone()));
        for (what, ok) in ask_every_call(&client, &calls).await {
            let kinds = taken.entry(what).or_default();
            if ok {
                kinds.insert(kind(&result));
            }
        }
    }
    assert_eq!(taken.len(), 64, "every typed call is made");
    for (what, kinds) in &taken {
        assert_eq!(kinds.len(), 1, "{what} takes replies of kinds {kinds:?}");
    }
}

/// `system.logs` names a service, `presets.get` a preset, and the
/// shell's `approvals.list` an app. An engine that answers with the
/// right kind of reply about a neighbour (another service's lines,
/// another preset's text, an approval waiting in another app) is
/// refused, so a window never shows them under the name it asked for.
/// The same answers about what was asked are taken, and an app's own
/// `approvals.list`, which names nobody, takes what it is given.
#[tokio::test]
async fn logs_a_preset_and_approvals_about_another_are_refused() {
    fn answering(shift: fn(&str) -> String) -> Answers {
        Arc::new(move |call| match call {
            Call::SystemLogs { service, .. } => {
                json!({"logs": {"service": shift(service), "lines": ["ready"]}})
            }
            Call::PresetsGet(get) => {
                let reference = json!({"id": shift(get.preset.as_str()), "version": 2});
                json!({"preset": {"reference": reference, "text": "name = \"T\"\n"}})
            }
            Call::ApprovalsList(list) => {
                let app = list.app.as_ref().map(|a| shift(a.as_str()));
                let app = app.unwrap_or_else(|| "com.isonomic.notes".into());
                let request = json!({"approval": "a-1", "call": "c-5", "summary": "Send",
                    "rule": "acts_outward", "effects": ["acts_outward"]});
                let own = json!({"session": "s-1", "app": "com.isonomic.chat", "request": request});
                let other = json!({"session": "s-2", "app": app, "request": request});
                json!({"approvals": [own, other]})
            }
            _ => json!({"done": {}}),
        })
    }
    async fn ask(client: &Client) -> Vec<(&'static str, Result<(), ClientError>)> {
        let chat = Some("com.isonomic.chat");
        let agents = client.agents();
        let logs = timeout(LIMIT, client.logs("postgres", Some(5)));
        let preset = timeout(LIMIT, agents.preset("travel"));
        let approvals = timeout(LIMIT, agents.approvals(chat));
        vec![
            ("system.logs", logs.await.expect("answered").map(|_| ())),
            ("presets.get", preset.await.expect("answered").map(|_| ())),
            (
                "approvals.list",
                approvals.await.expect("answered").map(|_| ()),
            ),
        ]
    }

    let honest = start(answering(|asked| asked.to_string()));
    for (what, outcome) in ask(&honest).await {
        assert!(outcome.is_ok(), "{what} about what was asked: {outcome:?}");
    }
    let shifts: [fn(&str) -> String; 5] = [
        |asked| format!("{asked}-2"),
        |asked| asked.to_uppercase(),
        |asked| format!("{asked} "),
        |asked| asked[..asked.len() - 1].to_string(),
        |_| String::new(),
    ];
    for shift in shifts {
        let client = start(answering(shift));
        for (what, outcome) in ask(&client).await {
            let refused = matches!(outcome, Err(ClientError::UnexpectedReply));
            assert!(refused, "{what} about {:?}: {outcome:?}", shift("asked"));
        }
        // Naming nobody, an app takes the approvals it is given.
        let own = client.scoped(Token::new("tok-chat-1")).agents();
        let pending = timeout(LIMIT, own.approvals(None)).await.unwrap().unwrap();
        assert_eq!(pending.len(), 2);
    }
}
