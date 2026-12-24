// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An app hands the window its settings page: plain data, there before
//! the app is built, held to the rules by `check_page`, with its lists,
//! acts and live notes routed to the app once it is.

#![cfg(feature = "test-support")]

use std::cell::Cell;

use isonomic_app::settings::{
    check, choices, AnySetting, Choice, ChoiceStyle, Group, ModelKind, Page, PageProblem, Row,
    Setting, Shared, Time,
};
use isonomic_app::testing::{check_page, TestHost};
use isonomic_app::ui::{self, div, AnyView, AppContext as _, Context, IntoElement, Render};
use isonomic_app::{register, App, AppContext, Manifest, SettingsStore, WindowRequest};
use isonomic_proto::Capabilities;
use serde_json::json;

const NOTES: &str = "com.isonomic.notes";

choices!(Wrap { Off = "off" "Off", Window = "window" "At the window edge" });

const SPELL: Setting<bool> = Setting::new("notes.spell", "Check spelling", || true).scope(NOTES);
const WRAP: Setting<Wrap> = Setting::new("notes.wrap", "Wrap lines", || Wrap::Window).scope(NOTES);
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
                Row::Switch(&SPELL),
                Row::choice(&WRAP, ChoiceStyle::Segmented),
                Row::Amount(&SIZE),
                Row::Text {
                    setting: &FOOTER,
                    limit: 200,
                },
                Row::Model {
                    setting: &MODEL,
                    kind: ModelKind::Chat,
                    empty: "Recommended",
                },
                Row::List {
                    setting: &BOOK,
                    options: "books",
                },
            ],
        ))
        .group(
            Group::new(
                "Every day",
                vec![
                    Row::With {
                        switch: &DIGEST,
                        rows: vec![Row::Time(&DIGEST_AT)],
                    },
                    Row::Link {
                        title: "Templates",
                        note: None,
                        link: "isonomic://notes/templates",
                    },
                ],
            )
            .note("Sent on this computer."),
        )
        .shares(&[Shared::Models, Shared::SaveFolder])
        .last(Group::new(
            "Your notes",
            vec![Row::Act {
                id: "delete-all",
                title: "Delete all notes",
                note: None,
                button: "Delete all",
            }],
        ))
}

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Notes".into(),
        version: "0.1.0".into(),
        icon: "notes".into(),
        capabilities: Capabilities::default(),
        schemas: Default::default(),
    }
}

thread_local!(static BUILT: Cell<u32> = const { Cell::new(0) });

struct Notes {
    acts: Vec<String>,
    count: u32,
}

impl Render for Notes {
    fn render(&mut self, _: &mut ui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = SPELL.get(cx);
        div()
    }
}

impl App for Notes {
    fn manifest() -> Manifest {
        manifest(NOTES)
    }
    fn build(_: AppContext, _: &mut ui::Window, app: &mut ui::App) -> AnyView {
        BUILT.with(|b| b.set(b.get() + 1));
        app.new(|_| Notes {
            acts: vec![],
            count: 42,
        })
        .into()
    }
    fn settings() -> Option<Page> {
        Some(page())
    }
    fn all_settings() -> &'static [&'static dyn AnySetting] {
        ALL
    }
    fn options(&mut self, id: &str, _: &mut Context<Self>) -> Vec<Choice> {
        assert_eq!(id, "books");
        let book = |v: &str| Choice {
            value: v.into(),
            label: v.to_uppercase(),
            note: None,
        };
        vec![book("work"), book("home")]
    }
    fn run_act(&mut self, id: &str, _: &mut ui::Window, cx: &mut Context<Self>) {
        self.acts.push(id.into());
        self.count = 0;
        cx.notify();
    }
    fn row_note(&self, id: &str, _: &ui::App) -> Option<String> {
        (id == "delete-all").then(|| format!("{} notes", self.count))
    }
}

/// An app that hands over no page.
struct Plain;

impl App for Plain {
    fn manifest() -> Manifest {
        manifest("com.isonomic.plain")
    }
    fn build(_: AppContext, _: &mut ui::Window, app: &mut ui::App) -> AnyView {
        app.new(|_| Plain).into()
    }
}

impl Render for Plain {
    fn render(&mut self, _: &mut ui::Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[test]
fn a_page_is_there_from_a_registration_whose_app_was_never_built() {
    let registration = register::<Notes>();
    let page = registration.settings().expect("Notes hands over a page");
    assert_eq!(BUILT.with(Cell::get), 0);
    assert_eq!(page.rows().len(), 10, "nested rows are walked too");
    assert_eq!(registration.all_settings().len(), ALL.len());
    assert_eq!(page.rows()[1].title(), "Wrap lines");
}

#[test]
fn an_app_with_no_page_gives_none() {
    let registration = register::<Plain>();
    assert!(registration.settings().is_none());
    assert!(registration.all_settings().is_empty());
    check_page::<Plain>();
}

#[test]
fn the_invented_app_passes_check_page() {
    check_page::<Notes>();
}

#[test]
fn an_app_cannot_name_another_apps_page() {
    assert!(WindowRequest::open_own_settings().allowed());
    let other = WindowRequest::OpenSettings {
        page: "app/com.isonomic.chat".into(),
    };
    assert!(!other.allowed());
    assert!(WindowRequest::OpenSettings {
        page: "models".into()
    }
    .allowed());
}

fn problems(page: &Page, all: &[&dyn AnySetting]) -> Vec<PageProblem> {
    check(NOTES, page, all)
}

#[test]
fn check_page_fails_on_two_rows_with_one_key() {
    let mut page = page();
    page.groups[1].rows.push(Row::Switch(&SPELL));
    assert_eq!(
        problems(&page, ALL),
        vec![PageProblem::TwoRowsOneKey("notes.spell".into())]
    );
}

#[test]
fn check_page_fails_on_a_setting_listed_and_not_shown_or_the_other_way() {
    let mut page = page();
    page.groups[0].rows.remove(0);
    assert_eq!(
        problems(&page, ALL),
        vec![PageProblem::NotOnPage("notes.spell".into())]
    );
    let fewer: Vec<&dyn AnySetting> = ALL[1..].to_vec();
    assert_eq!(
        problems(&self::page(), &fewer),
        vec![PageProblem::NotListed("notes.spell".into())]
    );
}

#[test]
fn check_page_fails_on_an_empty_title() {
    const BLANK: Setting<bool> = Setting::new("notes.blank", " ", || false).scope(NOTES);
    let mut page = page();
    page.groups[0].rows.push(Row::Switch(&BLANK));
    page.groups[1].title = "";
    let mut all = ALL.to_vec();
    all.push(&BLANK);
    let found = problems(&page, &all);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found
        .iter()
        .all(|p| matches!(p, PageProblem::EmptyTitle(_))));
}

#[test]
fn check_page_fails_on_a_reserved_word_in_a_key() {
    for key in ["notes.workspace_name", "notes.account", "device.notes"] {
        let leaked: &'static str = Box::leak(key.to_string().into_boxed_str());
        let setting: &'static Setting<bool> =
            Box::leak(Box::new(Setting::new(leaked, "Odd", || false).scope(NOTES)));
        let mut page = page();
        page.groups[0].rows.push(Row::Switch(setting));
        let mut all = ALL.to_vec();
        all.push(setting);
        assert_eq!(
            problems(&page, &all),
            vec![PageProblem::ReservedKey(key.into())],
            "{key}"
        );
    }
}

#[test]
fn check_page_fails_on_a_title_the_window_draws_itself() {
    const WEB: Setting<bool> = Setting::new("notes.web", "Web access", || false).scope(NOTES);
    let mut page = page();
    page.groups[0].rows.push(Row::Switch(&WEB));
    page.groups[1].title = "linked folders";
    let mut all = ALL.to_vec();
    all.push(&WEB);
    assert_eq!(
        problems(&page, &all),
        vec![
            PageProblem::DrawnByTheWindow("Web access".into()),
            PageProblem::DrawnByTheWindow("linked folders".into()),
        ]
    );
}

#[test]
fn check_page_fails_on_a_setting_of_another_scope_or_a_choice_that_is_not_one() {
    const STRAY: Setting<bool> = Setting::new("notes.stray", "Stray", || false);
    let mut page = page();
    page.groups[0]
        .rows
        .push(Row::choice(&STRAY, ChoiceStyle::Dropdown));
    let mut all = ALL.to_vec();
    all.push(&STRAY);
    assert_eq!(
        problems(&page, &all),
        vec![
            PageProblem::NotAChoice("notes.stray".into()),
            PageProblem::OtherScope {
                key: "notes.stray".into(),
                scope: "".into()
            },
        ]
    );
}

#[ui::test]
fn lists_acts_and_notes_reach_the_app_once_built(cx: &mut ui::TestAppContext) {
    let host = TestHost::new();
    host.settings().set(NOTES, "notes.spell", json!(false));
    let open = host.open::<Notes>(cx);
    let notes = open.root::<Notes>(cx);
    cx.update(|cx| assert!(!SPELL.get(cx), "the app reads its kept value"));

    let tab = open.tab(cx);
    let books = tab.update(cx, |tab, cx| tab.app().options("books", cx));
    assert_eq!(
        books.iter().map(|b| b.value.as_str()).collect::<Vec<_>>(),
        ["work", "home"]
    );
    let note = tab.read_with(cx, |tab, cx| tab.app().row_note("delete-all", cx));
    assert_eq!(note.as_deref(), Some("42 notes"));

    open.window
        .update(cx, |tab, window, cx| {
            assert!(tab.app().run_act("delete-all", window, cx))
        })
        .unwrap();
    notes.read_with(cx, |notes, _| assert_eq!(notes.acts, ["delete-all"]));
    let note = tab.read_with(cx, |tab, cx| tab.app().row_note("delete-all", cx));
    assert_eq!(note.as_deref(), Some("0 notes"));

    cx.update(|cx| WRAP.set(Wrap::Off, cx).unwrap());
    cx.run_until_parked();
    assert_eq!(
        host.settings().get(NOTES, "notes.wrap"),
        Some(json!("off")),
        "kept in its scope"
    );
}

#[test]
fn check_page_fails_on_rows_the_window_could_not_draw_right() {
    const PICKED: Setting<Option<String>> =
        Setting::new("notes.picked", "Picked", || Some("a".into())).scope(NOTES);
    const LOOSE: Setting<f64> = Setting::new("notes.loose", "Loose", || 1.0).scope(NOTES);
    let mut page = page().shares(&[Shared::Models]);
    page.groups[0].rows.push(Row::List {
        setting: &PICKED,
        options: "books",
    });
    page.groups[0].rows.push(Row::Amount(&LOOSE));
    page.groups[0].rows.push(Row::Text {
        setting: &FOOTER,
        limit: 0,
    });
    let mut all = ALL.to_vec();
    all.extend([&PICKED as &dyn AnySetting, &LOOSE, &SPELL]);
    let found = problems(&page, &all);
    for want in [
        PageProblem::PickWithDefault("notes.picked".into()),
        PageProblem::NoRange("notes.loose".into()),
        PageProblem::NoLimit("notes.footer".into()),
        PageProblem::TwoShares("Models".into()),
        PageProblem::TwoSettingsOneKey("notes.spell".into()),
    ] {
        assert!(found.contains(&want), "{want:?} not in {found:?}");
    }
}
