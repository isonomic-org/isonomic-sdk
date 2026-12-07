// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Agent sessions and the grant they were made under: what a session
//! made on a named model does once its app may no longer use that model.

use isonomic_client::ClientError;
use isonomic_proto::agents::CreateSession;
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

fn manifest(models: &[&str]) -> Manifest {
    Manifest {
        id: "com.isonomic.chat".into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            models: Some(ModelAccess {
                ids: models.iter().map(|m| m.to_string()).collect(),
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

/// The models the host has asked so far.
fn asked(engine: &TestEngine) -> Vec<String> {
    engine.agents().with(|host| {
        let requests = host.model.requests.lock().unwrap();
        requests.iter().map(|r| r.model.clone()).collect()
    })
}

/// An app makes a session on a model its manifest names. The shell then
/// approves the app again with a manifest that names no model. A new
/// session on that model is refused, and so is the next input to the old
/// one: the model is not asked again on the app's behalf, under the new
/// token or the old.
#[tokio::test]
#[ignore = "known failure: testkit.agents.session_outlives_model_grant"]
async fn a_session_on_a_named_model_stops_when_the_app_may_no_longer_use_it() {
    let engine = TestEngine::new();
    let before = engine
        .client()
        .scoped(engine.grant(&manifest(&["chat-small"])));
    let on = || CreateSession {
        preset: "test".into(),
        title: None,
        location_opt_in: false,
        model: Some("chat-small".into()),
    };
    let session = before.agents().create_with(on()).await.unwrap();
    before.agents().send_text(&session, "Hi").await.unwrap();
    let ran = asked(&engine).len();
    assert!(ran >= 1);

    let after = engine.client().scoped(engine.grant(&manifest(&[])));
    let fresh = after.agents().create_with(on()).await;
    assert!(
        matches!(&fresh, Err(ClientError::Engine(e)) if e.code == ErrorCode::CapabilityDenied),
        "{fresh:?}"
    );
    for caller in [&after, &before] {
        let sent = caller.agents().send_text(&session, "Again").await;
        let models = asked(&engine);
        assert_eq!(
            models.len(),
            ran,
            "the model was asked after the grant ended: {sent:?}, {models:?}"
        );
        assert!(
            matches!(&sent, Err(ClientError::Engine(e)) if e.code == ErrorCode::CapabilityDenied),
            "{sent:?}"
        );
    }
    // The session itself stays the app's: it opens, and its history reads.
    after.agents().open(&session).await.unwrap();
}
