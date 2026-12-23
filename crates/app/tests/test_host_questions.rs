// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An app answers and skips a plain question (`ask_user`) with the
//! person's token, minted by the test host as the window does: only for
//! the focused app, inside the person's input.

#![cfg(feature = "test-support")]

use isonomic_app::testing::TestHost;
use isonomic_app::{App, AppContext, Manifest, UserActionError};
use isonomic_client::ClientError;
use isonomic_proto::agents::{AnswerQuestion, QuestionId, SessionId, UserActionToken};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, ErrorCode};

const CHAT: &str = "com.isonomic.chat";

struct Chat;

impl App for Chat {
    fn manifest() -> Manifest {
        Manifest {
            id: CHAT.into(),
            name: "Chat".into(),
            version: "0.1.0".into(),
            icon: "chat".into(),
            capabilities: Capabilities {
                agents: Some(AgentsAccess::default()),
                ..Default::default()
            },
            schemas: vec![],
        }
    }
    fn build(
        _: AppContext,
        _: &mut isonomic_app::ui::Window,
        _: &mut isonomic_app::ui::App,
    ) -> isonomic_app::ui::AnyView {
        unreachable!("never opened here")
    }
}

/// A session of the app behind `cx` whose turn asks the person one
/// question.
fn asking(host: &TestHost, cx: &AppContext) -> (SessionId, QuestionId) {
    host.runtime().block_on(async {
        let agents = cx.client().agents();
        let session = agents.create("test").await.unwrap();
        host.engine()
            .agents()
            .with(|h| h.model.calls(&[("ask_user", r#"{"prompt":"Which one?"}"#)]));
        agents.send_text(&session, "Ask me.").await.unwrap();
        let open = agents.open(&session).await.unwrap();
        let question = open.questions.first().expect("an open question").clone();
        (session, question)
    })
}

fn reply(
    session: &SessionId,
    question: &QuestionId,
    skipped: bool,
    user_action: Option<UserActionToken>,
) -> AnswerQuestion {
    AnswerQuestion {
        session: session.clone(),
        question: question.clone(),
        selected: vec![],
        text: (!skipped).then(|| "The first.".into()),
        skipped,
        user_action,
    }
}

fn is_open(host: &TestHost, cx: &AppContext, session: &SessionId, q: &QuestionId) -> bool {
    let open = host
        .runtime()
        .block_on(cx.client().agents().open(session))
        .unwrap();
    open.questions.contains(q)
}

#[test]
fn an_app_answers_a_question_with_the_persons_token() {
    let host = TestHost::new();
    let (cx, _) = host.context::<Chat>();
    let (session, question) = asking(&host, &cx);
    // Outside the person's input the window gives nothing.
    let outside = host
        .runtime()
        .block_on(cx.question_user_action(&session, &question));
    assert_eq!(outside, Err(UserActionError::NoUserInput));
    // Without a token the engine refuses the answer.
    let agents = cx.client().agents();
    let bare = host
        .runtime()
        .block_on(agents.answer(reply(&session, &question, false, None)));
    match bare {
        Err(ClientError::Engine(e)) => assert_eq!(e.code, ErrorCode::MissingUserAction),
        other => panic!("expected missing_user_action, got {other:?}"),
    }
    assert!(is_open(&host, &cx, &session, &question));
    let minted = host.user_input(|| cx.question_user_action(&session, &question));
    let token = host.runtime().block_on(minted).unwrap();
    let answer = reply(&session, &question, false, Some(token));
    host.runtime().block_on(agents.answer(answer)).unwrap();
    assert!(!is_open(&host, &cx, &session, &question), "answered");
    assert_eq!(host.user_actions_asked(), [CHAT, CHAT]);
}

#[test]
fn an_app_skips_a_question_with_the_persons_token() {
    let host = TestHost::new();
    let (cx, _) = host.context::<Chat>();
    let (session, question) = asking(&host, &cx);
    let agents = cx.client().agents();
    let bare = host
        .runtime()
        .block_on(agents.answer(reply(&session, &question, true, None)));
    match bare {
        Err(ClientError::Engine(e)) => assert_eq!(e.code, ErrorCode::MissingUserAction),
        other => panic!("a skip needs the token too, got {other:?}"),
    }
    assert!(is_open(&host, &cx, &session, &question));
    let minted = host.user_input(|| cx.question_user_action(&session, &question));
    let token = host.runtime().block_on(minted).unwrap();
    let skip = reply(&session, &question, true, Some(token));
    host.runtime().block_on(agents.answer(skip)).unwrap();
    assert!(!is_open(&host, &cx, &session, &question), "skipped");
}

#[test]
fn a_context_without_a_source_gives_no_question_token() {
    let host = TestHost::new();
    let (cx, _) = host.context::<Chat>();
    let (session, question) = asking(&host, &cx);
    let store = std::sync::Arc::new(isonomic_app::MemorySettings::default());
    let (bare, _) = AppContext::new(CHAT, cx.client().clone(), store);
    let none = host
        .runtime()
        .block_on(bare.question_user_action(&session, &question));
    assert_eq!(none, Err(UserActionError::Unavailable));
}
