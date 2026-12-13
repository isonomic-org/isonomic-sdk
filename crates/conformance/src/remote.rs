// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `remote` group: the engine reached as another of the person's
//! devices, over a `wire` stream of the device link.
//!
//! Every call the allow-list (`isonomic_proto::remote`) refuses for the
//! device's roles must answer `device_not_allowed`, and so must every
//! request that carries an app token. The calls come from the frozen
//! fixtures, so a new method is covered the day its fixture lands, and the
//! allow-list itself does not build until the method is placed on it.
//! `system.shutdown` goes last, so an engine that wrongly obeys it fails
//! nothing else.
//!
//! The engine connects its own device link to itself, or hands the checks a
//! stream its broker serves as a remote caller, and runs
//! [`run_remote`] once with no roles and once with `control`.

use std::time::Duration;

use isonomic_client::{Client, Connector, Options};
use isonomic_proto::remote::{self, Role};
use isonomic_proto::{Call, ErrorCode, Token};

use crate::tokens::fixture_calls;
use crate::{ok, refused, Outcome, Report, CHECK_LIMIT};

/// The device fingerprint the checks name in their own expectations.
const DEVICE: &str = "conformance";

/// Run the `remote` group against an engine reached through `connector` as
/// a device this host gives `roles`. Needs a Tokio runtime.
pub async fn run_remote(connector: Connector, roles: &[Role]) -> Report {
    let options = Options::new("isonomic-conformance-remote")
        .with_reconnect_min(Duration::from_millis(10))
        .with_reconnect_max(Duration::from_millis(200));
    let device = Client::start(&tokio::runtime::Handle::current(), connector, options);
    let mut results = Vec::new();
    results.push(("remote.status", limit(status(device.clone())).await));
    let allow_list = limit(allow_list(device.clone(), roles.to_vec())).await;
    results.push(("remote.allow_list", allow_list));
    results.push(("remote.no_token", limit(no_token(device.clone())).await));
    results.push(("remote.no_shutdown", limit(no_shutdown(device)).await));
    Report { results }
}

async fn limit(check: impl std::future::Future<Output = Outcome>) -> Outcome {
    tokio::time::timeout(CHECK_LIMIT, check)
        .await
        .unwrap_or_else(|_| Err(format!("no result within {CHECK_LIMIT:?}")))
}

/// `system.status` answers any connected device.
async fn status(device: Client) -> Outcome {
    ok(device.status().await, "system.status").map(|_| ())
}

/// Every fixture call the allow-list refuses for these roles is refused.
async fn allow_list(device: Client, roles: Vec<Role>) -> Outcome {
    let mut checked = 0;
    for call in fixture_calls()? {
        if matches!(call, Call::SystemShutdown) || remote::authorize(DEVICE, &roles, &call).is_ok()
        {
            continue;
        }
        let method = call.method();
        refused(device.call(call).await, ErrorCode::DeviceNotAllowed, method)?;
        checked += 1;
    }
    match checked {
        0 => Err("no call was refused: the fixtures did not load".into()),
        _ => Ok(()),
    }
}

/// A request carrying an app token is refused before the token is looked
/// up: a dead token and a call the allow-list names answer alike.
async fn no_token(device: Client) -> Outcome {
    let borrowed = device.scoped(Token::new("tok-conformance-none"));
    refused(
        borrowed.call(Call::SystemStatus).await,
        ErrorCode::DeviceNotAllowed,
        "system.status with an app token",
    )
}

async fn no_shutdown(device: Client) -> Outcome {
    refused(
        device.shutdown().await,
        ErrorCode::DeviceNotAllowed,
        "system.shutdown",
    )
}
