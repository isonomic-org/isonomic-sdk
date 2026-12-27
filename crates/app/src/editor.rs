// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the editor toolkit needs from the engine: shared documents. An app
//! opens a page with `cx.client().documents().open(id)` and gets an
//! [`OpenDocument`], one replica of the page:
//!
//! - [`OpenDocument::take_start`] is what the replica starts from: the
//!   snapshot and the updates logged after it, to import in order.
//! - [`OpenDocument::append`] logs an edit made here and relays it to the
//!   other replicas; [`OpenDocument::send`] relays a frame of the
//!   replicas' own sync protocol and keeps nothing. Each carries at most
//!   [`OpenDocument::FRAME_BUDGET`] bytes.
//! - [`OpenDocument::next`] hands over what the others sent: an
//!   [`Incoming::Update`] to import, or an [`Incoming::Frame`] for the
//!   sync session.
//! - [`OpenDocument::save`] replaces the snapshot once the replica has
//!   imported everything it was handed; [`Documents::checkpoint`] keeps a
//!   named version.
//!
//! The bytes are the editor's own replicated format and the SDK never
//! reads them, so the SDK links no editor code. The adapter that makes an
//! [`OpenDocument`] the editor's transport lives with the code that links
//! both. See `docs/interfaces/documents.md`.

pub use isonomic_client::{Documents, Incoming, OpenDocument, Start};
pub use isonomic_proto::documents::{Checkpoint, DocumentInfo, Update};
