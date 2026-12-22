// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's user-action tokens for answering a question: minted only
//! for an open question of one session, for one decider that may answer
//! it, spent by one answer, void once the question is answered or closed,
//! and good for nothing else.

use isonomic_client::{Agents, ClientError};
use isonomic_proto::agents::{AnswerQuestion, QuestionId, SessionId, UserActionToken};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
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

fn agents(engine: &TestEngine, id: &str) -> Agents {
    engine.client().scoped(engine.grant(&manifest(id))).agents()
}

/// A new session of `agents`' whose turn asks the person one question.
async fn asking(engine: &TestEngine, agents: &Agents) -> (SessionId, QuestionId) {
    let session = agents.create("test").await.unwrap();
    engine.agents().with(|host| {
        host.model
            .calls(&[("ask_user", r#"{"prompt":"Which one?"}"#)])
    });
    agents.send_text(&session, "Ask me.").await.unwrap();
    let open = agents.open(&session).await.unwrap();
    let question = open.questions.first().expect("an open question").clone();
    (session, question)
}

fn answer(session: &SessionId, question: &QuestionId, token: Option<&str>) -> AnswerQuestion {
    AnswerQuestion {
        session: session.clone(),
        question: question.clone(),
        selected: vec![],
        text: Some("The first.".into()),
        skipped: false,
        user_action: token.map(UserActionToken::new),
    }
}

async fn is_open(agents: &Agents, session: &SessionId, question: &QuestionId) -> bool {
    let open = agents.open(session).await.unwrap();
    open.questions.contains(question)
}

#[tokio::test]
async fn the_window_mints_only_for_an_open_question_the_decider_may_answer() {
    let engine = TestEngine::new();
    let chat = agents(&engine, CHAT);
    agents(&engine, NOTES);
    let (session, question) = asking(&engine, &chat).await;
    let shell = engine.client().agents();
    let mint = |q: &str, app: Option<&'static str>| {
        let (shell, session, q) = (shell.clone(), session.clone(), QuestionId::from(q));
        async move { shell.question_user_action(&session, &q, app).await }
    };
    let q = question.to_string();
    assert!(mint(&q, Some(CHAT)).await.is_ok());
    assert!(mint(&q, None).await.is_ok());
    // Another app cannot see the session; an unknown question is not open.
    assert_eq!(code(mint(&q, Some(NOTES)).await), ErrorCode::NotFound);
    assert_eq!(code(mint("q-404", Some(CHAT)).await), ErrorCode::NotFound);
    // Only the window mints.
    let own = chat.question_user_action(&session, &question, Some(CHAT));
    assert_eq!(code(own.await), ErrorCode::CapabilityDenied);
    // Tokens are opaque: two for the same question differ.
    let (a, b) = (mint(&q, None).await.unwrap(), mint(&q, None).await.unwrap());
    assert_ne!(a, b);
    assert!(!a.as_str().contains(&q) && !a.as_str().contains(session.as_str()));
}

#[tokio::test]
async fn a_token_answers_once_for_its_own_decider_and_question() {
    let engine = TestEngine::new();
    let chat = agents(&engine, CHAT);
    let (session, question) = asking(&engine, &chat).await;
    let (other, other_question) = asking(&engine, &chat).await;
    let fake = engine.agents();
    let shells = fake.answer_action(None, &session, &question);
    let elsewhere = fake.answer_action(Some(CHAT), &other, &other_question);
    let mine = fake.answer_action(Some(CHAT), &session, &question);
    let sibling = fake.answer_action(Some(CHAT), &session, &question);
    // The shell's token, another question's or a made-up one answers
    // nothing, and spends nothing.
    for token in [shells.as_str(), elsewhere.as_str(), "ua-1", "void"] {
        let refused = chat.answer(answer(&session, &question, Some(token))).await;
        assert_eq!(code(refused), ErrorCode::MissingUserAction, "{token}");
        assert!(is_open(&chat, &session, &question).await);
    }
    chat.answer(answer(&session, &question, Some(mine.as_str())))
        .await
        .unwrap();
    assert!(!is_open(&chat, &session, &question).await, "answered");
    // Answered: the token is spent and its siblings are void.
    let again = chat
        .answer(answer(&session, &question, Some(sibling.as_str())))
        .await;
    assert_eq!(code(again), ErrorCode::NotFound);
    let late = fake.answer_action(Some(CHAT), &session, &question);
    assert_eq!(
        late.as_str(),
        "void",
        "nothing is minted for an answered question"
    );
    // The other question's token still answers it.
    chat.answer(answer(&other, &other_question, Some(elsewhere.as_str())))
        .await
        .unwrap();
}

#[tokio::test]
async fn an_approvals_token_never_answers_a_question() {
    use isonomic_proto::agents::schema::{Concurrency, Effect, ToolKind, Value};
    use isonomic_proto::agents::ToolSpec;
    let engine = TestEngine::new();
    let chat = agents(&engine, CHAT);
    let (session, question) = asking(&engine, &chat).await;
    let held = chat.create("test").await.unwrap();
    let post = ToolSpec {
        name: "post".into(),
        description: "The post tool.".into(),
        input_schema: Value::object([("type", Value::from("object"))]),
        kind: ToolKind::Client,
        effects: vec![Effect::ActsOutward],
        concurrency: Concurrency::Serial,
        scope: None,
    };
    chat.register_client_tools(&held, vec![post]).await.unwrap();
    engine
        .agents()
        .with(|host| host.model.calls(&[("post", "{}")]));
    chat.send_text(&held, "Post.").await.unwrap();
    let pending = chat.approvals(None).await.unwrap();
    let approval = pending[0].request.approval.clone();
    let decides = engine.agents().user_action(Some(CHAT), &held, &approval);
    let refused = chat
        .answer(answer(&session, &question, Some(decides.as_str())))
        .await;
    assert_eq!(code(refused), ErrorCode::MissingUserAction);
    // Nor does a question's token decide an approval.
    let answers = engine
        .agents()
        .answer_action(Some(CHAT), &session, &question);
    let allow = isonomic_proto::agents::DecisionInput::Allow;
    let decided = chat.decide(&held, &approval, allow, Some(&answers)).await;
    assert_eq!(code(decided), ErrorCode::MissingUserAction);
    let allow = isonomic_proto::agents::DecisionInput::Allow;
    chat.decide(&held, &approval, allow, Some(&decides))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_token_is_void_once_its_question_closes_unanswered() {
    let engine = TestEngine::new();
    let chat = agents(&engine, CHAT);
    let (session, question) = asking(&engine, &chat).await;
    let token = engine
        .agents()
        .answer_action(Some(CHAT), &session, &question);
    chat.cancel(&session).await.unwrap();
    assert!(
        !is_open(&chat, &session, &question).await,
        "the cancel closed it"
    );
    let late = chat
        .answer(answer(&session, &question, Some(token.as_str())))
        .await;
    assert_eq!(code(late), ErrorCode::NotFound);
    let minted = engine
        .agents()
        .answer_action(Some(CHAT), &session, &question);
    assert_eq!(minted.as_str(), "void");
}

/// The harness this testkit runs on does not yet require a token on an
/// answer; the requirement turns on when the harness pin moves to the
/// revision that does, and this test then expects `missing_user_action`.
#[tokio::test]
async fn an_answer_without_a_token_is_taken_until_the_host_requires_one() {
    let engine = TestEngine::new();
    let chat = agents(&engine, CHAT);
    let (session, question) = asking(&engine, &chat).await;
    chat.answer(answer(&session, &question, None))
        .await
        .unwrap();
    assert!(!is_open(&chat, &session, &question).await);
}

/// An answer the host refuses spends no token. The host refuses an answer
/// over its message limit (8 MiB as JSON) with `bad_request`, before the
/// token, but no such answer fits in one frame, so this one is taken. Run
/// this once the host refuses some answer a frame can carry.
#[tokio::test]
#[ignore = "no answer the host refuses for its size fits in one frame"]
async fn an_answer_the_host_refuses_keeps_its_token() {
    let engine = TestEngine::new();
    let chat = agents(&engine, CHAT);
    let (session, question) = asking(&engine, &chat).await;
    let token = engine
        .agents()
        .answer_action(Some(CHAT), &session, &question);
    let mut long = answer(&session, &question, Some(token.as_str()));
    long.text = Some("x".repeat(900_000));
    assert_eq!(code(chat.answer(long).await), ErrorCode::BadRequest);
    assert!(is_open(&chat, &session, &question).await);
    chat.answer(answer(&session, &question, Some(token.as_str())))
        .await
        .unwrap();
}
