// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Optional local document search on a dedicated, host-authenticated stream.
//!
//! The host selects the workspace and supplies a connection already scoped
//! to one installation. Use a blocking worker for negotiation and queries.
//! Do not send these frames to the engine socket or reuse a window stream.
//! If the host offers no dedicated stream, retain local application search.
//! Discard quotes, cursors and references on revocation or workspace change.
//!
//! Enable the `cortex` feature of `isonomic-client` on Unix. The optional
//! client dependency is distributed separately under GPL-3.0-only.

pub use isonomic_cortex_client::{
    Client, Cursor, EvidenceRef, Failure, KnowledgeV1, Limits, Page, Pending, Query, UntrustedQuote,
};

/// Negotiate the current protocol on a new authenticated session. No request
/// is sent over the SDK's existing engine, app or window connections.
pub fn connect(stream: std::os::unix::net::UnixStream) -> Result<Client, Failure> {
    Client::negotiate(stream, 1)
}
