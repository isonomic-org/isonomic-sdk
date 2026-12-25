// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `models.catalogue` and `models.remove` in the in-memory engine: the
//! window's model setup, derived from the fake models.
//!
//! The catalogue lists every local fake model, installed or not, with the
//! state `models.info` gives it. A model fits unless the memory gate
//! refuses it or its file is larger than the machine's memory; then
//! `required_bytes` is what the gate asked for, or the file size.
//!
//! What a test sets with `catalogue_facts` (kind, jobs, maker, links,
//! licence terms, languages, release date) is added to a model's entry;
//! `models.maker` answers the makers `add_maker` set.

use std::collections::HashMap;

use isonomic_proto::models::{
    CatalogueEntry, LicenceTerms, Link, Maker, MemoryRefusal, ModelDetail, ModelState,
};
use isonomic_proto::{Call, ErrorCode, Reply, WireError};

use crate::downloads::{recommended_id, state_of};
use crate::models::FakeModels;
use crate::State;

/// The catalogue's facts about one model, beyond `models.info`. Each is
/// copied to its field of the model's `CatalogueEntry`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogueFacts {
    pub kind: Option<String>,
    pub jobs: Vec<String>,
    pub maker: Option<String>,
    pub links: Vec<Link>,
    pub licence_terms: Option<LicenceTerms>,
    pub languages: Vec<String>,
    pub released: Option<String>,
}

/// The test engine's facts and makers.
#[derive(Default)]
pub(crate) struct Shelf {
    facts: HashMap<String, CatalogueFacts>,
    makers: Vec<Maker>,
}

impl FakeModels {
    /// What `models.catalogue` adds to a model's entry; replaces what was
    /// set before. A model added later under the same id keeps them.
    pub fn catalogue_facts(&self, id: &str, facts: CatalogueFacts) {
        self.with_model(id, |_| {});
        let mut models = self.state.models.lock().unwrap();
        models.shelf.facts.insert(id.to_string(), facts);
    }

    /// A maker `models.maker` answers; replaces one with the same id.
    pub fn add_maker(&self, maker: Maker) {
        let mut models = self.state.models.lock().unwrap();
        models.shelf.makers.retain(|m| m.id != maker.id);
        models.shelf.makers.push(maker);
    }

    /// The line and publisher `models.catalogue` shows for a model. Unset,
    /// both are absent.
    pub fn describe(&self, id: &str, about: Option<&str>, publisher: Option<&str>) {
        self.with_model(id, |model| {
            model.about = about.map(str::to_string);
            model.publisher = publisher.map(str::to_string);
        });
    }
}

fn catalogue(state: &State) -> Reply {
    let recommended = recommended_id(state);
    let memory = state.downloads.lock().unwrap().profile.total_memory_bytes;
    let models = state.models.lock().unwrap();
    let entries = models
        .models
        .iter()
        .filter(|m| !m.info.remote)
        .map(|m| {
            let detail = ModelDetail {
                info: crate::models::shown(m, recommended.as_deref()),
                size_bytes: m.size_bytes,
                license: Some("Test License".into()),
                state: state_of(state, m),
            };
            let admitted = m.refusal.is_none();
            let mut entry = CatalogueEntry::new(detail, fits(admitted, m.size_bytes, memory));
            entry.about = m.about.clone();
            entry.publisher = m.publisher.clone();
            entry.fit_reason = Some(fit_reason(m.refusal.as_ref(), m.size_bytes, memory));
            entry.required_bytes = required_bytes(m.refusal.as_ref(), m.size_bytes, memory);
            if let Some(facts) = models.shelf.facts.get(&m.info.id).cloned() {
                entry.kind = facts.kind;
                entry.jobs = facts.jobs;
                entry.maker = facts.maker;
                entry.links = facts.links;
                entry.licence_terms = facts.licence_terms;
                entry.languages = facts.languages;
                entry.released = facts.released;
            }
            entry
        })
        .collect();
    Reply::Catalogue(entries)
}

fn fits(admitted: bool, size: Option<u64>, memory: u64) -> bool {
    admitted && size.is_none_or(|size| size <= memory)
}

/// The memory a model that does not fit needs: what the gate asked for,
/// or its file size when that is over the machine's memory.
fn required_bytes(refusal: Option<&MemoryRefusal>, size: Option<u64>, memory: u64) -> Option<u64> {
    match (refusal, size) {
        (Some(refusal), _) => Some(refusal.required_bytes),
        (None, Some(size)) if size > memory => Some(size),
        _ => None,
    }
}

const GIB: u64 = 1 << 30;

/// A sentence on whether this machine suits the model. It names the
/// memory `required_bytes` is weighed against: what the gate found free
/// when it refused, this machine's total otherwise.
fn fit_reason(refusal: Option<&MemoryRefusal>, size: Option<u64>, memory: u64) -> String {
    let have = memory.div_ceil(GIB);
    match (refusal, size) {
        (Some(refusal), _) => format!(
            "It needs about {} GB of memory, and this computer has {} GB free.",
            refusal.required_bytes.div_ceil(GIB),
            refusal.available_bytes.div_ceil(GIB)
        ),
        (None, Some(size)) if size > memory => format!(
            "It needs about {} GB of memory, and this computer has {have} GB.",
            size.div_ceil(GIB)
        ),
        _ => format!("It fits in this computer's {have} GB of memory."),
    }
}

fn remove(state: &State, id: &str) -> Result<Reply, WireError> {
    let mut models = state.models.lock().unwrap();
    let Some(model) = models.models.iter_mut().find(|m| m.info.id == id) else {
        return Err(WireError::new(
            ErrorCode::UnknownModel,
            format!("no model {id}"),
        ));
    };
    if model.info.remote {
        let message = format!("{id} is a remote model; there is no file to remove");
        return Err(WireError::new(ErrorCode::Unsupported, message));
    }
    match state_of(state, model) {
        ModelState::Downloading => Err(WireError::new(
            ErrorCode::DownloadRunning,
            format!("{id} is downloading; cancel the download first"),
        )),
        ModelState::NotInstalled => Err(WireError::new(
            ErrorCode::NotInstalled,
            format!("{id} is not installed"),
        )),
        _ => {
            model.installed = false;
            Ok(Reply::Done {})
        }
    }
}

fn maker(state: &State, id: &str) -> Result<Reply, WireError> {
    let models = state.models.lock().unwrap();
    match models.shelf.makers.iter().find(|m| m.id == id) {
        Some(maker) => Ok(Reply::Maker(maker.clone())),
        None => Err(WireError::new(
            ErrorCode::NotFound,
            format!("no maker {id}"),
        )),
    }
}

/// Answer `models.catalogue`, `models.remove` or `models.maker`. The
/// token check has already kept apps out.
pub(crate) fn answer(state: &State, call: Call) -> Result<Reply, WireError> {
    match call {
        Call::ModelsCatalogue(_) => Ok(catalogue(state)),
        Call::ModelsRemove(request) => remove(state, &request.id),
        Call::ModelsMaker(request) => maker(state, &request.id),
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("the testkit has no method {}", other.method()),
        )),
    }
}
