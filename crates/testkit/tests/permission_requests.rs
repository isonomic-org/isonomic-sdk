// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's token behind `permissions.request`: it raises one
//! question, for the app it was minted for, and a token from the other
//! interface that has them raises none.

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::agents::schema::{Concurrency, Effect, ToolKind, Value};
use isonomic_proto::agents::{DecisionInput, ToolSpec};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::permissions::Asked;
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";
const NOTES: &str = "com.isonomic.notes";

fn app(engine: &TestEngine, id: &str, kits: &[&str]) -> AppClient {
    let manifest = Manifest {
        id: id.into(),
        name: "Kits app".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess {
                kits: kits.iter().map(|k| k.to_string()).collect(),
            }),
            ..Default::default()
        },
        schemas: vec![],
    };
    engine.client().scoped(engine.grant(&manifest))
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn web() -> Asked {
    Asked::Kit("web".into())
}

/// One token, minted for the chat app. Another app presenting it, the
/// chat app presenting it for a kit its manifest does not name, and near
/// misses of it raise no question and do not spend it. Then twenty
/// callers on four connections present it at the same moment: the window
/// is asked once, and the other nineteen hear that a user action is
/// missing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_token_raises_one_question_for_its_own_app() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT, &["web"]);
    let notes = app(&engine, NOTES, &["web", "files"]);
    let token = engine.permissions().user_action(CHAT);
    let asks = chat.permissions();
    let missing = ErrorCode::MissingUserAction;
    let theirs = notes.permissions().request(web(), Some(&token)).await;
    assert_eq!(code(theirs), missing, "another app's token");
    let unnamed = asks.request(Asked::Folder, Some(&token));
    assert_eq!(code(unnamed.await), ErrorCode::CapabilityDenied);
    let shell = engine.client().permissions();
    let window = shell.request(web(), Some(&token)).await;
    assert_eq!(
        code(window),
        ErrorCode::BadRequest,
        "the window asks nobody"
    );
    let near = [
        format!("{token} "),
        token.to_uppercase(),
        token[..token.len() - 1].to_string(),
        format!("{token}0"),
        token.replace(CHAT, NOTES),
        String::new(),
    ];
    for near in &near {
        let refused = asks.request(web(), Some(near)).await;
        assert_eq!(code(refused), missing, "{near:?}");
    }
    let none = asks.request(web(), None).await;
    assert_eq!(code(none), missing);
    assert!(
        engine.permissions().requests().is_empty(),
        "a question was raised"
    );

    let connections: Vec<AppClient> = (0..4).map(|_| app(&engine, CHAT, &["web"])).collect();
    let mut racing = Vec::new();
    for n in 0..20 {
        let (caller, token) = (connections[n % 4].permissions(), token.clone());
        racing.push(tokio::spawn(async move {
            caller.request(web(), Some(&token)).await
        }));
    }
    let (mut asked, mut refused) = (0, 0);
    for task in racing {
        match task.await.unwrap() {
            Ok(()) => asked += 1,
            Err(ClientError::Engine(e)) if e.code == missing => refused += 1,
            other => panic!("neither asked nor refused: {other:?}"),
        }
    }
    assert_eq!((asked, refused), (1, 19));
    assert_eq!(engine.permissions().requests(), [(CHAT.to_string(), web())]);
}

/// The two interfaces that take a person's token each mint their own.
/// A token minted for an approval raises no permission question, and a
/// token minted for a permission question decides no approval: the
/// approval stays pending and nothing is asked of the window.
#[tokio::test]
async fn a_token_minted_for_one_interface_is_no_token_for_the_other() {
    let engine = TestEngine::new();
    let chat = app(&engine, CHAT, &["web"]);
    let agents = chat.agents();
    let session = agents.create("test").await.unwrap();
    let post = ToolSpec {
        name: "post".into(),
        description: "The post tool.".into(),
        input_schema: Value::object([("type", Value::from("object"))]),
        kind: ToolKind::Client,
        effects: vec![Effect::ActsOutward],
        concurrency: Concurrency::Serial,
        scope: None,
    };
    let registered = agents.register_client_tools(&session, vec![post]).await;
    registered.unwrap();
    engine
        .agents()
        .with(|host| host.model.calls(&[("post", "{}")]));
    agents.send_text(&session, "Post.").await.unwrap();
    let approval = agents.approvals(None).await.unwrap()[0]
        .request
        .approval
        .clone();
    let for_approval = engine.agents().user_action(Some(CHAT), &session, &approval);
    let for_question = engine.permissions().user_action(CHAT);
    assert_ne!(for_approval, for_question);
    let asks = chat.permissions();

    let asked = asks.request(web(), Some(&for_approval));
    assert_eq!(code(asked.await), ErrorCode::MissingUserAction);
    assert!(engine.permissions().requests().is_empty());
    let allow = DecisionInput::Allow;
    let decided = agents.decide(&session, &approval, allow, Some(&for_question));
    assert_eq!(code(decided.await), ErrorCode::MissingUserAction);
    assert_eq!(agents.approvals(None).await.unwrap().len(), 1);

    // Each still works where it belongs, once.
    let allow = DecisionInput::Allow;
    let decided = agents.decide(&session, &approval, allow, Some(&for_approval));
    decided.await.unwrap();
    let asked = asks.request(web(), Some(&for_question));
    asked.await.unwrap();
    let again = asks.request(web(), Some(&for_question));
    assert_eq!(code(again.await), ErrorCode::MissingUserAction);
}
