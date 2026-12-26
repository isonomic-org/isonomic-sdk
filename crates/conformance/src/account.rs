// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The account interface's checks that need no sign-in service: the
//! local account, and malformed calls refused first.

use isonomic_proto::account::{AccountKind, EmailVerify, OneTimeCode, RenameDevice};
use isonomic_proto::Call;
use isonomic_proto::ErrorCode;

use crate::{ensure, ok, refused, Outcome, Target};

/// `account.get` answers, and a test engine that nobody signed in to is
/// local; its computers list this one.
pub async fn local(target: Target) -> Outcome {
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

/// A malformed email, code, name, sign-in session or pairing, or a
/// built-in wallet with no way back, is `bad_request` before anything
/// else, whether "Only this device" is on or the service is reachable.
pub async fn checked(target: Target) -> Outcome {
    let account = target.shell.account();
    let bad = ErrorCode::BadRequest;
    refused(
        account.email_begin("not an email").await,
        bad,
        "a malformed email",
    )?;
    refused(
        account.email_add_begin("not an email").await,
        bad,
        "a malformed email to add",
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
    )?;
    refused(
        account.sign_in_finish("").await,
        bad,
        "an empty sign-in session",
    )?;
    refused(
        account.wallet_pair_status("", None).await,
        bad,
        "an empty pairing session",
    )?;
    refused(
        account.wallet_create(Default::default()).await,
        bad,
        "a built-in wallet with neither an email nor the recovery kit",
    )
}
