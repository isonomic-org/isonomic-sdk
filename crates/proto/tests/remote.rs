// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Who may make the remote model calls: checking and changing a provider,
//! reading usage and turning the switch are the shell's alone, and any app
//! that may use a model may name a project for its reply.

use isonomic_proto::agents::CreateSession;
use isonomic_proto::auth::{authorize, Caller};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::models::{Message, StreamRequest};
use isonomic_proto::providers::{EditProvider, TestProvider};
use isonomic_proto::usage::{GetRemoteState, GetUsage, SetRemote};
use isonomic_proto::{Call, Capabilities, ErrorCode, Reply};

fn everything() -> Capabilities {
    Capabilities {
        models: Some(ModelAccess {
            any: true,
            remote: true,
            ..Default::default()
        }),
        agents: Some(AgentsAccess::default()),
        ..Default::default()
    }
}

fn shell_calls() -> Vec<Call> {
    vec![
        Call::ModelsProviderTest(TestProvider {
            id: "example".into(),
        }),
        Call::ModelsProviderEdit(EditProvider {
            id: "example".into(),
            name: Some("Example".into()),
            url: None,
            secret: None,
        }),
        Call::ModelsUsage(GetUsage::default()),
        Call::ModelsUsage(GetUsage {
            app: Some("com.isonomic.hello".into()),
        }),
        Call::ModelsRemote(SetRemote { on: true }),
        Call::ModelsRemote(SetRemote { on: false }),
        Call::ModelsRemoteState(GetRemoteState {}),
    ]
}

#[test]
fn the_remote_calls_are_the_shells_alone() {
    let capabilities = everything();
    let app = Caller::App {
        id: "com.isonomic.hello",
        capabilities: &capabilities,
    };
    for call in shell_calls() {
        let method = call.method();
        assert!(call.window_only(), "{method}");
        assert!(Call::METHODS.contains(&method), "{method}");
        let error = authorize(app, &call).unwrap_err();
        assert_eq!(error.code, ErrorCode::CapabilityDenied, "{method}");
        let expected = format!("app com.isonomic.hello may not call {method}");
        assert_eq!(error.message, expected);
        assert!(authorize(Caller::Shell, &call).is_ok(), "{method}");
    }
}

#[test]
fn an_app_may_name_a_project() {
    let capabilities = everything();
    let app = Caller::App {
        id: "com.isonomic.hello",
        capabilities: &capabilities,
    };
    let stream = Call::ModelsStream(StreamRequest {
        model: Some("example/chat-remote".into()),
        messages: vec![Message::user("hi")],
        project: Some("trip-to-lisbon".into()),
        ..Default::default()
    });
    let create = Call::SessionsCreate(CreateSession {
        preset: "chat".into(),
        title: None,
        location_opt_in: false,
        model: None,
        project: Some("trip-to-lisbon".into()),
        components: None,
        batch: false,
    });
    for call in [stream, create] {
        assert!(authorize(app, &call).is_ok(), "{}", call.method());
        assert!(authorize(Caller::Shell, &call).is_ok(), "{}", call.method());
    }
}

#[test]
fn a_request_without_a_project_reads_as_before() {
    let old = r#"{"messages":[{"role":"user","content":"hi"}]}"#;
    let request: StreamRequest = serde_json::from_str(old).unwrap();
    assert_eq!(request.project, None);
    assert_eq!(serde_json::to_string(&request).unwrap(), old);
    let old = r#"{"preset":"chat"}"#;
    let create: CreateSession = serde_json::from_str(old).unwrap();
    assert_eq!(create.project, None);
    assert_eq!(serde_json::to_string(&create).unwrap(), old);
}

#[test]
fn the_switchs_answers_open_no_subscription() {
    for reply in [Reply::RemoteState { on: true }, Reply::Usage(vec![])] {
        assert_eq!(reply.opened_subscription(), None);
    }
}
