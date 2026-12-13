// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's user-action tokens: minted only for a pending approval of
//! one session, for one decider, spent by one decision, and good for
//! nothing else.

use isonomic_client::{Agents, ClientError};
use isonomic_proto::agents::schema::{Concurrency, Effect, ToolKind, Value};
use isonomic_proto::agents::{ApprovalId, DecisionInput, SessionId, ToolSpec, UserActionToken};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::harness_host::{AppKind, Caller as HostCaller};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";
const NOTES: &str = "com.isonomic.notes";

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Agents app".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

/// An app's agents with one session waiting on one approval.
async fn waiting(engine: &TestEngine, id: &str) -> (Agents, SessionId, ApprovalId) {
    let agents = engine.client().scoped(engine.grant(&manifest(id))).agents();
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
    agents
        .register_client_tools(&session, vec![post])
        .await
        .unwrap();
    engine
        .agents()
        .with(|host| host.model.calls(&[("post", "{}")]));
    agents.send_text(&session, "Post.").await.unwrap();
    let pending = agents.approvals(None).await.unwrap();
    let approval = pending[0].request.approval.clone();
    (agents, session, approval)
}

async fn decide(
    agents: &Agents,
    session: &SessionId,
    approval: &ApprovalId,
    token: &UserActionToken,
) -> Result<(), ClientError> {
    let allow = DecisionInput::Allow;
    agents.decide(session, approval, allow, Some(token)).await
}

#[tokio::test]
async fn the_window_mints_only_for_a_pending_approval_the_decider_sees() {
    let engine = TestEngine::new();
    let (chat, session, approval) = waiting(&engine, CHAT).await;
    engine.grant(&manifest(NOTES));
    let window = engine.client().agents();
    let unknown: ApprovalId = "a-99".into();
    let none = window.user_action(&session, &unknown, Some(CHAT)).await;
    assert_eq!(code(none), ErrorCode::NotFound, "no such approval");
    let elsewhere = window.user_action(&session, &approval, Some(NOTES)).await;
    assert_eq!(
        code(elsewhere),
        ErrorCode::NotFound,
        "another app's session"
    );
    // What the scripting handle gives for those decides nothing.
    let void = engine.agents().user_action(Some(CHAT), &session, &unknown);
    let refused = decide(&chat, &session, &approval, &void).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction);
    let token = window
        .user_action(&session, &approval, Some(CHAT))
        .await
        .unwrap();
    decide(&chat, &session, &approval, &token).await.unwrap();
    let after = window.user_action(&session, &approval, Some(CHAT)).await;
    assert_eq!(code(after), ErrorCode::NotFound, "decided: nothing to mint");
}

#[tokio::test]
async fn a_token_is_good_only_for_its_own_decider() {
    let engine = TestEngine::new();
    let (chat, session, approval) = waiting(&engine, CHAT).await;
    let shell = engine.client().agents();
    let for_shell = engine.agents().user_action(None, &session, &approval);
    let refused = decide(&chat, &session, &approval, &for_shell).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction, "the shell's");
    let for_chat = engine.agents().user_action(Some(CHAT), &session, &approval);
    let refused = decide(&shell, &session, &approval, &for_chat).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction, "the app's");
    decide(&chat, &session, &approval, &for_chat).await.unwrap();
    // Decided by the app: the shell's token is void, and so is the spent one.
    for (agents, token) in [(&shell, &for_shell), (&chat, &for_chat)] {
        let late = decide(agents, &session, &approval, token).await;
        assert_eq!(code(late), ErrorCode::AlreadyDecided);
    }
}

#[tokio::test]
async fn a_token_cannot_be_worked_out_from_the_ids() {
    let engine = TestEngine::new();
    let (chat, session, approval) = waiting(&engine, CHAT).await;
    // The host's own token for this decision never leaves the testkit, so
    // an app that builds it from the ids it knows decides nothing.
    let built = engine.agents().with(|host| {
        let caller = HostCaller::app(CHAT, AppKind::FirstParty);
        UserActionToken::new(host.user_action(&caller, &session, &approval).0)
    });
    let refused = decide(&chat, &session, &approval, &built).await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction);
    let one = engine.agents().user_action(Some(CHAT), &session, &approval);
    let two = engine.agents().user_action(Some(CHAT), &session, &approval);
    assert_ne!(one, two);
    for token in [&one, &two] {
        assert!(!token.as_str().contains(CHAT) && !token.as_str().contains(approval.as_str()));
    }
    let asks = engine.permissions();
    let (first, second) = (asks.user_action(CHAT), asks.user_action(CHAT));
    assert_ne!(first, second);
    assert!(
        !first.as_str().contains(CHAT),
        "a permission token names no app"
    );
}
