// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's connections against a model of their rules: after
//! any sequence of adds, sign-ins, removals and scripted changes, every
//! answer is the one a small reference model gives, the list is the
//! model's, no id is ever given twice, and the client's folded view ends
//! where the engine is.

use std::collections::BTreeSet;
use std::time::Duration;

use isonomic_client::{Client, ClientError};
use isonomic_proto::connections::{
    AddConnection, Connection, ConnectionSecret, ConnectionState, ConnectionTool, Server,
};
use isonomic_proto::ErrorCode;
use isonomic_testkit::{TestEngine, SIGN_IN_PAGE};
use proptest::prelude::*;

const LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
enum Kind {
    /// A remote server, with a pasted secret or without.
    Remote(bool),
    Local,
    /// A kind this engine does not know.
    Newer,
}

#[derive(Debug, Clone)]
enum Step {
    Add(Kind, String),
    /// The rest name a connection by its place among every id given so
    /// far (removed ones too), or an id that was never given.
    SignIn(usize),
    Remove(usize),
    Tools(usize),
    SetTools(usize, u8),
    SetState(usize, bool),
    FailSignIns(bool),
}

fn step() -> impl Strategy<Value = Step> {
    let kind = prop_oneof![
        3 => any::<bool>().prop_map(Kind::Remote),
        2 => Just(Kind::Local),
        1 => Just(Kind::Newer),
    ];
    let name = prop_oneof![
        4 => "[A-Za-z]{1,8}",
        1 => "[ \t\u{a0}]{0,3}",
        1 => "\\PC{1,12}",
    ];
    let at = 0usize..8;
    prop_oneof![
        4 => (kind, name).prop_map(|(k, n)| Step::Add(k, n)),
        3 => at.clone().prop_map(Step::SignIn),
        2 => at.clone().prop_map(Step::Remove),
        1 => at.clone().prop_map(Step::Tools),
        1 => (at.clone(), 0u8..4).prop_map(|(a, n)| Step::SetTools(a, n)),
        2 => (at, any::<bool>()).prop_map(|(a, f)| Step::SetState(a, f)),
        1 => any::<bool>().prop_map(Step::FailSignIns),
    ]
}

fn code<T: std::fmt::Debug>(result: &Result<T, ClientError>) -> Option<ErrorCode> {
    match result {
        Ok(_) => None,
        Err(ClientError::Engine(error)) => Some(error.code),
        Err(other) => panic!("not an engine error: {other:?}"),
    }
}

fn server(kind: &Kind) -> Server {
    match kind {
        Kind::Remote(_) => Server::Remote {
            url: "https://tools.example.com/api".into(),
        },
        Kind::Local => Server::Local {
            command: "notes-server".into(),
            args: vec!["--stdio".into()],
        },
        Kind::Newer => serde_json::from_str(r#"{"kind":"socket","path":"/x"}"#).unwrap(),
    }
}

fn tools(count: u8) -> Vec<ConnectionTool> {
    let tool = |n| ConnectionTool {
        name: format!("tool_{n}"),
        description: String::new(),
    };
    (0..count).map(tool).collect()
}

/// What the engine must hold, kept beside it.
#[derive(Default)]
struct Model {
    /// Every id the engine gave, oldest first.
    given: Vec<String>,
    held: Vec<Connection>,
    tools: Vec<(String, u8)>,
    failing: bool,
    /// The ids whose last state the shell was told in an event.
    told: BTreeSet<String>,
}

impl Model {
    /// The id a step means, and whether the engine still holds it.
    fn named(&self, at: usize) -> (String, bool) {
        let id = (self.given.get(at).cloned()).unwrap_or_else(|| format!("conn-never-{at}"));
        let held = self.held.iter().any(|c| c.id == id);
        (id, held)
    }

    fn get(&mut self, id: &str) -> &mut Connection {
        let found = self.held.iter_mut().find(|c| c.id == id);
        found.expect("the model holds it")
    }
}

async fn run(steps: Vec<Step>) {
    let engine = TestEngine::new();
    let client: Client = engine.client();
    let mut live = client.live();
    let open = live.wait_for(|view| view.system.is_some());
    tokio::time::timeout(LIMIT, open).await.unwrap().unwrap();
    let (connections, fake) = (client.connections(), engine.connections());
    let mut model = Model::default();
    let missing = Some(ErrorCode::ConnectionNotFound);
    for step in steps {
        match step.clone() {
            Step::Add(kind, name) => {
                let secret = matches!(kind, Kind::Remote(true));
                let add = AddConnection {
                    name: name.clone(),
                    key: None,
                    server: server(&kind),
                    secret: secret.then(|| ConnectionSecret::new("sk-model-7f3a")),
                };
                let got = connections.add(add).await;
                if name.trim().is_empty() || matches!(kind, Kind::Newer) {
                    assert_eq!(code(&got), Some(ErrorCode::BadRequest), "{step:?}");
                    continue;
                }
                let added = got.unwrap();
                assert!(!model.given.contains(&added.id), "{} given twice", added.id);
                let state = match kind {
                    Kind::Remote(false) => ConnectionState::NeedsSignIn,
                    _ => ConnectionState::Ready,
                };
                assert_eq!((added.state, added.tools, &added.name), (state, 0, &name));
                assert_eq!(fake.secret(&added.id).is_some(), secret);
                model.given.push(added.id.clone());
                model.held.push(added);
            }
            Step::SignIn(at) => {
                let (id, held) = model.named(at);
                let got = connections.sign_in(&id).await;
                if !held {
                    assert_eq!(code(&got), missing, "{step:?}");
                    continue;
                }
                let failing = model.failing;
                let connection = model.get(&id);
                if !matches!(connection.server, Server::Remote { .. }) {
                    assert_eq!(code(&got), Some(ErrorCode::SignInFailed), "{step:?}");
                    continue;
                }
                assert_eq!(got.unwrap().url, format!("{SIGN_IN_PAGE}{id}"));
                (connection.state, connection.error) = match failing {
                    true => (ConnectionState::Failed, Some("It said no.".to_string())),
                    false => (ConnectionState::Ready, None),
                };
                model.told.insert(id);
            }
            Step::Remove(at) => {
                let (id, held) = model.named(at);
                let got = connections.remove(&id).await;
                assert_eq!(code(&got), (!held).then_some(ErrorCode::ConnectionNotFound));
                model.held.retain(|c| c.id != id);
                model.told.remove(&id);
            }
            Step::Tools(at) => {
                let (id, held) = model.named(at);
                let got = connections.tools(&id).await;
                if !held {
                    assert_eq!(code(&got), missing, "{step:?}");
                    continue;
                }
                let set = model.tools.iter().rev().find(|(of, _)| *of == id);
                assert_eq!(got.unwrap(), tools(set.map_or(0, |(_, n)| *n)));
            }
            Step::SetTools(at, count) => {
                let (id, held) = model.named(at);
                if held {
                    fake.set_tools(&id, tools(count));
                    model.get(&id).tools = u32::from(count);
                    model.tools.push((id, count));
                }
            }
            Step::SetState(at, failed) => {
                let (id, held) = model.named(at);
                if held {
                    let (state, error) = match failed {
                        true => (ConnectionState::Failed, Some("It went away.")),
                        false => (ConnectionState::Connecting, None),
                    };
                    fake.set_state(&id, state, error);
                    let connection = model.get(&id);
                    (connection.state, connection.error) = (state, error.map(str::to_string));
                    model.told.insert(id);
                }
            }
            Step::FailSignIns(failing) => {
                fake.fail_sign_ins(failing.then_some("It said no."));
                model.failing = failing;
            }
        }
        // After every step the list is the model's, in the order added.
        assert_eq!(connections.list().await.unwrap(), model.held, "{step:?}");
        assert_eq!(fake.list(), model.held);
    }
    // The folded view ends holding the last state the shell was told of
    // every connection, and nothing of a removed one. (A tool count set
    // by the test alone is told with the next change, so it is left out.)
    let told = |c: &&Connection| model.told.contains(&c.id);
    let told: Vec<&Connection> = model.held.iter().filter(told).collect();
    let mut changes = connections.changes();
    let settled = changes.wait_for(|states| {
        let same = |c: &&Connection| {
            let seen = states.get(&c.id).map(|s| (s.state, &s.error));
            seen == Some((c.state, &c.error))
        };
        told.iter().all(same)
            && states
                .keys()
                .all(|id| model.held.iter().any(|c| c.id == *id))
    });
    if tokio::time::timeout(LIMIT, settled).await.is_err() {
        let states = connections.changes().borrow().clone();
        panic!("the client holds {states:?}, the engine {:?}", model.held);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn any_sequence_of_connection_calls_leaves_the_engine_and_the_view_where_the_model_is(
        steps in prop::collection::vec(step(), 1..40),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(run(steps));
    }
}

/// A sign-in can end in the moment the person removes the connection: the
/// engine's last word on it is then already on its way. It must not put
/// the connection back in the view once the removal was answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_on_its_way_as_a_connection_is_removed_leaves_no_ghost_in_the_view() {
    let engine = TestEngine::new();
    let (window, other) = (engine.client(), engine.client());
    for client in [&window, &other] {
        let mut live = client.live();
        let open = live.wait_for(|view| view.system.is_some());
        tokio::time::timeout(LIMIT, open).await.unwrap().unwrap();
    }
    let add = |name: &str| AddConnection {
        name: name.to_string(),
        key: None,
        server: server(&Kind::Remote(false)),
        secret: None,
    };
    let connections = window.connections();
    for round in 0..400 {
        let added = connections.add(add("Design")).await.unwrap();
        let (signing, id) = (other.connections(), added.id.clone());
        let sign_in = tokio::spawn(async move { signing.sign_in(&id).await });
        connections.remove(&added.id).await.unwrap();
        let signed = sign_in.await.unwrap();
        assert!(matches!(
            code(&signed),
            None | Some(ErrorCode::ConnectionNotFound)
        ));
        // Events arrive in the order the engine made them, so once a
        // later change is seen, anything said of the removed connection
        // has arrived too.
        let marker = connections.add(add("Marker")).await.unwrap();
        let fake = engine.connections();
        fake.set_state(&marker.id, ConnectionState::Failed, Some("marker"));
        let mut changes = connections.changes();
        let seen = changes.wait_for(|states| states.contains_key(&marker.id));
        let states = tokio::time::timeout(LIMIT, seen)
            .await
            .unwrap()
            .unwrap()
            .clone();
        assert!(
            !states.contains_key(&added.id),
            "round {round}: {} is back after its removal: {states:?}",
            added.id
        );
        connections.remove(&marker.id).await.unwrap();
    }
}
