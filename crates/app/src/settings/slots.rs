// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! One live slot per setting, and who keeps the values.
//!
//! shown = wanted (a choice not yet answered), else confirmed (what the
//! keeper last said), else the default. One write per key is in flight;
//! further choices only replace `wanted`, and the latest is sent next.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use isonomic_ui::{self as gpui, AppContext as _, AsyncApp, Entity, Global, Subscription};
use serde_json::Value as Json;

use super::{AnySetting, Setting, Value};
use crate::{MemorySettings, SettingsStore};

/// The keeper's answer to one write: `Err` with the reason, in words for
/// the person, when it was refused.
pub type Answer = Pin<Box<dyn Future<Output = Result<(), String>>>>;

/// Who keeps the values: the engine, a file, or a test.
pub trait Keeper: 'static {
    /// What `scope` keeps under `key` now, for the first frame. `None`
    /// when it holds nothing or the keeper cannot say yet.
    fn load(&self, _scope: &str, _key: &str) -> Option<Json> {
        None
    }
    /// Keep `value` under `key`, or remove the key (`None`).
    fn keep(&self, scope: &str, key: &str, value: Option<Json>) -> Answer;
}

/// The keeper over today's [`SettingsStore`]: the window's file, or
/// [`MemorySettings`]. The store cannot refuse, so every write is kept.
/// Each scope is the store's app id; the window's own is
/// [`WINDOW`](super::WINDOW).
#[derive(Clone)]
pub struct LocalKeeper {
    store: Arc<dyn SettingsStore>,
}

impl LocalKeeper {
    pub fn new(store: Arc<dyn SettingsStore>) -> Self {
        Self { store }
    }
}

impl Keeper for LocalKeeper {
    fn load(&self, scope: &str, key: &str) -> Option<Json> {
        self.store.get(scope, key)
    }
    fn keep(&self, scope: &str, key: &str, value: Option<Json>) -> Answer {
        match value {
            Some(value) => self.store.set(scope, key, value),
            None => self.store.remove(scope, key),
        }
        Box::pin(async { Ok(()) })
    }
}

/// A keeper for tests: it records every write, keeps what it is told to
/// load, refuses while [`refuse`](Self::refuse) holds a reason, and waits
/// on [`gate`](Self::gate) before answering when one is set.
#[derive(Default)]
pub struct ScriptedKeeper {
    /// Every write so far: scope, key, value (`None` for a removal).
    pub calls: RefCell<Vec<(String, String, Option<Json>)>>,
    /// The values [`Keeper::load`] gives, by scope and key.
    pub kept: RefCell<HashMap<(String, String), Json>>,
    /// While set, every write is refused with this reason.
    pub refuse: RefCell<Option<String>>,
    /// Made once per write; the answer waits for it.
    #[allow(clippy::type_complexity)]
    pub gate: RefCell<Option<Rc<dyn Fn() -> Pin<Box<dyn Future<Output = ()>>>>>>,
}

impl Keeper for ScriptedKeeper {
    fn load(&self, scope: &str, key: &str) -> Option<Json> {
        let kept = self.kept.borrow();
        kept.get(&(scope.to_string(), key.to_string())).cloned()
    }
    fn keep(&self, scope: &str, key: &str, value: Option<Json>) -> Answer {
        self.calls
            .borrow_mut()
            .push((scope.into(), key.into(), value));
        let refused = self.refuse.borrow().clone();
        let wait = self.gate.borrow().as_ref().map(|gate| gate());
        Box::pin(async move {
            if let Some(wait) = wait {
                wait.await
            }
            refused.map_or(Ok(()), Err)
        })
    }
}

pub(super) struct Slot<T: Value> {
    setting: Setting<T>,
    default: T,
    confirmed: Option<T>,
    /// A choice not yet answered: `Some(None)` is a reset.
    wanted: Option<Option<T>>,
    asked: u64,
    /// Changes heard from the keeper, so a late answer never covers a
    /// newer change.
    heard: u64,
    sending: bool,
    failed: Option<String>,
}

impl<T: Value> Slot<T> {
    pub(super) fn shown(&self) -> &T {
        let chosen = match &self.wanted {
            Some(want) => want.as_ref(),
            None => self.confirmed.as_ref(),
        };
        match chosen {
            Some(value) => value,
            None => &self.default,
        }
    }
    pub(super) fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }
    /// A kept value as this setting reads it: junk and refused values are
    /// the default.
    fn read(&self, kept: Option<&Json>) -> Option<T> {
        kept.and_then(T::read)
            .filter(|v| self.setting.allows(v).is_ok())
    }
}

/// Run with the shown value as JSON each time it changes.
pub(super) type OnJson = Box<dyn FnMut(&Json, &mut gpui::App)>;
/// A slot's scope and key.
pub(super) type Name = (&'static str, &'static str);

pub(super) trait AnySlot {
    fn as_any(&self) -> &dyn Any;
    fn boxed(&self) -> Box<dyn AnySlot>;
    /// The setting's old keys.
    fn was(&self, cx: &gpui::App) -> &'static [&'static str];
    /// The shown value as JSON; `null` for a pick of none.
    fn shown_json(&self, cx: &gpui::App) -> Json;
    fn set_json(&self, value: &Json, cx: &mut gpui::App) -> Result<(), &'static str>;
    fn reset(&self, cx: &mut gpui::App);
    fn failed<'a>(&self, cx: &'a gpui::App) -> Option<&'a str>;
    fn observe(&self, cx: &mut gpui::App, f: OnJson) -> Subscription;
    fn take(&self, kept: Option<&Json>, cx: &mut gpui::App);
    /// A new keeper: take what it holds (under the key or an old one),
    /// and send a choice in flight again, to it.
    fn swap(&self, keeper: &dyn Keeper, cx: &mut gpui::App);
}

impl<T: Value> AnySlot for Entity<Slot<T>> {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn boxed(&self) -> Box<dyn AnySlot> {
        Box::new(self.clone())
    }
    fn was(&self, cx: &gpui::App) -> &'static [&'static str] {
        self.read(cx).setting.was
    }
    fn shown_json(&self, cx: &gpui::App) -> Json {
        self.read(cx).shown().write()
    }
    fn set_json(&self, value: &Json, cx: &mut gpui::App) -> Result<(), &'static str> {
        let setting = self.read(cx).setting;
        super::AnySetting::set_json(&setting, value, cx)
    }
    fn reset(&self, cx: &mut gpui::App) {
        let setting = self.read(cx).setting;
        want(&setting, None, cx)
    }
    fn failed<'a>(&self, cx: &'a gpui::App) -> Option<&'a str> {
        self.read(cx).failed()
    }
    fn observe(&self, cx: &mut gpui::App, mut f: OnJson) -> Subscription {
        let setting = self.read(cx).setting;
        observe(&setting, cx, move |value, cx| f(&value.write(), cx))
    }
    fn swap(&self, keeper: &dyn Keeper, cx: &mut gpui::App) {
        let setting = self.read(cx).setting;
        let kept = load(&setting, keeper);
        self.take(kept.as_ref(), cx);
        self.update(cx, |slot, _| {
            if slot.sending {
                slot.asked += 1; // the loop sends `wanted` again
            }
        });
    }
    fn take(&self, kept: Option<&Json>, cx: &mut gpui::App) {
        self.update(cx, |slot, cx| {
            slot.heard += 1;
            let value = slot.read(kept);
            if slot.confirmed == value {
                return;
            }
            slot.confirmed = value;
            if slot.wanted.is_none() {
                cx.notify()
            }
        });
    }
}

struct Slots {
    slots: HashMap<(&'static str, &'static str), Box<dyn AnySlot>>,
    keeper: Rc<dyn Keeper>,
    /// Changes heard for keys with no slot yet, used when one is made.
    unheard: HashMap<(String, String), Option<Json>>,
}

impl Global for Slots {}

/// Start the slots with `keeper`, then [`add`] each owner's list. Called
/// again, it only swaps the keeper (as when the engine starts keeping
/// settings): slots, subscriptions and writes in flight stay, and each
/// slot takes what the new keeper holds. Call it before any app is
/// registered or built; a setting used before is kept in memory until
/// then.
pub fn init(keeper: Rc<dyn Keeper>, cx: &mut gpui::App) {
    if !cx.has_global::<Slots>() {
        cx.set_global(Slots {
            slots: HashMap::new(),
            keeper,
            unheard: HashMap::new(),
        });
        return;
    }
    let slots = cx.global_mut::<Slots>();
    slots.keeper = keeper.clone();
    slots.unheard.clear(); // the new keeper's values are the truth
    let names: Vec<_> = slots.slots.keys().copied().collect();
    for name in names {
        let slot = cx.global_mut::<Slots>().slots.remove(&name).unwrap();
        slot.swap(&*keeper, cx);
        cx.global_mut::<Slots>().slots.insert(name, slot);
    }
}

/// What `keeper` holds for `setting`, under its key or an old one.
fn load<T: Value>(setting: &Setting<T>, keeper: &dyn Keeper) -> Option<Json> {
    let keys = std::iter::once(&setting.key).chain(setting.was);
    let mut found = keys.filter_map(|key| keeper.load(setting.scope, key));
    found.find(|kept| T::read(kept).is_some_and(|v| setting.allows(&v).is_ok()))
}

/// The slot of `key` in `scope`, if one was made, with its names.
pub(super) fn find(scope: &str, key: &str, cx: &gpui::App) -> Option<(Name, Box<dyn AnySlot>)> {
    let slots = cx.try_global::<Slots>()?;
    let (name, slot) = slots
        .slots
        .iter()
        .find(|((s, k), _)| *s == scope && *k == key)?;
    Some((*name, slot.boxed()))
}

/// The old keys of `key` a reset may remove: those that hold a value and
/// that no other setting of the scope has as its key or old key.
fn old_keys(
    scope: &'static str,
    key: &'static str,
    was: &'static [&'static str],
    keeper: &dyn Keeper,
    cx: &gpui::App,
) -> Vec<&'static str> {
    let Some(slots) = cx.try_global::<Slots>() else {
        return vec![];
    };
    let others: Vec<_> = (slots.slots.iter())
        .filter(|((s, k), _)| *s == scope && *k != key)
        .map(|((_, k), slot)| (*k, slot.was(cx)))
        .collect();
    let used = |old: &str| {
        others
            .iter()
            .any(|(k, was)| *k == old || was.contains(&old))
    };
    (was.iter().copied())
        .filter(|old| !used(old) && keeper.load(scope, old).is_some())
        .collect()
}

/// Why the last change of the slot named `name` was not kept.
pub(super) fn failed_of(name: Name, cx: &gpui::App) -> Option<&str> {
    cx.try_global::<Slots>()?.slots.get(&name)?.failed(cx)
}

/// The slot named `name`.
pub(super) fn get(name: Name, cx: &gpui::App) -> Option<Box<dyn AnySlot>> {
    Some(cx.try_global::<Slots>()?.slots.get(&name)?.boxed())
}

/// Whether [`init`] has run in this app.
pub fn started(cx: &gpui::App) -> bool {
    cx.has_global::<Slots>()
}

/// Make a slot for every setting in `all` that has none yet, from what the
/// keeper holds (or a [`was`](Setting::was) key). A setting used before
/// [`init`] is kept in memory.
pub fn add(all: &[&dyn AnySetting], cx: &mut gpui::App) {
    for setting in all {
        setting.add_slot(cx)
    }
}

/// A change made elsewhere (the engine's `setting_changed`), whoever made
/// it. `None` is a removal.
pub fn changed(scope: &str, key: &str, value: Option<&Json>, cx: &mut gpui::App) {
    if !cx.has_global::<Slots>() {
        return;
    }
    let slots = &mut cx.global_mut::<Slots>();
    let name = slots
        .slots
        .keys()
        .find(|(s, k)| *s == scope && *k == key)
        .copied();
    let Some((name, slot)) = name.and_then(|name| slots.slots.remove_entry(&name)) else {
        let heard = (scope.to_string(), key.to_string());
        slots.unheard.insert(heard, value.cloned());
        return;
    };
    slot.take(value, cx);
    cx.global_mut::<Slots>().slots.insert(name, slot);
}

fn ensure(cx: &mut gpui::App) {
    if !cx.has_global::<Slots>() {
        let memory: Arc<dyn SettingsStore> = Arc::new(MemorySettings::default());
        init(Rc::new(LocalKeeper::new(memory)), cx);
    }
}

pub(super) fn slot<'a, T: Value>(
    setting: &Setting<T>,
    cx: &'a gpui::App,
) -> Option<&'a Entity<Slot<T>>> {
    let slots = cx.try_global::<Slots>()?;
    let slot = slots.slots.get(&(setting.scope, setting.key))?;
    slot.as_any().downcast_ref::<Entity<Slot<T>>>()
}

pub(super) fn add_one<T: Value>(setting: &Setting<T>, cx: &mut gpui::App) {
    ensure(cx);
    let name = (setting.scope, setting.key);
    if cx.global::<Slots>().slots.contains_key(&name) {
        return;
    }
    let keeper = cx.global::<Slots>().keeper.clone();
    let heard = (setting.scope.to_string(), setting.key.to_string());
    let heard = cx.global_mut::<Slots>().unheard.remove(&heard);
    let mut slot = Slot {
        setting: *setting,
        default: (setting.default)(),
        confirmed: None,
        wanted: None,
        asked: 0,
        heard: 0,
        sending: false,
        failed: None,
    };
    slot.confirmed = match heard {
        Some(heard) => slot.read(heard.as_ref()),
        None => slot.read(load(setting, &*keeper).as_ref()),
    };
    let slot = cx.new(|_| slot);
    cx.global_mut::<Slots>().slots.insert(name, Box::new(slot));
}

fn slot_or_add<T: Value>(setting: &Setting<T>, cx: &mut gpui::App) -> Option<Entity<Slot<T>>> {
    add_one(setting, cx);
    slot(setting, cx).cloned()
}

pub(super) fn observe<T: Value>(
    setting: &Setting<T>,
    cx: &mut gpui::App,
    mut f: impl FnMut(&T, &mut gpui::App) + 'static,
) -> Subscription {
    let slot = slot_or_add(setting, cx).expect("one type per setting key");
    let mut last = slot.read(cx).shown().clone();
    cx.observe(&slot, move |slot, cx| {
        let now = slot.read(cx).shown().clone();
        if now != last {
            last = now.clone();
            f(&now, cx)
        }
    })
}

pub(super) fn want<T: Value>(setting: &Setting<T>, value: Option<T>, cx: &mut gpui::App) {
    // A value kept as `null` (a pick of none) removes the key: it is a
    // reset, and shows the default.
    let value = value.filter(|v| !v.write().is_null());
    let Some(slot) = slot_or_add(setting, cx) else {
        debug_assert!(
            false,
            "two settings of different types share {}",
            setting.key
        );
        return;
    };
    let start = slot.update(cx, |c, cx| {
        c.wanted = Some(value);
        c.failed = None;
        c.asked += 1;
        cx.notify();
        !std::mem::replace(&mut c.sending, true)
    });
    if !start {
        return;
    }
    let (scope, key, was) = (setting.scope, setting.key, setting.was);
    cx.spawn(async move |cx: &mut AsyncApp| loop {
        // The keeper of now: `init` may have swapped it since the last pass.
        let (asked, heard, value, keeper) = cx.update(|cx| {
            let c = slot.read(cx);
            let keeper = cx.global::<Slots>().keeper.clone();
            (c.asked, c.heard, c.wanted.clone().flatten(), keeper)
        });
        let kept = value.as_ref().map(Value::write);
        let reset = kept.is_none();
        let mut answer = keeper.keep(scope, key, kept).await;
        if reset && answer.is_ok() {
            // An old key would be read again at the next start. Only one
            // that holds something and that no other setting reads.
            let olds = cx.update(|cx| old_keys(scope, key, was, &*keeper, cx));
            for old in olds {
                if let Err(why) = keeper.keep(scope, old, None).await {
                    answer = Err(why);
                }
            }
        }
        let more = cx.update(|cx| {
            slot.update(cx, |c, cx| {
                if c.asked != asked {
                    // A newer choice is waiting; what was kept is still
                    // the value to put back if that one is refused.
                    if answer.is_ok() && c.heard == heard {
                        c.confirmed = value;
                    }
                    return true;
                }
                c.sending = false;
                c.wanted = None;
                match answer {
                    Ok(()) if c.heard == heard => c.confirmed = value,
                    Ok(()) => {} // the keeper's own event already said
                    Err(why) => c.failed = Some(why),
                }
                cx.notify();
                false
            })
        });
        if !more {
            break;
        }
    })
    .detach();
}
