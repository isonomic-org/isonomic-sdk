// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Only the window's endpoint speaks for the shell: on the engine endpoint,
//! where apps connect, a call without a token is refused whatever it calls,
//! and a call with an app's token is that app's
//! (`docs/interfaces/apps.md`, "Who is the shell").

use std::time::Duration;

use isonomic_client::{Client, Connector, Options};
use isonomic_proto::manifest::ModelAccess;
use isonomic_proto::{Call, Capabilities, ErrorCode};

use crate::{manifest, ok, refused, Outcome, CHECK_LIMIT};

/// A client on the engine endpoint, as an app opens one: it sends no call
/// without a token of its own accord.
async fn app_connection(engine: &Connector) -> Result<Client, String> {
    let options = Options::for_app("isonomic-conformance-app")
        .with_reconnect_min(Duration::from_millis(10))
        .with_reconnect_max(Duration::from_millis(200));
    let runtime = tokio::runtime::Handle::current();
    let client = Client::start(&runtime, engine.clone(), options);
    let mut live = client.live();
    let waiting = tokio::time::timeout(CHECK_LIMIT, live.wait_for(|l| l.connected));
    // Never bind the borrow `wait_for` returns: held, it blocks the
    // client's own updates to the live view.
    let connected = matches!(waiting.await, Ok(Ok(_)));
    if !connected {
        return Err(format!(
            "no engine endpoint connection within {CHECK_LIMIT:?}"
        ));
    }
    Ok(client)
}

/// Shell-only calls and one any app may make, each without a token: every
/// one is refused, and none is done.
pub(crate) async fn tokenless_refused(_shell: Client, engine: Connector) -> Outcome {
    let raw = app_connection(&engine).await?;
    let calls = [
        Call::SystemStatus,
        Call::AppsGrant {
            manifest: Box::new(manifest("endpoints-grant", Capabilities::default(), &[])),
        },
        Call::ModelsList,
    ];
    for call in calls {
        let what = format!("{} without a token on the engine endpoint", call.method());
        refused(raw.call(call).await, ErrorCode::CapabilityDenied, &what)?;
    }
    Ok(())
}

/// An app's token still works on the engine endpoint, and still only for
/// what its manifest allows.
pub(crate) async fn token_carried(shell: Client, engine: Connector) -> Outcome {
    let capabilities = Capabilities {
        models: Some(ModelAccess {
            any: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let app = manifest("endpoints-app", capabilities, &[]);
    let token = ok(shell.grant(app).await, "grant endpoints-app")?;
    let scoped = app_connection(&engine).await?.scoped(token);
    let what = "models.list with the app's token on the engine endpoint";
    ok(scoped.call(Call::ModelsList).await, what)?;
    let what = "system.status with an app token on the engine endpoint";
    refused(
        scoped.call(Call::SystemStatus).await,
        ErrorCode::CapabilityDenied,
        what,
    )
}
