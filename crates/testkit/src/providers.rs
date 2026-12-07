// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `models.providers`, `provider_add` and `provider_remove` in the
//! in-memory engine. Nothing is called and the key is dropped at once: a
//! provider added here is `ready` with one remote chat model,
//! `<provider id>/chat-remote`, which streams like any fake model.
//! Connecting one turns remote models on, as on the engine.

use std::net::{Ipv4Addr, Ipv6Addr};

use isonomic_proto::providers::{AddProvider, ModelProvider, ProviderFormat, ProviderState};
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
    // A space, a line break or any other character nobody sees reads as
    // one address to the person and as another (or as a second header
    // line) to whatever sends the request.
    if rest.chars().any(unreadable) {
        return false;
    }
    let authority = rest.split('/').next().unwrap_or_default();
    host(authority).is_some_and(|host| secure || is_loopback(&host))
}

/// White space, a control character or one that changes the direction
/// or joining of the text around it: never part of an address.
fn unreadable(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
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
    let base = base_id(request.key.as_deref(), &request.name);
    // An id is minted once: a provider removed and one connected later
    // under the same name are two providers, and a session or a manifest
    // that names a model of the first must not reach the second.
    let mut n = models.provider_counts.get(&base).copied().unwrap_or(0);
    let id = loop {
        n += 1;
        let id = match n {
            1 => base.clone(),
            n => format!("{base}-{n}"),
        };
        if models.provider_ids.insert(id.clone()) {
            break id;
        }
    };
    models.provider_counts.insert(base, n);
    let provider = ModelProvider {
        id: id.clone(),
        name: request.name,
        key: request.key,
        format: request.format,
        url: request.url.trim().to_string(),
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
        // Never the id as sent: what a person pasted into the wrong
        // field can be their key.
        let message = "no such provider is connected";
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
