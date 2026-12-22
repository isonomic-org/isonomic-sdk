// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The account: local until the person signs in, signing in with an email
//! code (a new account, or joining one), the computers in it, signing out,
//! closing, "Only this device", and the events the window follows.

use std::time::Duration;

use isonomic_client::{AccountCalls, Client, ClientError};
use isonomic_proto::account::{
    AccountKind, Anchor, ChangeKind, CloseFinish, EmailChangeFinish, EmailOutcome, OneTimeCode,
};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::{TestEngine, ACCOUNT_CODE, LOCAL_ADDRESS, PAIRING_CODE};

const OTHER: &str = "0x91c4e8b27d6a03f5e1b9c2d7a4f86e0b3c5d9a12";

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn the_code() -> OneTimeCode {
    OneTimeCode::new(ACCOUNT_CODE)
}

/// An engine with "Only this device" off, and its shell.
fn online() -> (TestEngine, Client) {
    let engine = TestEngine::new();
    engine.models().set_remote_enabled(true);
    let shell = engine.client();
    (engine, shell)
}

/// Sign in with `email` up to a checked code.
async fn verified(account: &AccountCalls, email: &str) -> (String, EmailOutcome) {
    let challenge = account.email_begin(email).await.unwrap();
    let id = challenge.challenge;
    let verified = account.email_verify(&id, the_code()).await.unwrap();
    (id, verified.outcome)
}

/// Wait until the shell's status subscription is open, so events reach it.
async fn subscribed(shell: &Client) {
    let mut live = shell.live();
    live.wait_for(|l| l.system.is_some()).await.unwrap();
}

#[tokio::test]
async fn not_signed_in_is_the_local_identity() {
    let (_engine, shell) = online();
    let account = shell.account().get().await.unwrap();
    assert_eq!(account.address, LOCAL_ADDRESS);
    assert_eq!(
        (account.kind, account.anchor),
        (AccountKind::Local, Anchor::NotAnchored)
    );
    assert!(!account.signed_in() && !account.deployed);
    let devices = shell.account().devices().await.unwrap();
    assert!(devices.len() == 1 && devices[0].this, "{devices:?}");
    let methods = shell.account().methods().await.unwrap();
    assert!(methods.email.is_none() && !methods.managed);
}

#[tokio::test]
async fn a_new_email_makes_the_account_from_this_identity() {
    let (engine, shell) = online();
    subscribed(&shell).await;
    let mut changes = shell.account().changes();
    let account = shell.account();
    let (challenge, outcome) = verified(&account, "name@example.com").await;
    assert_eq!(outcome, EmailOutcome::New);
    let made = account.email_create(&challenge).await.unwrap();
    assert_eq!(
        (made.kind, made.address.as_str()),
        (AccountKind::Email, LOCAL_ADDRESS)
    );
    let methods = account.methods().await.unwrap();
    assert_eq!(methods.email.as_deref(), Some("name@example.com"));
    assert!(methods.managed && !methods.strict);
    changes.wait_for(|c| c.is_some()).await.unwrap();
    let change = changes.borrow().clone().unwrap();
    assert_eq!(change.what, ChangeKind::SignedIn);
    assert_eq!(
        engine.account().emails(),
        [("name@example.com".into(), "code".into())]
    );
    // The challenge is spent.
    assert_eq!(
        code(account.email_create(&challenge).await),
        ErrorCode::CodeExpired
    );
}

#[tokio::test]
async fn an_email_with_an_account_brings_this_computer_in() {
    let (engine, shell) = online();
    engine.account().existing("name@example.com", OTHER);
    let account = shell.account();
    let (challenge, outcome) = verified(&account, "name@example.com").await;
    assert_eq!(outcome, EmailOutcome::Existing);
    assert_eq!(
        code(account.email_create(&challenge).await),
        ErrorCode::BadRequest
    );
    let joined = account.email_join(&challenge).await.unwrap();
    assert_eq!(
        (joined.address.as_str(), joined.kind),
        (OTHER, AccountKind::Email)
    );
    let devices = account.devices().await.unwrap();
    assert_eq!(devices.len(), 2);
    assert!(devices[0].this && !devices[1].this);
    let notice = ("name@example.com".to_string(), "notice".to_string());
    assert!(
        engine.account().emails().contains(&notice),
        "the person is told"
    );
}

#[tokio::test]
async fn strict_mode_and_data_on_this_computer_keep_it_out() {
    let (engine, shell) = online();
    engine.account().existing("name@example.com", OTHER);
    engine.account().set_strict("name@example.com", true);
    let account = shell.account();
    let (challenge, _) = verified(&account, "name@example.com").await;
    assert_eq!(
        code(account.email_join(&challenge).await),
        ErrorCode::AccountRefused
    );

    engine.account().set_strict("name@example.com", false);
    engine.identity().set_in_use(true);
    engine
        .account()
        .set_now(isonomic_testkit::DEFAULT_KIT_NOW + 31);
    let (challenge, _) = verified(&account, "name@example.com").await;
    assert_eq!(
        code(account.email_join(&challenge).await),
        ErrorCode::AccountRefused
    );
    assert!(!account.get().await.unwrap().signed_in());
}

#[tokio::test]
async fn wrong_codes_expiry_and_resending() {
    let (engine, shell) = online();
    let account = shell.account();
    let challenge = account.email_begin("name@example.com").await.unwrap();
    assert_eq!(challenge.resend_at, challenge.expires_at - 570);
    let id = challenge.challenge;
    let wrong = OneTimeCode::new("000000");
    for _ in 0..4 {
        assert_eq!(
            code(account.email_verify(&id, wrong.clone()).await),
            ErrorCode::CodeWrong
        );
    }
    let last = account.email_verify(&id, wrong).await;
    assert_eq!(
        code(last),
        ErrorCode::CodeExpired,
        "five wrong codes end it"
    );
    let soon = account.email_begin("name@example.com").await;
    assert_eq!(code(soon), ErrorCode::RateLimited);
    let malformed = account.email_verify(&id, OneTimeCode::new("12")).await;
    assert_eq!(code(malformed), ErrorCode::BadRequest);
    assert_eq!(
        code(account.email_begin("not an email").await),
        ErrorCode::BadRequest
    );

    engine
        .account()
        .set_now(isonomic_testkit::DEFAULT_KIT_NOW + 30);
    let again = account.email_begin("name@example.com").await.unwrap();
    engine
        .account()
        .set_now(isonomic_testkit::DEFAULT_KIT_NOW + 30 + 600);
    let late = account.email_verify(&again.challenge, the_code()).await;
    assert_eq!(code(late), ErrorCode::CodeExpired);
}

#[tokio::test]
async fn only_this_device_pauses_the_network_side() {
    let engine = TestEngine::new();
    let shell = engine.client();
    subscribed(&shell).await;
    let account = shell.account();
    let paused = account.email_begin("name@example.com").await;
    assert_eq!(code(paused), ErrorCode::RemoteDisabled);
    assert_eq!(account.get().await.unwrap().anchor, Anchor::Paused);
    assert!(account.devices().await.is_ok(), "reading works offline");

    let mut remote = shell.remote_state();
    engine.models().set_remote_enabled(true);
    remote.wait_for(|on| *on == Some(true)).await.unwrap();
    assert_eq!(account.get().await.unwrap().anchor, Anchor::NotAnchored);
    engine.account().set_reachable(false);
    let unreachable = account.email_begin("name@example.com").await;
    assert_eq!(code(unreachable), ErrorCode::ServiceUnreachable);
    engine.models().set_remote_enabled(false);
    remote.wait_for(|on| *on == Some(false)).await.unwrap();
}

#[tokio::test]
async fn computers_join_are_renamed_and_removed() {
    let (engine, shell) = online();
    subscribed(&shell).await;
    let account = shell.account();
    let (challenge, _) = verified(&account, "name@example.com").await;
    account.email_create(&challenge).await.unwrap();
    let mut changes = account.changes();
    let studio = engine.account().device_joins("Studio");
    changes
        .wait_for(|c| {
            c.as_ref()
                .is_some_and(|c| c.what == ChangeKind::DeviceJoined)
        })
        .await
        .unwrap();
    let this = account.devices().await.unwrap()[0].id.clone();
    let renamed = account.rename_device(&this, "Work laptop").await.unwrap();
    assert_eq!(renamed[0].name, "Work laptop");
    assert_eq!(
        code(account.rename_device(&this, " ").await),
        ErrorCode::BadRequest
    );
    assert_eq!(
        code(account.remove_device(&this).await),
        ErrorCode::BadRequest
    );
    assert_eq!(
        code(account.remove_device("dev-none").await),
        ErrorCode::NotFound
    );
    let left = account.remove_device(&studio.id).await.unwrap();
    assert_eq!(left.len(), 1);
    changes
        .wait_for(|c| c.as_ref().is_some_and(|c| c.what == ChangeKind::DeviceLeft))
        .await
        .unwrap();
    let (pairing, _) = account.add_device_begin().await.unwrap();
    assert_eq!(pairing.reveal(), PAIRING_CODE);
}

#[tokio::test]
async fn a_pairing_code_brings_a_local_computer_in() {
    let (engine, shell) = online();
    engine.account().existing("name@example.com", OTHER);
    engine
        .account()
        .offer_pairing(PAIRING_CODE, "name@example.com");
    let account = shell.account();
    assert_eq!(
        code(account.add_device_begin().await),
        ErrorCode::AccountRefused
    );
    let wrong = account.add_device_finish(OneTimeCode::new("111111")).await;
    assert_eq!(code(wrong), ErrorCode::CodeWrong);
    let joined = account
        .add_device_finish(OneTimeCode::new(PAIRING_CODE))
        .await
        .unwrap();
    assert_eq!(joined.address, OTHER);
}

#[tokio::test]
async fn signing_out_needs_a_saved_kit_on_the_only_computer() {
    let (engine, shell) = online();
    let account = shell.account();
    assert_eq!(
        code(account.sign_out(true).await),
        ErrorCode::AccountRefused
    );
    let (challenge, _) = verified(&account, "name@example.com").await;
    account.email_create(&challenge).await.unwrap();
    assert_eq!(
        code(account.sign_out(true).await),
        ErrorCode::AccountRefused
    );
    shell.kit_export(true).await.unwrap();
    shell.kit_saved().await.unwrap();
    // Signing out works with "Only this device" on.
    engine.models().set_remote_enabled(false);
    let local = account.sign_out(true).await.unwrap();
    assert_eq!(
        (local.kind, local.address.as_str()),
        (AccountKind::Local, LOCAL_ADDRESS)
    );
    assert_eq!(engine.account().sign_outs(), [true]);
    assert!(account.methods().await.unwrap().email.is_none());
}

#[tokio::test]
async fn the_email_changes_and_strict_mode_turns() {
    let (_engine, shell) = online();
    let account = shell.account();
    let (challenge, _) = verified(&account, "name@example.com").await;
    account.email_create(&challenge).await.unwrap();
    let change = account.email_change_begin("new@example.com").await.unwrap();
    let finish = |old: &str| EmailChangeFinish {
        challenge: change.challenge.clone(),
        code: the_code(),
        old_code: OneTimeCode::new(old),
    };
    assert_eq!(
        code(account.email_change_finish(finish("111111")).await),
        ErrorCode::CodeWrong
    );
    let methods = account
        .email_change_finish(finish(ACCOUNT_CODE))
        .await
        .unwrap();
    assert_eq!(methods.email.as_deref(), Some("new@example.com"));
    assert!(account.email_strict(true).await.unwrap().strict);
    let removed = account.email_remove().await;
    assert_eq!(code(removed), ErrorCode::AccountRefused, "the only method");
}

#[tokio::test]
async fn closing_needs_the_code_and_the_persons_confirmation() {
    let (engine, shell) = online();
    subscribed(&shell).await;
    let account = shell.account();
    let (challenge, _) = verified(&account, "name@example.com").await;
    account.email_create(&challenge).await.unwrap();
    engine
        .account()
        .set_now(isonomic_testkit::DEFAULT_KIT_NOW + 31);
    let closing = account.close_begin().await.unwrap();
    assert_eq!(closing.email.as_deref(), Some("name@example.com"));
    let finish = |confirmed| CloseFinish {
        challenge: closing.challenge.clone(),
        code: Some(the_code()),
        person_confirmed: confirmed,
    };
    assert_eq!(
        code(account.close_finish(finish(false)).await),
        ErrorCode::AccountRefused
    );
    let file = account.export().await.unwrap();
    assert!(file.contains(LOCAL_ADDRESS), "{file}");
    let mut changes = account.changes();
    let local = account.close_finish(finish(true)).await.unwrap();
    assert_eq!(local.kind, AccountKind::Local);
    changes
        .wait_for(|c| c.as_ref().is_some_and(|c| c.what == ChangeKind::Closed))
        .await
        .unwrap();
    // The service forgot the email: signing in again makes a new account.
    engine
        .account()
        .set_now(isonomic_testkit::DEFAULT_KIT_NOW + 62);
    let (_, outcome) = verified(&account, "name@example.com").await;
    assert_eq!(outcome, EmailOutcome::New);
}

#[tokio::test]
async fn apps_never_reach_the_account() {
    let (engine, _shell) = online();
    let manifest = Manifest {
        id: "com.isonomic.chat".into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities::default(),
        schemas: vec![],
    };
    let app = engine.app_client(&manifest);
    let call = isonomic_proto::Call::AccountGet(Default::default());
    let refused = tokio::time::timeout(Duration::from_secs(2), app.call(call)).await;
    assert_eq!(code(refused.unwrap()), ErrorCode::CapabilityDenied);
}
