// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's events against a model of itself: any sequence of
//! subscribing, publishing and dropping by the shell and two apps, in
//! their own scopes and in each other's, must deliver to each stream
//! exactly what a small reference model says, in order.

use isonomic_client::{ClientError, EventStream};
use isonomic_proto::{Call, Capabilities, ErrorCode, Json, Manifest, Reply};
use isonomic_testkit::TestEngine;
use proptest::prelude::*;
use serde_json::{json, Value};

const APPS: [&str; 2] = ["com.isonomic.first", "com.isonomic.second"];
/// The last is no topic: upper case is refused.
const TOPICS: [&str; 4] = ["a", "b.c", "x_1-y", "Bad"];

#[derive(Debug, Clone)]
enum Step {
    /// Who (0 the shell, 1 and 2 the apps), the app named if any, topics.
    Subscribe(usize, Option<usize>, Vec<usize>),
    /// Who, the app named if any, the topic, whether a sender is given.
    Publish(usize, Option<usize>, usize, bool),
    /// Drop the stream opened n-th, if it is still held.
    Drop(usize),
}

fn step() -> impl Strategy<Value = Step> {
    let named = || prop::option::weighted(0.5, 0usize..2);
    let topics = prop::collection::vec(prop::sample::select(vec![0usize, 0, 1, 1, 2, 2, 3]), 0..3);
    let topic = prop::sample::select(vec![0usize, 0, 0, 1, 1, 1, 2, 2, 3]);
    prop_oneof![
        3 => (0usize..3, named(), topics).prop_map(|(w, n, t)| Step::Subscribe(w, n, t)),
        6 => (0usize..3, named(), topic, any::<bool>())
            .prop_map(|(w, n, t, s)| Step::Publish(w, n, t, s)),
        1 => (0usize..12).prop_map(Step::Drop),
    ]
}

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Events".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities::default(),
        schemas: Vec::new(),
    }
}

/// What the rule says of a call: the scope it acts in, or the refusal.
/// The shell's own scope is its own; it may name any app. An app acts
/// in its own scope and may name only itself. A bad topic is refused
/// once the caller may act there at all.
fn scope(who: usize, named: Option<usize>, topics: &[usize]) -> Result<String, ErrorCode> {
    let scope = match (who, named) {
        (0, None) => "shell".to_string(),
        (0, Some(app)) => APPS[app].to_string(),
        (own, Some(app)) if app != own - 1 => return Err(ErrorCode::CapabilityDenied),
        (own, _) => APPS[own - 1].to_string(),
    };
    match topics.contains(&3) {
        true => Err(ErrorCode::BadRequest),
        false => Ok(scope),
    }
}

struct Held {
    stream: EventStream,
    scope: String,
    topics: Vec<usize>,
    /// What the model says it was sent: topic, data, sender.
    expected: Vec<(usize, Value, Option<String>)>,
}

fn code<T>(result: &Result<T, ClientError>) -> Option<ErrorCode> {
    match result {
        Ok(_) => None,
        Err(ClientError::Engine(error)) => Some(error.code),
        Err(other) => panic!("not an engine error: {other:?}"),
    }
}

async fn run(steps: Vec<Step>) -> Result<(), TestCaseError> {
    let engine = TestEngine::new();
    let shell = engine.client();
    let apps = [
        engine.app_client(&manifest(APPS[0])),
        engine.app_client(&manifest(APPS[1])),
    ];
    let mut held: Vec<Option<Held>> = Vec::new();
    for (n, step) in steps.into_iter().enumerate() {
        match step {
            Step::Subscribe(who, named, topics) => {
                let words: Vec<String> = topics.iter().map(|t| TOPICS[*t].into()).collect();
                let call = Call::EventsSubscribe {
                    topics: words.clone(),
                    app: named.map(|app| APPS[app].to_string()),
                };
                let expected = scope(who, named, &topics);
                // By the typed call where it can say the same; raw
                // otherwise (an app naming an app).
                let opened = match (who, named) {
                    (0, _) => shell.subscribe(call).await.map(|_| None),
                    (own, Some(_)) => apps[own - 1].subscribe(call).await.map(|_| None),
                    (own, None) => {
                        let words: Vec<&str> = words.iter().map(String::as_str).collect();
                        apps[own - 1].events().subscribe(&words).await.map(Some)
                    }
                };
                prop_assert_eq!(code(&opened), expected.clone().err(), "step {}", n);
                // Only typed streams are followed; the raw ones were
                // closed when their handle was dropped just above.
                if let (Ok(Some(stream)), Ok(scope)) = (opened, expected) {
                    held.push(Some(Held {
                        stream,
                        scope,
                        topics,
                        expected: Vec::new(),
                    }));
                }
            }
            Step::Publish(who, named, topic, with_sender) => {
                let data = json!({"step": n});
                let sender = with_sender.then(|| format!("tab-{n}"));
                let call = Call::EventsPublish {
                    topic: TOPICS[topic].into(),
                    data: Json(data.clone()),
                    sender: sender.clone(),
                    app: named.map(|app| APPS[app].to_string()),
                };
                let answer = match who {
                    0 => shell.call(call).await,
                    own => apps[own - 1].call(call).await,
                };
                let expected = scope(who, named, &[topic]);
                prop_assert_eq!(code(&answer), expected.clone().err(), "step {}", n);
                let Ok(scope) = expected else { continue };
                let published = matches!(answer, Ok(Reply::Published {}));
                prop_assert!(published, "step {}", n);
                for stream in held.iter_mut().flatten() {
                    let listens = stream.topics.is_empty() || stream.topics.contains(&topic);
                    if stream.scope == scope && listens {
                        stream.expected.push((topic, data.clone(), sender.clone()));
                    }
                }
            }
            Step::Drop(nth) => {
                if let Some(stream) = held.get_mut(nth) {
                    *stream = None;
                }
            }
        }
    }
    // An end mark on every topic of every scope: each stream's first is
    // where its events end.
    for app in [None, Some(0), Some(1)] {
        for topic in &TOPICS[..3] {
            let call = Call::EventsPublish {
                topic: topic.to_string(),
                data: Json(json!({"end": true})),
                sender: None,
                app: app.map(|app| APPS[app].to_string()),
            };
            shell.call(call).await.expect("the end mark is published");
        }
    }
    for (nth, stream) in held.iter_mut().enumerate() {
        let Some(stream) = stream else { continue };
        let mut heard = Vec::new();
        loop {
            let wait = std::time::Duration::from_secs(10);
            let event = tokio::time::timeout(wait, stream.stream.next()).await;
            let event = event
                .expect("an event or the end mark")
                .expect("the stream is open");
            if event.data.0 == json!({"end": true}) {
                break;
            }
            let topic = TOPICS.iter().position(|t| *t == event.topic).unwrap();
            heard.push((topic, event.data.0, event.sender));
        }
        prop_assert_eq!(
            &heard,
            &stream.expected,
            "stream {} in {}",
            nth,
            &stream.scope
        );
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// The shell and two apps subscribe, publish and drop streams in
    /// any order: in their own scope, in a named app's, on one topic,
    /// several or all, with a bad topic now and then. Every call is
    /// answered as the rule says (`capability_denied` for an app naming
    /// another, `bad_request` for a bad topic), and every stream hears
    /// exactly the events published in its scope on its topics after it
    /// opened, in order, with the data and sender they were sent with:
    /// none from another scope, none twice, none missing.
    #[test]
    fn any_run_of_subscribing_and_publishing_delivers_what_the_scope_rule_says(
        steps in prop::collection::vec(step(), 1..40)
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(run(steps))?;
    }
}
