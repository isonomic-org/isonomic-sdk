// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Who makes a model or a connector, the `makers` interface: one maker
//! record serves both catalogues, so a company's name, links and logo
//! permission are kept once. `makers.get` is the shell's alone, like
//! `models.maker`, which answers the same record.
//!
//! Link types are strings, so a newer engine's words never fail to decode.
//! `LogoPermission` reads an unknown word as `Unrecognized`.

use serde::{Deserialize, Serialize};

/// A typed address on a model, a connector or a maker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// What the address is: `model_card`, `website`, `code`, `paper`,
    /// `announcement`, `hub` (a maker's page on the model hub), `docs`,
    /// `source`, `licence`, `privacy`, or a word a newer engine adds. The window draws a button for the types it
    /// knows and leaves the others out.
    #[serde(rename = "type")]
    pub link_type: String,
    pub url: String,
}

impl Link {
    pub fn new(link_type: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            link_type: link_type.into(),
            url: url.into(),
        }
    }
}

/// Params of `makers.get` and `models.maker`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetMaker {
    /// A `maker` id from a model's or a connector's catalogue facts.
    pub id: String,
}

/// Whether the maker allows its logo to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogoPermission {
    /// The maker said yes to us.
    Granted,
    /// The maker's own published terms allow it.
    OpenTerms,
    NotAsked,
    Refused,
    #[serde(other)]
    Unrecognized,
}

/// A maker's logo: whether it may be shown. The window keeps the images,
/// keyed by the maker's id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MakerLogo {
    pub permission: LogoPermission,
    /// The maker's page with the terms for its marks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terms: Option<String>,
}

/// Who makes a model or a connector: the answer to `makers.get` (and
/// `models.maker`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Maker {
    /// Stable id, the `maker` of a model's or a connector's facts, and the
    /// key of the window's logo image.
    pub id: String,
    /// Name shown to a person.
    pub name: String,
    /// The maker it belongs to, by id, where it has one: `makers.get`
    /// answers it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// Absent when the engine has no logo for this maker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<MakerLogo>,
}

impl Maker {
    /// A maker with no parent, links or logo.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            parent: None,
            links: Vec::new(),
            logo: None,
        }
    }

    /// The window may show the logo: the maker granted it or its terms
    /// allow it. Otherwise it draws the maker's first letter.
    pub fn shows_logo(&self) -> bool {
        self.logo.as_ref().is_some_and(|logo| {
            matches!(
                logo.permission,
                LogoPermission::Granted | LogoPermission::OpenTerms
            )
        })
    }
}
