// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `connections.catalogue`: the tool servers the engine's catalogue offers,
//! each with what a person reads before connecting it (its maker, a plain
//! description, what it reads and changes, how it signs in) and whether
//! this version of the engine can connect it yet.
//!
//! Open-ended words (kind, category, sign-in, status, link types) are
//! strings, so a newer engine's words never fail to decode; the window
//! shows what it knows and leaves out the rest. `Availability` reads an
//! unknown state as `Unrecognized`.

use serde::{Deserialize, Serialize};

use super::Server;
use crate::makers::{Link, MakerLogo};

/// Params of `connections.catalogue`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListCatalogue {}

/// One tool server the catalogue offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CatalogueConnector {
    /// Stable catalogue key: the `key` of `connections.add`, and the key
    /// of a product's own logo image.
    pub key: String,
    /// The product's name, shown to a person.
    pub name: String,
    /// Where it runs: the `server` of `connections.add`. For a server with
    /// an address per region, the first of `regions`.
    pub server: Server,
    /// For a server with an address per region, each one the person picks
    /// from, in order; `server` is the first. Empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<Region>,
    /// How a remote server is reached: `http`, `sse`, or a word a newer
    /// engine adds. Absent for one that is not remote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    #[serde(flatten)]
    pub facts: ConnectorFacts,
    pub availability: Availability,
}

impl CatalogueConnector {
    /// A connector with no facts.
    pub fn new(
        key: impl Into<String>,
        name: impl Into<String>,
        server: Server,
        availability: Availability,
    ) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            server,
            regions: Vec::new(),
            transport: None,
            facts: ConnectorFacts::default(),
            availability,
        }
    }
}

/// One of a connector's regional addresses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    /// What the person picks, such as `US` or `EU`.
    pub name: String,
    pub url: String,
}

/// What the catalogue records of a connector, flattened into its
/// `CatalogueConnector`. Every fact is optional; one the engine does not
/// know is left out, and the window hides what it would have drawn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorFacts {
    /// Who makes it, by id: `makers.get` gives its name, links and logo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker: Option<String>,
    /// `official` (the product's own company), `community`, `reference`
    /// (the protocol project's examples), or a word a newer engine adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The window's group for it, in words: `Developer tools`,
    /// `Productivity` ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// One line, at most 80 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// Two or three plain sentences, with any catch (admin approval, a
    /// paid plan).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// What it can read, in short phrases.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<String>,
    /// What it can change, in short phrases: what will ask for approval.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
    /// How a person signs in: `browser`, `browser-registered-app`,
    /// `token`, `account-address`, `none`, or a word a newer engine adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<String>,
    /// A sentence on the sign-in, shown as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in_note: Option<String>,
    /// `free`, or the plan it needs, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_needed: Option<String>,
    /// Its addresses, one button each: `website`, `docs`, `source`,
    /// `licence`, `privacy`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// The server code's SPDX id, or words such as `hosted, closed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence: Option<String>,
    /// `generally available`, `beta`, `preview`, `archived`, or a word a
    /// newer engine adds. Absent when the maker says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The product's own mark (Gmail, Jira), when it has one apart from
    /// its maker's: whether it may be shown. The window keeps the image,
    /// keyed by the connector's `key`; without one it draws the maker's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_logo: Option<MakerLogo>,
}

/// Whether this version of the engine can connect it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Availability {
    /// `connections.add` takes it.
    Available,
    /// Listed but refused for now; `reason` says why, to show as given.
    ComingSoon { reason: String },
    /// A state from a newer engine: show it as not available.
    #[serde(other)]
    Unrecognized,
}

impl Availability {
    pub fn is_available(&self) -> bool {
        matches!(self, Availability::Available)
    }
}
