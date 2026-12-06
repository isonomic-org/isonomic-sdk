// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tokens against a model of the rule: any sequence of approving three
//! apps with different capabilities, withdrawing every token, and using
//! every token ever issued must answer as a small reference model says.
//! A token stands for its app as the app is approved now, not as it was
//! when the token was issued, and a withdrawn token never works again.

use std::collections::HashSet;

use isonomic_client::ClientError;
use isonomic_proto::manifest::{AgentsAccess, BlobAccess, ModelAccess};
use isonomic_proto::{Bytes, Call, Capabilities, ErrorCode, Json, Manifest, Token};
use isonomic_testkit::TestEngine;
use proptest::prelude::*;

const APPS: [&str; 3] = [
    "com.isonomic.one",
    "com.isonomic.one-1",
    "com.isonomic.one.two",
];

/// What a manifest asks for: blobs, agents, models.
type Asks = (bool, bool, bool);

#[derive(Debug, Clone)]
enum Step {
    /// Approve an app, over the wire or by the test's own handle.
    Grant(usize, Asks, bool),
    RevokeAll,
    /// Use the n-th token ever issued (if any) for a call of a kind.
    Use(usize, usize),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0usize..3, any::<Asks>(), any::<bool>()).prop_map(|(a, c, w)| Step::Grant(a, c, w)),
        1 => Just(Step::RevokeAll),
        9 => (0usize..40, 0usize..5).prop_map(|(t, k)| Step::Use(t, k)),
    ]
}

fn manifest(app: usize, (blobs, agents, models): Asks) -> Manifest {
    let models = models.then(|| ModelAccess {
        any: true,
        ..Default::default()
    });
    Manifest {
        id: APPS[app].into(),
        name: "Tokens".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            blobs: blobs.then(BlobAccess::default),
            agents: agents.then(AgentsAccess::default),
            models,
            ..Default::default()
        },
        schemas: Vec::new(),
    }
}

/// The five calls a token is tried with, and what each needs.
fn call(kind: usize) -> (Call, &'static str) {
    match kind {
        0 => {
            let call = Call::BlobsPut {
                content_type: "text/plain".into(),
                data: Bytes(b"x".to_vec()),
            };
            (call, "blobs.put")
        }
        1 => (Call::PresetsList(Default::default()), "presets.list"),
        2 => (Call::ModelsList, "models.list"),
        3 => {
            let call = Call::EventsPublish {
                topic: "a".into(),
                data: Json::default(),
                sender: None,
                app: None,
            };
            (call, "events.publish")
        }
        _ => (Call::SystemStatus, "system.status"),
    }
}

/// What the rule says of a call of `kind` by an app approved with `asks`.
fn allowed(kind: usize, (blobs, agents, models): Asks) -> Option<ErrorCode> {
    let may = match kind {
        0 => blobs,
        1 => agents,
        2 => models,
        3 => true,
        _ => false,
    };
    (!may).then_some(ErrorCode::CapabilityDenied)
}

async fn run(steps: Vec<Step>) -> Result<(), TestCaseError> {
    let engine = TestEngine::new();
    let shell = engine.client();
    // Every token ever issued: its app and whether it was withdrawn.
    let mut issued: Vec<(Token, usize, bool)> = Vec::new();
    let mut texts: HashSet<String> = HashSet::new();
    // Each app as approved now.
    let mut approved: [Option<Asks>; 3] = [None; 3];
    for (n, step) in steps.into_iter().enumerate() {
        match step {
            Step::Grant(app, asks, over_the_wire) => {
                let manifest = manifest(app, asks);
                let token = match over_the_wire {
                    true => shell.grant(manifest).await.expect("a valid manifest"),
                    false => engine.grant(&manifest),
                };
                let text = serde_json::to_string(&token).unwrap();
                prop_assert!(texts.insert(text), "step {}: a token was issued twice", n);
                issued.push((token, app, false));
                approved[app] = Some(asks);
            }
            Step::RevokeAll => {
                engine.revoke_all();
                issued.iter_mut().for_each(|token| token.2 = true);
            }
            Step::Use(nth, kind) => {
                if issued.is_empty() {
                    continue;
                }
                let (token, app, withdrawn) = &issued[nth % issued.len()];
                let (call, method) = call(kind);
                let before = engine.calls().len();
                let answer = shell.scoped(token.clone()).call(call).await;
                let got = match &answer {
                    Ok(_) => None,
                    Err(ClientError::Engine(error)) => Some(error.code),
                    Err(other) => panic!("step {n}: {other:?}"),
                };
                let asks = approved[*app].expect("an issued token's app was approved");
                let expected = match withdrawn {
                    true => Some(ErrorCode::UnknownToken),
                    false => allowed(kind, asks),
                };
                prop_assert_eq!(got, expected, "step {}: {} as {}", n, method, APPS[*app]);
                // A call under a live token is recorded once under the
                // token's own app, allowed or not; one under a withdrawn
                // token is not recorded at all.
                let recorded = engine.calls().split_off(before);
                let own: Vec<_> = recorded.iter().filter(|c| c.method == method).collect();
                match withdrawn {
                    false => {
                        prop_assert_eq!(own.len(), 1, "step {}: {:?}", n, &recorded);
                        prop_assert_eq!(own[0].app.as_deref(), Some(APPS[*app]), "step {}", n);
                    }
                    true => prop_assert!(own.is_empty(), "step {}: {:?}", n, &recorded),
                }
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Three apps whose ids are near each other are approved, approved
    /// again with other capabilities (over the wire or by the test's
    /// handle), and every token is withdrawn, in any order; between the
    /// steps any token ever issued makes one of five calls. A withdrawn
    /// token answers `unknown_token` for ever, also after its app is
    /// approved again. A live token is held to its app's newest
    /// manifest, whichever approval issued it: allowed, or
    /// `capability_denied`. A call under a live token is recorded once
    /// under the token's own app, one under a withdrawn token not at
    /// all, and no token text is issued twice.
    #[test]
    fn any_run_of_approvals_and_withdrawals_answers_each_token_by_the_rule(
        steps in prop::collection::vec(step(), 1..60)
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(run(steps))?;
    }
}
