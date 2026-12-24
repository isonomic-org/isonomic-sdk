// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A [`Page`] made into plain data ([`PageData`]), the form the window
//! draws from, so an app built into it and one installed later with a page
//! file are drawn the same way.

use isonomic_proto::settings_page::{
    AskData, ChoiceData, GroupData, PageData, RowData, SettingData, FORMAT,
};

use super::{AnySetting, ChoiceStyle, Control, Group, Page, Row, Shared};

impl Shared {
    /// The name the page data gives it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Models => "models",
            Self::Connectors => "connectors",
            Self::Shortcuts => "shortcuts",
            Self::SaveFolder => "save_folder",
        }
    }
}

impl ChoiceStyle {
    /// The name the page data gives it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Segmented => "segmented",
            Self::Dropdown => "dropdown",
        }
    }
}

impl Page {
    /// The page as plain data, for the window to draw and to search.
    pub fn data(&self) -> PageData {
        PageData {
            format: FORMAT,
            line: self.line.into(),
            groups: self.groups.iter().map(group).collect(),
            shares: self.shares.iter().map(|s| s.name().into()).collect(),
            last: self.last.as_ref().map(group),
        }
    }
}

fn group(group: &Group) -> GroupData {
    GroupData {
        title: group.title.into(),
        note: group.note.map(Into::into),
        rows: group.rows.iter().map(row).collect(),
    }
}

fn setting(s: &dyn AnySetting) -> SettingData {
    let default = s.default_json();
    SettingData {
        key: s.key().into(),
        title: s.title().into(),
        help: s.help().into(),
        words: s.words().iter().map(|w| w.to_string()).collect(),
        default: (!default.is_null()).then_some(default),
        was: s.was().iter().map(|w| w.to_string()).collect(),
    }
}

fn row(row: &Row) -> RowData {
    match row {
        Row::Switch(s) => RowData::Switch {
            setting: setting(*s),
        },
        Row::Choice { setting: s, style } => {
            let all: &[(&str, &str)] = match s.control() {
                Control::Choice(all) => all,
                _ => &[],
            };
            let choices = all.iter().map(|(value, label)| ChoiceData {
                value: value.to_string(),
                label: label.to_string(),
            });
            RowData::Choice {
                setting: setting(*s),
                style: style.name().into(),
                choices: choices.collect(),
            }
        }
        Row::Time(s) => RowData::Time {
            setting: setting(*s),
        },
        Row::Amount(s) => {
            let (min, max, step) = match s.control() {
                Control::Number { min, max, step } => (min, max, step),
                _ => (f64::MIN, f64::MAX, 1.0),
            };
            RowData::Amount {
                setting: setting(*s),
                min,
                max,
                step,
            }
        }
        Row::Text { setting: s, limit } => RowData::Text {
            setting: setting(*s),
            limit: *limit,
        },
        Row::Model {
            setting: s,
            kind,
            empty,
        } => RowData::Model {
            setting: setting(*s),
            capability: kind.capability().into(),
            empty: (*empty).into(),
        },
        Row::List {
            setting: s,
            options,
        } => RowData::List {
            setting: setting(*s),
            options: (*options).into(),
        },
        Row::With { switch, rows } => RowData::With {
            setting: setting(*switch),
            rows: rows.iter().map(self::row).collect(),
        },
        Row::Link { title, note, link } => RowData::Link {
            title: (*title).into(),
            note: note.map(Into::into),
            link: (*link).into(),
        },
        Row::Act {
            id,
            title,
            note,
            button,
            ask,
        } => RowData::Act {
            id: (*id).into(),
            title: (*title).into(),
            note: note.map(Into::into),
            button: (*button).into(),
            ask: ask.map(|a| AskData {
                title: a.title.into(),
                body: a.body.into(),
                button: a.button.into(),
            }),
        },
    }
}
