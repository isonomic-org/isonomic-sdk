// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `settings` interface of the in-memory engine: one map of keys per
//! scope (the window's own, or an app's), kept for the engine's life, and
//! a broadcast of every change for `settings.subscribe`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use isonomic_proto::agents::AppId;
use isonomic_proto::settings::{check_key, check_value, scope, Setting, SettingChange, MAX_KEYS};
use isonomic_proto::{Call, ErrorCode, Event, Json, Reply, ServerMessage, Token, WireError};
use tokio::sync::broadcast;

use crate::conn::{failure, result, Conn};
use crate::State;

/// A scope: `None` for the window's own, else the app's id.
type Scope = Option<String>;

pub(crate) struct SettingsState {
    scopes: HashMap<Scope, BTreeMap<String, Json>>,
    /// Every change, with the scope it was made in.
    changes: broadcast::Sender<(Scope, String, Option<Json>)>,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            scopes: HashMap::new(),
            changes: broadcast::channel(256).0,
        }
    }
}

impl SettingsState {
    fn items(&self, scope: &Scope) -> Vec<Setting> {
        let Some(keys) = self.scopes.get(scope) else {
            return Vec::new();
        };
        let item = |(key, value): (&String, &Json)| Setting {
            key: key.clone(),
            value: Some(value.clone()),
        };
        keys.iter().map(item).collect()
    }

    /// Keep or remove one key, telling subscribers when it changed.
    fn put(&mut self, scope: Scope, key: String, value: Option<Json>) -> Result<(), WireError> {
        let keys = self.scopes.entry(scope.clone()).or_default();
        let changed = match &value {
            Some(value) if keys.get(&key) == Some(value) => false,
            Some(value) => {
                if !keys.contains_key(&key) && keys.len() >= MAX_KEYS {
                    let message = format!("a scope holds at most {MAX_KEYS} settings");
                    return Err(WireError::new(ErrorCode::TooLarge, message));
                }
                keys.insert(key.clone(), value.clone());
                true
            }
            None => keys.remove(&key).is_some(),
        };
        if changed {
            let _ = self.changes.send((scope, key, value));
        }
        Ok(())
    }
}

fn owned(caller: Option<&str>, named: Option<&AppId>) -> Scope {
    scope(caller, named).map(str::to_string)
}

pub(crate) async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    app: Option<&str>,
    token: Option<Token>,
    call: Call,
) -> Option<ServerMessage> {
    let answer = |reply: Result<Reply, WireError>| match reply {
        Ok(reply) => result(id, reply),
        Err(error) => failure(id, error),
    };
    match call {
        Call::SettingsSubscribe(subscribe) => {
            subscribe_scope(state, conn, id, app, token, subscribe.app).await;
            None
        }
        Call::SettingsUnsubscribe { subscription } => Some(answer(
            match conn.close_owned(subscription, token.as_ref()) {
                true => Ok(Reply::Unsubscribed {}),
                false => Err(WireError::new(
                    ErrorCode::UnknownSubscription,
                    "no such subscription",
                )),
            },
        )),
        call => Some(answer(keep(state, app, call))),
    }
}

/// Answer the calls that read or change a scope.
fn keep(state: &State, app: Option<&str>, call: Call) -> Result<Reply, WireError> {
    let mut settings = state.settings.lock().unwrap();
    match call {
        Call::SettingsGet(get) => check_key(&get.key).map(|()| {
            let scope = owned(app, get.app.as_ref());
            let value = settings.scopes.get(&scope).and_then(|k| k.get(&get.key));
            Reply::Setting(Setting {
                key: get.key,
                value: value.cloned(),
            })
        }),
        Call::SettingsList(list) => Ok(Reply::Settings(
            settings.items(&owned(app, list.app.as_ref())),
        )),
        Call::SettingsSet(set) => check_key(&set.key)
            .and_then(|()| check_value(&set.value))
            .and_then(|()| {
                let scope = owned(app, set.app.as_ref());
                settings.put(scope, set.key, Some(set.value))
            })
            .map(|()| Reply::Done {}),
        Call::SettingsRemove(remove) => check_key(&remove.key)
            .and_then(|()| settings.put(owned(app, remove.app.as_ref()), remove.key, None))
            .map(|()| Reply::Done {}),
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("{} is not a settings method", other.method()),
        )),
    }
}

/// Answer `settings.subscribe`: the scope now, then its changes.
async fn subscribe_scope(
    state: &State,
    conn: &mut Conn,
    id: u64,
    app: Option<&str>,
    token: Option<Token>,
    named: Option<AppId>,
) {
    let scope = owned(app, named.as_ref());
    // Subscribe before the snapshot, under the same lock, so no change
    // falls between them.
    let (mut changes, items) = {
        let settings = state.settings.lock().unwrap();
        (settings.changes.subscribe(), settings.items(&scope))
    };
    let subscription = conn.open_subscription();
    let reply = Reply::SettingsStream {
        subscription,
        items,
    };
    let _ = conn.out.send(result(id, reply)).await;
    let out = conn.out.clone();
    let task = tokio::spawn(async move {
        loop {
            let (changed, key, value) = match changes.recv().await {
                Ok(change) => change,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            };
            if changed != scope {
                continue;
            }
            let change = SettingChange {
                app: named.clone(),
                key,
                value,
            };
            let message = ServerMessage::Event {
                subscription,
                event: Event::SettingChanged(change),
            };
            if out.send(message).await.is_err() {
                return;
            }
        }
    });
    conn.track(subscription, task, None, token);
}

/// Scripting handle for kept settings. From
/// [`TestEngine::settings`](crate::TestEngine::settings).
#[derive(Clone)]
pub struct FakeSettings {
    pub(crate) state: Arc<State>,
}

impl FakeSettings {
    /// One key of a scope (`None` for the window's own), as kept now.
    pub fn get(&self, app: Option<&str>, key: &str) -> Option<Json> {
        let settings = self.state.settings.lock().unwrap();
        let scope = settings.scopes.get(&app.map(str::to_string))?;
        scope.get(key).cloned()
    }

    /// Keep a value as if the window or the app had, telling subscribers.
    pub fn set(&self, app: Option<&str>, key: &str, value: Json) {
        let mut settings = self.state.settings.lock().unwrap();
        let scope = app.map(str::to_string);
        settings
            .put(scope, key.to_string(), Some(value))
            .expect("a scope with room");
    }
}

impl crate::TestEngine {
    /// What the window and each app keep through `settings.*`.
    pub fn settings(&self) -> FakeSettings {
        FakeSettings {
            state: Arc::clone(&self.state),
        }
    }
}
