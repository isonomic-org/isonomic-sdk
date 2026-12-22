// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `settings` interface: values the window and each app keep through
//! the engine, by key. An app reaches its own; the shell its own and,
//! through [`Settings::of`], any app's.

use isonomic_proto::agents::AppId;
use isonomic_proto::settings::{
    GetSetting, ListSettings, RemoveSetting, SetSetting, Setting, SettingChange, SubscribeSettings,
};
use isonomic_proto::{Call, Event, Json, Reply, Token};

use crate::{Client, ClientError, Subscription};

/// Settings calls on one scope: the caller's own, or (the shell's alone)
/// an app's.
#[derive(Clone)]
pub struct Settings {
    client: Client,
    token: Option<Token>,
    app: Option<AppId>,
}

impl Settings {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self {
            client,
            token,
            app: None,
        }
    }

    /// The same calls on `app`'s scope. Only the shell may name another
    /// app; an app naming one is refused with `capability_denied`.
    pub fn of(&self, app: &str) -> Self {
        Self {
            app: Some(AppId::from(app)),
            ..self.clone()
        }
    }

    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.send(self.token.clone(), call, None).await
    }

    /// One key's value; `None` when it holds none.
    pub async fn get(&self, key: &str) -> Result<Option<Json>, ClientError> {
        let call = Call::SettingsGet(GetSetting {
            app: self.app.clone(),
            key: key.into(),
        });
        match self.call(call).await? {
            Reply::Setting(setting) => Ok(setting.value),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Every key of the scope, in key order.
    pub async fn list(&self) -> Result<Vec<Setting>, ClientError> {
        let call = Call::SettingsList(ListSettings {
            app: self.app.clone(),
        });
        match self.call(call).await? {
            Reply::Settings(items) => Ok(items),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Keep `value` under `key`. `null` is refused: use
    /// [`remove`](Self::remove).
    pub async fn set(&self, key: &str, value: Json) -> Result<(), ClientError> {
        let call = Call::SettingsSet(SetSetting {
            app: self.app.clone(),
            key: key.into(),
            value,
        });
        match self.call(call).await? {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Remove `key`; done as well when it held nothing.
    pub async fn remove(&self, key: &str) -> Result<(), ClientError> {
        let call = Call::SettingsRemove(RemoveSetting {
            app: self.app.clone(),
            key: key.into(),
        });
        match self.call(call).await? {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The scope now, then every change to it, whoever makes it.
    pub async fn subscribe(&self) -> Result<SettingsStream, ClientError> {
        let call = Call::SettingsSubscribe(SubscribeSettings {
            app: self.app.clone(),
        });
        let (reply, events) = self.client.open(self.token.clone(), call).await?;
        let Reply::SettingsStream { items, .. } = reply else {
            return Err(ClientError::UnexpectedReply);
        };
        Ok(SettingsStream {
            items,
            events,
            client: self.client.clone(),
            token: self.token.clone(),
        })
    }
}

/// A scope's settings, live. Dropping it unsubscribes.
pub struct SettingsStream {
    items: Vec<Setting>,
    events: Subscription,
    client: Client,
    token: Option<Token>,
}

impl SettingsStream {
    /// The scope as it was when the stream opened.
    pub fn snapshot(&self) -> &[Setting] {
        &self.items
    }

    /// Whether it ended because it was not read fast enough. List and
    /// subscribe again.
    pub fn overflowed(&self) -> bool {
        self.events.overflowed()
    }

    /// Why the engine ended the stream with `subscription_ended`, once it
    /// has.
    pub fn ended(&self) -> Option<isonomic_proto::SubscriptionEndReason> {
        self.events.ended()
    }

    /// The next change: a key's new value, or `value: None` when it was
    /// removed. `None` once the connection drops or the engine ends the
    /// stream (`ended` then says why); subscribe again then.
    pub async fn next(&mut self) -> Option<SettingChange> {
        loop {
            match self.events.next().await? {
                Event::SettingChanged(change) => return Some(change),
                _ => continue,
            }
        }
    }
}

impl std::fmt::Debug for SettingsStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SettingsStream({})", self.events.id())
    }
}

impl Drop for SettingsStream {
    fn drop(&mut self) {
        // Nothing to unsubscribe from once it overflowed or the engine
        // ended it.
        if !self.events.release() || self.events.ended().is_some() {
            return;
        }
        let call = Call::SettingsUnsubscribe {
            subscription: self.events.id(),
        };
        self.client
            .send_now(self.events.connection(), self.token.clone(), call);
    }
}
