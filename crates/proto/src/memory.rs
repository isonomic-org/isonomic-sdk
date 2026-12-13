// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `memory` interface: the short, person-readable things the person
//! asked Isonomic to remember, kept by the engine and placed in agent
//! sessions by its host.
//!
//! A model saves a memory only through the host's own memory tools, which
//! check the person's words as evidence; those tools are never on this
//! wire. This interface is the person's: the window's editor lists,
//! searches, edits and forgets every memory, and an app reaches its own
//! scope (and the person's, when its manifest asks for it). An app's add,
//! edit, forget and reset need a user-action token, so nothing a model
//! writes reaches the store through an app.
//!
//! Everything a client decodes here is tolerant: a value from a newer
//! engine decodes as `unrecognized`, or as harness-core's `Other`.

use serde::{Deserialize, Serialize};

pub use harness_core::{MemoryId, MemoryRef};

use crate::agents::{AppId, Seq, SessionId};
use crate::{ErrorCode, WireError};

/// User, app or agent: harness-core's scope kind, an open enum.
pub type ScopeKind = harness_core::MemoryScope;

/// Created, revised or deleted: harness-core's, an open enum.
pub type MemoryOp = harness_core::MemoryOp;

/// The longest memory text the engine keeps, in bytes.
pub const MAX_TEXT_BYTES: usize = 2048;

/// The longest search query, in bytes.
pub const MAX_QUERY_BYTES: usize = 256;

/// The longest container name, in bytes.
pub const MAX_CONTAINER_BYTES: usize = 128;

/// Memories in one page when `limit` is absent.
pub const DEFAULT_PAGE: u32 = 50;

/// The most memories in one page.
pub const MAX_PAGE: u32 = 200;

/// What a memory is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum MemoryKind {
    /// Something true about the person ("Lives in Buffalo").
    Fact,
    /// How the person likes things done ("Answer briefly"). Placed ahead of
    /// facts in a session.
    Preference,
    /// A standing instruction ("Always reply in French").
    Instruction,
    /// A kind from a newer engine.
    #[serde(other)]
    Unrecognized,
}

/// Who wrote a memory's current revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum MemoryOrigin {
    /// A model, through the host's memory tools, on the person's words in
    /// a session (`source` says where).
    Model,
    /// The person, in the window's editor or an app's own controls.
    Person,
    /// An origin from a newer engine.
    #[serde(other)]
    Unrecognized,
}

/// Whose memory. `user` is about the person, read by the window and by
/// every app whose manifest asks for it; `app` is one app's own, optionally
/// split into containers (a project, say); `agent` is not on the wire yet.
///
/// In a call, an app's `{"kind":"app"}` is its own scope; only the shell
/// names `app`. In a reply, an app scope always names its `app`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Scope {
    pub kind: ScopeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
    /// One part of an app's scope. Only with `kind: app`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
}

impl Scope {
    /// The person's own scope.
    pub fn user() -> Self {
        Self {
            kind: ScopeKind::User,
            app: None,
            container: None,
        }
    }

    /// The calling app's own scope.
    pub fn own() -> Self {
        Self {
            kind: ScopeKind::App,
            app: None,
            container: None,
        }
    }

    /// The scope of `app`, as the shell names it.
    pub fn app(app: impl Into<String>) -> Self {
        Self {
            app: Some(AppId::new(app)),
            ..Self::own()
        }
    }

    /// The same scope, narrowed to one container.
    pub fn container(mut self, container: impl Into<String>) -> Self {
        self.container = Some(container.into());
        self
    }

    /// Whether the shape is one the engine takes: a container only in an
    /// app scope, never empty or over [`MAX_CONTAINER_BYTES`], and no app
    /// named in the person's scope. `bad_request` otherwise.
    pub fn check(&self) -> Result<(), WireError> {
        let bad = |why: &str| Err(WireError::new(ErrorCode::BadRequest, why));
        match (&self.kind, &self.app, &self.container) {
            (ScopeKind::User, Some(_), _) => bad("the person's scope names no app"),
            (ScopeKind::User, _, Some(_)) => bad("only an app scope has containers"),
            (_, _, Some(c)) if c.trim().is_empty() => bad("a container needs a name"),
            (_, _, Some(c)) if c.len() > MAX_CONTAINER_BYTES => bad("the container name is long"),
            _ => Ok(()),
        }
    }

    /// Whether a memory stored in `stored` is in this scope: the same kind,
    /// the same app when this names one, and the same container when this
    /// names one (an app scope without a container takes all of them).
    pub fn holds(&self, stored: &Scope) -> bool {
        self.kind == stored.kind
            && (self.app.is_none() || self.app == stored.app)
            && (self.container.is_none() || self.container == stored.container)
    }
}

/// Where a model saved a memory from: the `user` event whose words are the
/// evidence. Purging the session keeps the memory, and opening the source
/// then answers `not_found`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySource {
    pub session: SessionId,
    pub seq: Seq,
}

/// One memory at its current revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    pub id: MemoryId,
    /// From 1; each edit adds one.
    pub revision: u32,
    /// The revision's salted hash, as in a session's `memory_ref` block.
    pub hash: String,
    pub text: String,
    pub kind: MemoryKind,
    pub scope: Scope,
    pub origin: MemoryOrigin,
    /// When it was first saved, in milliseconds since the Unix epoch.
    pub created_at: u64,
    /// When its current revision was saved.
    pub updated_at: u64,
    /// Where a model first saved it, kept across edits; absent for what
    /// the person added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<MemorySource>,
}

impl Memory {
    /// The reference a session records for this revision.
    pub fn reference(&self) -> MemoryRef {
        MemoryRef {
            id: self.id.clone(),
            revision: self.revision,
            hash: self.hash.clone(),
        }
    }
}

/// One kept revision of a memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    pub revision: u32,
    pub hash: String,
    pub text: String,
    pub recorded_at: u64,
}

/// Answer to `memory.get`: the memory and every revision still kept,
/// oldest first; the last is the current one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryDetail {
    pub memory: Memory,
    pub revisions: Vec<Revision>,
}

/// Answer to `memory.list`: newest change first, or best match first with
/// a `query`. `next` is the cursor for the page after, absent on the last.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryPage {
    pub items: Vec<Memory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// Answer to `memory.export`: whole memories with their revisions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPage {
    pub items: Vec<MemoryDetail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// Answer to `memory.resolve`: the text of the revision a reference names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved {
    pub text: String,
    /// Whether it is still the memory's current revision.
    pub current: bool,
}

/// One change to the store, on a `memory.subscribe` stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryChange {
    /// `created`, `revised` or `deleted`; a reset sends one `deleted` per
    /// memory.
    pub op: MemoryOp,
    pub id: MemoryId,
    pub scope: Scope,
    /// The memory as it now is; absent for `deleted`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<Memory>,
}

/// The person's memory switches. Answer to `memory.settings` and
/// `memory.configure`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySettings {
    /// Whether agent sessions use memory and are offered the memory tools.
    /// Off keeps what is saved, and the editor still reaches it.
    pub enabled: bool,
}

/// Params of `memory.list`. Every field narrows; `{}` is every memory the
/// caller reaches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListMemories {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<MemoryKind>,
    /// Words to search for; the best matches come first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// A `next` cursor from an earlier page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// At most [`MAX_PAGE`]; [`DEFAULT_PAGE`] when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Params of `memory.get`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetMemory {
    pub id: MemoryId,
}

/// Params of `memory.add`: the person's own words, saved with origin
/// `person`. The same text (by [`normalized`]) already in the same scope
/// answers that memory instead of a second one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddMemory {
    pub text: String,
    pub kind: MemoryKind,
    pub scope: Scope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_action: Option<String>,
}

/// Params of `memory.edit`: a new revision. `text` or `kind` absent keeps
/// it; nothing changed adds no revision.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditMemory {
    pub id: MemoryId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<MemoryKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_action: Option<String>,
}

/// Params of `memory.forget`: the memory, every revision and its salts.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetMemory {
    pub id: MemoryId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_action: Option<String>,
}

/// Params of `memory.reset`: forget every memory in one scope.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetMemories {
    pub scope: Scope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_action: Option<String>,
}

/// Params of `memory.resolve`: the text a session's `memory_ref` names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveMemory {
    #[serde(rename = "ref")]
    pub reference: MemoryRef,
}

/// Params of `memory.subscribe`: changes in `scope`, else in every scope
/// the caller reaches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscribeMemory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
}

/// Params of `memory.export`, shell only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportMemories {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// Params of `memory.settings`, shell only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetMemorySettings {}

/// Params of `memory.configure`, shell only: each field present changes
/// that switch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigureMemory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

/// Params of `memory.user_action`, shell only: the window mints the token
/// for one memory write by `app` when the person acts in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MintMemoryAction {
    pub app: AppId,
}

macro_rules! debug_without_token {
    ($name:ident { $($field:ident),* }) => {
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name))
                    $(.field(stringify!($field), &self.$field))*
                    .field("user_action", &crate::agents::hidden(&self.user_action))
                    .finish()
            }
        }
    };
}

debug_without_token!(AddMemory { text, kind, scope });
debug_without_token!(EditMemory { id, text, kind });
debug_without_token!(ForgetMemory { id });
debug_without_token!(ResetMemories { scope });

/// The text as the engine compares it for "the same memory": trimmed,
/// runs of whitespace as one space, lower case.
pub fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// A memory's text as the engine takes it: not blank (`bad_request`) and
/// at most [`MAX_TEXT_BYTES`] (`too_large`).
pub fn check_text(text: &str) -> Result<(), WireError> {
    if text.trim().is_empty() {
        return Err(WireError::new(ErrorCode::BadRequest, "a memory needs text"));
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(crate::auth::too_large(
            text.len() as u64,
            MAX_TEXT_BYTES as u64,
        ));
    }
    Ok(())
}

/// A search query as the engine takes it: at most [`MAX_QUERY_BYTES`].
pub fn check_query(query: &str) -> Result<(), WireError> {
    match query.len() > MAX_QUERY_BYTES {
        true => Err(crate::auth::too_large(
            query.len() as u64,
            MAX_QUERY_BYTES as u64,
        )),
        false => Ok(()),
    }
}

/// The page size a `limit` asks for: [`DEFAULT_PAGE`] when absent, never
/// 0 or over [`MAX_PAGE`].
pub fn page_size(limit: Option<u32>) -> usize {
    limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE) as usize
}

#[cfg(test)]
#[path = "memory_tests.rs"]
mod tests;
