// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Every field of a report is scrubbed: a fully filled report of each
//! component, with a secret or a personal value planted in every text field
//! and in nested `extra` values, comes out with none of them, and scrubbing
//! the written document again changes nothing.

use isonomic_reports::scrub;
use isonomic_reports::{Build, Component, Kind, Report, System};
use serde_json::{json, Value};

const HOME: &str = "/Users/omar";

/// Each planted value, as it is written, and the part of it that must not
/// come out.
const PLANTED: &[(&str, &str)] = &[
    ("password=hunter2-plain", "hunter2"),
    ("passwd: swordfish", "swordfish"),
    ("apiKey=AKIAPLAINEXAMPLE", "AKIAPLAINEXAMPLE"),
    ("x-api-key: plainkeyvalue", "plainkeyvalue"),
    ("Authorization: Basic b21hcjpodW50ZXIy", "b21hcjpodW50ZXIy"),
    (
        "Authorization: Bearer opaque.bearer.value",
        "opaque.bearer.value",
    ),
    ("sent Bearer abcdefghijklmnop", "abcdefghijklmnop"),
    ("Cookie: sid=cookievalue; theme=dark", "cookievalue"),
    ("Set-Cookie: session=setcookievalue", "setcookievalue"),
    ("client_secret=clientsecretvalue", "clientsecretvalue"),
    ("refresh_token: refreshvalue", "refreshvalue"),
    ("using tok-chat-1 now", "tok-chat-1"),
    ("approved ua-secret-1", "ua-secret-1"),
    (
        "jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJvbWFyIn0.c2lnbmF0dXJl",
        "eyJhbGci",
    ),
    (
        "digest 9f86d081884c7d659a2feaa0c55ad015",
        "9f86d081884c7d65",
    ),
    ("blob AbCdEfGhIjKlMnOpQrSt1uVw", "AbCdEfGhIjKlMnOpQrSt1uVw"),
    ("GET https://omar:pa55word@example.com/x", "pa55word"),
    (
        "GET https://example.com/cb?code=oauthcode&state=s",
        "oauthcode",
    ),
    (
        "redirect https://example.com/#access_token=fragvalue",
        "fragvalue",
    ),
    ("mail omar.q@example.org please", "omar.q@example.org"),
    ("opened /Users/omar/Documents/plan.txt", "/Users/omar"),
    ("opened /home/lena/notes.txt", "lena"),
    ("opened C:\\Users\\lena\\notes.txt", "lena"),
    ("hello Omar, from omar", "mar"),
    ("for did:iso:3f9c0a7e1b2d", "3f9c0a7e1b2d"),
    ("shown isonomic:7Q4K-M2XD-9PLV", "7Q4K"),
    ("typed \"Lisbon with my sister\"", "Lisbon"),
];

fn all_planted() -> String {
    PLANTED
        .iter()
        .map(|(text, _)| *text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn build() -> Build {
    Build {
        version: "0.9.0 password=buildpw".into(),
        build: "214".into(),
        arch: "x86_64".into(),
        sdk: "e49e3d5".into(),
        chat: "9b58161c0a7e1b2d4c5f8e6a7b9c0d1e2f3a3f9c".into(),
        engine: "token=enginepin".into(),
    }
}

fn system() -> System {
    System {
        os_version: format!("15.1 at {HOME}/sys"),
        profile: Some("standard token: profiletoken".into()),
        memory_gb: Some(16),
        capsule_format: Some(1),
    }
}

fn components() -> Vec<Component> {
    let text = all_planted();
    vec![
        Component::Window,
        Component::Engine,
        Component::App {
            id: format!("com.isonomic.chat {text}"),
            version: format!("0.1.0 {text}"),
        },
        Component::Service {
            name: format!("database {text}"),
            version: format!("18.4 {text}"),
            restarts: 6,
            last_exit: Some(format!("exit code 1 {text}")),
        },
        Component::ModelServer {
            model: format!("chat-small {text}"),
            runtime: format!("model-server {text}"),
            version: format!("b12387 {text}"),
            restarts: 5,
            last_exit: Some(format!("signal 9 {text}")),
        },
    ]
}

fn filled(component: Component) -> Report {
    let text = all_planted();
    let mut report = Report::new(Kind::Panic, component, text.replace('\n', " "));
    report.backtrace = text.lines().map(String::from).collect();
    report.log_tail = text.lines().map(String::from).collect();
    report.tab = Some(format!("com.isonomic.chat {text}"));
    report.uptime_secs = 42;
    let extra = json!({
        "context": text,
        "lines": text.lines().collect::<Vec<_>>(),
        "headers": { "Authorization": "plain-header-value", "X-Api-Key": "plain-api-value",
                     "Cookie": "plain-cookie-value", "Accept": "text/plain" },
        "request": { "url": "https://omar:urlpw@example.com/a?token=urlquery",
                     "nested": [{ "accessToken": "nested-access", "note": text }] },
        "user": { "email": "plain-email-value", "phone": "plain-phone-value",
                  "sessionId": "plain-session-value", "recovery_phrase": ["seedwordone"] },
        "env": { "ISONOMIC_TOKEN": "plain-env-token", "HOME": HOME, "PATH": "/usr/bin" },
        "error_chain": [text.clone(), format!("caused by: {text}")],
        "privateKey": { "der": "plain-private-der" },
        "count": 3,
    });
    if let Value::Object(map) = extra {
        report.extra = map;
    }
    report
}

fn write(report: &Report) -> Value {
    report
        .document(&build(), &system(), Some(HOME), 1_700_000_000)
        .to_value()
}

fn survivors(doc: &Value) -> Vec<&'static str> {
    let text = doc.to_string();
    let mut gone: Vec<&str> = PLANTED.iter().map(|(_, secret)| *secret).collect();
    gone.extend([
        "buildpw",
        "enginepin",
        "profiletoken",
        "plain-header-value",
        "plain-api-value",
        "plain-cookie-value",
        "urlpw",
        "urlquery",
        "nested-access",
        "plain-email-value",
        "plain-phone-value",
        "plain-session-value",
        "seedwordone",
        "plain-env-token",
        "plain-private-der",
        "omar",
        "Omar",
    ]);
    gone.into_iter().filter(|s| text.contains(s)).collect()
}

#[test]
fn no_planted_value_survives_in_any_field_of_any_component() {
    for component in components() {
        let doc = write(&filled(component));
        let left = survivors(&doc);
        assert!(left.is_empty(), "{left:?} in {doc:#}");
    }
}

#[test]
fn scrubbing_the_written_report_again_changes_nothing() {
    for component in components() {
        let doc = write(&filled(component));
        let mut again = doc.clone();
        scrub::value(&mut again, Some(HOME));
        let id = doc["id"].clone();
        again["id"] = id;
        again["product"]["pins"] = doc["product"]["pins"].clone();
        assert_eq!(again, doc);
    }
}

#[test]
fn what_is_not_secret_stays_readable() {
    let doc = write(&filled(Component::Window));
    assert_eq!(doc["format"], 1);
    assert_eq!(doc["kind"], "panic");
    assert_eq!(doc["when"]["uptime_secs"], 42);
    assert_eq!(doc["count"], 3);
    assert_eq!(doc["headers"]["Accept"], "text/plain");
    assert_eq!(doc["env"]["PATH"], "/usr/bin");
    assert_eq!(doc["env"]["HOME"], "~");
    assert_eq!(doc["product"]["pins"]["sdk"], "e49e3d5");
    let chat = "9b58161c0a7e1b2d4c5f8e6a7b9c0d1e2f3a3f9c";
    assert_eq!(doc["product"]["pins"]["chat"], chat);
    assert_eq!(doc["system"]["memory_gb"], 16);
    let tab = doc["tab"].as_str().unwrap();
    assert!(tab.starts_with("com.isonomic.chat "), "{tab}");
    let tail = doc["log_tail"].to_string();
    assert!(tail.contains("opened ~/Documents/plan.txt"), "{tail}");
    assert!(tail.contains("Cookie: [key removed]"), "{tail}");
    assert!(tail.contains("[email removed]"), "{tail}");
    assert!(
        tail.contains("https://[key removed]@example.com/x"),
        "{tail}"
    );
    assert!(
        tail.contains("?code=[text removed]&state=[text removed]"),
        "{tail}"
    );
    assert!(
        tail.contains("hello [name removed], from [name removed]"),
        "{tail}"
    );
}

#[test]
fn the_reports_own_id_and_format_win_over_extra() {
    let mut report = filled(Component::Window);
    report.extra.insert("id".into(), json!("not-the-id"));
    report.extra.insert("format".into(), json!(9));
    let doc = write(&report);
    assert_eq!(doc["id"], report.id.clone().unwrap().as_str());
    assert_eq!(doc["format"], 1);
}

#[test]
fn a_long_message_of_any_script_is_cut_and_scrubbed() {
    let text = "café — 日本語 password=été1 at /Users/omar/x … ".repeat(40);
    let mut report = Report::new(Kind::AppError, Component::Window, text);
    report.log_tail = vec!["ünï — 日本".into(); 3];
    let doc = write(&report);
    let message = doc["message"].as_str().unwrap();
    assert!(message.ends_with('…'), "{message}");
    assert!(
        message.chars().count() <= scrub::MESSAGE_LIMIT + 1,
        "{message}"
    );
    assert!(
        !message.contains("été1") && !message.contains("omar"),
        "{message}"
    );
    assert_eq!(doc["log_tail"][0], "ünï — 日本");
}

#[test]
fn a_pem_block_over_several_log_lines_goes_whole() {
    let mut report = Report::new(Kind::Panic, Component::Window, "x");
    report.log_tail = [
        "before",
        "-----BEGIN EC PRIVATE KEY-----",
        "b3BlbnNzaC1rZXktdjEAAAAABG5vbmU",
        "AAAA",
        "-----END EC PRIVATE KEY-----",
        "after",
    ]
    .map(String::from)
    .to_vec();
    let doc = write(&report);
    let want = json!([
        "before",
        "[key removed]",
        "[key removed]",
        "[key removed]",
        "[key removed]",
        "after"
    ]);
    assert_eq!(doc["log_tail"], want);
}

#[test]
fn numbers_under_a_secrets_name_become_the_marker() {
    let mut report = Report::new(Kind::Panic, Component::Window, "x");
    report.extra.insert("pin".into(), json!(1234));
    report.extra.insert(
        "card".into(),
        json!({ "cvv": 123, "card_number": 4111111111111111u64 }),
    );
    report.extra.insert("count".into(), json!(3));
    let doc = write(&report);
    assert_eq!(doc["pin"], "[key removed]");
    assert_eq!(doc["card"]["cvv"], "[key removed]");
    assert_eq!(doc["card"]["card_number"], "[key removed]");
    assert_eq!(doc["count"], 3);
}

#[test]
fn a_model_servers_model_stays_readable() {
    let worker = Component::ModelServer {
        model: "Model2.5-7B-Instruct-Q4_K_M.gguf".into(),
        runtime: "model-server".into(),
        version: "b12387".into(),
        restarts: 1,
        last_exit: None,
    };
    let doc = write(&Report::new(Kind::ModelServerFailed, worker, "stopped"));
    assert_eq!(doc["model"]["id"], "Model2.5-7B-Instruct-Q4_K_M.gguf");
}
