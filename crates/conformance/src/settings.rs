// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings interface (values kept by key, an app's own scope, a live
//! scope) and the account interface's checks that need no sign-in
//! service: the local account, and malformed calls refused first.
//!
//! The settings checks write keys under `conformance.` in the test apps'
//! scopes and in the window's own, and remove the window's again.

use std::time::Duration;

use isonomic_proto::account::{AccountKind, EmailVerify, OneTimeCode, RenameDevice};
use isonomic_proto::{Call, Capabilities, ErrorCode, Json};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

fn json(value: serde_json::Value) -> Json {
    Json(value)
}

/// The window keeps, reads, lists and removes a key of its own; `null`
/// and a malformed key are `bad_request`.
pub async fn round_trip(target: Target) -> Outcome {
    let settings = target.shell.settings();
    let key = "conformance.round_trip";
    let value = json(serde_json::json!({"on": true, "n": [1, 2]}));
    ok(settings.set(key, value.clone()).await, "set")?;
    let got = ok(settings.get(key).await, "get")?;
    ensure(got.as_ref() == Some(&value), || {
        format!("get answered {got:?}")
    })?;
    let listed = ok(settings.list().await, "list")?;
    ensure(listed.iter().any(|s| s.key == key), || {
        "list left it out".into()
    })?;
    ok(settings.remove(key).await, "remove")?;
    ok(settings.remove(key).await, "remove again")?;
    let gone = ok(settings.get(key).await, "get after remove")?;
    ensure(gone.is_none(), || format!("removed, still {gone:?}"))?;
    let null = settings.set(key, json(serde_json::Value::Null)).await;
    refused(null, ErrorCode::BadRequest, "a null value")?;
    let upper = settings
        .set("Conformance", json(serde_json::json!(1)))
        .await;
    refused(upper, ErrorCode::BadRequest, "a key with a capital")
}

/// An app needs no capability for its own scope, never reaches another
/// app's, and the shell reaches both.
pub async fn scoped(target: Target) -> Outcome {
    let one = manifest("settings-one", Capabilities::default(), &[]);
    let two = manifest("settings-two", Capabilities::default(), &[]);
    let (one_id, two_id) = (one.id.clone(), two.id.clone());
    let one = target.app(one).await?.settings();
    let two = target.app(two).await?.settings();
    let key = "conformance.scoped";
    ok(
        one.set(key, json(serde_json::json!("one"))).await,
        "an app's own",
    )?;
    let other = ok(two.get(key).await, "another app's same key")?;
    ensure(other.is_none(), || format!("scopes are shared: {other:?}"))?;
    let named = two.of(&one_id).get(key).await;
    refused(named, ErrorCode::CapabilityDenied, "another app's scope")?;
    let shell = target.shell.settings();
    let seen = ok(shell.of(&one_id).get(key).await, "the shell naming the app")?;
    ensure(seen.is_some(), || {
        "the shell does not see the app's key".into()
    })?;
    let window = ok(shell.get(key).await, "the window's own")?;
    ensure(window.is_none(), || {
        "the app's key is in the window's scope".into()
    })?;
    ok(shell.of(&two_id).list().await, "the shell listing an app").map(|_| ())
}

/// A live scope answers it as it is, then each change: the shell's change
/// to an app's key reaches the app's stream, and a removal arrives with
/// no value.
pub async fn subscribe(target: Target) -> Outcome {
    let app = manifest("settings-live", Capabilities::default(), &[]);
    let id = app.id.clone();
    let app = target.app(app).await?.settings();
    let key = "conformance.live";
    ok(app.set(key, json(serde_json::json!(1))).await, "set")?;
    let mut live = ok(app.subscribe().await, "subscribe")?;
    let snapshot = live.snapshot().to_vec();
    ensure(snapshot.iter().any(|s| s.key == key), || {
        format!("the snapshot left the key out: {snapshot:?}")
    })?;
    let shell = target.shell.settings().of(&id);
    ok(
        shell.set(key, json(serde_json::json!(2))).await,
        "the shell's set",
    )?;
    ok(shell.remove(key).await, "the shell's remove")?;
    let mut seen = Vec::new();
    for _ in 0..2 {
        match tokio::time::timeout(Duration::from_secs(5), live.next()).await {
            Ok(Some(change)) => seen.push(change),
            other => return Err(format!("a change did not arrive: {other:?}")),
        }
    }
    let values: Vec<Option<Json>> = seen.iter().map(|c| c.value.clone()).collect();
    let want = vec![Some(json(serde_json::json!(2))), None];
    ensure(values == want && seen.iter().all(|c| c.key == key), || {
        format!("changes {seen:?}")
    })
}

/// `account.get` answers, and a test engine that nobody signed in to is
/// local; its computers list this one.
pub async fn account_local(target: Target) -> Outcome {
    let account = ok(target.shell.account().get().await, "account.get")?;
    ensure(!account.address.is_empty(), || "an empty address".into())?;
    ensure(account.kind == AccountKind::Local, || {
        format!("a test engine already signed in: {account:?}")
    })?;
    let devices = ok(target.shell.account().devices().await, "account.devices")?;
    let this = devices.iter().filter(|d| d.this).count();
    ensure(this == 1, || {
        format!("{this} computers are this one: {devices:?}")
    })
}

/// A malformed email, code or name is `bad_request` before anything else,
/// whether "Only this device" is on or the service is reachable.
pub async fn account_checked(target: Target) -> Outcome {
    let account = target.shell.account();
    let bad = ErrorCode::BadRequest;
    refused(
        account.email_begin("not an email").await,
        bad,
        "a malformed email",
    )?;
    let verify = Call::AccountEmailVerify(EmailVerify {
        challenge: "conformance-none".into(),
        code: OneTimeCode::new("12"),
    });
    refused(target.shell.call(verify).await, bad, "a two-digit code")?;
    let rename = Call::AccountRenameDevice(RenameDevice {
        device: "conformance-none".into(),
        name: "\n".into(),
    });
    refused(
        target.shell.call(rename).await,
        bad,
        "a blank computer name",
    )
}
