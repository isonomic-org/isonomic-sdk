// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An app's settings page as plain data: what the window draws, read from
//! and written to JSON. An app built into the window makes it from its
//! setting constants (`isonomic_app::settings::Page::data`); an app
//! installed later brings it as a file. The window draws both the same way.
//!
//! A newer page can carry a row kind or a field this build does not know:
//! the kind reads as [`RowData::Unknown`], which the window leaves out, and
//! the field is read past. `format` changes only when an older window
//! could no longer read a page right.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// The page format this crate writes and reads.
pub const FORMAT: u32 = 1;

/// One app's page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageData {
    /// [`FORMAT`] when written by this crate.
    pub format: u32,
    /// One line under the app's name.
    pub line: String,
    #[serde(default)]
    pub groups: Vec<GroupData>,
    /// The general pages the app uses (`models`, `connectors`,
    /// `shortcuts`, `save_folder`). A name the window does not know is
    /// left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shares: Vec<String>,
    /// The group drawn last, after the window's own blocks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<GroupData>,
}

/// A titled group of rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupData {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, deserialize_with = "lenient_rows")]
    pub rows: Vec<RowData>,
}

/// What every row that shows a setting carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingData {
    /// The key in the app's scope.
    pub key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help: String,
    /// More words search finds the row by.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    /// The default value; absent when the default is none (a pick).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Json>,
    /// Old keys read while the key holds nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
}

/// One choice of a choice row: the stored word and its label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoiceData {
    pub value: String,
    pub label: String,
}

/// The question an act asks before it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskData {
    pub title: String,
    pub body: String,
    /// The button that runs the act (`Delete all`).
    pub button: String,
}

/// Rows, each read on its own: one this build can't read (a kind it does
/// not know, or a known kind with a field it can't take) reads as
/// [`RowData::Unknown`] and the rest of the page still reads.
fn lenient_rows<'de, D: serde::Deserializer<'de>>(into: D) -> Result<Vec<RowData>, D::Error> {
    let rows = Vec::<Json>::deserialize(into)?;
    Ok(rows
        .into_iter()
        .map(|row| serde_json::from_value(row).unwrap_or(RowData::Unknown))
        .collect())
}

/// Why a page could not be read.
#[derive(Debug, thiserror::Error)]
pub enum PageError {
    /// Not a page at all.
    #[error("not a settings page: {0}")]
    Json(#[from] serde_json::Error),
    /// A page in a format this build can't read right; a newer window can.
    #[error("settings page format {0} is not one this build reads (it reads 1 to {FORMAT})")]
    Format(u32),
}

/// One row, by its `kind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum RowData {
    Switch {
        #[serde(flatten)]
        setting: SettingData,
    },
    Choice {
        #[serde(flatten)]
        setting: SettingData,
        /// `segmented` or `dropdown`.
        style: String,
        choices: Vec<ChoiceData>,
    },
    Time {
        #[serde(flatten)]
        setting: SettingData,
    },
    Amount {
        #[serde(flatten)]
        setting: SettingData,
        min: f64,
        max: f64,
        step: f64,
    },
    Text {
        #[serde(flatten)]
        setting: SettingData,
        /// The most characters it takes.
        limit: usize,
    },
    Model {
        #[serde(flatten)]
        setting: SettingData,
        /// The capability a model needs to be offered (`chat`).
        capability: String,
        /// What none reads as (`Recommended`).
        empty: String,
    },
    List {
        #[serde(flatten)]
        setting: SettingData,
        /// The app's name for the list, handed to it for the items.
        options: String,
    },
    With {
        #[serde(flatten)]
        setting: SettingData,
        /// Shown only while the switch is on.
        #[serde(default, deserialize_with = "lenient_rows")]
        rows: Vec<RowData>,
    },
    Link {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        link: String,
    },
    Act {
        id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        button: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ask: Option<AskData>,
    },
    /// A kind this build does not know. The window leaves it out.
    #[serde(other)]
    Unknown,
}

impl RowData {
    /// The setting the row shows, if it shows one.
    pub fn setting(&self) -> Option<&SettingData> {
        match self {
            Self::Switch { setting }
            | Self::Choice { setting, .. }
            | Self::Time { setting }
            | Self::Amount { setting, .. }
            | Self::Text { setting, .. }
            | Self::Model { setting, .. }
            | Self::List { setting, .. }
            | Self::With { setting, .. } => Some(setting),
            Self::Link { .. } | Self::Act { .. } | Self::Unknown => None,
        }
    }
}

impl PageData {
    /// Read a page from JSON text. A page of a format above [`FORMAT`],
    /// or of none, is refused rather than drawn wrong.
    pub fn from_json(text: &str) -> Result<Self, PageError> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let Format { format } = serde_json::from_str(text)?;
        if format == 0 || format > FORMAT {
            return Err(PageError::Format(format));
        }
        Ok(serde_json::from_str(text)?)
    }

    /// The page as JSON text. A number reads back as the same `f64` only
    /// to the last digit or so: a page carries amounts like `0.5` and
    /// `12`, not values that need every bit.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a page is always JSON")
    }

    /// Every row, those inside a switch's `rows` after it, `last` included.
    pub fn rows(&self) -> Vec<&RowData> {
        fn walk<'a>(rows: &'a [RowData], into: &mut Vec<&'a RowData>) {
            for row in rows {
                into.push(row);
                if let RowData::With { rows, .. } = row {
                    walk(rows, into);
                }
            }
        }
        let mut all = Vec::new();
        for group in self.groups.iter().chain(self.last.as_ref()) {
            walk(&group.rows, &mut all);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_unknown_kind_and_an_unknown_field_are_read_past() {
        let text = json!({
            "format": 1, "line": "Notes.", "colour": "blue",
            "groups": [{ "title": "Writing", "rows": [
                { "kind": "slider3d", "key": "notes.x", "title": "X" },
                { "kind": "switch", "key": "notes.spell", "title": "Check spelling",
                  "default": true, "since": "2027" }
            ]}]
        })
        .to_string();
        let page = PageData::from_json(&text).unwrap();
        let rows = &page.groups[0].rows;
        assert_eq!(rows[0], RowData::Unknown);
        assert_eq!(rows[1].setting().unwrap().default, Some(json!(true)));
    }

    #[test]
    fn a_known_kind_that_does_not_read_is_left_out_alone() {
        let text = json!({
            "format": 1, "line": "Notes.",
            "groups": [{ "title": "Writing", "rows": [
                { "kind": "amount", "key": "notes.size", "title": "Size", "min": "big" },
                { "kind": "with", "key": "notes.sync", "title": "Sync", "default": false,
                  "rows": [{ "kind": "text", "key": "notes.name", "title": "Name" }] },
                { "kind": "switch", "key": "notes.spell", "title": "Check spelling" }
            ]}]
        })
        .to_string();
        let page = PageData::from_json(&text).unwrap();
        let rows = &page.groups[0].rows;
        assert_eq!(rows[0], RowData::Unknown);
        let RowData::With { rows: inner, .. } = &rows[1] else {
            panic!("the switch reads: {:?}", rows[1]);
        };
        assert_eq!(inner[0], RowData::Unknown);
        assert!(rows[2].setting().is_some());
    }

    #[test]
    fn a_format_this_build_does_not_read_is_refused() {
        for format in [0, FORMAT + 1] {
            let text = json!({ "format": format, "line": "Notes." }).to_string();
            let error = PageData::from_json(&text).unwrap_err();
            assert!(
                matches!(error, PageError::Format(f) if f == format),
                "{error}"
            );
        }
        let error = PageData::from_json("[1]").unwrap_err();
        assert!(matches!(error, PageError::Json(_)));
    }
}
