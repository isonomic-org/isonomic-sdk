// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Adding an email to an account that has none, as a wallet account: the
//! code step, what the email then reaches, and the rules that refuse it.

use isonomic_client::{AccountCalls, Client, ClientError};
use isonomic_proto::account::{ChangeKind, EmailOutcome, OneTimeCode, SignInMethod};
use isonomic_proto::ErrorCode;
use isonomic_testkit::{TestEngine, ACCOUNT_CODE, LOCAL_ADDRESS, WALLET_ADDRESS};

const EMAIL: &str = "added@example.com";
const OTHER_WALLET: &str = "0x6d2a9f4c1e8b37d05a3c9e1f7b4d2a8c6e0f5b93";

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

/// The refusal's code, after checking its words never repeat `email`.
fn quiet<T: std::fmt::Debug>(result: Result<T, ClientError>, email: &str) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => {
            assert!(!error.message.contains(email), "{}", error.message);
            error.code
        }
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn the_code() -> OneTimeCode {
    OneTimeCode::new(ACCOUNT_CODE)
}

/// An engine with "Only this device" off, signed in with a wallet on the
/// sign-in page, and its shell.
async fn wallet_account() -> (TestEngine, Client) {
    let engine = TestEngine::new();
    engine.models().set_remote_enabled(true);
    let shell = engine.client();
    let account = shell.account();
    let page = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    account.sign_in_finish(&page.session).await.unwrap();
    (engine, shell)
}

async fn added(account: &AccountCalls, email: &str) -> Result<(), ClientError> {
    let challenge = account.email_add_begin(email).await?;
    assert_eq!(challenge.email.as_deref(), Some(email));
    account
        .email_add_finish(&challenge.challenge, the_code())
        .await
        .map(drop)
}

#[tokio::test]
async fn a_wallet_account_adds_an_email_that_then_reaches_it() {
    let (engine, shell) = wallet_account().await;
    let mut live = shell.live();
    live.wait_for(|l| l.system.is_some()).await.unwrap();
    let mut changes = shell.account().changes();
    let account = shell.account();
    let before = account.methods().await.unwrap();
    assert!(before.email.is_none() && !before.managed);

    let challenge = account.email_add_begin(EMAIL).await.unwrap();
    assert!(engine
        .account()
        .emails()
        .contains(&(EMAIL.into(), "code".into())));
    let methods = account
        .email_add_finish(&challenge.challenge, the_code())
        .await
        .unwrap();
    assert_eq!(methods.email.as_deref(), Some(EMAIL));
    assert_eq!(methods.wallet.as_deref(), Some(WALLET_ADDRESS));
    assert!(methods.managed && !methods.strict);
    assert_eq!(account.methods().await.unwrap(), methods);
    let change = changes.wait_for(|c| c.is_some()).await.unwrap().clone();
    assert_eq!(change.unwrap().what, ChangeKind::MethodChanged);
    // The account is where it was.
    assert_eq!(account.get().await.unwrap().address, WALLET_ADDRESS);

    // Signed out, the email now finds the wallet's account.
    account.sign_out(true).await.unwrap();
    engine.account().set_now(challenge.resend_at);
    let begin = account.email_begin(EMAIL).await.unwrap();
    let verified = account
        .email_verify(&begin.challenge, the_code())
        .await
        .unwrap();
    assert_eq!(verified.outcome, EmailOutcome::Existing);
    assert_eq!(verified.address.as_deref(), Some(WALLET_ADDRESS));
}

#[tokio::test]
async fn only_an_account_with_no_email_adds_one() {
    let engine = TestEngine::new();
    engine.models().set_remote_enabled(true);
    let shell = engine.client();
    let account = shell.account();
    // A local computer is not signed in.
    let local = account.email_add_begin(EMAIL).await;
    assert_eq!(quiet(local, EMAIL), ErrorCode::AccountRefused);
    assert_eq!(account.get().await.unwrap().address, LOCAL_ADDRESS);

    // An email account changes its email instead.
    let begin = account.email_begin("first@example.com").await.unwrap();
    account
        .email_verify(&begin.challenge, the_code())
        .await
        .unwrap();
    account.email_create(&begin.challenge).await.unwrap();
    let again = account.email_add_begin(EMAIL).await;
    assert_eq!(quiet(again, EMAIL), ErrorCode::AccountRefused);
}

#[tokio::test]
async fn a_second_email_begun_alongside_is_refused_once_one_is_added() {
    let (_engine, shell) = wallet_account().await;
    let account = shell.account();
    let first = account.email_add_begin(EMAIL).await.unwrap().challenge;
    let second = account
        .email_add_begin("second@example.com")
        .await
        .unwrap()
        .challenge;
    account.email_add_finish(&first, the_code()).await.unwrap();
    let late = account.email_add_finish(&second, the_code()).await;
    assert_eq!(code(late), ErrorCode::AccountRefused);
    let methods = account.methods().await.unwrap();
    assert_eq!(methods.email.as_deref(), Some(EMAIL));
}

#[tokio::test]
async fn signing_out_ends_the_challenge_and_sign_in_challenges_add_nothing() {
    let (engine, shell) = wallet_account().await;
    let account = shell.account();
    let challenge = account.email_add_begin(EMAIL).await.unwrap().challenge;
    account.sign_out(true).await.unwrap();
    // Local again, a sign-in challenge is opened and its code checked.
    let sign_in = account.email_begin("local@example.com").await.unwrap();
    let sign_in = sign_in.challenge;
    account.email_verify(&sign_in, the_code()).await.unwrap();
    // Another wallet account signs in on this computer.
    engine.account().set_page_wallet(OTHER_WALLET);
    let page = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    account.sign_in_finish(&page.session).await.unwrap();
    let old = account.email_add_finish(&challenge, the_code()).await;
    assert_eq!(code(old), ErrorCode::CodeExpired);
    let foreign = account.email_add_finish(&sign_in, the_code()).await;
    assert_eq!(code(foreign), ErrorCode::CodeExpired);
    assert!(account.methods().await.unwrap().email.is_none());
}

#[tokio::test]
async fn codes_are_resent_only_after_the_wait() {
    let (engine, shell) = wallet_account().await;
    let account = shell.account();
    let first = account.email_add_begin(EMAIL).await.unwrap();
    let soon = account.email_add_begin(EMAIL).await;
    assert_eq!(quiet(soon, EMAIL), ErrorCode::RateLimited);
    engine.account().set_now(first.resend_at);
    account.email_add_begin(EMAIL).await.unwrap();
}

#[tokio::test]
async fn an_email_with_an_account_of_its_own_is_refused() {
    let (engine, shell) = wallet_account().await;
    engine.account().existing(EMAIL, "0x7c1d");
    let account = shell.account();
    let challenge = account.email_add_begin(EMAIL).await.unwrap().challenge;
    let taken = account.email_add_finish(&challenge, the_code()).await;
    assert_eq!(quiet(taken, EMAIL), ErrorCode::AccountRefused);
    // The checked code spent the challenge.
    let again = account.email_add_finish(&challenge, the_code()).await;
    assert_eq!(code(again), ErrorCode::CodeExpired);
    let methods = account.methods().await.unwrap();
    assert!(methods.email.is_none() && !methods.managed);
    // Another email still works.
    added(&account, "other@example.com").await.unwrap();
}

#[tokio::test]
async fn codes_and_challenges_are_checked() {
    let (_engine, shell) = wallet_account().await;
    let account = shell.account();
    assert_eq!(
        code(account.email_add_begin("not an email").await),
        ErrorCode::BadRequest
    );
    let challenge = account.email_add_begin(EMAIL).await.unwrap().challenge;
    let short = account
        .email_add_finish(&challenge, OneTimeCode::new("12"))
        .await;
    assert_eq!(code(short), ErrorCode::BadRequest);
    let wrong = account
        .email_add_finish(&challenge, OneTimeCode::new("000000"))
        .await;
    assert_eq!(code(wrong), ErrorCode::CodeWrong);
    // A challenge of another kind does not add an email.
    let close = account.close_begin().await.unwrap().challenge;
    let other = account.email_add_finish(&close, the_code()).await;
    assert_eq!(code(other), ErrorCode::CodeExpired);
    let unknown = account.email_add_finish("ch-404", the_code()).await;
    assert_eq!(code(unknown), ErrorCode::CodeExpired);
    // The right code still adds it, and spends the challenge.
    account
        .email_add_finish(&challenge, the_code())
        .await
        .unwrap();
    let spent = account.email_add_finish(&challenge, the_code()).await;
    assert_eq!(code(spent), ErrorCode::CodeExpired);
}

#[tokio::test]
async fn it_needs_the_network_and_the_service() {
    let (engine, shell) = wallet_account().await;
    let account = shell.account();
    engine.models().set_remote_enabled(false);
    let off = account.email_add_begin(EMAIL).await;
    assert_eq!(code(off), ErrorCode::RemoteDisabled);
    let off = account.email_add_finish("ch-1", the_code()).await;
    assert_eq!(code(off), ErrorCode::RemoteDisabled);
    // A malformed call is bad_request first, whatever the switch.
    let bad = account.email_add_begin("x").await;
    assert_eq!(code(bad), ErrorCode::BadRequest);

    engine.models().set_remote_enabled(true);
    engine.account().set_reachable(false);
    let gone = account.email_add_begin(EMAIL).await;
    assert_eq!(code(gone), ErrorCode::ServiceUnreachable);
}
