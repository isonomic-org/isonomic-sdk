// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Wire types for the Isonomic engine API, protocol version 0. How the
//! messages travel: [`ClientMessage`] and [`frame`].

pub mod account;
pub mod agent;
pub mod agents;
pub mod auth;
pub mod backup;
pub mod blobs;
mod call;
mod calls;
mod calls_shell;
pub mod connections;
pub mod documents;
mod error;
pub mod events;
pub mod files;
pub mod frame;
pub mod identity;
#[cfg(feature = "tokio")]
pub mod io;
mod json;
pub mod lenient;
pub mod link;
pub mod locate;
pub mod makers;
pub mod manifest;
pub mod memory;
mod messages;
pub mod models;
pub mod permissions;
pub mod providers;
pub mod remote;
mod reply;
pub mod settings;
pub mod settings_page;
pub mod shared_state;
pub mod skills;
pub mod sql;
pub mod system;
pub mod usage;
pub mod wallet;

pub use blobs::{BlobInfo, Bytes};
pub use call::Call;
pub use error::{ErrorCode, WireError};
pub use events::AppEvent;
pub use json::Json;
pub use manifest::{Capabilities, Manifest, Token};
pub use messages::{negotiate, ClientMessage, Outcome, ServerMessage};
pub use models::{
    MemoryRefusal, Message, ModelChunk, ModelDetail, ModelInfo, StopReason, StreamRequest,
};
pub use reply::{Event, Reply, SubscriptionEndReason, SubscriptionEnded};
pub use sql::{Rows, SqlValue};
pub use system::{HardwareProfile, ServiceState, ServiceStatus, SystemStatus};

/// The protocol version this crate describes.
pub const PROTOCOL_VERSION: u32 = 0;

/// Largest frame either side accepts.
pub const MAX_FRAME_BYTES: usize = 1 << 20;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_apps;
