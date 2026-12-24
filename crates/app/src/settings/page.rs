// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings page an app hands the window: plain data, a list of rows
//! over the app's [`Setting`] constants, never a view. The window draws
//! it with the kit's parts, keeps the values, and searches it, also while
//! the app is not built.

use super::{AnySetting, Setting, Time, Value};

/// An app's page in Settings, under Apps.
#[derive(Debug, Clone)]
pub struct Page {
    /// One line under the app's name.
    pub line: &'static str,
    pub groups: Vec<Group>,
    /// The general pages this app uses, listed under "Set once for every
    /// app". The window fills in their values.
    pub shares: Vec<Shared>,
    /// A group drawn last, after the window's own blocks (such as Delete
    /// all chats).
    pub last: Option<Group>,
}

/// A titled group of rows.
#[derive(Debug, Clone)]
pub struct Group {
    pub title: &'static str,
    pub note: Option<&'static str>,
    pub rows: Vec<Row>,
}

/// How a choice is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceStyle {
    /// Every choice side by side; for two to four short ones.
    Segmented,
    Dropdown,
}

/// The models a [`Row::Model`] offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModelKind {
    /// Models with the `chat` capability.
    Chat,
    /// Models with the `embeddings` capability.
    Embeddings,
}

impl ModelKind {
    /// The capability a model needs to be offered (`ModelInfo::supports`).
    pub fn capability(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Embeddings => "embeddings",
        }
    }
}

/// One row of a page.
#[derive(Debug, Clone)]
pub enum Row {
    Switch(&'static Setting<bool>),
    /// A [`choices!`](crate::choices) setting. Make it with [`Row::choice`].
    Choice {
        setting: &'static dyn AnySetting,
        style: ChoiceStyle,
    },
    Time(&'static Setting<Time>),
    /// A number, drawn with the setting's [`range`](Setting::range).
    Amount(&'static Setting<f64>),
    /// Text of at most `limit` characters.
    Text {
        setting: &'static Setting<String>,
        limit: usize,
    },
    /// A model the window lists, of `kind`; none is `empty` ("Recommended").
    Model {
        setting: &'static Setting<Option<String>>,
        kind: ModelKind,
        empty: &'static str,
    },
    /// One of a list the app fills in: [`App::options`](crate::App::options)
    /// with `options`.
    List {
        setting: &'static Setting<Option<String>>,
        options: &'static str,
    },
    /// Rows shown only while `switch` is on.
    With {
        switch: &'static Setting<bool>,
        rows: Vec<Row>,
    },
    /// A deep link into the app (`isonomic://<app>/...`).
    Link {
        title: &'static str,
        note: Option<&'static str>,
        link: &'static str,
    },
    /// A button the app runs: [`App::run_act`](crate::App::run_act) with
    /// `id`. Its live second line is [`App::row_note`](crate::App::row_note).
    Act {
        id: &'static str,
        title: &'static str,
        note: Option<&'static str>,
        button: &'static str,
    },
}

impl Row {
    /// A choice row. The setting must be a [`choices!`](crate::choices)
    /// type; `check_page` fails on any other.
    pub fn choice<T: Value>(setting: &'static Setting<T>, style: ChoiceStyle) -> Self {
        Row::Choice { setting, style }
    }

    /// The setting this row shows, if it shows one.
    pub fn setting(&self) -> Option<&'static dyn AnySetting> {
        Some(match self {
            Row::Switch(s) | Row::With { switch: s, .. } => *s,
            Row::Choice { setting, .. } => *setting,
            Row::Time(s) => *s,
            Row::Amount(s) => *s,
            Row::Text { setting, .. } => *setting,
            Row::Model { setting, .. } | Row::List { setting, .. } => *setting,
            Row::Link { .. } | Row::Act { .. } => return None,
        })
    }

    /// The row's title.
    pub fn title(&self) -> &'static str {
        match self {
            Row::Link { title, .. } | Row::Act { title, .. } => title,
            row => row.setting().map_or("", |s| s.title()),
        }
    }

    /// The rows inside a [`Row::With`]; none for every other row.
    pub fn inner(&self) -> &[Row] {
        match self {
            Row::With { rows, .. } => rows,
            _ => &[],
        }
    }
}

impl Page {
    /// Every group, `last` included, in the order drawn.
    pub fn all_groups(&self) -> impl Iterator<Item = &Group> {
        self.groups.iter().chain(self.last.as_ref())
    }

    /// Every row, those inside a [`Row::With`] after it.
    pub fn rows(&self) -> Vec<&Row> {
        fn walk<'a>(rows: &'a [Row], into: &mut Vec<&'a Row>) {
            for row in rows {
                into.push(row);
                walk(row.inner(), into);
            }
        }
        let mut all = Vec::new();
        for group in self.all_groups() {
            walk(&group.rows, &mut all);
        }
        all
    }
}

/// A general page an app uses, which the window keeps once for every app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Shared {
    Models,
    Connectors,
    Shortcuts,
    SaveFolder,
}

/// One item of a list an app fills in, for [`Row::List`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// What is kept.
    pub value: String,
    pub label: String,
    pub note: Option<String>,
}
