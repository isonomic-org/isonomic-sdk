// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test host gives user-action tokens as the window does: only to the
//! focused app, and one per input event.

#![cfg(feature = "test-support")]

use isonomic_app::testing::TestHost;
use isonomic_app::{App, AppContext, Manifest, UserActionError};
use isonomic_proto::agents::schema::{Concurrency, Effect, ToolKind, Value};
use isonomic_proto::agents::{ApprovalId, SessionId, ToolSpec};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::Capabilities;

const CHAT: &str = "com.isonomic.chat";
const NOTES: &str = "com.isonomic.notes";

fn manifest(id: &str, name: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: name.into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

struct Chat;
struct Notes;

impl App for Chat {
    fn manifest() -> Manifest {
        manifest(CHAT, "Chat")
    }
    fn build(
        _: AppContext,
        _: &mut isonomic_app::ui::Window,
        _: &mut isonomic_app::ui::App,
    ) -> isonomic_app::ui::AnyView {
        unreachable!("never opened here")
    }
}

impl App for Notes {
    fn manifest() -> Manifest {
        manifest(NOTES, "Notes")
    }
    fn build(
        _: AppContext,
        _: &mut isonomic_app::ui::Window,
        _: &mut isonomic_app::ui::App,
    ) -> isonomic_app::ui::AnyView {
        unreachable!("never opened here")
    }
}

/// A session of the app behind `cx` with one approval waiting.
fn waiting(host: &TestHost, cx: &AppContext) -> (SessionId, ApprovalId) {
    host.runtime().block_on(async {
        let agents = cx.client().agents();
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
        host.engine()
            .agents()
            .with(|h| h.model.calls(&[("post", "{\"text\":\"hi\"}")]));
        agents.send_text(&session, "Post hi.").await.unwrap();
        let pending = agents.approvals(None).await.unwrap();
        (session, pending[0].request.approval.clone())
    })
}

#[test]
fn only_the_focused_app_gets_a_token() {
    let host = TestHost::new();
    let (chat, _) = host.context::<Chat>();
    let (session, approval) = waiting(&host, &chat);
    // Notes opened last, so its tab has the focus.
    let (notes, _) = host.context::<Notes>();
    let ask = |cx: &AppContext| {
        let asked = host.user_input(|| cx.user_action(&session, &approval));
        host.runtime().block_on(asked)
    };
    assert_eq!(ask(&chat), Err(UserActionError::NoUserInput));
    host.set_user_input(true);
    let held = host
        .runtime()
        .block_on(chat.user_action(&session, &approval));
    assert_eq!(held, Err(UserActionError::NoUserInput), "held on for Notes");
    host.set_user_input(false);
    host.focus(CHAT);
    assert!(ask(&chat).is_ok(), "Chat is focused now");
    assert_eq!(ask(&notes), Err(UserActionError::NoUserInput));
    assert_eq!(host.user_actions_asked(), [CHAT, CHAT, CHAT, NOTES]);
}

#[test]
fn one_input_event_gives_one_token() {
    let host = TestHost::new();
    let (cx, _) = host.context::<Chat>();
    let (session, approval) = waiting(&host, &cx);
    let (first, second) = host.user_input(|| {
        let first = cx.user_action(&session, &approval);
        let second = cx.user_action(&session, &approval);
        (first, second)
    });
    host.runtime().block_on(async {
        assert!(first.await.is_ok());
        assert_eq!(second.await, Err(UserActionError::NoUserInput));
    });
    // The next click gives another.
    let next = host.user_input(|| cx.user_action(&session, &approval));
    assert!(host.runtime().block_on(next).is_ok());
    // Held on, each ask counts as its own input.
    host.set_user_input(true);
    for _ in 0..2 {
        let asked = cx.user_action(&session, &approval);
        assert!(host.runtime().block_on(asked).is_ok());
    }
}

#[test]
fn a_nested_input_is_the_same_input() {
    let host = TestHost::new();
    let (cx, _) = host.context::<Chat>();
    let (session, approval) = waiting(&host, &cx);
    let (inner, outer) = host.user_input(|| {
        let inner = host.user_input(|| cx.user_action(&session, &approval));
        (inner, cx.user_action(&session, &approval))
    });
    host.runtime().block_on(async {
        assert!(inner.await.is_ok());
        assert_eq!(outer.await, Err(UserActionError::NoUserInput));
    });
    // Once the outer input is over, nothing more is given.
    let after = cx.user_action(&session, &approval);
    assert_eq!(
        host.runtime().block_on(after),
        Err(UserActionError::NoUserInput)
    );
}
