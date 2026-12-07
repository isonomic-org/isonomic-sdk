// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine under attack: blob offsets at the limits, writers
//! racing on one blob, tokens that are nearly right or revoked mid-call,
//! and another app guessing subscription ids.

use std::time::Duration;

use isonomic_client::{AppClient, ClientError};
use isonomic_proto::blobs::CHUNK_BYTES;
use isonomic_proto::manifest::{AgentsAccess, BlobAccess, ModelAccess, Schema, SqlAccess};
use isonomic_proto::{
    Bytes, Call, Capabilities, ErrorCode, Json, Manifest, Reply, ServiceState, Token,
};
use isonomic_testkit::TestEngine;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

/// An app that may use every interface an app can.
fn manifest(name: &str) -> Manifest {
    Manifest {
        id: format!("com.isonomic.{name}"),
        name: name.into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess::default()),
            models: Some(ModelAccess {
                any: true,
                ..ModelAccess::default()
            }),
            blobs: Some(BlobAccess::default()),
            agents: Some(AgentsAccess::default()),
            ..Capabilities::default()
        },
        schemas: vec![Schema {
            name: name.replace('-', "_"),
        }],
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn blob_offsets_and_lengths_at_the_limits_are_typed_errors() {
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("blob-limits"));
    let other = engine.app_client(&manifest("blob-other"));
    let foreign = other.blobs().put("x", b"theirs").await.unwrap().handle;
    let whole = app.blobs().put("x", b"0123456789").await.unwrap().handle;
    let get = |handle: &str, offset, length| Call::BlobsGet {
        handle: handle.to_string(),
        offset,
        length,
    };
    let write = |handle: &str, offset, len: usize| Call::BlobsWrite {
        handle: handle.to_string(),
        offset,
        data: Bytes(vec![1; len]),
    };
    // Reads past the end are empty, never out of range.
    for (offset, length) in [
        (u64::MAX, Some(u64::MAX)),
        (u64::MAX, None),
        (10, Some(0)),
        (11, Some(1)),
        (9, Some(u64::MAX)),
        (0, Some(0)),
    ] {
        let reply = app.call(get(&whole, offset, length)).await.unwrap();
        let Reply::BlobData {
            offset: at, data, ..
        } = reply
        else {
            panic!("{reply:?}");
        };
        let expected = &b"0123456789"[offset.min(10) as usize..];
        let expected = &expected[..expected.len().min(length.unwrap_or(u64::MAX) as usize)];
        assert_eq!((at, data.0.as_slice()), (offset.min(10), expected));
    }
    // Writes anywhere but the next byte, or past the size, change nothing.
    let open = Call::BlobsCreate {
        content_type: "x".into(),
        size: 8,
    };
    let Reply::Blob(open) = app.call(open).await.unwrap() else {
        panic!("not a blob");
    };
    for (offset, len) in [(u64::MAX, 1), (u64::MAX - 3, 4), (1, 1), (8, 1), (0, 9)] {
        let refused = code(app.call(write(&open.handle, offset, len)).await);
        assert!(
            matches!(refused, ErrorCode::BadRequest | ErrorCode::TooLarge),
            "{offset} {len}: {refused:?}"
        );
    }
    assert_eq!(engine.blobs().stored(&open.handle), Some(vec![]));
    assert_eq!(
        code(app.call(get(&open.handle, 0, None)).await),
        ErrorCode::Incomplete
    );
    // A size no machine holds is refused by the engine's own limit.
    for size in [
        u64::MAX,
        u64::MAX - 1,
        isonomic_testkit::DEFAULT_BLOB_LIMIT + 1,
    ] {
        let call = Call::BlobsCreate {
            content_type: "x".into(),
            size,
        };
        assert_eq!(code(app.call(call).await), ErrorCode::TooLarge, "{size}");
    }
    // Handles that are not this app's, however they are spelled.
    let spellings = [
        foreign.clone(),
        String::new(),
        "blob-0".into(),
        "blob-18446744073709551616".into(),
        format!("{whole} "),
        format!("../{whole}"),
        whole.to_uppercase(),
        format!("{whole}\0"),
    ];
    for handle in spellings {
        for call in [
            get(&handle, 0, None),
            write(&handle, 0, 1),
            Call::BlobsInfo {
                handle: handle.clone(),
            },
            Call::BlobsDelete {
                handle: handle.clone(),
            },
        ] {
            assert_eq!(
                code(app.call(call).await),
                ErrorCode::UnknownBlob,
                "{handle:?}"
            );
        }
    }
    // Nothing above broke the store.
    assert_eq!(other.blobs().get(&foreign).await.unwrap().1, b"theirs");
    assert_eq!(app.blobs().get(&whole).await.unwrap().1, b"0123456789");
    let big = vec![7u8; CHUNK_BYTES as usize + 5];
    let stored = app.blobs().put("x", &big).await.unwrap();
    assert_eq!(app.blobs().get(&stored.handle).await.unwrap().1, big);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_writers_racing_on_one_blob_never_mix_their_chunks() {
    const CHUNK: usize = 1024;
    const CHUNKS: usize = 32;
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("blob-race"));
    let create = Call::BlobsCreate {
        content_type: "x".into(),
        size: (CHUNK * CHUNKS) as u64,
    };
    let Reply::Blob(blob) = app.call(create).await.unwrap() else {
        panic!("not a blob");
    };
    let writer = |fill: u8| {
        let (app, handle): (AppClient, String) = (app.clone(), blob.handle.clone());
        tokio::spawn(async move {
            let mut accepted = 0;
            loop {
                let written = app.blobs().info(&handle).await.unwrap().written;
                if written == (CHUNK * CHUNKS) as u64 {
                    return accepted;
                }
                let call = Call::BlobsWrite {
                    handle: handle.clone(),
                    offset: written,
                    data: Bytes(vec![fill; CHUNK]),
                };
                // Lost the race for this offset: look again.
                match app.call(call).await {
                    Ok(_) => accepted += 1,
                    Err(ClientError::Engine(e)) if e.code == ErrorCode::BadRequest => {}
                    Err(other) => panic!("{other:?}"),
                }
            }
        })
    };
    let (a, b) = (writer(0xaa), writer(0xbb));
    let accepted =
        timeout(LIMIT, a).await.unwrap().unwrap() + timeout(LIMIT, b).await.unwrap().unwrap();
    assert_eq!(accepted, CHUNKS, "a chunk was taken twice or not at all");
    let (info, bytes) = app.blobs().get(&blob.handle).await.unwrap();
    assert!(info.complete());
    assert_eq!(bytes.len(), CHUNK * CHUNKS);
    for chunk in bytes.chunks(CHUNK) {
        assert!(
            chunk.iter().all(|b| *b == chunk[0]) && [0xaa, 0xbb].contains(&chunk[0]),
            "a chunk holds bytes of both writers"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_is_nearly_right_is_unknown_and_never_quoted() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let token = shell.grant(manifest("near-miss")).await.unwrap();
    let real = token.as_str().to_string();
    let nearly = [
        String::new(),
        format!("{real} "),
        format!(" {real}"),
        format!("{real}\n"),
        format!("{real}\0"),
        real.to_uppercase(),
        real[..real.len() - 1].to_string(),
        format!("{real}0"),
        real.repeat(2),
        real.replace('1', "\u{ff11}"),
        real.replace("tok-", "tok\u{2010}"),
        format!("{real}{}", "x".repeat(300_000)),
        "null".into(),
        "*".into(),
    ];
    let before = engine.calls().len();
    for forged in nearly {
        assert_ne!(forged, real);
        // Its own events: the one call an app needs no capability for.
        let call = Call::EventsPublish {
            topic: "t".into(),
            data: Json(1.into()),
            sender: None,
            app: None,
        };
        let result = shell.scoped(Token::new(forged.clone())).call(call).await;
        let Err(ClientError::Engine(error)) = result else {
            panic!("{forged:?} was accepted: {result:?}");
        };
        assert_eq!(error.code, ErrorCode::UnknownToken, "{forged:?}");
        assert!(error.message.len() < 200 && !error.message.contains("near-miss"));
    }
    assert_eq!(engine.calls().len(), before, "a forged call was recorded");
    shell
        .scoped(token)
        .events()
        .publish("t", Json(1.into()), None)
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tokens_revoked_while_calls_are_in_flight_answer_each_call_once() {
    let engine = TestEngine::new();
    let app = engine.app_client(&manifest("revoked"));
    let calls: Vec<_> = (0..300)
        .map(|n| {
            let app = app.clone();
            tokio::spawn(async move { app.events().publish("t", Json(n.into()), None).await })
        })
        .collect();
    tokio::task::yield_now().await;
    engine.revoke_all();
    let mut ran = 0;
    for call in calls {
        match timeout(LIMIT, call).await.unwrap().unwrap() {
            Ok(()) => ran += 1,
            Err(ClientError::Engine(e)) if e.code == ErrorCode::UnknownToken => {}
            Err(other) => panic!("{other:?}"),
        }
    }
    // Each call ran or was refused, never both: the engine recorded
    // exactly the ones that were answered as done.
    let recorded = engine.calls().iter().filter(|c| c.app.is_some()).count();
    assert_eq!(recorded, ran);
    let after = app.events().publish("t", Json(0.into()), None).await;
    assert_eq!(code(after), ErrorCode::UnknownToken);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_app_guessing_subscription_ids_closes_nothing() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let owner = shell.scoped(shell.grant(manifest("owner")).await.unwrap());
    let thief = shell.scoped(shell.grant(manifest("thief")).await.unwrap());
    let mut stream = owner.events().subscribe(&[]).await.unwrap();
    let highest = stream.subscription();
    for subscription in 0..=highest + 3 {
        for call in [
            Call::EventsUnsubscribe { subscription },
            Call::SqlUnsubscribe { subscription },
            Call::SessionsUnsubscribe { subscription },
            Call::ModelsCancel { subscription },
            Call::SystemUnsubscribe { subscription },
        ] {
            let result = thief.call(call.clone()).await;
            assert!(result.is_err(), "{call:?} answered {result:?}");
        }
    }
    // The owner's stream and the shell's own status stream both go on.
    owner
        .events()
        .publish("t", Json(5.into()), None)
        .await
        .unwrap();
    let heard = timeout(LIMIT, stream.next()).await.unwrap().unwrap();
    assert_eq!(heard.data, Json(5.into()));
    engine.set_state("postgres", ServiceState::Degraded);
    let mut live = shell.live();
    let degraded = |l: &isonomic_client::Live| {
        l.system
            .as_ref()
            .is_some_and(|s| s.aggregate == ServiceState::Degraded)
    };
    timeout(LIMIT, live.wait_for(degraded))
        .await
        .unwrap()
        .unwrap();
}
