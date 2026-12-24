// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! One constant per setting, read live: a change shows at once and in
//! every view that reads it, a refused one goes back with the reason,
//! junk reads as the default, and scopes never touch.

#![cfg(feature = "test-support")]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use isonomic_app::settings::{self, choices, AnySetting, LocalKeeper, ScriptedKeeper, Setting};
use isonomic_app::ui::{self, div, Context, IntoElement, Render, TestAppContext, Window};
use isonomic_app::{MemorySettings, SettingsStore};
use serde_json::json;

const NOTES: &str = "com.isonomic.notes";

choices!(Wrap { Off = "off" "Off", Window = "window" "At the window edge" });

const SPELL: Setting<bool> = Setting::new("notes.spell", "Check spelling", || true)
    .scope(NOTES)
    .words(&["typos"]);
const WRAP: Setting<Wrap> = Setting::new("notes.wrap", "Wrap lines", || Wrap::Window)
    .scope(NOTES)
    .was(&["notes.soft_wrap"]);
const SIZE: Setting<f64> = Setting::new("notes.size", "Text size", || 14.0)
    .scope(NOTES)
    .range(10.0, 32.0, 1.0);
const ALL: &[&dyn AnySetting] = &[&SPELL, &WRAP, &SIZE];

/// The window's own setting with the same key as an app's.
const WINDOW_SPELL: Setting<bool> = Setting::new("notes.spell", "Check spelling", || false);

fn start(cx: &mut TestAppContext) -> Rc<ScriptedKeeper> {
    let keeper = Rc::new(ScriptedKeeper::default());
    let given = keeper.clone();
    cx.update(|cx| {
        settings::init(given, cx);
        settings::add(ALL, cx);
    });
    keeper
}

/// Every answer of the keeper waits 20 ms of the test clock.
fn slow(keeper: &ScriptedKeeper, cx: &TestAppContext) {
    let ex = cx.executor();
    *keeper.gate.borrow_mut() = Some(Rc::new(move || {
        let ex = ex.clone();
        Box::pin(async move { ex.timer(Duration::from_millis(20)).await })
    }));
}

fn settle(cx: &mut TestAppContext) {
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(30));
        cx.run_until_parked();
    }
}

#[ui::test]
fn a_set_shows_at_once_and_is_kept_after(cx: &mut TestAppContext) {
    let keeper = start(cx);
    slow(&keeper, cx);
    cx.update(|cx| {
        SPELL.set(false, cx).unwrap();
        assert!(!SPELL.get(cx), "shown before the keeper answers");
    });
    settle(cx);
    cx.update(|cx| assert!(!SPELL.get(cx)));
    let calls = keeper.calls.borrow();
    assert_eq!(
        calls.as_slice(),
        &[(NOTES.into(), "notes.spell".into(), Some(json!(false)))]
    );
}

struct Reads {
    draws: Rc<Cell<u32>>,
    seen: Rc<RefCell<Vec<bool>>>,
}

impl Render for Reads {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws.set(self.draws.get() + 1);
        self.seen.borrow_mut().push(SPELL.get(cx));
        div()
    }
}

struct Other(Rc<Cell<u32>>);

impl Render for Other {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.set(self.0.get() + 1);
        let _ = WRAP.get(cx);
        div()
    }
}

#[ui::test]
fn a_set_is_seen_in_the_same_frame_by_a_reader_in_another_view(cx: &mut TestAppContext) {
    let keeper = start(cx);
    slow(&keeper, cx);
    let (draws, seen) = (Rc::new(Cell::new(0)), Rc::new(RefCell::new(Vec::new())));
    let (d, s) = (draws.clone(), seen.clone());
    cx.add_window(move |_, _| Reads { draws: d, seen: s });
    let other = Rc::new(Cell::new(0));
    let o = other.clone();
    cx.add_window(move |_, _| Other(o));
    cx.run_until_parked();
    let (before, other_before) = (draws.get(), other.get());

    // The change is made elsewhere (the Settings page), then one frame.
    cx.update(|cx| SPELL.set(false, cx).unwrap());
    cx.run_until_parked();
    assert!(draws.get() > before, "the reader drew again");
    assert_eq!(
        seen.borrow().last(),
        Some(&false),
        "before the keeper answered"
    );
    assert!(keeper.calls.borrow().len() == 1);
    assert_eq!(
        other.get(),
        other_before,
        "a view that reads another setting did not draw"
    );
}

#[ui::test]
fn a_refused_save_puts_the_old_value_back_and_says_why(cx: &mut TestAppContext) {
    let keeper = start(cx);
    slow(&keeper, cx);
    *keeper.refuse.borrow_mut() = Some("The disk is full.".into());
    cx.update(|cx| {
        WRAP.set(Wrap::Off, cx).unwrap();
        assert_eq!(WRAP.get(cx), Wrap::Off);
        assert_eq!(WRAP.failed(cx), None);
    });
    settle(cx);
    cx.update(|cx| {
        assert_eq!(WRAP.get(cx), Wrap::Window, "back to what was kept");
        assert_eq!(WRAP.failed(cx), Some("The disk is full."));
    });
    *keeper.refuse.borrow_mut() = None;
    cx.update(|cx| WRAP.set(Wrap::Off, cx).unwrap());
    settle(cx);
    cx.update(|cx| {
        assert_eq!(WRAP.get(cx), Wrap::Off);
        assert_eq!(WRAP.failed(cx), None, "a kept change clears the reason");
    });
}

#[ui::test]
fn junk_in_the_store_reads_as_the_default(cx: &mut TestAppContext) {
    let store = Arc::new(MemorySettings::default());
    store.set(NOTES, "notes.spell", json!("yes"));
    store.set(NOTES, "notes.size", json!(400));
    store.set(NOTES, "notes.soft_wrap", json!("off"));
    let shared: Arc<dyn SettingsStore> = store.clone();
    cx.update(|cx| {
        settings::init(Rc::new(LocalKeeper::new(shared)), cx);
        settings::add(ALL, cx);
        assert!(SPELL.get(cx), "a string is not a switch");
        assert_eq!(SIZE.get(cx), 14.0, "out of range");
        assert_eq!(WRAP.get(cx), Wrap::Off, "read from its old key");
        assert!(
            SIZE.set(9.0, cx).is_err(),
            "refused before anything is sent"
        );
    });
    for setting in ALL {
        assert!(
            setting.accepts(&setting.default_json()),
            "{}",
            setting.key()
        );
        assert!(
            !setting.accepts(&json!({ "not": "it" })),
            "{}",
            setting.key()
        );
    }
    assert_eq!(ALL.iter().filter(|s| s.matches("typos")).count(), 1);
    assert_eq!(
        store.get(NOTES, "notes.spell"),
        Some(json!("yes")),
        "reading wrote nothing"
    );
}

#[ui::test]
fn a_drag_writes_twice_not_a_hundred_times(cx: &mut TestAppContext) {
    let keeper = start(cx);
    slow(&keeper, cx);
    cx.update(|cx| {
        for i in 0..=22 {
            SIZE.set(10.0 + i as f64, cx).unwrap()
        }
    });
    settle(cx);
    let calls = keeper.calls.borrow();
    assert!(calls.len() <= 2, "{} writes", calls.len());
    assert_eq!(calls.last().unwrap().2, Some(json!(32.0)));
}

#[ui::test]
fn a_change_from_elsewhere_arrives_and_a_late_answer_never_covers_it(cx: &mut TestAppContext) {
    let keeper = start(cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    let _sub = cx.update(|cx| WRAP.observe(cx, move |w, _| s.borrow_mut().push(*w)));
    cx.update(|cx| settings::changed(NOTES, "notes.wrap", Some(&json!("off")), cx));
    cx.run_until_parked();
    slow(&keeper, cx);
    cx.update(|cx| WRAP.set(Wrap::Window, cx).unwrap());
    cx.run_until_parked(); // the write is in flight
    cx.update(|cx| settings::changed(NOTES, "notes.wrap", Some(&json!("window")), cx));
    cx.update(|cx| settings::changed(NOTES, "notes.wrap", Some(&json!("off")), cx));
    settle(cx);
    cx.update(|cx| assert_eq!(WRAP.get(cx), Wrap::Off, "the newest change wins"));
    assert_eq!(seen.borrow().first(), Some(&Wrap::Off));
    assert_eq!(seen.borrow().last(), Some(&Wrap::Off));
}

#[ui::test]
fn a_reset_removes_the_key(cx: &mut TestAppContext) {
    let keeper = start(cx);
    cx.update(|cx| SIZE.set(20.0, cx).unwrap());
    cx.run_until_parked();
    cx.update(|cx| SIZE.reset(cx));
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(SIZE.get(cx), 14.0));
    assert_eq!(keeper.calls.borrow().last().unwrap().2, None);
}

#[ui::test]
fn the_window_and_an_app_with_one_key_never_touch(cx: &mut TestAppContext) {
    let keeper = start(cx);
    cx.update(|cx| {
        settings::add(&[&WINDOW_SPELL], cx);
        SPELL.set(false, cx).unwrap();
        WINDOW_SPELL.set(true, cx).unwrap();
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(!SPELL.get(cx));
        assert!(WINDOW_SPELL.get(cx));
        settings::changed(settings::WINDOW, "notes.spell", Some(&json!(false)), cx);
        assert!(!WINDOW_SPELL.get(cx));
        assert!(!SPELL.get(cx));
    });
    let scopes: HashMap<_, _> = keeper
        .calls
        .borrow()
        .iter()
        .map(|(scope, _, value)| (scope.clone(), value.clone()))
        .collect();
    assert_eq!(scopes[NOTES], Some(json!(false)));
    assert_eq!(scopes[""], Some(json!(true)));
}

#[ui::test]
fn a_kept_value_is_what_a_later_refusal_puts_back(cx: &mut TestAppContext) {
    let keeper = start(cx);
    slow(&keeper, cx);
    cx.update(|cx| SIZE.set(20.0, cx).unwrap());
    cx.run_until_parked(); // 20 is in flight
    cx.update(|cx| SIZE.set(25.0, cx).unwrap());
    *keeper.refuse.borrow_mut() = Some("No.".into());
    settle(cx);
    cx.update(|cx| {
        assert_eq!(SIZE.get(cx), 20.0, "20 was kept, 25 was refused");
        assert_eq!(SIZE.failed(cx), Some("No."));
    });
}

#[ui::test]
fn a_pick_of_none_shows_and_keeps_the_default(cx: &mut TestAppContext) {
    const PICK: Setting<Option<String>> =
        Setting::new("notes.pick", "Pick", || Some("a".into())).scope(NOTES);
    let keeper = start(cx);
    cx.update(|cx| {
        PICK.set(Some("b".into()), cx).unwrap();
        PICK.set(None, cx).unwrap();
        assert_eq!(PICK.get(cx), Some("a".into()), "none is the default");
    });
    cx.run_until_parked();
    assert_eq!(
        keeper.calls.borrow().last().unwrap().2,
        None,
        "the key is removed"
    );
    cx.update(|cx| {
        PICK.set(Some("b".into()), cx).unwrap();
        AnySetting::set_json(&PICK, &json!(null), cx).unwrap();
        assert_eq!(PICK.get(cx), Some("a".into()), "null from a row is a reset");
        assert!(SIZE.set(f64::NAN, cx).is_err());
        assert!(SIZE.set(f64::INFINITY, cx).is_err());
    });
}

#[ui::test]
fn a_new_keeper_keeps_the_slots_and_a_change_before_a_slot_is_not_lost(cx: &mut TestAppContext) {
    let first = start(cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    let _sub = cx.update(|cx| SPELL.observe(cx, move |v, _| s.borrow_mut().push(*v)));
    let second = Rc::new(ScriptedKeeper::default());
    second
        .kept
        .borrow_mut()
        .insert((NOTES.into(), "notes.spell".into()), json!(false));
    let given = second.clone();
    cx.update(|cx| settings::init(given, cx));
    cx.run_until_parked();
    assert_eq!(*seen.borrow(), [false], "the subscription still hears");
    cx.update(|cx| SPELL.set(true, cx).unwrap());
    cx.run_until_parked();
    assert!(first.calls.borrow().is_empty());
    assert_eq!(
        second.calls.borrow().len(),
        1,
        "writes go to the new keeper"
    );

    const LATE: Setting<bool> = Setting::new("notes.late", "Late", || false).scope(NOTES);
    cx.update(|cx| {
        settings::changed(NOTES, "notes.late", Some(&json!(true)), cx);
        settings::add(&[&LATE], cx);
        assert!(LATE.get(cx), "the change heard before the slot was made");
    });
}

#[ui::test]
fn a_write_in_flight_goes_to_the_new_keeper(cx: &mut TestAppContext) {
    let first = start(cx);
    slow(&first, cx);
    cx.update(|cx| SIZE.set(20.0, cx).unwrap());
    cx.run_until_parked(); // 20 is in flight to the first keeper
    cx.update(|cx| SIZE.set(25.0, cx).unwrap());
    let second = Rc::new(ScriptedKeeper::default());
    second
        .kept
        .borrow_mut()
        .insert((NOTES.into(), "notes.soft_wrap".into()), json!("off"));
    let given = second.clone();
    cx.update(|cx| settings::init(given, cx));
    settle(cx);
    let sent: Vec<_> = second.calls.borrow().iter().map(|c| c.2.clone()).collect();
    assert_eq!(
        sent,
        [Some(json!(25.0))],
        "the latest choice reaches the new keeper"
    );
    cx.update(|cx| {
        assert_eq!(SIZE.get(cx), 25.0);
        assert_eq!(
            WRAP.get(cx),
            Wrap::Off,
            "read from the old key of the new keeper"
        );
    });
}

#[ui::test]
fn a_swap_sends_the_write_in_flight_again(cx: &mut TestAppContext) {
    let first = start(cx);
    slow(&first, cx);
    cx.update(|cx| SIZE.set(20.0, cx).unwrap());
    cx.run_until_parked(); // 20 is in flight, nothing newer chosen
    let second = Rc::new(ScriptedKeeper::default());
    let given = second.clone();
    cx.update(|cx| settings::init(given, cx));
    settle(cx);
    let sent: Vec<_> = second.calls.borrow().iter().map(|c| c.2.clone()).collect();
    assert_eq!(sent, [Some(json!(20.0))]);
    cx.update(|cx| assert_eq!(SIZE.get(cx), 20.0));
}
