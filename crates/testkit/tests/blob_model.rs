// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's blob store against a model of itself: any sequence
//! of blob calls from the shell and two apps must answer, step by step,
//! as a small reference model says.

use std::collections::BTreeMap;

use isonomic_client::{AppClient, Client, ClientError};
use isonomic_proto::manifest::BlobAccess;
use isonomic_proto::{Bytes, Call, Capabilities, ErrorCode, Manifest, Reply};
use isonomic_testkit::TestEngine;
use proptest::prelude::*;

fn code<T: std::fmt::Debug>(result: &Result<T, ClientError>) -> Option<ErrorCode> {
    match result {
        Ok(_) => None,
        Err(ClientError::Engine(error)) => Some(error.code),
        Err(other) => panic!("not an engine error: {other:?}"),
    }
}

#[derive(Debug, Clone)]
enum BlobStep {
    Put(usize),
    Create(u64),
    /// Which blob, whether the offset is the right one, how many bytes.
    Write(usize, bool, usize),
    Get(usize, u64, Option<u64>),
    Info(usize),
    Delete(usize),
}

fn blob_step() -> impl Strategy<Value = (u8, BlobStep)> {
    let step = prop_oneof![
        2 => (0usize..70).prop_map(BlobStep::Put),
        3 => (0u64..70).prop_map(BlobStep::Create),
        6 => (0usize..8, prop::bool::weighted(0.85), 0usize..40)
            .prop_map(|(b, right, n)| BlobStep::Write(b, right, n)),
        4 => (0usize..8, 0u64..80, prop::option::of(0u64..80))
            .prop_map(|(b, o, l)| BlobStep::Get(b, o, l)),
        1 => (0usize..8).prop_map(BlobStep::Info),
        1 => (0usize..8).prop_map(BlobStep::Delete),
    ];
    (0u8..3, step)
}

/// The engine's own limit, and the second app's from its manifest.
const ENGINE_LIMIT: u64 = 60;
const APP_LIMIT: u64 = 45;

struct Held {
    owner: u8,
    size: u64,
    data: Vec<u8>,
}

fn blob_app(name: &str, max_bytes: Option<u64>) -> Manifest {
    Manifest {
        id: format!("com.isonomic.{name}"),
        name: name.into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            blobs: Some(BlobAccess { max_bytes }),
            ..Capabilities::default()
        },
        schemas: Vec::new(),
    }
}

enum Who {
    Shell(Client),
    App(AppClient),
}

impl Who {
    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        match self {
            Who::Shell(client) => client.call(call).await,
            Who::App(app) => app.call(call).await,
        }
    }
}

async fn run_blobs(steps: Vec<(u8, BlobStep)>) {
    let engine = TestEngine::new();
    engine.blobs().set_limit(ENGINE_LIMIT);
    // Caller 0 is the shell, 1 an app with no limit of its own, 2 one
    // with a limit under the engine's.
    let callers = [
        Who::Shell(engine.client()),
        Who::App(engine.app_client(&blob_app("one", None))),
        Who::App(engine.app_client(&blob_app("two", Some(APP_LIMIT)))),
    ];
    let mut model: BTreeMap<String, Held> = BTreeMap::new();
    // Every handle ever given out, deleted ones too.
    let mut handles: Vec<String> = Vec::new();
    let mut fill = 0u8;
    let mut bytes = |n: usize| -> Vec<u8> {
        (0..n)
            .map(|_| {
                fill = fill.wrapping_add(1);
                fill
            })
            .collect()
    };
    for (at, (who, step)) in steps.into_iter().enumerate() {
        let caller = &callers[who as usize];
        let limit = match who {
            2 => APP_LIMIT,
            _ => ENGINE_LIMIT,
        };
        let pick = |n: usize| match handles.is_empty() {
            true => "blob-none".to_string(),
            false => handles[n % handles.len()].clone(),
        };
        // The caller's own blob, or any blob for the shell.
        let mine = |model: &BTreeMap<String, Held>, handle: &str| {
            model
                .get(handle)
                .is_some_and(|b| who == 0 || b.owner == who)
        };
        let context = format!("step {at}: caller {who} {step:?}");
        match step {
            BlobStep::Put(n) => {
                let data = bytes(n);
                let call = Call::BlobsPut {
                    content_type: "x".into(),
                    data: Bytes(data.clone()),
                };
                let got = caller.call(call).await;
                if n as u64 > limit {
                    assert_eq!(code(&got), Some(ErrorCode::TooLarge), "{context}");
                    continue;
                }
                let Ok(Reply::Blob(info)) = got else {
                    panic!("{context}: {got:?}");
                };
                assert_eq!((info.size, info.written), (n as u64, n as u64), "{context}");
                assert!(!handles.contains(&info.handle), "{context}: handle reused");
                handles.push(info.handle.clone());
                let size = n as u64;
                model.insert(
                    info.handle,
                    Held {
                        owner: who,
                        size,
                        data,
                    },
                );
            }
            BlobStep::Create(size) => {
                let content_type = "x".into();
                let got = caller.call(Call::BlobsCreate { content_type, size }).await;
                if size > limit {
                    assert_eq!(code(&got), Some(ErrorCode::TooLarge), "{context}");
                    continue;
                }
                let Ok(Reply::Blob(info)) = got else {
                    panic!("{context}: {got:?}");
                };
                assert_eq!((info.size, info.written), (size, 0), "{context}");
                assert!(!handles.contains(&info.handle), "{context}: handle reused");
                handles.push(info.handle.clone());
                let data = Vec::new();
                model.insert(
                    info.handle,
                    Held {
                        owner: who,
                        size,
                        data,
                    },
                );
            }
            BlobStep::Write(blob, right, n) => {
                let handle = pick(blob);
                let written = model.get(&handle).map_or(0, |b| b.data.len() as u64);
                let offset = match right {
                    true => written,
                    false => written + 1,
                };
                let data = bytes(n);
                let call = Call::BlobsWrite {
                    handle: handle.clone(),
                    offset,
                    data: Bytes(data.clone()),
                };
                let got = caller.call(call).await;
                if !mine(&model, &handle) {
                    assert_eq!(code(&got), Some(ErrorCode::UnknownBlob), "{context}");
                    continue;
                }
                let held = model.get_mut(&handle).unwrap();
                if !right {
                    assert_eq!(code(&got), Some(ErrorCode::BadRequest), "{context}");
                } else if written + n as u64 > held.size {
                    assert_eq!(code(&got), Some(ErrorCode::TooLarge), "{context}");
                } else {
                    let Ok(Reply::Blob(info)) = got else {
                        panic!("{context}: {got:?}");
                    };
                    held.data.extend_from_slice(&data);
                    assert_eq!(info.written, held.data.len() as u64, "{context}");
                }
            }
            BlobStep::Get(blob, offset, length) => {
                let handle = pick(blob);
                let call = Call::BlobsGet {
                    handle: handle.clone(),
                    offset,
                    length,
                };
                let got = caller.call(call).await;
                if !mine(&model, &handle) {
                    assert_eq!(code(&got), Some(ErrorCode::UnknownBlob), "{context}");
                    continue;
                }
                let held = &model[&handle];
                if (held.data.len() as u64) < held.size {
                    assert_eq!(code(&got), Some(ErrorCode::Incomplete), "{context}");
                    continue;
                }
                let Ok(Reply::BlobData {
                    info,
                    offset: from,
                    data,
                }) = got
                else {
                    panic!("{context}: {got:?}");
                };
                let start = offset.min(held.size);
                let end = length.map_or(held.size, |l| (start + l).min(held.size));
                assert_eq!(from, start, "{context}");
                assert_eq!(data.0, held.data[start as usize..end as usize], "{context}");
                assert_eq!(
                    (info.size, info.written),
                    (held.size, held.size),
                    "{context}"
                );
            }
            BlobStep::Info(blob) => {
                let handle = pick(blob);
                let got = caller
                    .call(Call::BlobsInfo {
                        handle: handle.clone(),
                    })
                    .await;
                match mine(&model, &handle) {
                    false => assert_eq!(code(&got), Some(ErrorCode::UnknownBlob), "{context}"),
                    true => {
                        let Ok(Reply::Blob(info)) = got else {
                            panic!("{context}: {got:?}");
                        };
                        let held = &model[&handle];
                        let stands = (info.size, info.written);
                        assert_eq!(stands, (held.size, held.data.len() as u64), "{context}");
                    }
                }
            }
            BlobStep::Delete(blob) => {
                let handle = pick(blob);
                let got = caller
                    .call(Call::BlobsDelete {
                        handle: handle.clone(),
                    })
                    .await;
                match mine(&model, &handle) {
                    false => assert_eq!(code(&got), Some(ErrorCode::UnknownBlob), "{context}"),
                    true => {
                        assert!(matches!(got, Ok(Reply::Deleted {})), "{context}: {got:?}");
                        model.remove(&handle);
                    }
                }
            }
        }
    }
    assert_eq!(engine.blobs().count(), model.len());
    for (handle, held) in &model {
        assert_eq!(engine.blobs().stored(handle).as_ref(), Some(&held.data));
    }
}

fn block_on(future: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn any_sequence_of_blob_calls_from_three_callers_answers_as_the_model_does(
        steps in prop::collection::vec(blob_step(), 1..60),
    ) {
        block_on(run_blobs(steps));
    }
}
