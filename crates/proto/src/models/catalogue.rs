// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the catalogue says of a model beyond `models.info`: its kind and
//! jobs, its maker, its links and its licence terms. The maker itself, its
//! links and logo are [`crate::makers`], shared with the connectors.
//!
//! Kinds, jobs and link types are strings, so a newer engine's words never
//! fail to decode; the window shows what it knows and leaves out the rest.
//! The one closed list here (`Commercial`) reads an unknown word as
//! `Unrecognized`.

use serde::{Deserialize, Serialize};

use crate::makers::Link;

/// Whether the licence allows commercial use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Commercial {
    Yes,
    /// Allowed within limits, which `conditions` names.
    Limits,
    No,
    #[serde(other)]
    Unrecognized,
}

/// What a model's licence lets a person do, in the words of the licence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct LicenceTerms {
    /// The licence's own name, as `license` gives it (`Apache-2.0`).
    pub name: String,
    /// The licence text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub commercial: Commercial,
    /// The conditions the licence sets, in a sentence or two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<String>,
    /// Regions the licence grants no rights in, as the licence names them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_regions: Vec<String>,
}

impl LicenceTerms {
    /// Terms with no url, conditions or excluded regions.
    pub fn new(name: impl Into<String>, commercial: Commercial) -> Self {
        Self {
            name: name.into(),
            url: None,
            commercial,
            conditions: None,
            excluded_regions: Vec::new(),
        }
    }
}

/// What the engine's catalogue records of a model, beyond `models.info`:
/// flattened into its `CatalogueEntry`. Every fact is optional; one the
/// engine does not know is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFacts {
    /// What a person looks for: `text`, `search`, `speech`, `voice`,
    /// `music`, `image`, `video`, `vision`, `3d`, `biology`, or a word a
    /// newer engine adds. The window groups the list by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// What an app can ask of it (`chat`, `embeddings`, `rerank`,
    /// `transcription`, `speech_detection` ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<String>,
    /// Who trained it, by id: `makers.get` gives its name, links and logo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker: Option<String>,
    /// Its own addresses, one button each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// What its licence allows, beyond the name `license` gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence_terms: Option<LicenceTerms>,
    /// The languages it reads or speaks, as ISO 639-1 codes (`en`, `zh`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// When its maker published the weights, as `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<String>,
}
