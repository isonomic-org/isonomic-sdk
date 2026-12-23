// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A plain question (`ask_user`) answered through the app's context with
//! the window's own source: the shell mints the person's token while they
//! act, and the answer goes with it.

use std::sync::{Arc, Mutex};

use isonomic_app::{AppContext, MemorySettings, ShellUserActions, UserActionError};
use isonomic_proto::agents::AnswerQuestion;
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";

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

#[tokio::test(flavor = "multi_thread")]
async fn a_question_is_answered_with_the_token_minted_inside_the_persons_input() {
    let engine = TestEngine::new();
    let client = engine.client().scoped(engine.grant(&manifest()));
    let agents = client.agents();
    let session = agents.create("chat").await.unwrap();
    engine.agents().with(|host| {
        host.model
            .calls(&[("ask_user", r#"{"prompt":"Which one?"}"#)])
    });
    agents.send_text(&session, "Ask me.").await.unwrap();
    let open = agents.open(&session).await.unwrap();
    let question = open.questions.first().expect("an open question").clone();
    let acting = Arc::new(Mutex::new(false));
    let now = acting.clone();
    let source = ShellUserActions::new(engine.client().agents(), move |_| *now.lock().unwrap());
    let store = Arc::new(MemorySettings::default());
    let (cx, _) = AppContext::new(CHAT, client.clone(), store);
    let cx = cx.with_user_actions(Arc::new(source));
    let refused = cx.question_user_action(&session, &question).await;
    assert_eq!(refused, Err(UserActionError::NoUserInput));
    *acting.lock().unwrap() = true;
    let token = cx.question_user_action(&session, &question).await.unwrap();
    let skip = AnswerQuestion {
        session: session.clone(),
        question: question.clone(),
        selected: vec![],
        text: None,
        skipped: true,
        user_action: Some(token),
    };
    agents.answer(skip).await.unwrap();
    let open = agents.open(&session).await.unwrap();
    assert!(!open.questions.contains(&question), "skipped");
}
