// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What every app's page must hold to: [`check`], which
//! `testing::check_page` runs in each app's tests.

use std::collections::HashSet;

use super::{AnySetting, Control, Page, Row};

/// Words no key may hold: a setting never names a workspace, an account or
/// a computer, and `device.` is the window's reserved prefix.
pub const RESERVED_WORDS: &[&str] = &["workspace", "account", "device"];

/// Titles of what the window draws on every app's page itself, from the
/// app's manifest. An app's own row may not look like one.
pub const DRAWN_BY_THE_WINDOW: &[&str] = &["Linked folders", "Web access", "Remembered approvals"];

/// One thing wrong with a page.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PageProblem {
    /// Two rows show this key.
    TwoRowsOneKey(String),
    /// In the app's list of settings, on no row.
    NotOnPage(String),
    /// On a row, not in the app's list of settings.
    NotListed(String),
    /// A group or a row has no title; the text says which group.
    EmptyTitle(String),
    /// The key holds one of the [`RESERVED_WORDS`].
    ReservedKey(String),
    /// A row or a group has one of the [`DRAWN_BY_THE_WINDOW`] titles.
    DrawnByTheWindow(String),
    /// The setting's scope is not the app's manifest id.
    OtherScope { key: String, scope: String },
    /// The engine would refuse the key (`proto::settings::check_key`).
    BadKey(String),
    /// A choice row over a setting that is not a list of choices.
    NotAChoice(String),
    /// Two act rows with this id.
    TwoActsOneId(String),
    /// Two settings in the app's list with this key.
    TwoSettingsOneKey(String),
    /// A model or list row over a setting whose default is not none: a
    /// pick of none removes the key, so it would read as the default.
    PickWithDefault(String),
    /// An amount row over a setting with no [`range`](super::Setting::range).
    NoRange(String),
    /// A text row with a limit of 0.
    NoLimit(String),
    /// The page lists this shared page twice.
    TwoShares(String),
    /// A setting on the page has a check of its own, which page data
    /// can't carry. Say it with a range, choices or a text limit.
    HiddenCheck(String),
    /// An amount whose range is not finite, runs backwards, or steps by 0
    /// or less.
    BadRange(String),
    /// An old (`was`) key that is a listed setting's key, or that two
    /// settings both list: a reset of one would remove the other's value.
    SharedOldKey(String),
    /// An act id with a `/`, which `row_note` keeps for `<id>/ask`.
    BadActId(String),
}

/// Everything wrong with `page`, the page of app `app` (its manifest id),
/// whose settings are `all`. Empty when the page is fine.
pub fn check(app: &str, page: &Page, all: &[&dyn AnySetting]) -> Vec<PageProblem> {
    use PageProblem as P;
    let mut problems = Vec::new();
    let drawn_by_window = |title: &str| {
        let title = title.trim();
        DRAWN_BY_THE_WINDOW
            .iter()
            .any(|t| t.eq_ignore_ascii_case(title))
    };

    for group in page.all_groups() {
        if group.title.trim().is_empty() {
            problems.push(P::EmptyTitle("a group".into()));
        }
        if drawn_by_window(group.title) {
            problems.push(P::DrawnByTheWindow(group.title.into()));
        }
        let mut walk = Vec::new();
        collect(&group.rows, &mut walk);
        for row in walk {
            let title = row.title();
            if title.trim().is_empty() {
                problems.push(P::EmptyTitle(format!("a row of {:?}", group.title)));
            }
            if drawn_by_window(title) {
                problems.push(P::DrawnByTheWindow(title.into()));
            }
            match row {
                Row::Choice { setting, .. } if !matches!(setting.control(), Control::Choice(_)) => {
                    problems.push(P::NotAChoice(setting.key().into()))
                }
                Row::Model { setting, .. } | Row::List { setting, .. }
                    if !setting.default_json().is_null() =>
                {
                    problems.push(P::PickWithDefault(setting.key.into()))
                }
                Row::Amount(setting) => match setting.range {
                    None => problems.push(P::NoRange(setting.key.into())),
                    Some((min, max, step))
                        if !(min.is_finite() && max.is_finite() && step.is_finite())
                            || min > max
                            || step <= 0.0 =>
                    {
                        problems.push(P::BadRange(setting.key.into()))
                    }
                    Some(_) => {}
                },
                Row::Text { setting, limit: 0 } => problems.push(P::NoLimit(setting.key.into())),
                _ => {}
            }
        }
    }

    let mut shown = HashSet::new();
    let mut acts = HashSet::new();
    for row in page.rows() {
        if let Row::Act { id, .. } = row {
            if !acts.insert(*id) {
                problems.push(P::TwoActsOneId(id.to_string()));
            }
            if id.contains('/') {
                problems.push(P::BadActId(id.to_string()));
            }
        }
        let Some(setting) = row.setting() else {
            continue;
        };
        let key = setting.key();
        if setting.checked() {
            problems.push(P::HiddenCheck(key.into()));
        }
        if !shown.insert(key) {
            problems.push(P::TwoRowsOneKey(key.into()));
        }
        if !all.iter().any(|s| s.key() == key) {
            problems.push(P::NotListed(key.into()));
            check_key(app, setting, &mut problems);
        }
    }

    let mut shares = HashSet::new();
    for share in &page.shares {
        if !shares.insert(share) {
            problems.push(P::TwoShares(format!("{share:?}")));
        }
    }

    let mut listed = HashSet::new();
    for setting in all {
        if !listed.insert(setting.key()) {
            problems.push(P::TwoSettingsOneKey(setting.key().into()));
        }
        if !shown.contains(setting.key()) {
            problems.push(P::NotOnPage(setting.key().into()));
        }
        check_key(app, *setting, &mut problems);
    }

    let mut olds = HashSet::new();
    for setting in all {
        for old in setting.was() {
            if listed.contains(old) || !olds.insert(*old) {
                problems.push(P::SharedOldKey(old.to_string()));
            }
        }
    }
    problems
}

fn collect<'a>(rows: &'a [Row], into: &mut Vec<&'a Row>) {
    for row in rows {
        into.push(row);
        collect(row.inner(), into);
    }
}

fn check_key(app: &str, setting: &dyn AnySetting, problems: &mut Vec<PageProblem>) {
    let key = setting.key();
    if RESERVED_WORDS.iter().any(|word| key.contains(word)) {
        problems.push(PageProblem::ReservedKey(key.into()));
    }
    if isonomic_proto::settings::check_key(key).is_err() {
        problems.push(PageProblem::BadKey(key.into()));
    }
    if setting.scope() != app {
        problems.push(PageProblem::OtherScope {
            key: key.into(),
            scope: setting.scope().into(),
        });
    }
}
