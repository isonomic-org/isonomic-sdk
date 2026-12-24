// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A page as plain data, and settings reached by name: what the window
//! draws from, the same for an app built into it and one installed later.

#![cfg(feature = "test-support")]

use std::rc::Rc;
use std::sync::Arc;

use isonomic_app::settings::{
    self, check, choices, named, AnySetting, ChoiceStyle, Group, LocalKeeper, ModelKind, Page,
    PageProblem, Row, Setting, Shared, Time,
};
use isonomic_app::ui::{self, TestAppContext};
use isonomic_app::{register, App, AppContext, Manifest, MemorySettings, SettingsStore};
use isonomic_proto::settings_page::{PageData, RowData, FORMAT};
use isonomic_proto::Capabilities;
use serde_json::json;

const NOTES: &str = "com.isonomic.notes";

choices!(Wrap { Off = "off" "Off", Window = "window" "At the window edge" });

const SPELL: Setting<bool> = Setting::new("notes.spell", "Check spelling", || true)
    .scope(NOTES)
    .help("Underlines words it does not know.")
    .words(&["typos"]);
const WRAP: Setting<Wrap> = Setting::new("notes.wrap", "Wrap lines", || Wrap::Window)
    .scope(NOTES)
    .was(&["notes.soft_wrap"]);
const DIGEST: Setting<bool> = Setting::new("notes.digest", "Daily digest", || false).scope(NOTES);
const DIGEST_AT: Setting<Time> =
    Setting::new("notes.digest_at", "Send at", || Time::new(8, 0).unwrap()).scope(NOTES);
const SIZE: Setting<f64> = Setting::new("notes.size", "Text size", || 14.0)
    .scope(NOTES)
    .range(10.0, 32.0, 1.0);
const FOOTER: Setting<String> = Setting::new("notes.footer", "Footer", String::new).scope(NOTES);
const MODEL: Setting<Option<String>> =
    Setting::new("notes.model", "Summary model", || None).scope(NOTES);
const BOOK: Setting<Option<String>> =
    Setting::new("notes.book", "New notes go to", || None).scope(NOTES);
const ALL: &[&dyn AnySetting] = &[
    &SPELL, &WRAP, &DIGEST, &DIGEST_AT, &SIZE, &FOOTER, &MODEL, &BOOK,
];

fn page() -> Page {
    Page::new("Notes you write and keep.")
        .group(Group::new(
            "Writing",
            vec![
                Row::switch(&SPELL),
                Row::choice(&WRAP, ChoiceStyle::Dropdown),
                Row::amount(&SIZE),
                Row::text(&FOOTER, 200),
                Row::model(&MODEL, ModelKind::Chat, "Recommended"),
                Row::list(&BOOK, "books"),
            ],
        ))
        .group(
            Group::new(
                "Every day",
                vec![
                    Row::with(&DIGEST, vec![Row::time(&DIGEST_AT)]),
                    Row::link("Templates", "isonomic://notes/templates").note("Start from one."),
                ],
            )
            .note("Sent on this computer."),
        )
        .shares(&[Shared::Models, Shared::SaveFolder])
        .last(Group::new(
            "Your notes",
            vec![Row::act("delete-all", "Delete all notes", "Delete all")
                .note("Removes every note.")
                .ask("Delete all notes?", "Every note is removed.", "Delete all")],
        ))
}

struct Notes;

impl App for Notes {
    fn manifest() -> Manifest {
        Manifest {
            id: NOTES.into(),
            name: "Notes".into(),
            version: "0.1.0".into(),
            icon: "notes".into(),
            capabilities: Capabilities::default(),
            schemas: Default::default(),
        }
    }
    fn build(_: AppContext, _: &mut ui::Window, _: &mut ui::App) -> ui::AnyView {
        unreachable!("never built here")
    }
    fn settings() -> Option<Page> {
        Some(page())
    }
    fn all_settings() -> &'static [&'static dyn AnySetting] {
        ALL
    }
}

#[test]
fn every_row_kind_goes_to_json_and_back_unchanged() {
    let data = register::<Notes>().page_data().expect("Notes has a page");
    assert_eq!(data.format, FORMAT);
    let text = data.to_json();
    assert_eq!(PageData::from_json(&text).unwrap(), data);

    let kinds: Vec<_> = data
        .rows()
        .iter()
        .map(|r| json!(r)["kind"].clone())
        .collect();
    let want = [
        "switch", "choice", "amount", "text", "model", "list", "with", "time", "link", "act",
    ];
    assert_eq!(kinds, want.map(|k| json!(k)));

    let rows = data.rows();
    let spell = rows[0].setting().unwrap();
    assert_eq!(
        (spell.default.clone(), spell.words.clone()),
        (Some(json!(true)), vec!["typos".into()])
    );
    match rows[1] {
        RowData::Choice {
            setting,
            choices,
            style,
            ..
        } => {
            assert_eq!(setting.was, ["notes.soft_wrap"]);
            assert_eq!(style, "dropdown");
            assert_eq!(choices[1].label, "At the window edge");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(rows[2], RowData::Amount { min, max, .. } if (*min, *max) == (10.0, 32.0)));
    assert_eq!(
        rows[4].setting().unwrap().default,
        None,
        "a pick of none has no default"
    );
    assert!(
        matches!(rows[9], RowData::Act { ask: Some(ask), .. } if ask.body == "Every note is removed.")
    );
    assert_eq!(data.shares, ["models", "save_folder"]);
}

#[test]
fn a_page_check_fails_on_a_check_of_its_own() {
    const ODD: Setting<String> = Setting::new("notes.odd", "Odd", String::new)
        .scope(NOTES)
        .check(|s| {
            if s.len() % 2 == 1 {
                Ok(())
            } else {
                Err("Odd only.")
            }
        });
    let mut page = page();
    page.groups[0].rows.push(Row::text(&ODD, 9));
    let mut all = ALL.to_vec();
    all.push(&ODD);
    assert_eq!(
        check(NOTES, &page, &all),
        vec![PageProblem::HiddenCheck("notes.odd".into())]
    );
    assert!(check(NOTES, &self::page(), ALL).is_empty());
}

#[ui::test]
fn a_setting_by_name_and_its_constant_see_each_others_change_at_once(cx: &mut TestAppContext) {
    cx.update(|cx| {
        settings::init(Rc::new(settings::ScriptedKeeper::default()), cx);
        register::<Notes>().add_settings(cx);
        let wrap = named(NOTES, "notes.wrap", cx).expect("the slot is made");
        assert!(named(NOTES, "notes.nothing", cx).is_none());
        assert!(named("", "notes.wrap", cx).is_none(), "another scope");

        wrap.set_json(&json!("off"), cx).unwrap();
        assert_eq!(WRAP.get(cx), Wrap::Off, "the constant sees it");
        WRAP.set(Wrap::Window, cx).unwrap();
        assert_eq!(wrap.get_json(cx), json!("window"), "the name sees it");
        assert!(
            wrap.set_json(&json!(3), cx).is_err(),
            "not a value it takes"
        );

        let model = named(NOTES, "notes.model", cx).unwrap();
        model.set_json(&json!("m1"), cx).unwrap();
        assert_eq!(MODEL.get(cx), Some("m1".into()));
        model.set_json(&json!(null), cx).unwrap();
        assert_eq!(model.get_json(cx), json!(null));
        let size = named(NOTES, "notes.size", cx).unwrap();
        assert!(
            size.set_json(&json!(99), cx).is_err(),
            "the range holds by name"
        );
    });
}

#[ui::test]
fn a_reset_with_an_old_key_stays_reset_after_a_new_start(cx: &mut TestAppContext) {
    let store = Arc::new(MemorySettings::default());
    store.set(NOTES, "notes.soft_wrap", json!("off"));
    let shared: Arc<dyn SettingsStore> = store.clone();
    cx.update(|cx| {
        settings::init(Rc::new(LocalKeeper::new(shared.clone())), cx);
        settings::add(ALL, cx);
        assert_eq!(WRAP.get(cx), Wrap::Off, "read from the old key");
        WRAP.reset(cx);
    });
    cx.run_until_parked();
    assert_eq!(
        store.get(NOTES, "notes.soft_wrap"),
        None,
        "the old key is gone too"
    );
    // A new start: the slots read the store again.
    cx.update(|cx| {
        settings::init(Rc::new(LocalKeeper::new(shared)), cx);
        assert_eq!(WRAP.get(cx), Wrap::Window);
    });
}

#[test]
fn a_page_check_fails_on_a_bad_range_a_shared_old_key_and_a_slash_in_an_act() {
    const BACKWARDS: Setting<f64> = Setting::new("notes.back", "Back", || 1.0)
        .scope(NOTES)
        .range(5.0, 1.0, 1.0);
    const STILL: Setting<f64> = Setting::new("notes.still", "Still", || 1.0)
        .scope(NOTES)
        .range(0.0, 9.0, 0.0);
    const TAKES: Setting<bool> = Setting::new("notes.takes", "Takes", || true)
        .scope(NOTES)
        .was(&["notes.spell"]);
    let mut page = page();
    page.groups[0].rows.extend([
        Row::amount(&BACKWARDS),
        Row::amount(&STILL),
        Row::switch(&TAKES),
        Row::act("wipe/all", "Wipe", "Wipe"),
    ]);
    let mut all = ALL.to_vec();
    all.extend([&BACKWARDS as &dyn AnySetting, &STILL, &TAKES]);
    assert_eq!(
        check(NOTES, &page, &all),
        vec![
            PageProblem::BadRange("notes.back".into()),
            PageProblem::BadRange("notes.still".into()),
            PageProblem::BadActId("wipe/all".into()),
            PageProblem::SharedOldKey("notes.spell".into()),
        ]
    );
}

#[ui::test]
fn a_reset_leaves_an_old_key_another_setting_reads(cx: &mut TestAppContext) {
    const A: Setting<bool> = Setting::new("notes.a", "A", || false)
        .scope(NOTES)
        .was(&["notes.old"]);
    const B: Setting<bool> = Setting::new("notes.b", "B", || false)
        .scope(NOTES)
        .was(&["notes.old"]);
    const C: Setting<bool> = Setting::new("notes.c", "C", || false)
        .scope(NOTES)
        .was(&["notes.b", "notes.gone"]);
    let store = Arc::new(MemorySettings::default());
    store.set(NOTES, "notes.old", json!(true));
    store.set(NOTES, "notes.b", json!(true));
    let shared: Arc<dyn SettingsStore> = store.clone();
    cx.update(|cx| {
        settings::init(Rc::new(LocalKeeper::new(shared)), cx);
        settings::add(&[&A, &B, &C], cx);
        A.reset(cx);
        C.reset(cx);
    });
    cx.run_until_parked();
    assert_eq!(
        store.get(NOTES, "notes.old"),
        Some(json!(true)),
        "B still reads it"
    );
    assert_eq!(
        store.get(NOTES, "notes.b"),
        Some(json!(true)),
        "B's own key"
    );
    cx.update(|cx| {
        assert!(B.get(cx));
        assert!(A.failed(cx).is_none() && C.failed(cx).is_none());
    });
}
