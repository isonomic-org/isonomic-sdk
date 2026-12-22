// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's memory rules that need no state: its never-store
//! stand-in, its search, its cursors and its revision hashes.

use isonomic_proto::memory::Memory;
use isonomic_proto::{ErrorCode, WireError};
use sha2::{Digest, Sha256};

use super::error;

/// The test engine's stand-in for the host's never-store detectors: a run
/// of twelve or more digits, spaces and dashes apart, is a card or account
/// number. The engine runs the host's own detectors instead.
pub(super) fn never_store(text: &str) -> Result<(), WireError> {
    let mut digits = 0;
    for c in text.chars() {
        match c {
            '0'..='9' => digits += 1,
            ' ' | '-' => {}
            _ => digits = 0,
        }
        if digits >= 12 {
            let message =
                "That looks like a card or account number, which is never saved to memory.";
            return Err(error(ErrorCode::MemoryRefused, message));
        }
    }
    Ok(())
}

/// A cursor: the sort key of the last memory on a page.
pub(super) fn cursor(memory: &Memory) -> String {
    format!("c-{}-{}", memory.updated_at, memory.id.as_str())
}

fn after_cursor(after: Option<&str>) -> Result<Option<(u64, String)>, WireError> {
    let Some(after) = after else {
        return Ok(None);
    };
    let parsed = after.strip_prefix("c-").and_then(|rest| {
        let (at, id) = rest.split_once('-')?;
        Some((at.parse().ok()?, id.to_string()))
    });
    parsed
        .map(Some)
        .ok_or_else(|| error(ErrorCode::BadRequest, "not a cursor from this engine"))
}

/// Every word of `query` is in `text`, case aside.
pub(super) fn matches(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

/// SHA-256 over the salt and the text, in lowercase hex.
pub(super) fn hash(salt: &[u8; 16], text: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(salt);
    digest.update(text.as_bytes());
    digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One page of `items`, after `after`.
pub(super) fn page<T>(
    items: impl Iterator<Item = T>,
    key: impl Fn(&T) -> &Memory,
    after: Option<&str>,
    limit: usize,
) -> Result<(Vec<T>, Option<String>), WireError> {
    let after = after_cursor(after)?;
    let mut rest = items.skip_while(|item| {
        let memory = key(item);
        after
            .as_ref()
            .is_some_and(|(at, id)| (memory.updated_at, memory.id.as_str()) >= (*at, id.as_str()))
    });
    let items: Vec<T> = rest.by_ref().take(limit).collect();
    let next = match rest.next() {
        Some(_) => items.last().map(|item| cursor(key(item))),
        None => None,
    };
    Ok((items, next))
}
