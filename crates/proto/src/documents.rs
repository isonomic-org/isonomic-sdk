// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared documents (`documents.*`): replicated documents an app opens by
//! id, edits on a replica of its own, and keeps in step with every other
//! replica open on the same document.
//!
//! The engine never reads what a document holds. It keeps, per document,
//! the last saved snapshot, the log of updates sent after it, and named
//! checkpoints, all as opaque bytes in the app's own replicated format.
//! While a document is open the engine relays, to every other replica
//! open on it, each update as it is logged and each frame the replicas'
//! own sync protocol sends (acknowledgements, presence), which it does not
//! keep. Snapshots are larger than a frame, so they travel as blobs.
//!
//! A document belongs to the app that created it; another app gets
//! `unknown_document` for it. The shell reaches every document. See
//! `docs/interfaces/documents.md`.

use serde::{Deserialize, Serialize};

use crate::blobs::{BlobInfo, CHUNK_BYTES};
use crate::{Bytes, Call, ErrorCode, WireError};

/// The largest update or frame one call carries: one blob chunk, so a
/// request stays under the frame limit once encoded.
pub const MAX_PART: u64 = CHUNK_BYTES;
/// The longest `kind`, in bytes.
pub const MAX_KIND: usize = 64;
/// The longest checkpoint `name`, in bytes.
pub const MAX_NAME: usize = 256;
/// The largest checkpoint `version`, in bytes.
pub const MAX_VERSION: usize = 64 * 1024;
/// The most bytes of entries one page (`document_list`,
/// `document_updates`, `document_checkpoints`) carries once encoded as
/// JSON, leaving room under the frame limit for the reply around them.
pub const PAGE_BYTES: usize = 768 * 1024;

/// The `documents` capability of a manifest: the app's own documents.
/// Nothing narrows it yet; fields may come later.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentsAccess {}

/// Params of `documents.create`: a new, empty document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Create {
    /// What the bytes are, in the app's words (`page`, say): lowercase
    /// letters, digits, dots, dashes and underscores, at most [`MAX_KIND`]
    /// bytes. The engine keeps it and lists by it; it reads nothing else.
    pub kind: String,
}

/// Params of `documents.list`: the caller's documents, oldest first, a
/// page at a time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Only documents of this kind; every kind when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The last id of the page before; from the oldest when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// Params naming one document: `documents.open` (open a replica: the
/// last snapshot and a subscription that carries every later update and
/// frame, in one answer) and `documents.delete` (the document, its log
/// and its checkpoints).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentRef {
    pub id: String,
}

/// Params of `documents.updates` and `documents.checkpoints`: a page of
/// the entries numbered after `after`, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadAfter {
    pub id: String,
    /// Entries with a higher number come back; from the first when `0`.
    /// For updates, at least the document's `through`: older ones are in
    /// the snapshot (`document_compacted`).
    #[serde(default)]
    pub after: u64,
}

/// Params of `documents.append` and `documents.send`: bytes for the other
/// replicas of the document `subscription` opened, at most [`MAX_PART`].
/// An append is logged and relayed as a `document_update`; a send is
/// relayed as a `document_frame` and not kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub subscription: u64,
    pub data: Bytes,
}

/// Params of `documents.save`: replace the snapshot, folding the log in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Save {
    pub id: String,
    /// A complete blob of the caller's holding the whole document. A save
    /// that succeeds takes it, and the handle is gone; a refused save
    /// leaves it with the caller.
    pub blob: String,
    /// The last update the snapshot holds, with every update before it.
    /// Updates up to here leave the log; later ones stay. Never below the
    /// document's `through` (`document_stale`) or above its `seq`.
    pub through: u64,
}

/// Params of `documents.checkpoint`: keep a named version in the
/// document's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteCheckpoint {
    pub id: String,
    /// The person's name for it, at most [`MAX_NAME`] bytes, not blank.
    pub name: String,
    /// The app's own bytes for the version, at most [`MAX_VERSION`].
    pub version: Bytes,
}

/// Params of `documents.close`: close a replica the caller opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Close {
    pub subscription: u64,
}

/// A document as the engine keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentInfo {
    /// Opaque, made by the engine, never reused.
    pub id: String,
    pub kind: String,
    /// Bytes in the last saved snapshot; `0` before the first save.
    pub size: u64,
    /// The last update the snapshot holds; `0` before the first save.
    pub through: u64,
    /// The last update logged; `0` before the first append. Sequence
    /// numbers start at 1 and rise by one per update.
    pub seq: u64,
}

/// The `document_list` answer to `documents.list`: one page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentList {
    pub documents: Vec<DocumentInfo>,
    /// More follow the last one here: ask again after its id.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// The `document_opened` answer to `documents.open`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    /// Carries `document_update` and `document_frame` events from now on.
    pub subscription: u64,
    pub document: DocumentInfo,
    /// A blob of the caller's holding the snapshot as it was at the open,
    /// for `blobs.get`; delete it once read. Absent before the first save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<BlobInfo>,
}

/// One logged update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    pub seq: u64,
    pub data: Bytes,
}

/// The `document_updates` answer: one page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatePage {
    pub updates: Vec<Update>,
    /// More updates follow the last one here: ask again after its seq.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// The `document_appended` answer: where the update went in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appended {
    pub seq: u64,
}

/// A named version, as `documents.checkpoint` kept it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Its place in the document's history, from 1.
    pub number: u64,
    pub name: String,
    pub version: Bytes,
    /// The document's `seq` when it was written.
    pub seq: u64,
    /// When, in Unix seconds.
    pub at: u64,
}

/// The `document_checkpoints` answer: one page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoints {
    pub checkpoints: Vec<Checkpoint>,
    /// More follow the last one here: ask again after its number.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// One page of `entries`, oldest first: as many as fit in [`PAGE_BYTES`]
/// once encoded, and never none while any is left. `true` when more are
/// left. Every engine pages the same way.
pub fn page<T: Serialize>(entries: impl IntoIterator<Item = T>) -> (Vec<T>, bool) {
    let mut page = Vec::new();
    let mut bytes: usize = 0;
    let mut left = entries.into_iter().peekable();
    while let Some(entry) = left.peek() {
        // One more for the comma between entries.
        let size = serde_json::to_vec(entry).map_or(usize::MAX, |json| json.len());
        let size = size.saturating_add(1);
        if !page.is_empty() && bytes.saturating_add(size) > PAGE_BYTES {
            break;
        }
        bytes = bytes.saturating_add(size);
        page.push(left.next().expect("peeked"));
    }
    (page, left.peek().is_some())
}

/// A `document_update` event: another replica logged an update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentUpdate {
    pub document: String,
    pub seq: u64,
    pub data: Bytes,
}

/// A `document_frame` event: another replica sent a frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentFrame {
    pub document: String,
    pub data: Bytes,
}

/// The content type of every snapshot blob, either way.
pub const SNAPSHOT_TYPE: &str = "application/octet-stream";

/// Whether `kind` is a kind the engine keeps.
pub fn valid_kind(kind: &str) -> bool {
    crate::events::valid_name(kind, MAX_KIND)
}

/// The checks every engine makes on a documents call before it looks at
/// the document: kinds, sizes and names. `Ok` says nothing of the
/// document, and nothing of a call on another interface.
pub fn check(call: &Call) -> Result<(), WireError> {
    let bad = |message: String| Err(WireError::new(ErrorCode::BadRequest, message));
    let too_large = |size: usize, max: usize| Err(crate::auth::too_large(size as u64, max as u64));
    match call {
        Call::DocumentsCreate(Create { kind }) | Call::DocumentsList(List {
            kind: Some(kind), ..
        })
            if !valid_kind(kind) =>
        {
            bad(format!(
                "kind {kind:?} must be at most {MAX_KIND} bytes of lowercase letters, digits, dots, dashes and underscores"
            ))
        }
        Call::DocumentsAppend(part) | Call::DocumentsSend(part)
            if part.data.0.len() as u64 > MAX_PART =>
        {
            too_large(part.data.0.len(), MAX_PART as usize)
        }
        Call::DocumentsAppend(part) if part.data.0.is_empty() => bad("an empty update".into()),
        Call::DocumentsCheckpoint(write) if write.name.trim().is_empty() => {
            bad("a checkpoint needs a name".into())
        }
        Call::DocumentsCheckpoint(write) if write.name.len() > MAX_NAME => {
            too_large(write.name.len(), MAX_NAME)
        }
        Call::DocumentsCheckpoint(write) if write.version.0.len() > MAX_VERSION => {
            too_large(write.version.0.len(), MAX_VERSION)
        }
        _ => Ok(()),
    }
}

/// `unknown_document`: no such document for this caller, or deleted.
pub fn unknown(id: &str) -> WireError {
    WireError::new(ErrorCode::UnknownDocument, format!("no document {id}"))
}
