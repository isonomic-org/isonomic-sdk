// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The shared interface: copies of one artifact's state hear each other,
//! keep the greater stamp, and stay inside their app.
//!
//! Each run opens an artifact id of its own, so state an engine kept from
//! an earlier run is never read.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use isonomic_client::SharedCopy;
use isonomic_proto::agents::ArtifactId;
use isonomic_proto::shared_state::{Stamp, StateWrite, WriteKind};
use isonomic_proto::{Capabilities, ErrorCode};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

fn fresh(name: &str) -> ArtifactId {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let id = format!(
        "conformance-{name}-{}-{}",
        std::process::id(),
        now.as_nanos()
    );
    id.as_str().into()
}

fn set(copy: &SharedCopy, path: &str, value: serde_json::Value, clock: u64) -> StateWrite {
    let replica = copy.replica();
    let write = serde_json::json!({
        "path": [path], "value": value, "kind": WriteKind::Set,
        "stamp": Stamp { clock, replica },
    });
    serde_json::from_value(write).expect("a write")
}

/// Two copies get numbers of their own and hear each other's writes, not
/// their own; of two crossing writes the greater stamp is kept and the
/// other is not passed on; a copy opened later gets what still counts.
pub async fn live(target: Target) -> Outcome {
    let app = target
        .app(manifest("shared-live", Capabilities::default(), &[]))
        .await?;
    let artifact = fresh("live");
    let one = ok(app.shared().open(&artifact).await, "open")?;
    let two = ok(app.shared().open(&artifact).await, "open again")?;
    ensure(one.replica() != two.replica(), || {
        format!("both copies got replica {}", one.replica())
    })?;
    // Made at the same clock before either heard the other: the greater
    // replica number wins, whichever arrives last.
    let (mut low, mut high) = match one.replica() < two.replica() {
        true => (one, two),
        false => (two, one),
    };
    let wins = set(&high, "seats", 2.into(), 5);
    let loses = set(&low, "seats", 1.into(), 5);
    ok(high.write(vec![wins.clone()]).await, "write")?;
    ok(low.write(vec![loses]).await, "a crossing write")?;
    let heard = tokio::time::timeout(Duration::from_secs(5), low.next()).await;
    ensure(
        matches!(&heard, Ok(Some(w)) if w == std::slice::from_ref(&wins)),
        || format!("the other copy heard {heard:?}"),
    )?;
    // The writer hears nothing back, and nobody hears the losing write.
    let back = tokio::time::timeout(Duration::from_millis(200), high.next()).await;
    ensure(back.is_err(), || format!("the writer heard {back:?}"))?;
    let late = ok(app.shared().open(&artifact).await, "a late copy")?;
    ensure(late.writes() == std::slice::from_ref(&wins), || {
        format!("a late copy got {:?}", late.writes())
    })
}

/// An app's artifacts are its own: another app's same id is another
/// artifact, naming another app is `capability_denied`, and a write under
/// another copy's number is `bad_request`.
pub async fn scoped(target: Target) -> Outcome {
    let one = manifest("shared-one", Capabilities::default(), &[]);
    let two = manifest("shared-two", Capabilities::default(), &[]);
    let one_id = one.id.clone();
    let one = target.app(one).await?.shared();
    let two = target.app(two).await?.shared();
    let artifact = fresh("scoped");
    let mine = ok(one.open(&artifact).await, "open")?;
    ok(
        mine.write(vec![set(&mine, "x", 1.into(), 1)]).await,
        "write",
    )?;
    let theirs = ok(two.open(&artifact).await, "another app's same id")?;
    ensure(theirs.writes().is_empty(), || {
        format!("apps share state: {:?}", theirs.writes())
    })?;
    let named = two.of(&one_id).open(&artifact).await;
    refused(named, ErrorCode::CapabilityDenied, "another app's artifact")?;
    let other = ok(one.open(&artifact).await, "a second copy")?;
    let forged = set(&other, "x", 2.into(), 2);
    refused(
        mine.write(vec![forged]).await,
        ErrorCode::BadRequest,
        "a write under another copy's number",
    )
}
