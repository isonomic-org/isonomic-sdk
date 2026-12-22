// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote model providers the person connects with their own key: part of
//! the `models` interface, shell only.
//!
//! A provider is a model service reached at a URL, speaking one of two
//! wire formats, and paid for by the person's own account there. The
//! engine keeps the key in the computer's key store, never in a file, a
//! log, a reply or an event, and never hands it to an app. A connected
//! provider's models are listed by `models.list` with `remote: true`, under
//! ids of the form `<provider id>/<the provider's own model id>`.
//!
//! Connecting a provider is the person's opt-in to remote models. An app
//! still needs `remote: true` in its `models` capability to see or use one.

use serde::{Deserialize, Serialize};

use crate::connections::ConnectionSecret;

/// The wire format a provider speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ProviderFormat {
    /// Chat completions: `POST <url>/chat/completions` and
    /// `GET <url>/models`, with the key as a bearer token.
    Chat,
    /// Messages: `POST <url>/messages` and `GET <url>/models`, with the key
    /// in the format's own key header.
    Messages,
    /// A format from a newer engine.
    #[serde(other)]
    Unrecognized,
}

/// Where a provider stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ProviderState {
    /// Its models are listed and can be used.
    Ready,
    /// The engine could not list its models when it last tried (at start,
    /// say, with no network); `error` says why. Its models as last listed
    /// stay available.
    Failed,
    /// A state from a newer engine.
    #[serde(other)]
    Unrecognized,
}

/// One provider the person connected. It never carries the person's key:
/// `key` here is the window's catalogue key, as in `connections`, and the
/// person's key only ever travels as `AddProvider::secret`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelProvider {
    /// Minted by the engine; stable for the provider's life. It is the
    /// first part of each of its models' ids.
    pub id: String,
    /// Shown to the person.
    pub name: String,
    /// The window's own catalogue key for it (picks the logo), if it came
    /// from the catalogue. The engine keeps it as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub format: ProviderFormat,
    /// The base URL the engine calls.
    pub url: String,
    pub state: ProviderState,
    /// With `failed`: plain words about what went wrong, to show as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// How many models it offers.
    #[serde(default)]
    pub models: u32,
}

/// Params of `models.providers`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListProviders {}

/// Params of `models.provider_add`.
///
/// The secret's `Debug` is redacted; never log the call as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddProvider {
    /// Shown to the person.
    pub name: String,
    /// The window's catalogue key, if it came from the catalogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub format: ProviderFormat,
    /// The provider's base URL, `https` only (plain `http` is accepted for
    /// this computer's own loopback address).
    pub url: String,
    /// The person's key at the provider.
    pub secret: ConnectionSecret,
}

/// Params of `models.provider_remove`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveProvider {
    pub id: String,
}

/// Params of `models.provider_test`: list a connected provider's models
/// again with the key the engine keeps for it. The answer is the provider
/// with the `state`, `error` and `models` the try left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestProvider {
    pub id: String,
}

/// Params of `models.provider_edit`: change a provider in place. A field
/// left out stays as it is; `id`, `key` and `format` never change.
///
/// The secret's `Debug` is redacted; never log the call as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditProvider {
    pub id: String,
    /// Shown to the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The provider's base URL, under `AddProvider::url`'s rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The person's new key at the provider: it replaces the kept one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<ConnectionSecret>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "test-key-0001";

    #[test]
    fn debug_never_prints_the_key() {
        let add = AddProvider {
            name: "Example".into(),
            key: None,
            format: ProviderFormat::Chat,
            url: "https://models.example.com/v1".into(),
            secret: ConnectionSecret::new(KEY),
        };
        let text = format!("{add:?}");
        assert!(!text.contains(KEY), "{text}");
        assert!(text.contains("[secret]"), "{text}");
    }

    #[test]
    fn an_edit_never_prints_or_quotes_the_key() {
        let edit = EditProvider {
            id: "example".into(),
            name: None,
            url: None,
            secret: Some(ConnectionSecret::new(KEY)),
        };
        let text = format!("{edit:?}");
        assert!(!text.contains(KEY), "{text}");
        let json = format!(r#"{{"id":"example","secret":["{KEY}"]}}"#);
        let error = serde_json::from_str::<EditProvider>(&json).unwrap_err();
        assert!(!error.to_string().contains(KEY), "{error}");
        // Only the id travels when nothing changes.
        let bare: EditProvider = serde_json::from_str(r#"{"id":"example"}"#).unwrap();
        assert_eq!(serde_json::to_string(&bare).unwrap(), r#"{"id":"example"}"#);
    }

    #[test]
    fn a_malformed_key_is_never_quoted() {
        let json = format!(
            r#"{{"name":"x","format":"chat","url":"https://u.example","secret":["{KEY}"]}}"#
        );
        let error = serde_json::from_str::<AddProvider>(&json).unwrap_err();
        assert!(!error.to_string().contains(KEY), "{error}");
    }

    #[test]
    fn a_newer_format_and_state_still_decode() {
        let format: ProviderFormat = serde_json::from_str(r#""responses""#).unwrap();
        assert_eq!(format, ProviderFormat::Unrecognized);
        let state: ProviderState = serde_json::from_str(r#""paused""#).unwrap();
        assert_eq!(state, ProviderState::Unrecognized);
    }
}
