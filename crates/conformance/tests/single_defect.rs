// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The conformance checks against engines with one defect each. A proxy
//! in front of the testkit gets one thing wrong (it forgets the token
//! on one method, answers one refusal under another code, takes any
//! token, ends anybody's subscription, widens every manifest) and the
//! checks must notice: a defect no check fails on is a rule the checks
//! do not hold an engine to.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use isonomic_client::{BoxedStream, Connector};
use isonomic_conformance::run_only;
use isonomic_proto::io::read_frame;
use isonomic_proto::Call;
use isonomic_testkit::TestEngine;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

/// What the proxy has seen pass: who asked what, and what was issued.
#[derive(Default)]
struct Seen {
    /// The newest token an `apps.grant` answered.
    token: Option<Value>,
    /// Request id to the token it carried, on this connection.
    asked: HashMap<u64, Value>,
    /// Subscription to the token that opened it.
    owners: HashMap<u64, Value>,
    /// Every error code the engine answered.
    codes: BTreeSet<String>,
}

type Rewrite = Arc<dyn Fn(&mut Value, &mut Seen) + Send + Sync>;

async fn pump<R, W>(mut from: R, mut to: W, seen: Arc<Mutex<Seen>>, rewrite: Rewrite)
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    while let Ok(Some(body)) = read_frame(&mut from).await {
        // What is not JSON, and what the defect leaves alone, goes on
        // byte for byte: the wire checks send frames no writer would.
        let body = match serde_json::from_slice::<Value>(&body) {
            Ok(message) => {
                let mut changed = message.clone();
                rewrite(&mut changed, &mut seen.lock().unwrap());
                match changed == message {
                    true => body,
                    false => serde_json::to_vec(&changed).unwrap(),
                }
            }
            Err(_) => body,
        };
        let mut frame = (body.len() as u32).to_be_bytes().to_vec();
        frame.extend_from_slice(&body);
        if to.write_all(&frame).await.is_err() {
            return;
        }
    }
}

/// The testkit behind a proxy that rewrites requests and responses.
fn defective(
    engine: &TestEngine,
    seen: Arc<Mutex<Seen>>,
    request: Rewrite,
    response: Rewrite,
) -> Connector {
    let inner = engine.connector();
    Arc::new(move || {
        let (inner, seen) = (inner.clone(), seen.clone());
        let (request, response) = (request.clone(), response.clone());
        Box::pin(async move {
            let upstream = inner().await?;
            let (client_side, proxy) = tokio::io::duplex(1 << 21);
            let (from_client, to_client) = tokio::io::split(proxy);
            let (from_engine, to_engine) = tokio::io::split(upstream);
            tokio::spawn(pump(from_client, to_engine, seen.clone(), request));
            tokio::spawn(pump(from_engine, to_client, seen, response));
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

/// Remember who asked what and what the engine issued and refused.
fn note_request(message: &mut Value, seen: &mut Seen) {
    if let (Some(id), Some(token)) = (message["id"].as_u64(), message.get("token")) {
        seen.asked.insert(id, token.clone());
    }
}

fn note_response(message: &mut Value, seen: &mut Seen) {
    if let Some(code) = message["error"]["code"].as_str() {
        seen.codes.insert(code.to_string());
    }
    let result = &message["result"];
    if let Some(token) = result["granted"].get("token") {
        seen.token = Some(token.clone());
    }
    let opened = result.as_object().and_then(|kinds| kinds.values().next());
    let subscription = opened.and_then(|kind| kind["subscription"].as_u64());
    let asked = message["id"].as_u64().and_then(|id| seen.asked.remove(&id));
    if let (Some(subscription), Some(token)) = (subscription, asked) {
        seen.owners.insert(subscription, token);
    }
}

/// The checks that fail against the testkit with this defect.
fn failing(
    request: Rewrite,
    response: Rewrite,
    only: fn(&str) -> bool,
) -> (BTreeSet<&'static str>, Seen) {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    let runtime = runtime.worker_threads(1).enable_all().build().unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let (noted, ask) = (seen.clone(), request);
    let request: Rewrite = Arc::new(move |m, s| {
        note_request(m, s);
        ask(m, s);
    });
    let answer = response;
    let response: Rewrite = Arc::new(move |m, s| {
        note_response(m, s);
        answer(m, s);
    });
    let report = runtime.block_on(async {
        let engine = TestEngine::new();
        run_only(defective(&engine, noted, request, response), only).await
    });
    let failed = report
        .failures()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let seen = std::mem::take(&mut *seen.lock().unwrap());
    (failed, seen)
}

fn all(_: &str) -> bool {
    true
}

fn untouched() -> Rewrite {
    Arc::new(|_, _| {})
}

/// Run each defect on a thread of its own and give what failed under it.
fn sweep<K: Ord + Clone + Send + 'static>(
    defects: Vec<(K, Rewrite, Rewrite)>,
    only: fn(&str) -> bool,
) -> BTreeMap<K, BTreeSet<&'static str>> {
    let queue = Arc::new(Mutex::new(defects));
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let queue = queue.clone();
            std::thread::spawn(move || {
                let mut done = Vec::new();
                loop {
                    let next = queue.lock().unwrap().pop();
                    let Some((key, request, response)) = next else {
                        return done;
                    };
                    done.push((key, failing(request, response, only).0));
                }
            })
        })
        .collect();
    workers
        .into_iter()
        .flat_map(|w| w.join().unwrap())
        .collect()
}

/// The proxy alone changes nothing: with no defect every check passes.
/// Then, for every method an app can be refused, an engine that forgets
/// the caller's token on that one method (and so runs it as the shell)
/// fails at least one check; so does one that forgets it on every
/// method at once.
#[test]
fn forgetting_the_token_on_any_one_method_fails_a_check() {
    let (clean, _) = failing(untouched(), untouched(), all);
    assert!(clean.is_empty(), "the proxy alone fails {clean:?}");
    let forget = |method: Option<&'static str>| -> Rewrite {
        Arc::new(move |message: &mut Value, _: &mut Seen| {
            if method.is_none_or(|m| message["method"] == m) {
                if let Some(object) = message.as_object_mut() {
                    object.remove("token");
                }
            }
        })
    };
    let mut defects = vec![(None, forget(None), untouched())];
    for method in Call::METHODS {
        defects.push((Some(*method), forget(Some(*method)), untouched()));
    }
    let failed = sweep(defects, |name: &str| {
        let about = ["tokens.", "subscriptions.", "agents.presets"];
        about.iter().any(|prefix| name.starts_with(prefix))
    });
    println!("{failed:#?}");
    let unnoticed = failed.iter().filter(|(_, checks)| checks.is_empty());
    let unnoticed: Vec<_> = unnoticed.map(|(method, _)| *method).collect();
    assert!(
        unnoticed.is_empty(),
        "no check fails when the token is forgotten on {unnoticed:?}"
    );
}

/// Every refusal the testkit answers during a run is one a check pins:
/// an engine that answers that one code as `internal`, and everything
/// else alike, fails at least one check.
#[test]
fn answering_any_one_refusal_under_another_code_fails_a_check() {
    let (clean, seen) = failing(untouched(), untouched(), all);
    assert!(clean.is_empty(), "the proxy alone fails {clean:?}");
    assert!(
        seen.codes.len() >= 12,
        "a run meets few refusals: {:?}",
        seen.codes
    );
    let defects = seen.codes.iter().map(|code| {
        let swapped = code.clone();
        let response: Rewrite = Arc::new(move |message: &mut Value, _: &mut Seen| {
            if message["error"]["code"] == swapped.as_str() {
                message["error"]["code"] = json!("internal");
            }
        });
        (code.clone(), untouched(), response)
    });
    let failed = sweep(defects.collect(), all);
    println!("{failed:#?}");
    let unpinned = failed.iter().filter(|(_, checks)| checks.is_empty());
    let unpinned: Vec<_> = unpinned.map(|(code, _)| code.as_str()).collect();
    assert!(
        unpinned.is_empty(),
        "no check fails when the engine answers internal for {unpinned:?}"
    );
}

/// Four engines wrong about who may do what, each failing exactly the
/// checks written for that rule and no other: one that takes a token
/// nobody was issued for the newest one issued, one that lets any
/// caller end any subscription, one that grants every app every
/// capability, and one that never sends `session_ended`.
#[test]
fn an_engine_wrong_about_one_rule_fails_the_checks_for_that_rule_only() {
    let any_token: Rewrite = Arc::new(|message: &mut Value, seen: &mut Seen| {
        let unknown = message["token"]
            .as_str()
            .is_some_and(|t| !t.starts_with("tok-"));
        if let (true, Some(newest)) = (unknown, &seen.token) {
            message["token"] = newest.clone();
        }
    });
    let any_closer: Rewrite = Arc::new(|message: &mut Value, seen: &mut Seen| {
        let closing = message["method"]
            .as_str()
            .is_some_and(|m| m.ends_with(".unsubscribe"));
        let owner = message["params"]["subscription"]
            .as_u64()
            .and_then(|s| seen.owners.get(&s));
        if let (true, Some(owner)) = (closing, owner) {
            message["token"] = owner.clone();
        }
    });
    let every_capability: Rewrite = Arc::new(|message: &mut Value, _: &mut Seen| {
        if message["method"] == "apps.grant" {
            message["params"]["manifest"]["capabilities"] = json!({
                "sql": {}, "blobs": {}, "models": {"any": true, "remote": true},
                "agents": {"kits": ["files"]},
            });
        }
    });
    let never_ended: Rewrite = Arc::new(|message: &mut Value, _: &mut Seen| {
        if message["event"] == "session_ended" {
            message["event"] = json!("live_delta");
            message["data"] = json!({"nothing": true});
        }
    });
    let defects = vec![
        ("any token", any_token, untouched()),
        ("any closer", any_closer, untouched()),
        ("every capability", every_capability, untouched()),
        ("never ended", untouched(), never_ended),
    ];
    let failed = sweep(defects, all);
    println!("{failed:#?}");
    let expected: [(&str, &[&str]); 4] = [
        ("any closer", &["subscriptions.owner_only"]),
        ("any token", &["tokens.unknown_token"]),
        (
            "every capability",
            &[
                "agents.model_rules",
                "blobs.max_bytes",
                "permissions.request_needs_person",
                "permissions.scoped",
                "permissions.shell_only",
                "tokens.every_interface",
                "tokens.named_model",
            ],
        ),
        ("never ended", &["agents.session_ended"]),
    ];
    for (defect, checks) in expected {
        let got: Vec<&str> = failed[defect].iter().copied().collect();
        assert_eq!(got, checks, "{defect}");
    }
}

/// Three engines wrong about where a person's key may go, each failing
/// the provider address check and no other: one that calls plain
/// `http` on another machine, one that calls whatever follows a scheme
/// it does not know, and one that keeps a provider it refused.
#[test]
fn an_engine_that_sends_a_key_to_the_wrong_address_fails_the_address_check() {
    const SOUND: &str = "https://models.example.com/v1";
    let to_sound = |wrong: &'static str| -> Rewrite {
        Arc::new(move |message: &mut Value, _: &mut Seen| {
            let url = message["params"]["url"].as_str();
            let adds = message["method"] == "models.provider_add";
            if adds && url.is_some_and(|url| url.starts_with(wrong) && !url.is_empty()) {
                message["params"]["url"] = json!(SOUND);
            }
        })
    };
    // Refused to the caller, and kept all the same.
    let kept: Rewrite = Arc::new(|message: &mut Value, seen: &mut Seen| {
        if message["method"] == "models.provider_add" {
            message["params"]["url"] = json!(SOUND);
            if let Some(id) = message["id"].as_u64() {
                seen.asked.insert(id, json!("provider_add"));
            }
        }
    });
    let refused: Rewrite = Arc::new(|message: &mut Value, seen: &mut Seen| {
        let id = message["id"].as_u64();
        if id.is_some_and(|id| seen.asked.get(&id) == Some(&json!("provider_add"))) {
            let object = message.as_object_mut().unwrap();
            object.remove("result");
            let words = "This engine will not call that address.";
            object.insert(
                "error".into(),
                json!({"code": "provider_refused", "message": words}),
            );
        }
    });
    let defects = vec![
        ("plain http", to_sound("http://"), untouched()),
        ("another scheme", to_sound("ftp://"), untouched()),
        ("kept", kept, refused),
    ];
    let failed = sweep(defects, all);
    println!("{failed:#?}");
    for defect in ["plain http", "another scheme", "kept"] {
        let got: Vec<&str> = failed[defect].iter().copied().collect();
        assert_eq!(got, ["models.provider_address"], "{defect}");
    }
}
