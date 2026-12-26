// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `settings` interface: values the window and each app keep through
//! the engine, by key.
//!
//! Each scope is a set of keys, each holding one JSON value. The window's
//! own scope is the shell's when it names no app; each app has a scope of
//! its own. An app reaches only its own scope and needs no capability for
//! it. The shell reaches its own and any app's, so Settings can show and
//! reset what an app keeps. The engine keeps every scope with the person's
//! other data, so a backup or a restore carries them.
//!
//! `settings.subscribe` answers the scope as it is, then a
//! `setting_changed` event for every later change to it, whoever made it.

use serde::{Deserialize, Serialize};

use crate::agents::AppId;
use crate::{ErrorCode, Json, WireError};

/// The longest key, in bytes.
pub const MAX_KEY_BYTES: usize = 128;

/// The largest value, as compact JSON, in bytes.
pub const MAX_VALUE_BYTES: usize = 64 * 1024;

/// The most keys one scope holds.
pub const MAX_KEYS: usize = 512;

/// Keys under this prefix are kept in a workspace and follow it. Reserved
/// until workspaces are on the wire: [`check_key`] refuses them.
pub const WORKSPACE_PREFIX: &str = "workspace.";

/// Keys under this prefix are this computer's own: an engine never syncs
/// them, and never moves them into a workspace. Kept as any other key.
pub const DEVICE_PREFIX: &str = "device.";

/// One key and its value. `value` is absent for a key that holds none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Json>,
}

/// Params of `settings.get`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetSetting {
    /// Whose scope: the caller's own when absent; only the shell names an
    /// app, and the shell naming none means the window's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
    pub key: String,
}

/// Params of `settings.list`: every key of one scope, in key order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
}

/// Params of `settings.set`: keep `value` under `key`, replacing what was
/// there. `null` is refused: remove the key instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetSetting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
    pub key: String,
    pub value: Json,
}

/// Params of `settings.remove`. Removing a key that holds nothing is done
/// too, and tells no subscriber.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveSetting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
    pub key: String,
}

/// Params of `settings.subscribe`: one scope, as for `settings.list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscribeSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
}

/// One change to a scope, on its `settings.subscribe` stream: `value` is
/// the new value, absent when the key was removed. `app` names the scope
/// as the subscriber named it: absent for the window's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Json>,
}

fn bad(why: impl Into<String>) -> WireError {
    WireError::new(ErrorCode::BadRequest, why)
}

/// A key is 1 to [`MAX_KEY_BYTES`] bytes of lower-case ASCII letters,
/// digits, `.`, `_` and `-`, starting with a letter: `general.confirm_quit`.
/// A key under [`WORKSPACE_PREFIX`] is reserved and refused.
pub fn check_key(key: &str) -> Result<(), WireError> {
    let plain = key
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
    match key.bytes().next() {
        None => Err(bad("a setting's key must not be empty")),
        _ if key.len() > MAX_KEY_BYTES => Err(bad(format!(
            "a setting's key is at most {MAX_KEY_BYTES} bytes"
        ))),
        Some(first) if !first.is_ascii_lowercase() || !plain => Err(bad(
            "a setting's key is lower-case letters, digits, '.', '_' and '-', starting with a letter",
        )),
        _ if key.starts_with(WORKSPACE_PREFIX) => Err(bad(
            "keys under workspace. are kept for workspaces, which are not available yet",
        )),
        _ => Ok(()),
    }
}

/// A value is any JSON but `null`, at most [`MAX_VALUE_BYTES`] as compact
/// JSON; over that is `too_large`.
pub fn check_value(value: &Json) -> Result<(), WireError> {
    if value.0.is_null() {
        return Err(bad("a setting's value must not be null: remove the key"));
    }
    let size = serde_json::to_vec(&value.0).map_or(usize::MAX, |v| v.len());
    match size > MAX_VALUE_BYTES {
        true => Err(crate::auth::too_large(size as u64, MAX_VALUE_BYTES as u64)),
        false => Ok(()),
    }
}

/// The scope a call reaches: `None` for the window's own, else the app's.
/// The caller's own when the call names none; the shell may name any app,
/// an app only itself (`proto::auth` refuses the rest first).
pub fn scope<'a>(caller_app: Option<&'a str>, named: Option<&'a AppId>) -> Option<&'a str> {
    named.map(AppId::as_str).or(caller_app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_follow_the_rule() {
        for good in ["general.confirm_quit", "a", "window.size-2", "x_1"] {
            assert!(check_key(good).is_ok(), "{good}");
        }
        let long = "a".repeat(MAX_KEY_BYTES + 1);
        for wrong in ["", "General", "1st", ".a", "a b", "é", long.as_str()] {
            assert_eq!(check_key(wrong).unwrap_err().code, ErrorCode::BadRequest);
        }
    }

    #[test]
    fn workspace_keys_are_reserved_and_device_keys_are_kept() {
        let refused = check_key("workspace.theme").unwrap_err();
        assert_eq!(refused.code, ErrorCode::BadRequest);
        assert!(check_key("workspace.device.size").is_err());
        assert!(check_key("device.window_size").is_ok());
        // Only the prefix with its dot is reserved.
        assert!(check_key("workspaces_seen").is_ok());
    }

    #[test]
    fn values_are_not_null_and_not_too_large() {
        let json = |v: serde_json::Value| Json(v);
        assert!(check_value(&json(serde_json::json!({"a": [1, true]}))).is_ok());
        let null = check_value(&json(serde_json::Value::Null)).unwrap_err();
        assert_eq!(null.code, ErrorCode::BadRequest);
        let big = json(serde_json::Value::String("x".repeat(MAX_VALUE_BYTES)));
        assert_eq!(check_value(&big).unwrap_err().code, ErrorCode::TooLarge);
    }

    #[test]
    fn a_call_reaches_its_own_scope_unless_it_names_one() {
        let other = AppId::from("com.isonomic.notes");
        assert_eq!(scope(None, None), None);
        assert_eq!(
            scope(Some("com.isonomic.chat"), None),
            Some("com.isonomic.chat")
        );
        assert_eq!(scope(None, Some(&other)), Some("com.isonomic.notes"));
    }
}
