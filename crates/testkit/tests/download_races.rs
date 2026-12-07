// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! One model downloaded, cancelled and removed by several windows at the
//! same moment, many times over. However the calls fall, every follower
//! hears one ending, nobody is left waiting, and the model ends in a
//! state that what the callers were told can explain.

use std::time::Duration;

use isonomic_client::{Client, ClientError};
use isonomic_proto::models::{DownloadOutcome, ModelState};
use isonomic_proto::ErrorCode;
use isonomic_testkit::{DownloadStep, TestEngine};
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);
const SIZE: u64 = 1 << 20;
const MODEL: &str = "chat-small";

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> Option<ErrorCode> {
    match result {
        Ok(_) => None,
        Err(ClientError::Engine(error)) => Some(error.code),
        Err(other) => panic!("not an engine error: {other:?}"),
    }
}

/// Follow one download to its end: the outcome, with progress checked on
/// the way.
async fn follow(client: Client, pause: u32) -> DownloadOutcome {
    for _ in 0..pause {
        tokio::task::yield_now().await;
    }
    let mut stream = client.models().download(MODEL).await.unwrap();
    assert_eq!(stream.total_bytes(), Some(SIZE));
    let mut before = 0;
    loop {
        let event = stream.next().await.expect("ended with no outcome");
        let event = event.expect("the connection dropped");
        assert_eq!(event.model, MODEL);
        assert!(
            before <= event.received_bytes && event.received_bytes <= SIZE,
            "progress went from {before} to {event:?}"
        );
        before = event.received_bytes;
        if let Some(outcome) = event.outcome {
            assert!(stream.next().await.is_none(), "an event after the last");
            return outcome;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn downloads_cancels_and_removals_at_once_end_every_follower_and_agree_with_the_model() {
    let engine = TestEngine::new();
    let windows = [engine.client(), engine.client(), engine.client()];
    let steps = (1..=16).map(|n| DownloadStep::Progress(n * SIZE / 16));
    engine.models().set_size(MODEL, Some(SIZE));
    engine.models().script_download(MODEL, steps.collect());
    for round in 0..150u32 {
        engine.models().uninstall(MODEL);
        let mut followers = Vec::new();
        for n in 0..6u32 {
            let client = windows[n as usize % 3].clone();
            followers.push(tokio::spawn(follow(client, (round + n * 7) % 23)));
        }
        let canceller = windows[1].models();
        let cancelling = tokio::spawn(async move {
            let mut cancelled = 0;
            for _ in 0..round % 5 {
                tokio::task::yield_now().await;
                match code(canceller.cancel_download(MODEL).await) {
                    None => cancelled += 1,
                    Some(ErrorCode::NotDownloading) => {}
                    Some(other) => panic!("cancel answered {other:?}"),
                }
            }
            cancelled
        });
        let remover = windows[2].models();
        let removing = tokio::spawn(async move {
            let mut removed = 0;
            for _ in 0..round % 3 {
                tokio::task::yield_now().await;
                match code(remover.remove(MODEL).await) {
                    None => removed += 1,
                    Some(ErrorCode::NotInstalled | ErrorCode::DownloadRunning) => {}
                    Some(other) => panic!("remove answered {other:?}"),
                }
            }
            removed
        });
        let what = format!("round {round}");
        let mut outcomes = Vec::new();
        for follower in followers {
            let ended = timeout(LIMIT, follower).await;
            let outcome = ended.unwrap_or_else(|_| panic!("{what}: a follower never heard an end"));
            outcomes.push(outcome.unwrap());
        }
        let cancelled = timeout(LIMIT, cancelling).await.unwrap().unwrap();
        let removed = timeout(LIMIT, removing).await.unwrap().unwrap();
        // Nothing was scripted to fail, and nothing is of a newer kind.
        let known = |o: &DownloadOutcome| {
            matches!(o, DownloadOutcome::Installed | DownloadOutcome::Cancelled)
        };
        assert!(outcomes.iter().all(known), "{what}: {outcomes:?}");
        let installs = outcomes
            .iter()
            .filter(|o| **o == DownloadOutcome::Installed);
        let installs = installs.count();
        // A cancelled ending needs a cancel that was accepted.
        if cancelled == 0 {
            assert_eq!(installs, outcomes.len(), "{what}: {outcomes:?}");
        }
        // Every follower is done, so no download runs, and the model is
        // on this machine exactly when somebody saw it arrive and nobody
        // took it away again.
        let state = windows[0].models().info(MODEL).await.unwrap().state;
        assert_ne!(state, ModelState::Downloading, "{what}");
        let cancel = code(windows[0].models().cancel_download(MODEL).await);
        assert_eq!(cancel, Some(ErrorCode::NotDownloading), "{what}");
        if removed == 0 {
            let installed = state != ModelState::NotInstalled;
            assert_eq!(
                installed,
                installs > 0,
                "{what}: {state:?} after {outcomes:?}"
            );
        }
        if installs == 0 {
            assert_eq!(state, ModelState::NotInstalled, "{what}: {outcomes:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_come_newest_last_within_any_limit() {
    let engine = TestEngine::new();
    let client = engine.client();
    let lines: Vec<String> = (0..120).map(|n| format!("line {n}")).collect();
    let borrowed: Vec<&str> = lines.iter().map(String::as_str).collect();
    engine.set_logs("postgres", &borrowed);
    let limits = [
        None,
        Some(0),
        Some(1),
        Some(49),
        Some(50),
        Some(51),
        Some(119),
        Some(120),
        Some(121),
        Some(u32::MAX),
    ];
    for limit in limits {
        let got = client.logs("postgres", limit).await.unwrap();
        // The newest lines, oldest of them first: 50 when no limit is
        // given, never more than there are.
        let keep = limit.map_or(50, |n| n as usize).min(lines.len());
        assert_eq!(got, lines[lines.len() - keep..], "limit {limit:?}");
    }
    // A service with no lines yet has an empty log, not an error; a
    // service that does not exist is an error whatever the limit.
    engine.set_service(isonomic_testkit::healthy("cache", 2));
    assert!(client
        .logs("cache", Some(u32::MAX))
        .await
        .unwrap()
        .is_empty());
    for limit in [None, Some(0), Some(u32::MAX)] {
        let code = code(client.logs("nothing", limit).await);
        assert_eq!(code, Some(ErrorCode::UnknownService), "limit {limit:?}");
    }
}
