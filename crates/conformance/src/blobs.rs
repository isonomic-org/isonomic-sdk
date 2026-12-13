// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A blob written in pieces (`docs/interfaces/blobs.md`): each write goes
//! where the bytes so far end, the blob reports how far it got so a writer
//! that lost its connection carries on from there, and nothing reads as
//! whole before every byte is in.

use std::time::Duration;

use isonomic_client::{AppClient, Client, Options};
use isonomic_proto::manifest::BlobAccess;
use isonomic_proto::{BlobInfo, Bytes, Call, Capabilities, ErrorCode, Reply};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

fn capabilities() -> Capabilities {
    Capabilities {
        blobs: Some(BlobAccess { max_bytes: None }),
        ..Default::default()
    }
}

async fn create(app: &AppClient, size: u64) -> Result<BlobInfo, String> {
    let call = Call::BlobsCreate {
        content_type: "application/octet-stream".into(),
        size,
    };
    match ok(app.call(call).await, "blobs.create")? {
        Reply::Blob(info) => Ok(info),
        other => Err(format!("blobs.create answered {other:?}")),
    }
}

fn write_call(handle: &str, offset: u64, data: &[u8]) -> Call {
    Call::BlobsWrite {
        handle: handle.to_string(),
        offset,
        data: Bytes(data.to_vec()),
    }
}

async fn write(
    app: &AppClient,
    handle: &str,
    offset: u64,
    data: &[u8],
) -> Result<BlobInfo, String> {
    let what = format!("blobs.write at {offset}");
    match ok(app.call(write_call(handle, offset, data)).await, &what)? {
        Reply::Blob(info) => Ok(info),
        other => Err(format!("{what} answered {other:?}")),
    }
}

async fn info(app: &AppClient, handle: &str) -> Result<BlobInfo, String> {
    ok(app.blobs().info(handle).await, "blobs.info")
}

/// Run `body` on a fresh blob of `size`, then delete it whatever happened.
async fn with_blob<F, Fut>(app: &AppClient, size: u64, body: F) -> Outcome
where
    F: FnOnce(AppClient, BlobInfo) -> Fut,
    Fut: std::future::Future<Output = Outcome>,
{
    let blob = create(app, size).await?;
    let handle = blob.handle.clone();
    let result = body(app.clone(), blob).await;
    ok(app.blobs().delete(&handle).await, "delete")?;
    result
}

/// A write whose offset is not the bytes written so far is `bad_request`
/// ("each `offset` must equal the bytes written so far"), before or past
/// the end, and leaves the blob as it was. A write past the declared size
/// is `too_large`.
pub async fn wrong_offset(target: Target) -> Outcome {
    let app = target
        .app(manifest("blobs-offset", capabilities(), &[]))
        .await?;
    with_blob(&app, 8, |app, blob| async move {
        let handle = blob.handle.as_str();
        write(&app, handle, 0, b"abcd").await?;
        for offset in [0, 2, 6] {
            // Two bytes: every one of these writes ends inside the declared
            // size, so the offset is the only thing wrong with it.
            let call = write_call(handle, offset, b"zz");
            let what = format!("a write at {offset} after 4 bytes");
            refused(app.call(call).await, ErrorCode::BadRequest, &what)?;
        }
        let now = info(&app, handle).await?;
        ensure(now.written == 4, || {
            format!("after refused writes the blob reports {now:?}")
        })?;
        write(&app, handle, 4, b"efgh").await?;
        let past = app.call(write_call(handle, 8, b"x")).await;
        refused(past, ErrorCode::TooLarge, "a write past the declared size")?;
        let (_, bytes) = ok(app.blobs().get(handle).await, "get")?;
        ensure(bytes == b"abcdefgh", || {
            format!("the refused writes changed the blob: {bytes:?}")
        })
    })
    .await
}

/// A writer whose connection is gone carries on from another: `blobs.info`
/// reports `written`, the next write at that offset is taken, and the blob
/// reads back whole. A handle belongs to the app that stored it, not to a
/// connection, so the app's token reaches it from anywhere.
pub async fn resume(target: Target) -> Outcome {
    let spec = manifest("blobs-resume", capabilities(), &[]);
    let options = Options::new("isonomic-conformance-blob-writer")
        .with_reconnect_min(Duration::from_millis(10))
        .with_reconnect_max(Duration::from_millis(200));
    let first = Client::start(
        &tokio::runtime::Handle::current(),
        target.connector.clone(),
        options,
    );
    let token = ok(first.grant(spec).await, "grant on the first connection")?;
    let writer = first.scoped(token.clone());
    let blob = create(&writer, 8).await?;
    let handle = blob.handle.clone();
    let wrote = write(&writer, &handle, 0, b"abc").await;
    // The first connection goes away mid-blob. Its client lets go of its
    // live state once it has shut the connection; wait for that, so the
    // next write really comes after the disconnect.
    let mut live = first.live();
    drop(writer);
    drop(first);
    let closed = async { while live.changed().await.is_ok() {} };
    let closed = tokio::time::timeout(Duration::from_secs(5), closed).await;
    let app = target.shell.scoped(token);
    let result = async {
        wrote?;
        ensure(closed.is_ok(), || {
            "the first connection was still open 5 s after its client was dropped".into()
        })?;
        let reported = info(&app, &handle).await?;
        ensure(reported.written == 3 && reported.size == 8, || {
            format!("after the disconnect the blob reports {reported:?}")
        })?;
        let done = write(&app, &handle, reported.written, b"defgh").await?;
        ensure(done.complete(), || format!("the last write left {done:?}"))?;
        let (_, bytes) = ok(app.blobs().get(&handle).await, "get")?;
        ensure(bytes == b"abcdefgh", || {
            format!("the resumed blob reads {bytes:?}")
        })
    }
    .await;
    ok(app.blobs().delete(&handle).await, "delete")?;
    result
}

/// `blobs.get` before every byte was written is `incomplete`, from any
/// offset and for any length: never the bytes so far as if they were the
/// blob. Once complete it reads.
pub async fn incomplete(target: Target) -> Outcome {
    let app = target
        .app(manifest("blobs-incomplete", capabilities(), &[]))
        .await?;
    with_blob(&app, 8, |app, blob| async move {
        let handle = blob.handle.as_str();
        let get = |offset, length| Call::BlobsGet {
            handle: handle.to_string(),
            offset,
            length,
        };
        let empty = app.call(get(0, None)).await;
        refused(empty, ErrorCode::Incomplete, "a get before any write")?;
        write(&app, handle, 0, b"abcd").await?;
        for (offset, length) in [(0, None), (0, Some(2)), (2, Some(2))] {
            let what = format!("a get at {offset} ({length:?}) of 4 of 8 bytes");
            let read = app.call(get(offset, length)).await;
            refused(read, ErrorCode::Incomplete, &what)?;
        }
        ensure(app.blobs().get(handle).await.is_err(), || {
            "Blobs::get returned a blob with 4 of 8 bytes".into()
        })?;
        write(&app, handle, 4, b"efgh").await?;
        let (_, bytes) = ok(app.blobs().get(handle).await, "get once complete")?;
        ensure(bytes == b"abcdefgh", || format!("read back {bytes:?}"))
    })
    .await
}
