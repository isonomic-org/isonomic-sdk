// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings page an app hands the window: plain data, a list of rows
//! over the app's [`Setting`] constants, never a view. The window draws
//! it with the kit's parts, keeps the values, and searches it, also while
//! the app is not built.

use super::{AnySetting, Setting, Time, Value};

/// An app's page in Settings, under Apps. Made with [`Page::new`] and its
/// builders, so a field added later breaks no app.
#[derive(Debug, Clone)]
#[non_exhaustive]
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

/// A titled group of rows. Made with [`Group::new`].
#[derive(Debug, Clone)]
#[non_exhaustive]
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

/// One row of a page. Made with the constructors ([`Row::switch`],
/// [`Row::act`] and the rest), so a field or a kind added later breaks no
/// app; match it with a wildcard arm.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Row {
    #[non_exhaustive]
    Switch(&'static Setting<bool>),
    /// A [`choices!`](crate::choices) setting.
    #[non_exhaustive]
    Choice {
        setting: &'static dyn AnySetting,
        style: ChoiceStyle,
    },
    #[non_exhaustive]
    Time(&'static Setting<Time>),
    /// A number, drawn with the setting's [`range`](Setting::range).
    #[non_exhaustive]
    Amount(&'static Setting<f64>),
    /// Text of at most `limit` characters; the window refuses more.
    #[non_exhaustive]
    Text {
        setting: &'static Setting<String>,
        limit: usize,
    },
    /// A model the window lists, of `kind`; none is `empty` ("Recommended").
    #[non_exhaustive]
    Model {
        setting: &'static Setting<Option<String>>,
        kind: ModelKind,
        empty: &'static str,
    },
    /// One of a list the app fills in: [`App::options`](crate::App::options)
    /// with `options`.
    #[non_exhaustive]
    List {
        setting: &'static Setting<Option<String>>,
        options: &'static str,
    },
    /// Rows shown only while `switch` is on.
    #[non_exhaustive]
    With {
        switch: &'static Setting<bool>,
        rows: Vec<Row>,
    },
    /// A deep link into the app (`isonomic://<app>/...`).
    #[non_exhaustive]
    Link {
        title: &'static str,
        note: Option<&'static str>,
        link: &'static str,
    },
    /// A button the app runs: [`App::run_act`](crate::App::run_act) with
    /// `id`, after the window asks `ask` if there is one. Its live second
    /// line is [`App::row_note`](crate::App::row_note) of `id`, and the
    /// question's live body that of `<id>/ask`.
    #[non_exhaustive]
    Act {
        id: &'static str,
        title: &'static str,
        note: Option<&'static str>,
        button: &'static str,
        ask: Option<Ask>,
    },
}

/// The question the window asks before it runs an act: an app may run
/// outside the window and cannot draw a dialog over Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask {
    pub title: &'static str,
    pub body: &'static str,
    /// The button that runs the act (`Delete all`).
    pub button: &'static str,
}

impl Row {
    pub fn switch(setting: &'static Setting<bool>) -> Self {
        Row::Switch(setting)
    }

    /// A choice row. The setting must be a [`choices!`](crate::choices)
    /// type; `check_page` fails on any other.
    pub fn choice<T: Value>(setting: &'static Setting<T>, style: ChoiceStyle) -> Self {
        Row::Choice { setting, style }
    }

    pub fn time(setting: &'static Setting<Time>) -> Self {
        Row::Time(setting)
    }

    pub fn amount(setting: &'static Setting<f64>) -> Self {
        Row::Amount(setting)
    }

    pub fn text(setting: &'static Setting<String>, limit: usize) -> Self {
        Row::Text { setting, limit }
    }

    pub fn model(
        setting: &'static Setting<Option<String>>,
        kind: ModelKind,
        empty: &'static str,
    ) -> Self {
        Row::Model {
            setting,
            kind,
            empty,
        }
    }

    pub fn list(setting: &'static Setting<Option<String>>, options: &'static str) -> Self {
        Row::List { setting, options }
    }

    pub fn with(switch: &'static Setting<bool>, rows: Vec<Row>) -> Self {
        Row::With { switch, rows }
    }

    pub fn link(title: &'static str, link: &'static str) -> Self {
        Row::Link {
            title,
            note: None,
            link,
        }
    }

    pub fn act(id: &'static str, title: &'static str, button: &'static str) -> Self {
        Row::Act {
            id,
            title,
            note: None,
            button,
            ask: None,
        }
    }

    /// A second line, for a link or an act; other rows take theirs from
    /// the setting's help.
    pub fn note(mut self, line: &'static str) -> Self {
        if let Row::Link { note, .. } | Row::Act { note, .. } = &mut self {
            *note = Some(line);
        }
        self
    }

    /// The question an act asks before it runs. Other rows ignore it.
    pub fn ask(mut self, title: &'static str, body: &'static str, button: &'static str) -> Self {
        if let Row::Act { ask, .. } = &mut self {
            *ask = Some(Ask {
                title,
                body,
                button,
            });
        }
        self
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

impl Group {
    pub fn new(title: &'static str, rows: Vec<Row>) -> Self {
        Self {
            title,
            note: None,
            rows,
        }
    }
    /// A line under the group's title.
    pub fn note(mut self, note: &'static str) -> Self {
        self.note = Some(note);
        self
    }
}

impl Page {
    /// A page with `line` under the app's name and no groups yet.
    pub fn new(line: &'static str) -> Self {
        Self {
            line,
            groups: vec![],
            shares: vec![],
            last: None,
        }
    }
    pub fn group(mut self, group: Group) -> Self {
        self.groups.push(group);
        self
    }
    /// The general pages this app uses.
    pub fn shares(mut self, shares: &[Shared]) -> Self {
        self.shares.extend_from_slice(shares);
        self
    }
    /// The group drawn last.
    pub fn last(mut self, group: Group) -> Self {
        self.last = Some(group);
        self
    }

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
