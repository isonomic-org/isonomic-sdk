// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `models.providers`, `provider_add`, `provider_remove`, `provider_test`
//! and `provider_edit` in the in-memory engine. Nothing is called, and the
//! key is kept only for a test to read back: a provider added here is
//! `ready` with one remote chat model, `<provider id>/chat-remote`, which
//! streams like any fake model. Connecting one turns remote models on,
//! unless the switch was set before. A test makes a provider unreachable
//! with `FakeModels::fail_provider`.

use std::net::{Ipv4Addr, Ipv6Addr};

use isonomic_proto::providers::{
    AddProvider, EditProvider, ModelProvider, ProviderFormat, ProviderState,
};
use isonomic_proto::{Call, ErrorCode, ModelInfo, Reply, WireError};

use crate::State;

fn refused(message: &str) -> WireError {
    WireError::new(ErrorCode::ProviderRefused, message)
}

/// Lowercase letters, digits and dashes; `None` when the text has none.
fn slug(text: &str) -> Option<String> {
    let mut slug = String::new();
    for c in text.trim().chars().take(48) {
        match c {
            c if c.is_ascii_alphanumeric() => slug.push(c.to_ascii_lowercase()),
            _ if !slug.ends_with('-') && !slug.is_empty() => slug.push('-'),
            _ => {}
        }
    }
    let slug = slug.trim_end_matches('-');
    (!slug.is_empty()).then(|| slug.to_string())
}

/// A provider's id before it is made unique: from the catalogue key, or
/// from the name when the key is missing or empty; never empty, never
/// with a slash.
fn base_id(key: Option<&str>, name: &str) -> String {
    key.and_then(slug)
        .or_else(|| slug(name))
        .unwrap_or_else(|| "provider".to_string())
}

/// The host of an address's authority (`host`, `host:port`, `[v6]` or
/// `[v6]:port`): a name or IPv4 address as written, an IPv6 address
/// parsed. `None` when it is not one of those forms.
enum Host<'a> {
    Name(&'a str),
    V6(Ipv6Addr),
}

fn port_ok(port: &str) -> bool {
    port.parse::<u16>().is_ok() && port.bytes().all(|b| b.is_ascii_digit())
}

fn host(authority: &str) -> Option<Host<'_>> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (address, after) = rest.split_once(']')?;
        let port = after.is_empty() || after.strip_prefix(':').is_some_and(port_ok);
        return port.then(|| address.parse().ok().map(Host::V6))?;
    }
    let (name, port) = match authority.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (authority, None),
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_');
    let ok = !name.is_empty() && name.chars().all(plain) && port.is_none_or(port_ok);
    ok.then_some(Host::Name(name))
}

/// Whether a host is this computer: `localhost`, `127.0.0.0/8` or `::1`.
fn is_loopback(host: &Host<'_>) -> bool {
    match host {
        Host::V6(address) => address.is_loopback(),
        Host::Name(name) => match name.parse::<Ipv4Addr>() {
            Ok(address) => address.is_loopback(),
            Err(_) => name.eq_ignore_ascii_case("localhost"),
        },
    }
}

/// The engine's rule, near enough for a test: `https`, or `http` to this
/// computer alone; no sign-in in the address, no query.
fn address_allowed(url: &str) -> bool {
    let (rest, secure) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => (rest, true),
        (None, Some(rest)) => (rest, false),
        _ => return false,
    };
    if rest.contains(['@', '?', '#']) {
        return false;
    }
    let authority = rest.split('/').next().unwrap_or_default();
    host(authority).is_some_and(|host| secure || is_loopback(&host))
}

/// The rules a provider's name, address and key each keep, for the ones
/// a call carries. A refusal names the field and the rule, never a value.
fn check(name: Option<&str>, url: Option<&str>, secret: Option<&str>) -> Result<(), WireError> {
    if name.is_some_and(|name| name.trim().is_empty()) {
        let message = "a provider needs a name";
        return Err(WireError::new(ErrorCode::BadRequest, message));
    }
    if url.is_some_and(|url| !address_allowed(url.trim())) {
        let message = "A provider's address must be a web address that starts with https://.";
        return Err(refused(message));
    }
    if secret.is_some_and(|secret| secret.trim().is_empty()) {
        return Err(refused("A provider needs a key."));
    }
    Ok(())
}

fn not_found(id: &str) -> WireError {
    WireError::new(ErrorCode::ProviderNotFound, format!("no provider {id}"))
}

/// `models.provider_test`: the provider as the try left it.
fn test(state: &State, id: &str) -> Result<Reply, WireError> {
    let mut models = state.models.lock().unwrap();
    let found = models.providers.iter_mut().find(|p| p.id == id);
    let provider = found.ok_or_else(|| not_found(id))?;
    let fault = state.remote.lock().unwrap().faults.get(id).cloned();
    provider.state = match fault {
        Some(_) => ProviderState::Failed,
        None => ProviderState::Ready,
    };
    provider.error = fault;
    Ok(Reply::Provider(provider.clone()))
}

/// `models.provider_edit`: all of it or none. A new address or key is
/// tried first, as `provider_add` tries one.
fn edit(state: &State, request: EditProvider) -> Result<Reply, WireError> {
    let mut models = state.models.lock().unwrap();
    let found = models.providers.iter_mut().find(|p| p.id == request.id);
    let provider = found.ok_or_else(|| not_found(&request.id))?;
    let secret = request.secret.as_ref().map(|s| s.reveal());
    check(request.name.as_deref(), request.url.as_deref(), secret)?;
    let mut remote = state.remote.lock().unwrap();
    if request.url.is_some() || secret.is_some() {
        if let Some(words) = remote.faults.get(&request.id) {
            return Err(refused(words));
        }
        (provider.state, provider.error) = (ProviderState::Ready, None);
    }
    if let Some(name) = request.name {
        provider.name = name;
    }
    if let Some(url) = request.url {
        provider.url = url;
    }
    if let Some(secret) = secret {
        remote.keys.insert(request.id, secret.to_string());
    }
    Ok(Reply::Provider(provider.clone()))
}

fn add(state: &State, request: AddProvider) -> Result<Reply, WireError> {
    let secret = request.secret.reveal();
    check(Some(&request.name), None, None)?;
    if request.format == ProviderFormat::Unrecognized {
        return Err(refused("This engine does not know that provider format."));
    }
    check(None, Some(&request.url), Some(secret))?;
    let mut models = state.models.lock().unwrap();
    let base = base_id(request.key.as_deref(), &request.name);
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
    let mut remote = state.remote.lock().unwrap();
    remote.keys.insert(id.clone(), secret.to_string());
    drop(remote);
    let turned = models.add_remote(ModelInfo {
        id: format!("{id}/chat-remote"),
        name: "Chat Remote".into(),
        context_length: Some(8192),
        capabilities: vec!["chat".into()],
        remote: true,
        recommended: false,
    });
    drop(models);
    if turned {
        let _ = state.remote_changes.send(true);
    }
    Ok(Reply::Provider(provider))
}

fn remove(state: &State, id: &str) -> Result<Reply, WireError> {
    let mut models = state.models.lock().unwrap();
    let before = models.providers.len();
    models.providers.retain(|p| p.id != id);
    if models.providers.len() == before {
        return Err(not_found(id));
    }
    let mut remote = state.remote.lock().unwrap();
    remote.keys.remove(id);
    remote.faults.remove(id);
    drop(remote);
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
        Call::ModelsProviderTest(request) => test(state, &request.id),
        Call::ModelsProviderEdit(request) => edit(state, request),
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("the testkit has no method {}", other.method()),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_goes_anywhere_with_a_real_host() {
        for url in [
            "https://models.example.com/v1",
            "https://models.example.com:8443/v1",
            "https://[2001:db8::1]/v1",
            "https://localhost",
        ] {
            assert!(address_allowed(url), "{url}");
        }
        for url in [
            "https://",
            "https:///v1",
            "https://:443/v1",
            "https://models.example.com:port/v1",
            "https://models.example.com:99999/v1",
            "https://[::1/v1",
            "https://[not-an-address]/v1",
            "https://someone@models.example.com/v1",
            "https://models.example.com/v1?to=elsewhere",
            "https://models.example.com/v1#part",
            "ftp://models.example.com/v1",
            "models.example.com/v1",
        ] {
            assert!(!address_allowed(url), "{url}");
        }
    }

    #[test]
    fn plain_http_is_for_this_computer_alone() {
        for url in [
            "http://localhost",
            "http://localhost/v1",
            "http://LOCALHOST:8080/v1",
            "http://127.0.0.1/v1",
            "http://127.0.0.1:8080/v1",
            "http://127.8.9.10:8080",
            "http://[::1]",
            "http://[::1]/v1",
            "http://[::1]:8080/v1",
            "http://[0:0:0:0:0:0:0:1]:8080/v1",
        ] {
            assert!(address_allowed(url), "{url}");
        }
        for url in [
            "http://models.example.com/v1",
            "http://[::1].example.com/v1",
            "http://[::1]example.com/v1",
            "http://[::1]:8080.example.com/v1",
            "http://[::2]/v1",
            "http://[2001:db8::1]:8080/v1",
            "http://localhost.example.com/v1",
            "http://localhost.:8080/v1",
            "http://127.0.0.1.example.com/v1",
            "http://128.0.0.1/v1",
            "http://0.0.0.0:8080/v1",
            "http://localhost:/v1",
            "http://::1/v1",
        ] {
            assert!(!address_allowed(url), "{url}");
        }
    }

    #[test]
    fn an_id_comes_from_the_key_then_the_name() {
        assert_eq!(base_id(Some("example"), "Example Models"), "example");
        assert_eq!(base_id(None, " Example  Models! "), "example-models");
        assert_eq!(base_id(Some(""), "Example Models"), "example-models");
        assert_eq!(base_id(Some(" / "), "Example Models"), "example-models");
        assert_eq!(base_id(Some("a/b"), "Example Models"), "a-b");
        assert_eq!(base_id(Some(""), "//"), "provider");
    }
}
