// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A manifest as large as a frame. `apps.grant` carries a manifest an
//! app's author wrote, and the engine validates it and then checks
//! every call against it; neither may take time that grows with the
//! square of what the manifest lists.

use std::time::{Duration, Instant};

use isonomic_proto::auth::{authorize, Caller};
use isonomic_proto::frame::encode;
use isonomic_proto::manifest::{AgentsAccess, ManifestError, ModelAccess, Schema, SqlAccess};
use isonomic_proto::{Call, Capabilities, ClientMessage, Manifest, MAX_FRAME_BYTES};

/// A manifest that lists `n` different kits, models, schemas, other
/// apps' schemas and hosts.
fn listing(n: usize) -> Manifest {
    let names = |prefix: &str| (0..n).map(|i| format!("{prefix}{i}")).collect::<Vec<_>>();
    Manifest {
        id: "com.isonomic.large".into(),
        name: "Large".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess {
                schemas: names("o"),
            }),
            models: Some(ModelAccess {
                ids: names("m"),
                ..Default::default()
            }),
            egress: names("h"),
            agents: Some(AgentsAccess { kits: names("k") }),
            ..Default::default()
        },
        schemas: names("s").into_iter().map(|name| Schema { name }).collect(),
    }
}

/// How long validating `manifest` and authorizing a few calls under it
/// takes.
fn checked(manifest: &Manifest) -> Duration {
    let start = Instant::now();
    manifest.validate().expect("a sound manifest");
    let caller = Caller::App {
        id: &manifest.id,
        capabilities: &manifest.capabilities,
    };
    for call in [Call::ModelsList, Call::PresetsList(Default::default())] {
        authorize(caller, &call).expect("allowed");
    }
    start.elapsed()
}

/// A manifest that lists 1,200 names of each kind is checked, then one
/// that lists 19,200, sixteen times as many and still inside one frame
/// as an `apps.grant` request. The larger takes time in proportion: not
/// the 256 times a search of the earlier names for each name would. A
/// kit named twice is still refused wherever the second stands: first
/// and second, first and last, last two.
#[test]
fn checking_a_manifest_as_large_as_a_frame_takes_time_in_proportion_to_its_size() {
    let small = listing(1_200);
    let large = listing(19_200);
    let request = ClientMessage::Request {
        id: 1,
        token: None,
        call: Call::AppsGrant {
            manifest: Box::new(large.clone()),
        },
    };
    let frame = encode(&request).expect("the large manifest fits a frame");
    assert!(frame.len() > MAX_FRAME_BYTES / 2, "{} bytes", frame.len());

    // The best of three: a busy machine slows a run, never speeds it.
    let best = |manifest: &Manifest| (0..3).map(|_| checked(manifest)).min().unwrap();
    let base = best(&small);
    let taken = best(&large);
    let allowed = (base * 80).max(Duration::from_millis(250));
    assert!(
        taken <= allowed,
        "{taken:?} for 19,200 names against {base:?} for 1,200"
    );

    for (first, second) in [(0, 1), (0, 19_199), (19_198, 19_199)] {
        let mut twice = large.clone();
        let kits = &mut twice.capabilities.agents.as_mut().unwrap().kits;
        let repeated = kits[first].clone();
        kits[second] = repeated.clone();
        let refused = twice.validate();
        let named = matches!(&refused, Err(ManifestError::BadKit(_, kit)) if kit == &repeated);
        assert!(named, "{first} and {second}: {refused:?}");
    }
}
