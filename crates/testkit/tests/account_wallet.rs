// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Signing in with no browser: the built-in wallet with an email or the
//! recovery kit, and a phone wallet paired by QR code, followed state by
//! state; the purposes' rules, cancelling, expiry and "Only this device".

use std::time::Duration;

use isonomic_client::{Client, ClientError};
use isonomic_proto::account::{
    AccountKind, Anchor, ChangeKind, EmailOutcome, OneTimeCode, PairingBegin, PairingPurpose,
    PairingState, WalletCreate,
};
use isonomic_proto::{Call, ErrorCode};
use isonomic_testkit::{
    TestEngine, ACCOUNT_CODE, LOCAL_ADDRESS, PAIRING_URI, PHONE_WALLET, PHONE_WALLET_NAME,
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

/// Wait until a status is waiting on `session`, so what the test does next
/// has to wake it.
async fn until_waiting(engine: &TestEngine, session: &str) {
    while engine.account().waiting_statuses(session) == 0 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

fn kit() -> WalletCreate {
    WalletCreate {
        kit_confirmed: true,
        ..Default::default()
    }
}

#[tokio::test]
async fn the_built_in_wallet_with_the_kit_works_offline() {
    let engine = TestEngine::new();
    let shell = engine.client();
    subscribed(&shell).await;
    let mut changes = shell.account().changes();
    let account = shell.account();
    // Neither way back: bad_request; the kit not saved yet: refused.
    let neither = account.wallet_create(WalletCreate::default()).await;
    assert_eq!(code(neither), ErrorCode::BadRequest);
    assert_eq!(
        code(account.wallet_create(kit()).await),
        ErrorCode::AccountRefused
    );
    shell.kit_export(true).await.unwrap();
    shell.kit_saved().await.unwrap();
    let made = account.wallet_create(kit()).await.unwrap();
    assert_eq!(made.address, LOCAL_ADDRESS);
    assert_eq!(made.kind, AccountKind::IsonomicWallet);
    assert!(made.signed_in() && !made.deployed);
    // Offline, the answer reads as `account.get` does.
    assert_eq!(made.anchor, Anchor::Paused);
    let methods = account.methods().await.unwrap();
    assert!(methods.email.is_none() && methods.wallet.is_none() && !methods.managed);
    let change = changes.wait_for(|c| c.is_some()).await.unwrap().clone();
    assert_eq!(change.unwrap().what, ChangeKind::SignedIn);
    let again = account.wallet_create(kit()).await;
    assert_eq!(code(again), ErrorCode::AccountRefused);
}

#[tokio::test]
async fn the_built_in_wallet_with_an_email_needs_a_new_email_online() {
    let (engine, shell) = online();
    let account = shell.account();
    engine.account().existing("taken@example.com", OTHER_WALLET);
    let taken = account.email_begin("taken@example.com").await.unwrap();
    let checked = account
        .email_verify(&taken.challenge, OneTimeCode::new(ACCOUNT_CODE))
        .await
        .unwrap();
    assert_eq!(checked.outcome, EmailOutcome::Existing);
    let create = |challenge: &str| WalletCreate {
        email_challenge: Some(challenge.into()),
        kit_confirmed: false,
    };
    let refused = account.wallet_create(create(&taken.challenge)).await;
    assert_eq!(code(refused), ErrorCode::BadRequest);
    let fresh = account.email_begin("name@example.com").await.unwrap();
    account
        .email_verify(&fresh.challenge, OneTimeCode::new(ACCOUNT_CODE))
        .await
        .unwrap();
    engine.models().set_remote_enabled(false);
    let offline = account.wallet_create(create(&fresh.challenge)).await;
    assert_eq!(code(offline), ErrorCode::RemoteDisabled);
    engine.models().set_remote_enabled(true);
    let made = account
        .wallet_create(create(&fresh.challenge))
        .await
        .unwrap();
    assert_eq!(made.kind, AccountKind::IsonomicWallet);
    let methods = account.methods().await.unwrap();
    assert_eq!(methods.email.as_deref(), Some("name@example.com"));
    assert!(methods.managed && methods.wallet.is_none());
    // Signed in now: refused, and the challenge is spent.
    let spent = account.wallet_create(create(&fresh.challenge)).await;
    assert_eq!(code(spent), ErrorCode::AccountRefused);
}

#[tokio::test]
async fn a_phone_wallet_signs_up_through_every_state() {
    let (engine, shell) = online();
    subscribed(&shell).await;
    engine.account().hold_pairings(true);
    let account = shell.account();
    let pairing = account
        .wallet_pair_begin(PairingPurpose::SignUp)
        .await
        .unwrap();
    assert_eq!(pairing.uri, PAIRING_URI);
    assert!(!pairing.computer_name.is_empty() && !pairing.fingerprint.is_empty());
    let session = pairing.session.clone();
    let now = account.wallet_pair_status(&session, None).await.unwrap();
    assert_eq!((now.step, now.state), (1, PairingState::Waiting));
    // A status for the next state waits until the phone scans.
    let next = {
        let account = shell.account();
        let session = session.clone();
        tokio::spawn(async move { account.wallet_pair_status(&session, Some(1)).await })
    };
    until_waiting(&engine, &session).await;
    assert!(!next.is_finished());
    assert!(engine.account().scan_pairing(&session));
    let connected = next.await.unwrap().unwrap();
    let expected = PairingState::Connected {
        wallet: PHONE_WALLET.into(),
        wallet_name: PHONE_WALLET_NAME.into(),
    };
    assert_eq!((connected.step, connected.state), (2, expected));
    let signing = account.wallet_pair_status(&session, Some(2)).await.unwrap();
    assert_eq!((signing.step, signing.state), (3, PairingState::Signing));
    let mut changes = shell.account().changes();
    assert!(engine.account().sign_pairing(&session));
    let done = account.wallet_pair_status(&session, Some(3)).await.unwrap();
    let PairingState::Done {
        account: signed,
        wallet,
    } = done.state
    else {
        panic!("expected done, got {:?}", done.state);
    };
    assert_eq!((done.step, wallet.as_str()), (4, PHONE_WALLET));
    assert_eq!(
        (signed.address.as_str(), signed.kind),
        (PHONE_WALLET, AccountKind::Wallet)
    );
    assert_eq!(account.get().await.unwrap(), signed);
    let change = changes.wait_for(|c| c.is_some()).await.unwrap().clone();
    assert_eq!(change.unwrap().what, ChangeKind::SignedIn);
    // An ended pairing answers its last state, whatever `after` is.
    let late = account.wallet_pair_status(&session, Some(9)).await.unwrap();
    assert_eq!(late.step, 4);
    assert!(engine.account().open_pairings().is_empty());
}

#[tokio::test]
async fn a_pairing_that_is_not_held_runs_through_as_it_opens() {
    let (engine, shell) = online();
    engine
        .account()
        .set_phone_wallet(OTHER_WALLET, "Another wallet");
    let account = shell.account();
    let pairing = account
        .wallet_pair_begin(PairingPurpose::SignUp)
        .await
        .unwrap();
    let latest = account
        .wallet_pair_status(&pairing.session, None)
        .await
        .unwrap();
    assert!(
        matches!(latest.state, PairingState::Done { ref wallet, .. } if wallet == OTHER_WALLET)
    );
    // Each state is still there, step by step.
    let first = account
        .wallet_pair_status(&pairing.session, Some(0))
        .await
        .unwrap();
    assert_eq!(first.state, PairingState::Waiting);
    // Signed in now: another sign-up is refused at begin.
    let again = account.wallet_pair_begin(PairingPurpose::SignUp).await;
    assert_eq!(code(again), ErrorCode::AccountRefused);
}

#[tokio::test]
async fn join_sign_up_and_link_follow_their_rules() {
    let (engine, shell) = online();
    let account = shell.account();
    let last = |session: String| {
        let account = shell.account();
        async move {
            account
                .wallet_pair_status(&session, None)
                .await
                .unwrap()
                .state
        }
    };
    // Join a wallet with no account, or sign up one that has: refused.
    let join = account
        .wallet_pair_begin(PairingPurpose::Join)
        .await
        .unwrap();
    assert!(matches!(
        last(join.session).await,
        PairingState::Refused { .. }
    ));
    engine.account().existing_wallet(PHONE_WALLET);
    let up = account
        .wallet_pair_begin(PairingPurpose::SignUp)
        .await
        .unwrap();
    assert!(matches!(
        last(up.session).await,
        PairingState::Refused { .. }
    ));
    // Link needs a signed-in computer.
    let link = account.wallet_pair_begin(PairingPurpose::Link).await;
    assert_eq!(code(link), ErrorCode::AccountRefused);
    let join = account
        .wallet_pair_begin(PairingPurpose::Join)
        .await
        .unwrap();
    let PairingState::Done {
        account: joined, ..
    } = last(join.session).await
    else {
        panic!("expected the join to finish");
    };
    assert!(joined.deployed);
    assert_eq!(account.devices().await.unwrap().len(), 2);
    // A wallet account has its wallet: linking a second is refused.
    engine
        .account()
        .set_phone_wallet(OTHER_WALLET, "Another wallet");
    let link = account
        .wallet_pair_begin(PairingPurpose::Link)
        .await
        .unwrap();
    assert!(matches!(
        last(link.session).await,
        PairingState::Refused { .. }
    ));
    let methods = account.methods().await.unwrap();
    assert_eq!(methods.wallet.as_deref(), Some(PHONE_WALLET));
}

#[tokio::test]
async fn a_pairing_ends_declined_cancelled_expired_or_refused() {
    let (engine, shell) = online();
    engine.account().hold_pairings(true);
    let fake = engine.account();
    let account = shell.account();
    let begin = || account.wallet_pair_begin(PairingPurpose::SignUp);
    let declined = begin().await.unwrap().session;
    fake.scan_pairing(&declined);
    assert!(fake.decline_pairing(&declined));
    let expired = begin().await.unwrap().session;
    assert!(fake.expire_pairing(&expired));
    let refused = begin().await.unwrap().session;
    fake.scan_pairing(&refused);
    assert!(fake.refuse_pairing(&refused, "A contract wallet."));
    let cancelled = begin().await.unwrap().session;
    // A status waiting when the window cancels answers `declined`.
    let waiting = {
        let account = shell.account();
        let session = cancelled.clone();
        tokio::spawn(async move { account.wallet_pair_status(&session, Some(1)).await })
    };
    until_waiting(&engine, &cancelled).await;
    account.wallet_pair_cancel(&cancelled).await.unwrap();
    let ended = waiting.await.unwrap().unwrap();
    assert_eq!((ended.step, ended.state), (2, PairingState::Declined));
    let state = |s: &str| {
        let account = shell.account();
        let s = s.to_string();
        async move { account.wallet_pair_status(&s, None).await.unwrap().state }
    };
    assert_eq!(state(&declined).await, PairingState::Declined);
    assert_eq!(state(&expired).await, PairingState::Expired);
    assert_eq!(
        state(&refused).await,
        PairingState::Refused {
            why: "A contract wallet.".into()
        }
    );
    // Ended pairings take no more from the phone, and nobody signed in.
    assert!(!fake.sign_pairing(&declined));
    assert!(!account.get().await.unwrap().signed_in());
    // Cancelling again, or an unknown session, is done; its status is not.
    account.wallet_pair_cancel(&cancelled).await.unwrap();
    account.wallet_pair_cancel("pair-unknown").await.unwrap();
    let unknown = account.wallet_pair_status("pair-unknown", None).await;
    assert_eq!(code(unknown), ErrorCode::CodeExpired);
    // The clock past `expires_at` ends a pairing still waiting.
    let late = begin().await.unwrap();
    fake.set_now(late.expires_at);
    assert_eq!(state(&late.session).await, PairingState::Expired);
}

#[tokio::test]
async fn pairing_needs_the_network_and_a_well_formed_call() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let account = shell.account();
    let offline = account.wallet_pair_begin(PairingPurpose::Join).await;
    assert_eq!(code(offline), ErrorCode::RemoteDisabled);
    let empty = account.wallet_pair_status("", None).await;
    assert_eq!(code(empty), ErrorCode::BadRequest);
    // Cancelling works offline.
    account.wallet_pair_cancel("pair-1").await.unwrap();
    let offline = account.wallet_pair_status("pair-1", None).await;
    assert_eq!(code(offline), ErrorCode::RemoteDisabled);
    let unknown = Call::AccountWalletPairBegin(PairingBegin {
        purpose: PairingPurpose::Unrecognized,
    });
    assert_eq!(code(shell.call(unknown).await), ErrorCode::BadRequest);
    engine.models().set_remote_enabled(true);
    engine.account().set_reachable(false);
    let email = WalletCreate {
        email_challenge: Some("ch-1".into()),
        kit_confirmed: false,
    };
    assert_eq!(
        code(account.wallet_create(email).await),
        ErrorCode::ServiceUnreachable
    );
    engine.account().set_reachable(true);
    let pairing = account
        .wallet_pair_begin(PairingPurpose::SignUp)
        .await
        .unwrap();
    engine.account().set_reachable(false);
    let unreachable = account.wallet_pair_begin(PairingPurpose::SignUp).await;
    assert_eq!(code(unreachable), ErrorCode::ServiceUnreachable);
    let status = account.wallet_pair_status(&pairing.session, None).await;
    assert_eq!(code(status), ErrorCode::ServiceUnreachable);
}

#[tokio::test]
async fn a_waiting_status_wakes_when_the_pairing_ends_or_the_clock_passes() {
    let (engine, shell) = online();
    engine.account().hold_pairings(true);
    let fake = engine.account();
    let account = shell.account();
    let wait = |session: String, after: u32| {
        let account = shell.account();
        tokio::spawn(async move { account.wallet_pair_status(&session, Some(after)).await })
    };
    // Asked for a step far past the current one: the end still answers.
    let far = account
        .wallet_pair_begin(PairingPurpose::SignUp)
        .await
        .unwrap();
    let waiting = wait(far.session.clone(), 5);
    until_waiting(&engine, &far.session).await;
    assert!(fake.decline_pairing(&far.session));
    let ended = waiting.await.unwrap().unwrap();
    assert_eq!((ended.step, ended.state), (2, PairingState::Declined));
    // The clock passing `expires_at` wakes a status already waiting.
    let late = account
        .wallet_pair_begin(PairingPurpose::SignUp)
        .await
        .unwrap();
    let waiting = wait(late.session.clone(), 1);
    until_waiting(&engine, &late.session).await;
    fake.set_now(late.expires_at);
    let ended = waiting.await.unwrap().unwrap();
    assert_eq!((ended.step, ended.state), (2, PairingState::Expired));
    assert!(
        !fake.scan_pairing(&late.session),
        "an expired pairing takes nothing more"
    );
}

#[tokio::test]
async fn a_dropped_connection_leaves_the_pairing_to_follow_again() {
    let (engine, shell) = online();
    engine.account().hold_pairings(true);
    let account = shell.account();
    let pairing = account
        .wallet_pair_begin(PairingPurpose::SignUp)
        .await
        .unwrap();
    let waiting = {
        let account = shell.account();
        let session = pairing.session.clone();
        tokio::spawn(async move { account.wallet_pair_status(&session, Some(1)).await })
    };
    until_waiting(&engine, &pairing.session).await;
    engine.go_offline();
    assert!(waiting.await.unwrap().is_err());
    let mut live = shell.live();
    live.wait_for(|view| !view.connected).await.unwrap();
    engine.go_online();
    live.wait_for(|view| view.connected).await.unwrap();
    assert_eq!(
        engine.account().open_pairings(),
        vec![pairing.session.clone()]
    );
    assert!(engine.account().scan_pairing(&pairing.session));
    let again = shell.account();
    let next = again
        .wallet_pair_status(&pairing.session, Some(1))
        .await
        .unwrap();
    assert!(matches!(next.state, PairingState::Connected { .. }));
}

#[tokio::test]
async fn joining_with_data_is_refused_and_a_link_is_told() {
    let (engine, shell) = online();
    subscribed(&shell).await;
    let account = shell.account();
    engine.account().existing_wallet(PHONE_WALLET);
    engine.identity().set_in_use(true);
    let join = account
        .wallet_pair_begin(PairingPurpose::Join)
        .await
        .unwrap();
    let state = account
        .wallet_pair_status(&join.session, None)
        .await
        .unwrap()
        .state;
    assert!(matches!(state, PairingState::Refused { .. }), "{state:?}");
    engine.identity().set_in_use(false);
    // Signed in with the built-in wallet and an email, then a phone wallet
    // linked: `method_changed`.
    let challenge = account
        .email_begin("name@example.com")
        .await
        .unwrap()
        .challenge;
    account
        .email_verify(&challenge, OneTimeCode::new(ACCOUNT_CODE))
        .await
        .unwrap();
    shell.kit_export(true).await.unwrap();
    shell.kit_saved().await.unwrap();
    let both = WalletCreate {
        email_challenge: Some(challenge),
        kit_confirmed: true,
    };
    let made = account.wallet_create(both).await.unwrap();
    assert_eq!(made.kind, AccountKind::IsonomicWallet);
    let mut changes = shell.account().changes();
    // A wallet with an account of its own can't be linked.
    let taken = account
        .wallet_pair_begin(PairingPurpose::Link)
        .await
        .unwrap();
    let state = account
        .wallet_pair_status(&taken.session, None)
        .await
        .unwrap()
        .state;
    assert!(matches!(state, PairingState::Refused { .. }), "{state:?}");
    engine
        .account()
        .set_phone_wallet(OTHER_WALLET, "Another wallet");
    let link = account
        .wallet_pair_begin(PairingPurpose::Link)
        .await
        .unwrap();
    let state = account
        .wallet_pair_status(&link.session, None)
        .await
        .unwrap()
        .state;
    assert!(matches!(state, PairingState::Done { .. }), "{state:?}");
    let change = changes.wait_for(|c| c.is_some()).await.unwrap().clone();
    assert_eq!(change.unwrap().what, ChangeKind::MethodChanged);
    let methods = account.methods().await.unwrap();
    assert_eq!(methods.email.as_deref(), Some("name@example.com"));
    assert_eq!(methods.wallet.as_deref(), Some(OTHER_WALLET));
}
