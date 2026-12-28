// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared documents (`docs/interfaces/documents.md`): two replicas of one
//! document, on two connections, hear each other's updates and frames, and
//! a snapshot saved through one is where the next replica starts.

use std::time::Duration;

use isonomic_client::{AppClient, Client, Incoming, OpenDocument, Options};
use isonomic_proto::documents::{DocumentsAccess, ReadAfter, Update};
use isonomic_proto::manifest::BlobAccess;
use isonomic_proto::{Bytes, Call, Capabilities, ErrorCode};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

const WAIT: Duration = Duration::from_secs(5);
/// How long a replica listens for a frame of its own that must not come.
const QUIET: Duration = Duration::from_millis(300);

fn capabilities() -> Capabilities {
    Capabilities {
        blobs: Some(BlobAccess { max_bytes: None }),
        documents: Some(DocumentsAccess {}),
        ..Default::default()
    }
}

/// What `replica` hears next, within [`WAIT`].
async fn heard(replica: &mut OpenDocument, what: &str) -> Result<Incoming, String> {
    match tokio::time::timeout(WAIT, replica.next()).await {
        Ok(Some(incoming)) => Ok(incoming),
        Ok(None) => Err(format!("{what}: the stream ended ({:?})", replica.ended())),
        Err(_) => Err(format!("{what}: nothing within {WAIT:?}")),
    }
}

/// Two replicas relay updates and frames to each other, with sequence
/// numbers from 1, and a frame never comes back to its sender. A save
/// folds the log, so the next replica starts from the snapshot alone; an
/// update from before the save is `document_compacted` to read, and a save
/// behind the stored one is `document_stale`.
pub async fn relay(target: Target) -> Outcome {
    let spec = manifest("documents", capabilities(), &[]);
    let token = ok(target.shell.grant(spec).await, "grant")?;
    let other = Client::start(
        &tokio::runtime::Handle::current(),
        target.connector.clone(),
        Options::new("isonomic-conformance-second-replica"),
    );
    let (here, there) = (target.shell.scoped(token.clone()), other.scoped(token));
    let document = ok(here.documents().create("conformance").await, "create")?;
    let result = replicas(&here, &there, &document.id).await;
    let deleted = ok(here.documents().delete(&document.id).await, "delete");
    drop(there);
    drop(other);
    result.and(deleted)
}

async fn replicas(here: &AppClient, there: &AppClient, id: &str) -> Outcome {
    let (one, two) = (here.documents(), there.documents());
    let id = id.to_string();
    let mut first = ok(one.open(&id).await, "open the first replica")?;
    let mut second = ok(two.open(&id).await, "open the second replica")?;
    ensure(first.take_start().snapshot.is_empty(), || {
        "a new document has a snapshot".into()
    })?;
    let seq = ok(first.append(b"edit").await, "append")?;
    ensure(seq == 1, || format!("the first update is seq {seq}"))?;
    let update = Incoming::Update(Update {
        seq: 1,
        data: Bytes(b"edit".to_vec()),
    });
    let got = heard(&mut second, "the second replica").await?;
    ensure(got == update, || {
        format!("the second replica heard {got:?}")
    })?;
    ok(second.send(b"cursor").await, "send")?;
    let got = heard(&mut first, "the first replica").await?;
    ensure(got == Incoming::Frame(b"cursor".to_vec()), || {
        format!("the first replica heard {got:?}")
    })?;
    let echo = tokio::time::timeout(QUIET, second.next()).await;
    ensure(echo.is_err(), || {
        format!("the sender heard {echo:?} after its own frame")
    })?;
    let saved = ok(first.save(b"whole").await, "save")?;
    ensure(saved.through == 1, || {
        format!("saved through {}", saved.through)
    })?;
    refused(
        one.save(&id, b"older", 0).await,
        ErrorCode::DocumentStale,
        "a save behind the stored one",
    )?;
    let after = ReadAfter {
        id: id.clone(),
        after: 0,
    };
    refused(
        here.call(Call::DocumentsUpdates(after)).await,
        ErrorCode::DocumentCompacted,
        "an update from before the save",
    )?;
    let mut third = ok(two.open(&id).await, "open after the save")?;
    let start = third.take_start();
    ensure(
        start.snapshot == b"whole" && start.updates.is_empty(),
        || format!("a replica opened after the save started from {start:?}"),
    )?;
    Ok(())
}
