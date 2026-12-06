// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which models an app sees and uses, against the rule written out: for
//! every shape of the `models` capability, every state of the user's
//! remote switch and default models, and every model (installed or
//! not, remote, refused by the memory gate, failing, of either kind,
//! missing, or named nearly right), each of `list`, `info`, `stream`
//! and `embed` answers what the rule says. And an app is never told
//! the name of a model its manifest does not name.

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::manifest::ModelAccess;
use isonomic_proto::models::{Message, StreamRequest};
use isonomic_proto::{Capabilities, ErrorCode, Manifest, ModelInfo, WireError};
use isonomic_testkit::TestEngine;

/// The engine's models: id, kinds, remote, and what is wrong with it.
const MODELS: [(&str, &[&str], bool, Option<ErrorCode>); 8] = [
    ("chat-small", &["chat"], false, None),
    ("embed-small", &["embeddings"], false, None),
    ("chat-remote", &["chat"], true, None),
    ("embed-remote", &["embeddings"], true, None),
    (
        "chat-far",
        &["chat"],
        false,
        Some(ErrorCode::ModelUnavailable),
    ),
    (
        "chat-full",
        &["chat"],
        false,
        Some(ErrorCode::InsufficientMemory),
    ),
    (
        "chat-down",
        &["chat", "embeddings"],
        false,
        Some(ErrorCode::Internal),
    ),
    ("both", &["chat", "embeddings"], false, None),
];
/// Names that are no model: missing, and three nearly `chat-small`.
const NO_MODEL: [&str; 5] = ["ghost", " chat-small", "chat-small ", "Chat-Small", ""];

fn engine(remote_enabled: bool, default_chat: Option<&str>) -> TestEngine {
    let engine = TestEngine::new();
    let models = engine.models();
    for (id, kinds, remote, wrong) in MODELS {
        models.add(ModelInfo {
            id: id.into(),
            name: id.to_uppercase(),
            context_length: None,
            capabilities: kinds.iter().map(|k| k.to_string()).collect(),
            remote,
            recommended: false,
        });
        match wrong {
            Some(ErrorCode::ModelUnavailable) => models.uninstall(id),
            Some(ErrorCode::InsufficientMemory) => models.refuse(id, 2, 1, "too large"),
            Some(code) => models.fail(id, WireError::new(code, "worker crashed")),
            None => {}
        }
    }
    models.set_remote_enabled(remote_enabled);
    models.set_default_chat(default_chat);
    engine
}

fn accesses() -> Vec<Option<ModelAccess>> {
    let ids = |ids: &[&str], remote| {
        Some(ModelAccess {
            any: false,
            ids: ids.iter().map(|id| id.to_string()).collect(),
            remote,
        })
    };
    let any = |remote| {
        Some(ModelAccess {
            any: true,
            ids: vec!["ghost".into()],
            remote,
        })
    };
    vec![
        None,
        any(false),
        any(true),
        ids(&[], true),
        ids(&["chat-small"], false),
        ids(&["chat-remote", "embed-remote"], false),
        ids(&["chat-remote", "embed-remote", "embed-small"], true),
        ids(
            &["ghost", "chat-far", "chat-full", "chat-down", "both"],
            false,
        ),
        ids(&[" chat-small", "Chat-Small", "chat-small ", ""], true),
    ]
}

/// The rule. `named` is what the call names; `kind` what it needs of
/// the model (`None` for `models.info`, which needs nothing of it).
fn rule(
    access: &Option<ModelAccess>,
    remote_enabled: bool,
    default: Option<&str>,
    named: Option<&str>,
    kind: Option<&str>,
) -> Result<(), ErrorCode> {
    let access = access.as_ref().ok_or(ErrorCode::CapabilityDenied)?;
    // A name outside the manifest is refused whether or not it is a
    // model, and so is the user's default, which the app did not name.
    let id = named.or(default).ok_or(ErrorCode::UnknownModel)?;
    if !access.names(id) {
        return Err(ErrorCode::CapabilityDenied);
    }
    let found = MODELS.iter().find(|model| model.0 == id);
    let (_, kinds, remote, wrong) = found.ok_or(ErrorCode::UnknownModel)?;
    if !access.permits(id, *remote) {
        return Err(ErrorCode::CapabilityDenied);
    }
    let Some(kind) = kind else { return Ok(()) };
    if !kinds.contains(&kind) {
        return Err(ErrorCode::Unsupported);
    }
    if *remote && !remote_enabled {
        return Err(ErrorCode::RemoteDisabled);
    }
    wrong.map_or(Ok(()), Err)
}

/// The outcome's code, and that a refusal names no model outside the
/// manifest other than the one the caller named itself.
fn outcome<T>(
    result: Result<T, ClientError>,
    access: &Option<ModelAccess>,
    named: Option<&str>,
) -> Result<(), ErrorCode> {
    let error = match result {
        Ok(_) => return Ok(()),
        Err(ClientError::Engine(error)) => error,
        Err(other) => panic!("not an engine error: {other:?}"),
    };
    // What the caller named itself, however spelled, it may be told back.
    let own = named.unwrap_or_default().trim();
    let may_name = |id: &str| access.as_ref().is_some_and(|a| a.names(id)) || id == own;
    for (id, ..) in MODELS.iter().filter(|model| !may_name(model.0)) {
        let told = error
            .message
            .split(|c: char| !(c.is_alphanumeric() || c == '-'));
        assert!(
            !told.into_iter().any(|word| word == *id),
            "{access:?} asking for {named:?} is told of {id}: {}",
            error.message
        );
    }
    Err(error.code)
}

async fn check(
    app: &AppClient,
    access: &Option<ModelAccess>,
    remote_enabled: bool,
    default: Option<&str>,
) {
    let models = app.models();
    let rule = |named, kind, default| rule(access, remote_enabled, default, named, kind);
    let context = format!("{access:?} remote {remote_enabled} default {default:?}");
    // The list is exactly what the manifest permits, wherever it runs.
    let listed = models.list().await.map(|list| {
        let mut ids: Vec<String> = list.into_iter().map(|m| m.id).collect();
        ids.sort();
        ids
    });
    let permitted = |a: &ModelAccess| {
        let all = MODELS.iter().filter(|m| a.permits(m.0, m.2));
        let mut ids: Vec<String> = all.map(|m| m.0.to_string()).collect();
        ids.sort();
        ids
    };
    match access {
        None => assert_eq!(
            outcome(listed, access, None),
            Err(ErrorCode::CapabilityDenied)
        ),
        Some(access) => assert_eq!(listed.unwrap(), permitted(access), "{context}"),
    }
    let names = MODELS.iter().map(|m| Some(m.0)).chain(NO_MODEL.map(Some));
    for named in names.chain([None]) {
        let request = StreamRequest {
            model: named.map(str::to_string),
            messages: vec![Message::user("hello")],
            ..Default::default()
        };
        let stream = outcome(models.stream(request).await, access, named);
        assert_eq!(
            stream,
            rule(named, Some("chat"), default),
            "{context}: stream {named:?}"
        );
        let embed = outcome(models.embed(named, vec!["a".into()]).await, access, named);
        let expected = rule(named, Some("embeddings"), Some("embed-small"));
        assert_eq!(embed, expected, "{context}: embed {named:?}");
        if let Some(name) = named {
            let info = outcome(models.info(name).await, access, named);
            assert_eq!(info, rule(named, None, None), "{context}: info {name:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_model_call_follows_the_manifest_the_switch_and_the_models_state() {
    for remote_enabled in [false, true] {
        for default in [Some("chat-small"), Some("chat-remote"), Some("ghost"), None] {
            let engine = engine(remote_enabled, default);
            let shell = engine.client();
            for (n, access) in accesses().into_iter().enumerate() {
                let manifest = Manifest {
                    id: format!("com.isonomic.access-{n}"),
                    name: "Access".into(),
                    version: "0.1.0".into(),
                    icon: "sparkle".into(),
                    capabilities: Capabilities {
                        models: access.clone(),
                        ..Default::default()
                    },
                    schemas: vec![],
                };
                let app = shell.scoped(engine.grant(&manifest));
                check(&app, &access, remote_enabled, default).await;
            }
        }
    }
}
