// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `sign_in` group ([`run_sign_in`]): an email account made from this
//! computer, left, and come back to with the same email. It runs apart
//! from `run`, against an engine whose sign-in service is a test one the
//! caller can read codes from ([`TestSignIn`]): the test engine's, or a
//! test sign-in program with a mailbox file.
//!
//! The group turns "Only this device" off for its run and back as it was,
//! and leaves the engine signed out, as it found it.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use isonomic_client::{AccountCalls, Connector};
use isonomic_proto::account::{AccountKind, EmailOutcome, OneTimeCode};

use crate::{connect, ensure, ok, Outcome, Report};

/// How long the group's one check may take: a code may have to wait for
/// the service's resend time.
pub const SIGN_IN_LIMIT: Duration = Duration::from_secs(120);

/// The email the group signs in with. The test service must not know it.
pub const SIGN_IN_EMAIL: &str = "conformance-sign-in@example.com";

/// The test sign-in service behind the engine, as the caller reaches it.
pub trait TestSignIn: Send + Sync {
    /// The code the service sent to `email` just now, once it has come:
    /// never one read before. `None` when none came.
    fn code(&self, email: &str) -> Option<OneTimeCode>;

    /// Let the service send `email` a new code now, after one sent at
    /// most a moment ago: move its clock past `resend_at` (Unix seconds),
    /// or wait until then.
    fn allow_resend<'a>(
        &'a self,
        email: &'a str,
        resend_at: u64,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
}

/// Run the `sign_in` group against the engine behind `connector`, reading
/// codes through `service`. Needs a Tokio runtime.
pub async fn run_sign_in(connector: Connector, service: &dyn TestSignIn) -> Report {
    let target = match connect(connector).await {
        Ok(target) => target,
        Err(report) => return report,
    };
    let models = target.shell.models();
    let account = target.shell.account();
    let was = models.remote().await;
    let started_local = matches!(account.get().await, Ok(a) if !a.signed_in());
    let check = async {
        ok(models.set_remote(true).await, "models.remote on")?;
        email_round_trip(&account, service).await
    };
    let outcome = tokio::time::timeout(SIGN_IN_LIMIT, check)
        .await
        .unwrap_or_else(|_| Err(format!("no result within {SIGN_IN_LIMIT:?}")));
    // A check that failed half way leaves no account it made behind.
    let signed_in = matches!(account.get().await, Ok(a) if a.signed_in());
    if started_local && signed_in {
        let _ = account.sign_out(true).await;
    }
    if let Ok(was) = was {
        let _ = models.set_remote(was).await;
    }
    Report {
        results: vec![("sign_in.email_round_trip", outcome)],
    }
}

/// A new email makes the account from this computer's identity; signed
/// out with its data kept, the same email finds that account and brings
/// this computer back in at the same address.
async fn email_round_trip(account: &AccountCalls, service: &dyn TestSignIn) -> Outcome {
    let local = ok(account.get().await, "account.get")?;
    ensure(local.kind == AccountKind::Local, || {
        format!("the engine is already signed in: {local:?}")
    })?;

    let (challenge, resend_at, verified) = code_step(account, service).await?;
    ensure(verified == EmailOutcome::New, || {
        format!("{SIGN_IN_EMAIL} is known to the test service: {verified:?}")
    })?;
    let made = ok(account.email_create(&challenge).await, "email_create")?;
    ensure(made.kind == AccountKind::Email, || {
        format!("email_create made {made:?}")
    })?;
    ensure(made.address == local.address, || {
        format!("a new email moved the address to {}", made.address)
    })?;
    let methods = ok(account.methods().await, "account.methods")?;
    ensure(methods.email.as_deref() == Some(SIGN_IN_EMAIL), || {
        format!("the methods read {methods:?}")
    })?;

    let left = ok(account.sign_out(true).await, "sign_out")?;
    ensure(left.kind == AccountKind::Local, || {
        format!("signed out, still {left:?}")
    })?;
    service.allow_resend(SIGN_IN_EMAIL, resend_at).await;
    let (challenge, _, verified) = code_step(account, service).await?;
    ensure(verified == EmailOutcome::Existing, || {
        format!("the email no longer finds its account: {verified:?}")
    })?;
    let back = ok(account.email_join(&challenge).await, "email_join")?;
    ensure(back.address == made.address, || {
        format!("came back at {}, made at {}", back.address, made.address)
    })?;
    ok(account.sign_out(true).await, "sign_out at the end").map(drop)
}

/// Send a code to [`SIGN_IN_EMAIL`], read it from the service and check
/// it: the challenge, when the next code may be sent, and the outcome.
async fn code_step(
    account: &AccountCalls,
    service: &dyn TestSignIn,
) -> Result<(String, u64, EmailOutcome), String> {
    let sent = ok(account.email_begin(SIGN_IN_EMAIL).await, "email_begin")?;
    let code = service
        .code(SIGN_IN_EMAIL)
        .ok_or_else(|| "the test service sent no code".to_string())?;
    let verified = ok(
        account.email_verify(&sent.challenge, code).await,
        "email_verify",
    )?;
    Ok((sent.challenge, sent.resend_at, verified.outcome))
}
