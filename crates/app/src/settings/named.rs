// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A setting reached by its scope and key, as JSON: how the window's rows
//! read and write an app's settings from page data, without the app's
//! constants. It is the same slot the constant reads, so each sees the
//! other's change in the same frame.

use isonomic_ui::{self as gpui, Subscription};
use serde_json::Value as Json;

/// A setting by name. Find one with [`named`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Named {
    scope: &'static str,
    key: &'static str,
}

/// The setting `key` in `scope`, if its slot was made ([`add`](super::add),
/// or `Registration::add_settings`).
pub fn named(scope: &str, key: &str, cx: &gpui::App) -> Option<Named> {
    let ((scope, key), _) = super::slots::find(scope, key, cx)?;
    Some(Named { scope, key })
}

impl Named {
    pub fn scope(&self) -> &'static str {
        self.scope
    }

    pub fn key(&self) -> &'static str {
        self.key
    }

    fn slot(&self, cx: &gpui::App) -> Option<Box<dyn super::slots::AnySlot>> {
        super::slots::find(self.scope, self.key, cx).map(|(_, slot)| slot)
    }

    /// The value shown now, as JSON: `null` for a pick of none. Read while
    /// drawing, the view draws again when it changes.
    pub fn get_json(&self, cx: &gpui::App) -> Json {
        self.slot(cx).map_or(Json::Null, |slot| slot.shown_json(cx))
    }

    /// Change it: shown at once, kept after. `null` is a reset. A value of
    /// the wrong type, or one the setting refuses, changes nothing.
    pub fn set_json(&self, value: &Json, cx: &mut gpui::App) -> Result<(), &'static str> {
        match self.slot(cx) {
            Some(slot) => slot.set_json(value, cx),
            None => Err("That setting is not there."),
        }
    }

    /// Back to the default.
    pub fn reset(&self, cx: &mut gpui::App) {
        if let Some(slot) = self.slot(cx) {
            slot.reset(cx)
        }
    }

    /// Why the last change was not kept, until the next change.
    pub fn failed<'a>(&self, cx: &'a gpui::App) -> Option<&'a str> {
        super::slots::failed_of(self.scope, self.key, cx)
    }

    /// Run `f` with the shown value each time it changes.
    pub fn observe(
        &self,
        cx: &mut gpui::App,
        f: impl FnMut(&Json, &mut gpui::App) + 'static,
    ) -> Option<Subscription> {
        let slot = self.slot(cx)?;
        Some(slot.observe(cx, Box::new(f)))
    }
}
