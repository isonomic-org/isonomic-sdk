// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote providers under load, against the in-memory engine: windows
//! that connect and disconnect providers of one name at the same moment
//! must each be given an id of their own and take away only their own,
//! and connecting the thousandth provider of a name must cost what the
//! first did.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use isonomic_client::ClientError;
use isonomic_proto::connections::ConnectionSecret;
use isonomic_proto::providers::{AddProvider, ProviderFormat};
use isonomic_proto::ErrorCode;
use isonomic_testkit::TestEngine;
use tokio::sync::Barrier;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(60);

fn add(name: &str) -> AddProvider {
    AddProvider {
        name: name.into(),
        key: None,
        format: ProviderFormat::Chat,
        url: "https://models.example.com/v1".into(),
        secret: ConnectionSecret::new("test-key-0001"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_windows_each_get_and_take_away_their_own_provider() {
    const CALLERS: usize = 12;
    const ROUNDS: usize = 30;
    let engine = TestEngine::new();
    // Four connections, three callers on each.
    let clients: Vec<_> = (0..4).map(|_| engine.client()).collect();
    let start = Arc::new(Barrier::new(CALLERS));
    let mut tasks = Vec::new();
    for caller in 0..CALLERS {
        let models = clients[caller % 4].models();
        let rival = clients[(caller + 1) % 4].models();
        let start = start.clone();
        tasks.push(tokio::spawn(async move {
            start.wait().await;
            let (mut given, mut left) = (Vec::new(), Vec::new());
            for round in 0..ROUNDS {
                let provider = models.add_provider(add("Same Name")).await.unwrap();
                given.push(provider.id.clone());
                match round % 3 {
                    // Kept.
                    0 => left.push(provider.id),
                    // Taken away by the one who connected it.
                    1 => models.remove_provider(&provider.id).await.unwrap(),
                    // Taken away twice at once, on two connections: one
                    // of the two is told it was there.
                    _ => {
                        let (a, b) = tokio::join!(
                            models.remove_provider(&provider.id),
                            rival.remove_provider(&provider.id)
                        );
                        let gone = |r: &Result<(), ClientError>| match r {
                            Ok(()) => true,
                            Err(ClientError::Engine(e)) => {
                                assert_eq!(e.code, ErrorCode::ProviderNotFound);
                                false
                            }
                            Err(other) => panic!("{other:?}"),
                        };
                        assert!(gone(&a) != gone(&b), "removed twice or never");
                    }
                }
            }
            (given, left)
        }));
    }
    let (mut given, mut left) = (Vec::new(), BTreeSet::new());
    for task in tasks {
        let (ids, kept) = timeout(LIMIT, task).await.expect("a caller hung").unwrap();
        given.extend(ids);
        left.extend(kept);
    }
    let distinct: HashSet<&String> = given.iter().collect();
    assert_eq!(distinct.len(), CALLERS * ROUNDS, "an id was given twice");

    // What is left is what was kept: as providers, and as their models.
    let models = clients[0].models();
    let listed: BTreeSet<String> = models
        .providers()
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(listed, left);
    let remote: BTreeSet<String> = (models.list().await.unwrap().into_iter())
        .filter(|m| m.remote)
        .map(|m| m.id)
        .collect();
    let expected: BTreeSet<String> = left.iter().map(|id| format!("{id}/chat-remote")).collect();
    assert_eq!(remote, expected);
}

/// Connect `count` providers of one name, disconnecting every other one.
async fn connect(count: usize) -> Duration {
    let engine = TestEngine::new();
    let models = engine.client().models();
    let started = Instant::now();
    for n in 0..count {
        let provider = models.add_provider(add("Same Name")).await.unwrap();
        if n % 2 == 1 {
            models.remove_provider(&provider.id).await.unwrap();
        }
    }
    started.elapsed()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_thousandth_provider_of_a_name_costs_what_the_first_did() {
    const SMALL: usize = 150;
    const TIMES: usize = 16;
    // The best of three, so a busy machine does not decide.
    let mut small = Duration::MAX;
    let mut large = Duration::MAX;
    for _ in 0..3 {
        small = small.min(connect(SMALL).await);
        large = large.min(connect(SMALL * TIMES).await);
    }
    // In proportion it is 16 times; the list each removal searches adds
    // a little. With the square it is 256 times, with the cube 4096.
    let limit = small * (TIMES as u32) * 6 + Duration::from_millis(200);
    assert!(
        large <= limit,
        "{SMALL} providers took {small:?}, {} took {large:?}",
        SMALL * TIMES
    );
}
