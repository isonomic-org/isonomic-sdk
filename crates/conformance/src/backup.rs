// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The backup interface: its state reads the same however it is asked,
//! and a folder that is not a full path is refused before anything is
//! kept or read. The checks save nothing and restore nothing.

use isonomic_proto::backup::{Configure, Destination, ListSnapshots, Restore};
use isonomic_proto::{Call, ErrorCode};

use crate::{ensure, ok, refused, Outcome, Target};

/// `backup.get` and a `backup.configure` that changes nothing answer the
/// same settings. Progress and the next time may move between the two.
pub async fn state(target: Target) -> Outcome {
    let backup = target.shell.backup();
    let first = ok(backup.get().await, "backup.get")?;
    let same = ok(backup.configure(Configure::default()).await, "configure {}")?;
    let kept = |b: &isonomic_proto::backup::Backup| (b.destination.clone(), b.automatic, b.every);
    ensure(kept(&same) == kept(&first), || {
        format!("configure {{}} answered {same:?}, get {first:?}")
    })
}

/// A relative folder, or one that steps out with `..`, is `bad_request`
/// on every call that names one, and the destination stays as it was.
pub async fn checked(target: Target) -> Outcome {
    let backup = target.shell.backup();
    let before = ok(backup.get().await, "backup.get")?;
    let bad = ErrorCode::BadRequest;
    let configure = Call::BackupConfigure(Configure {
        destination: Some(Destination::Folder {
            path: "Backups".into(),
        }),
        ..Default::default()
    });
    refused(target.shell.call(configure).await, bad, "a relative folder")?;
    let list = Call::BackupSnapshots(ListSnapshots {
        folder: Some("/conformance/../none".into()),
    });
    refused(target.shell.call(list).await, bad, "a folder with ..")?;
    let restore = Call::BackupRestore(Restore {
        folder: "conformance-none".into(),
        backup: "conformance-none".into(),
        number: 1,
    });
    refused(target.shell.call(restore).await, bad, "a relative restore")?;
    let after = ok(backup.get().await, "backup.get again")?;
    ensure(after.destination == before.destination, || {
        format!("the destination moved to {:?}", after.destination)
    })
}
