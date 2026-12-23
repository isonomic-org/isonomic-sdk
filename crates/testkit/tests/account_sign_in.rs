// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Signing in on the sign-in page, by email and with a wallet, from begin
//! to finish; a page that waits, is declined, cancelled or expires; the
//! join rule; "Only this device"; and the passkey read.

use std::time::Duration;

use isonomic_client::{Client, ClientError};
use isonomic_proto::account::{AccountKind, Anchor, ChangeKind, SignInMethod};
use isonomic_proto::ErrorCode;
use isonomic_testkit::{
    TestEngine, EMAIL_WALLET, LOCAL_ADDRESS, PAGE_CODE, PAGE_EMAIL, SIGN_IN_PAGE_URL,
    WALLET_ADDRESS,
};

const OTHER_WALLET: &str = "0x6d2a9f4c1e8b37d05a3c9e1f7b4d2a8c6e0f5b93";

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn online() -> (TestEngine, Client) {
    let engine = TestEngine::new();
    engine.models().set_remote_enabled(true);
    let shell = engine.client();
    (engine, shell)
}

async fn subscribed(shell: &Client) {
    let mut live = shell.live();
    live.wait_for(|l| l.system.is_some()).await.unwrap();
}

#[tokio::test]
async fn email_on_the_page_signs_in_from_begin_to_finish() {
    let (engine, shell) = online();
    subscribed(&shell).await;
    let mut changes = shell.account().changes();
    let account = shell.account();
    let page = account.sign_in_begin(SignInMethod::Email).await.unwrap();
    assert_eq!(page.url, SIGN_IN_PAGE_URL);
    assert_eq!(page.code, PAGE_CODE);
    let signed = account.sign_in_finish(&page.session).await.unwrap();
    assert_eq!(signed.method, SignInMethod::Email);
    assert_eq!(signed.email.as_deref(), Some(PAGE_EMAIL));
    assert_eq!(signed.wallet, EMAIL_WALLET);
    // Today the account lives at the wallet's address: two fields, one value.
    assert_eq!(signed.account.address, EMAIL_WALLET);
    assert_eq!(signed.account.kind, AccountKind::Email);
    assert!(!signed.account.deployed);
    assert_eq!(signed.account.anchor, Anchor::NotAnchored);
    assert_eq!(account.get().await.unwrap(), signed.account);
    let methods = account.methods().await.unwrap();
    assert_eq!(methods.email.as_deref(), Some(PAGE_EMAIL));
    assert_eq!(methods.wallet.as_deref(), Some(EMAIL_WALLET));
    assert!(methods.managed);
    let change = changes.wait_for(|c| c.is_some()).await.unwrap().clone();
    assert_eq!(change.unwrap().what, ChangeKind::SignedIn);
    assert!(engine.account().open_pages().is_empty());
}

#[tokio::test]
async fn a_wallet_on_the_page_makes_a_wallet_account() {
    let (engine, shell) = online();
    engine.account().set_page_wallet(OTHER_WALLET);
    let account = shell.account();
    let page = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    let signed = account.sign_in_finish(&page.session).await.unwrap();
    assert_eq!((signed.method, signed.email), (SignInMethod::Wallet, None));
    assert_eq!(signed.wallet, OTHER_WALLET);
    assert_eq!(signed.account.address, OTHER_WALLET);
    assert_eq!(signed.account.kind, AccountKind::Wallet);
    assert_ne!(signed.account.address, LOCAL_ADDRESS);
    let methods = account.methods().await.unwrap();
    assert!(methods.email.is_none() && !methods.managed);
    // A wallet account may sign out without a saved kit.
    let local = account.sign_out(true).await.unwrap();
    assert_eq!(local.address, LOCAL_ADDRESS);
}

#[tokio::test]
async fn a_held_page_waits_for_the_person() {
    let (engine, shell) = online();
    engine.account().hold_pages(true);
    let account = shell.account();
    let page = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    let waiting = tokio::spawn({
        let account = account.clone();
        let session = page.session.clone();
        async move { account.sign_in_finish(&session).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        !waiting.is_finished(),
        "finish answered before the page ended"
    );
    // Other account calls go on meanwhile.
    assert!(!account.get().await.unwrap().signed_in());
    assert_eq!(engine.account().open_pages(), vec![page.session.clone()]);
    assert!(engine.account().finish_page(&page.session));
    let signed = waiting.await.unwrap().unwrap();
    assert_eq!(signed.account.address, WALLET_ADDRESS);
    assert!(
        !engine.account().finish_page(&page.session),
        "already ended"
    );
    // A second finish for a page that ended and was answered.
    let again = account.sign_in_finish(&page.session).await;
    assert_eq!(code(again), ErrorCode::CodeExpired);
}

#[tokio::test]
async fn the_network_is_checked_again_when_the_page_ends() {
    let (engine, shell) = online();
    engine.account().hold_pages(true);
    let account = shell.account();
    let page = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    let waiting = tokio::spawn({
        let account = account.clone();
        let session = page.session.clone();
        async move { account.sign_in_finish(&session).await }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    engine.models().set_remote_enabled(false);
    engine.account().finish_page(&page.session);
    assert_eq!(code(waiting.await.unwrap()), ErrorCode::RemoteDisabled);

    engine.models().set_remote_enabled(true);
    let page = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    let waiting = tokio::spawn({
        let account = account.clone();
        let session = page.session.clone();
        async move { account.sign_in_finish(&session).await }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    engine.account().set_reachable(false);
    engine.account().finish_page(&page.session);
    assert_eq!(code(waiting.await.unwrap()), ErrorCode::ServiceUnreachable);
    assert!(!account.get().await.unwrap().signed_in());
}

#[tokio::test]
async fn a_finish_whose_connection_drops_signs_nothing_in() {
    let (engine, shell) = online();
    engine.account().hold_pages(true);
    let page = shell
        .account()
        .sign_in_begin(SignInMethod::Wallet)
        .await
        .unwrap();
    let waiting = tokio::spawn({
        let account = shell.account();
        let session = page.session.clone();
        async move { account.sign_in_finish(&session).await }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    engine.go_offline();
    assert!(waiting.await.unwrap().is_err());
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!engine.account().finish_page(&page.session), "given up");
    assert!(!engine.account().account().signed_in());
}

#[tokio::test]
async fn declined_cancelled_and_expired_pages_change_nothing() {
    let (engine, shell) = online();
    engine.account().hold_pages(true);
    let account = shell.account();
    let declined = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    engine.account().decline_page(&declined.session);
    let answer = account.sign_in_finish(&declined.session).await;
    assert_eq!(code(answer), ErrorCode::SignInDeclined);

    let cancelled = account.sign_in_begin(SignInMethod::Email).await.unwrap();
    let waiting = tokio::spawn({
        let account = account.clone();
        let session = cancelled.session.clone();
        async move { account.sign_in_finish(&session).await }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    account.sign_in_cancel(&cancelled.session).await.unwrap();
    assert_eq!(code(waiting.await.unwrap()), ErrorCode::SignInDeclined);

    // A wallet that never answers: the page expires.
    let silent = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    engine.account().expire_page(&silent.session);
    let answer = account.sign_in_finish(&silent.session).await;
    assert_eq!(code(answer), ErrorCode::CodeExpired);

    // Past its time, by the clock.
    let late = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    engine.account().set_now(late.expires_at);
    let answer = account.sign_in_finish(&late.session).await;
    assert_eq!(code(answer), ErrorCode::CodeExpired);

    let unknown = account.sign_in_finish("si-none").await;
    assert_eq!(code(unknown), ErrorCode::CodeExpired);
    assert!(!account.get().await.unwrap().signed_in());
}

#[tokio::test]
async fn joining_an_account_with_computers_follows_the_join_rule() {
    let (engine, shell) = online();
    engine.account().existing_wallet(WALLET_ADDRESS);
    engine.identity().set_in_use(true);
    let account = shell.account();
    let page = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    let refused = account.sign_in_finish(&page.session).await;
    assert_eq!(code(refused), ErrorCode::AccountRefused);

    engine.identity().set_in_use(false);
    let page = account.sign_in_begin(SignInMethod::Wallet).await.unwrap();
    let signed = account.sign_in_finish(&page.session).await.unwrap();
    assert!(signed.account.deployed);
    assert_eq!(account.devices().await.unwrap().len(), 2);

    // Already signed in: no second page.
    let again = account.sign_in_begin(SignInMethod::Email).await;
    assert_eq!(code(again), ErrorCode::AccountRefused);
}

#[tokio::test]
async fn only_this_device_and_an_unreachable_service_stop_it() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let account = shell.account();
    let begin = account.sign_in_begin(SignInMethod::Email).await;
    assert_eq!(code(begin), ErrorCode::RemoteDisabled);
    let finish = account.sign_in_finish("si-1").await;
    assert_eq!(code(finish), ErrorCode::RemoteDisabled);
    // A malformed session is bad_request first.
    assert_eq!(
        code(account.sign_in_finish("").await),
        ErrorCode::BadRequest
    );
    // Cancelling and reading the passkey work offline.
    account.sign_in_cancel("si-1").await.unwrap();
    assert!(!account.passkey().await.unwrap().set_up);

    engine.models().set_remote_enabled(true);
    engine.account().set_reachable(false);
    let begin = account.sign_in_begin(SignInMethod::Wallet).await;
    assert_eq!(code(begin), ErrorCode::ServiceUnreachable);
}

#[tokio::test]
async fn a_passkey_is_read_only_on_an_account() {
    let (engine, shell) = online();
    engine.account().set_passkey(Some(1_794_850_300));
    let account = shell.account();
    // A passkey never makes an account: local reads none.
    assert!(!account.passkey().await.unwrap().set_up);
    let page = account.sign_in_begin(SignInMethod::Email).await.unwrap();
    account.sign_in_finish(&page.session).await.unwrap();
    let passkey = account.passkey().await.unwrap();
    assert!(passkey.set_up);
    assert_eq!(passkey.added, Some(1_794_850_300));
    engine.account().set_passkey(None);
    assert!(!account.passkey().await.unwrap().set_up);
}
