// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The backup interface: its state reads the same however it is asked,
//! a folder that is not a full path is refused before anything is kept or
//! read, and a save to a folder comes back. `backup.saved` saves one
//! snapshot to a scratch folder it then deletes, and leaves that folder as
//! the destination, with backups turned off on their own.

use isonomic_proto::backup::{Approve, Configure, Destination, ListSnapshots, Restore, Snapshot};
use isonomic_proto::{Call, ErrorCode};

use crate::scratch::ScratchFolder;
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
/// on every call that names one, and so is a list or a restore that names
/// a folder and Vault both, and an approval that names no computer. The
/// destination stays as it was.
pub async fn checked(target: Target) -> Outcome {
    let backup = target.shell.backup();
    let before = ok(backup.get().await, "backup.get")?;
    let bad = ErrorCode::BadRequest;
    let configure = Call::BackupConfigure(Configure {
        destination: Some(Destination::folder("Backups")),
        ..Default::default()
    });
    refused(target.shell.call(configure).await, bad, "a relative folder")?;
    let list = Call::BackupSnapshots(ListSnapshots {
        folder: Some("/conformance/../none".into()),
        vault: false,
    });
    refused(target.shell.call(list).await, bad, "a folder with ..")?;
    let both = Call::BackupSnapshots(ListSnapshots {
        folder: Some("/conformance".into()),
        vault: true,
    });
    refused(target.shell.call(both).await, bad, "a folder and Vault")?;
    let restore = Call::BackupRestore(Restore {
        folder: Some("conformance-none".into()),
        vault: false,
        backup: "conformance-none".into(),
        number: 1,
        wallet: false,
    });
    refused(target.shell.call(restore).await, bad, "a relative restore")?;
    let approve = Call::BackupApprove(Approve {
        device: String::new(),
    });
    refused(
        target.shell.call(approve).await,
        bad,
        "an approval of no computer",
    )?;
    let after = ok(backup.get().await, "backup.get again")?;
    ensure(after.destination == before.destination, || {
        format!("the destination moved to {:?}", after.destination)
    })
}

/// A save to a folder answers its snapshot, which `backup.get` keeps as
/// the last and the folder then lists. A restore of it is either fetched,
/// then thrown away with `backup.restore_cancel`, or, on a Capsule that
/// holds data, `backup_not_fresh`. Snapshots are compared by their name
/// and number: a folder may count bytes or name computers its own way.
pub async fn saved(target: Target) -> Outcome {
    let backup = target.shell.backup();
    let folder = ScratchFolder::new("backup")?;
    let place = Destination::folder(folder.path());
    let to_folder = Configure {
        destination: Some(place.clone()),
        automatic: Some(false),
        every: None,
    };
    ok(backup.configure(to_folder).await, "set the folder")?;
    let snapshot = ok(backup.now(None).await, "backup.now")?;
    let same = |s: &Snapshot| s.backup == snapshot.backup && s.number == snapshot.number;
    let last = ok(backup.get().await, "backup.get")?.last;
    ensure(last.as_ref().is_some_and(same), || {
        format!("saved {snapshot:?}, the last is {last:?}")
    })?;
    let listed = ok(backup.snapshots(Some(&place)).await, "snapshots there")?;
    ensure(listed.items.first().is_some_and(same), || {
        format!("saved {snapshot:?}, the folder lists {:?}", listed.items)
    })?;
    match backup.restore(&place, &snapshot).await {
        Ok(ready) => {
            // Thrown away first, so a wrong answer leaves nothing waiting.
            ok(backup.restore_cancel().await, "backup.restore_cancel")?;
            ensure(same(&ready.snapshot), || {
                format!("asked for {snapshot:?}, fetched {:?}", ready.snapshot)
            })?;
            let waiting = ok(backup.get().await, "backup.get after cancel")?.restore;
            ensure(waiting.is_none(), || format!("still waiting: {waiting:?}"))
        }
        not_fresh => refused(not_fresh, ErrorCode::BackupNotFresh, "backup.restore"),
    }
}
