// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `models.providers`, `provider_add` and `provider_remove` in the
//! in-memory engine. Nothing is called and the key is dropped at once: a
//! provider added here is `ready` with one remote chat model,
//! `<provider id>/chat-remote`, which streams like any fake model.
//! Connecting one turns remote models on, as on the engine.

use isonomic_proto::providers::{AddProvider, ModelProvider, ProviderFormat, ProviderState};
use isonomic_proto::{Call, ErrorCode, ModelInfo, Reply, WireError};

use crate::State;

fn refused(message: &str) -> WireError {
    WireError::new(ErrorCode::ProviderRefused, message)
}

/// Lowercase letters, digits and dashes, from the catalogue key or the
/// name; never empty, never with a slash.
pub(crate) fn slug(text: &str) -> String {
    let mut slug = String::new();
    for c in text.trim().chars().take(48) {
        match c {
            c if c.is_ascii_alphanumeric() => slug.push(c.to_ascii_lowercase()),
            _ if !slug.ends_with('-') && !slug.is_empty() => slug.push('-'),
            _ => {}
        }
    }
    let slug = slug.trim_end_matches('-');
    match slug.is_empty() {
        true => "provider".to_string(),
        false => slug.to_string(),
    }
}

/// The engine's rule, near enough for a test: `https`, or `http` to this
/// computer alone; no sign-in in the address, no query.
fn address_allowed(url: &str) -> bool {
    let rest = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => rest,
        (None, Some(rest)) => {
            let host = rest.split(['/', ':']).next().unwrap_or_default();
            if !matches!(host, "localhost" | "127.0.0.1") && !rest.starts_with("[::1]") {
                return false;
            }
            rest
        }
        _ => return false,
    };
    !rest.is_empty() && !rest.starts_with('/') && !rest.contains(['@', '?', '#'])
}

fn add(state: &State, request: AddProvider) -> Result<Reply, WireError> {
    if request.name.trim().is_empty() {
        let message = "a provider needs a name";
        return Err(WireError::new(ErrorCode::BadRequest, message));
    }
    if request.format == ProviderFormat::Unrecognized {
        return Err(refused("This engine does not know that provider format."));
    }
    if !address_allowed(request.url.trim()) {
        let message = "A provider's address must be a web address that starts with https://.";
        return Err(refused(message));
    }
    if request.secret.reveal().trim().is_empty() {
        return Err(refused("A provider needs a key."));
    }
    let mut models = state.models.lock().unwrap();
    let base = slug(request.key.as_deref().unwrap_or(&request.name));
    let mut id = base.clone();
    let mut n = 1;
    while models.providers.iter().any(|p| p.id == id) {
        n += 1;
        id = format!("{base}-{n}");
    }
    let provider = ModelProvider {
        id: id.clone(),
        name: request.name,
        key: request.key,
        format: request.format,
        url: request.url,
        state: ProviderState::Ready,
        error: None,
        models: 1,
    };
    models.providers.push(provider.clone());
    models.add_remote(ModelInfo {
        id: format!("{id}/chat-remote"),
        name: "Chat Remote".into(),
        context_length: Some(8192),
        capabilities: vec!["chat".into()],
        remote: true,
        recommended: false,
    });
    Ok(Reply::Provider(provider))
}

fn remove(state: &State, id: &str) -> Result<Reply, WireError> {
    let mut models = state.models.lock().unwrap();
    let before = models.providers.len();
    models.providers.retain(|p| p.id != id);
    if models.providers.len() == before {
        let message = format!("no provider {id}");
        return Err(WireError::new(ErrorCode::ProviderNotFound, message));
    }
    let prefix = format!("{id}/");
    models.models.retain(|m| !m.info.id.starts_with(&prefix));
    Ok(Reply::Done {})
}

/// Answer one provider call. The token check has already kept apps out.
pub(crate) fn answer(state: &State, call: Call) -> Result<Reply, WireError> {
    match call {
        Call::ModelsProviders(_) => {
            let models = state.models.lock().unwrap();
            Ok(Reply::Providers(models.providers.clone()))
        }
        Call::ModelsProviderAdd(request) => add(state, request),
        Call::ModelsProviderRemove(request) => remove(state, &request.id),
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("the testkit has no method {}", other.method()),
        )),
    }
}
