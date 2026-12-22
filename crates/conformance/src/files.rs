// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The files interface: an app lists only its own changes in linked
//! folders, and only the window undoes one.
//!
//! No check sends input, so no change is made here: the checks that need
//! a files tool called (a change listed, undone, and an undo that waits
//! for a later change) are not here yet: see `docs/conformance.md`.

use isonomic_proto::files::ListChanges;
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, ErrorCode};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

fn kits(kits: &[&str]) -> Capabilities {
    Capabilities {
        agents: Some(AgentsAccess {
            kits: kits.iter().map(|k| k.to_string()).collect(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn of(app: &str) -> ListChanges {
    ListChanges {
        app: Some(app.into()),
        ..Default::default()
    }
}

/// An app whose manifest names the files kit lists its own changes (none
/// yet) and no other app's; one that does not name it lists nothing; no
/// app undoes; the shell names the app, and an id that is no change of
/// that app's is `not_found`.
pub async fn scoped(target: Target) -> Outcome {
    let own = manifest("files-owner", kits(&["files"]), &[]);
    let other = manifest("files-other", kits(&["files"]), &[]);
    let plain = manifest("files-plain", kits(&[]), &[]);
    let (own_id, other_id) = (own.id.clone(), other.id.clone());
    let owner = target.app(own).await?;
    target.app(other).await?;
    let plain = target.app(plain).await?;
    let denied = ErrorCode::CapabilityDenied;

    let page = ok(
        owner.files().changes(ListChanges::default()).await,
        "an app's own changes",
    )?;
    ensure(page.items.is_empty() && page.next.is_none(), || {
        format!("a new app already has changes: {page:?}")
    })?;
    let named = owner.files().changes(of(&other_id)).await;
    refused(named, denied, "list another app's changes")?;
    let undo = owner.files().undo(&own_id, "no-such-change").await;
    refused(undo, denied, "an app's undo")?;
    let unkitted = plain.files().changes(ListChanges::default()).await;
    refused(unkitted, denied, "list without the files kit")?;

    let shell = target.shell.files();
    let unnamed = shell.changes(ListChanges::default()).await;
    refused(unnamed, ErrorCode::BadRequest, "the shell naming no app")?;
    let page = ok(shell.changes(of(&own_id)).await, "the shell's list")?;
    ensure(page.items.is_empty(), || {
        format!("a new app already has changes: {page:?}")
    })?;
    let unknown = shell.undo(&own_id, "no-such-change").await;
    refused(unknown, ErrorCode::NotFound, "undo a change that is not")
}
