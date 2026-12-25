// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The wallet: an app asks, the window shows the request and the person
//! decides; the balance, the activity, and a chain or touch that fails.

use std::time::Duration;

use isonomic_client::{AppClient, Client, ClientError};
use isonomic_proto::account::{AccountKind, ChangeKind, KeyStore, WalletCreate};
use isonomic_proto::wallet::{
    ChainCall, OperationState, WalletAccess, WalletChange, WalletChangeKind,
};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::{native, TestEngine, FEE};

const SHOP: &str = "0x8c2f6e1a9d3b47c05e8a2d6f1b9c4e7a3d0f5b62";

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn app(id: &str, wallet: bool) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Studio".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            wallet: wallet.then(WalletAccess::default),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn pay(value: &str) -> Vec<ChainCall> {
    vec![ChainCall {
        to: SHOP.into(),
        value: value.into(),
        data: String::new(),
    }]
}

/// Online, subscribed, and signed in with the built-in wallet.
async fn signed_in() -> (TestEngine, Client) {
    let engine = TestEngine::new();
    engine.models().set_remote_enabled(true);
    let shell = engine.client();
    shell.live().wait_for(|l| l.system.is_some()).await.unwrap();
    shell.kit_export(true).await.unwrap();
    shell.kit_saved().await.unwrap();
    let kit = WalletCreate {
        kit_confirmed: true,
        ..Default::default()
    };
    shell.account().wallet_create(kit).await.unwrap();
    (engine, shell)
}

/// The latest `wallet_change`, once it is of kind `what`.
async fn next_change(shell: &Client, what: WalletChangeKind) -> WalletChange {
    let mut changes = shell.wallet().changes();
    let found = async {
        let latest = changes.wait_for(|c| c.as_ref().is_some_and(|c| c.what == what));
        latest.await.unwrap().clone().unwrap()
    };
    tokio::time::timeout(Duration::from_secs(5), found)
        .await
        .expect("the change came")
}

fn studio(engine: &TestEngine) -> AppClient {
    engine.app_client(&app("com.isonomic.studio", true))
}

#[tokio::test]
async fn an_app_asks_and_the_window_approves() {
    let (engine, shell) = signed_in().await;
    let wallet = shell.wallet();
    let before = wallet.get().await.unwrap();
    assert!(!before.on_chain && before.balance.is_none());
    assert_eq!(before.key_store, Some(KeyStore::SecureChip));
    engine
        .wallet()
        .set_balance(Some(native("250000000000000000")));
    next_change(&shell, WalletChangeKind::Balance).await;
    assert_eq!(
        wallet.get().await.unwrap().balance,
        Some(native("250000000000000000"))
    );

    let id = studio(&engine)
        .wallet()
        .request(pay("10000000000000000"), "Pay for the plan")
        .await
        .unwrap();
    let waiting = next_change(&shell, WalletChangeKind::RequestWaiting).await;
    assert_eq!(waiting.request.as_deref(), Some(id.as_str()));
    let pending = wallet.pending().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(
        pending[0].app.as_ref().map(|a| a.as_str()),
        Some("com.isonomic.studio")
    );
    assert_eq!(pending[0].summary, "Send 0.01 COIN to 0x8c2f…5b62");
    assert_eq!(pending[0].fee, Some(native(FEE)));

    // The app waits for the person; the window's approve answers it.
    let asker = studio(&engine).wallet();
    let result = tokio::spawn({
        let id = id.clone();
        async move { asker.result(id).await }
    });
    let mut account = shell.account().changes();
    let sent = wallet.approve(&id).await.unwrap();
    assert_eq!(result.await.unwrap().unwrap(), sent);
    assert!(wallet.pending().await.unwrap().is_empty());
    // The first approve put the account on the chain.
    let anchored = account.wait_for(|c| {
        c.as_ref()
            .is_some_and(|c| c.what == ChangeKind::AnchorChanged)
    });
    assert!(anchored.await.unwrap().as_ref().unwrap().account.deployed);
    assert!(wallet.get().await.unwrap().on_chain);
    // A decided request is not decided again; its answer stays.
    assert_eq!(code(wallet.approve(&id).await), ErrorCode::AccountRefused);
    assert_eq!(studio(&engine).wallet().result(&id).await.unwrap(), sent);

    let activity = wallet.activity().await.unwrap();
    assert_eq!(activity[0].operation, sent.operation);
    assert_eq!(activity[0].state, OperationState::Sent);
    assert!(engine
        .wallet()
        .move_operation(&sent.operation, OperationState::Confirmed));
    let moved = next_change(&shell, WalletChangeKind::OperationChanged).await;
    assert_eq!(moved.operation, Some(sent.operation));
    assert_eq!(
        wallet.activity().await.unwrap()[0].state,
        OperationState::Confirmed
    );
}

#[tokio::test]
async fn a_declined_request_answers_its_asker_declined() {
    let (engine, shell) = signed_in().await;
    let asker = studio(&engine).wallet();
    let id = asker.request(pay("1"), "Tip").await.unwrap();
    let waiting = tokio::spawn({
        let (asker, id) = (asker.clone(), id.clone());
        async move { asker.result(id).await }
    });
    shell.wallet().decline(&id).await.unwrap();
    assert_eq!(code(waiting.await.unwrap()), ErrorCode::WalletDeclined);
    assert_eq!(code(asker.result(&id).await), ErrorCode::WalletDeclined);
    assert_eq!(engine.wallet().requests()[0].id, id);
    assert!(shell.wallet().activity().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_chain_or_touch_that_fails_leaves_the_request_waiting() {
    let (engine, shell) = signed_in().await;
    let wallet = shell.wallet();
    let id = wallet
        .asks()
        .request(pay("1"), "Send to Sam")
        .await
        .unwrap();
    assert!(wallet.pending().await.unwrap()[0].app.is_none());
    engine.wallet().set_reachable(false);
    assert_eq!(
        code(wallet.approve(&id).await),
        ErrorCode::WalletUnavailable
    );
    engine.wallet().set_reachable(true);
    engine.models().set_remote_enabled(false);
    assert_eq!(code(wallet.approve(&id).await), ErrorCode::RemoteDisabled);
    engine.models().set_remote_enabled(true);
    engine.wallet().set_touch(false);
    assert_eq!(code(wallet.approve(&id).await), ErrorCode::WalletDeclined);
    assert_eq!(wallet.pending().await.unwrap().len(), 1);
    engine.wallet().set_touch(true);
    let sent = wallet.approve(&id).await.unwrap();
    assert_eq!(wallet.asks().result(&id).await.unwrap(), sent);
}

#[tokio::test]
async fn apps_reach_only_their_own_asks() {
    let (engine, _shell) = signed_in().await;
    let without = engine
        .app_client(&app("com.isonomic.notes", false))
        .wallet();
    assert_eq!(
        code(without.request(pay("1"), "Pay").await),
        ErrorCode::CapabilityDenied
    );
    let id = studio(&engine)
        .wallet()
        .request(pay("1"), "Pay")
        .await
        .unwrap();
    // Another app with the capability does not see it.
    let other = engine.app_client(&app("com.isonomic.shop", true)).wallet();
    assert_eq!(code(other.result(&id).await), ErrorCode::NotFound);
    // Nothing but asking is an app's.
    let call = isonomic_proto::Call::WalletPending(Default::default());
    let studio = studio(&engine);
    assert_eq!(code(studio.call(call).await), ErrorCode::CapabilityDenied);
    let approve = isonomic_proto::Call::WalletApprove(isonomic_proto::wallet::RequestId { id });
    assert_eq!(
        code(studio.call(approve).await),
        ErrorCode::CapabilityDenied
    );
}

#[tokio::test]
async fn requests_are_checked_and_need_an_account() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let asks = shell.wallet().asks();
    assert_eq!(
        code(asks.request(vec![], "Pay").await),
        ErrorCode::BadRequest
    );
    let bad_to = vec![ChainCall {
        to: "0x12".into(),
        value: "1".into(),
        data: String::new(),
    }];
    assert_eq!(
        code(asks.request(bad_to, "Pay").await),
        ErrorCode::BadRequest
    );
    let bad_value = pay("1.5");
    assert_eq!(
        code(asks.request(bad_value, "Pay").await),
        ErrorCode::BadRequest
    );
    let odd_data = vec![ChainCall {
        data: "0xabc".into(),
        ..pay("0").remove(0)
    }];
    assert_eq!(
        code(asks.request(odd_data, "Pay").await),
        ErrorCode::BadRequest
    );
    assert_eq!(
        code(asks.request(pay("1"), " ").await),
        ErrorCode::BadRequest
    );
    let seventeen = vec![pay("1").remove(0); isonomic_proto::wallet::MAX_CALLS + 1];
    assert_eq!(
        code(asks.request(seventeen, "Pay").await),
        ErrorCode::BadRequest
    );
    let long = "a".repeat(isonomic_proto::wallet::MAX_REASON + 1);
    assert_eq!(
        code(asks.request(pay("1"), long).await),
        ErrorCode::BadRequest
    );
    assert_eq!(
        code(asks.request(pay("01"), "Pay").await),
        ErrorCode::BadRequest
    );
    // Well formed, but nobody is signed in.
    assert_eq!(
        code(asks.request(pay("1"), "Pay").await),
        ErrorCode::AccountRefused
    );
    assert_eq!(code(shell.wallet().get().await), ErrorCode::AccountRefused);
    assert_eq!(code(asks.result("req-9").await), ErrorCode::NotFound);
}

#[tokio::test]
async fn a_phone_wallet_account_shows_its_wallet_but_cannot_approve_here() {
    let engine = TestEngine::new();
    engine.models().set_remote_enabled(true);
    let shell = engine.client();
    let purpose = isonomic_proto::account::PairingPurpose::SignUp;
    let pairing = shell.account().wallet_pair_begin(purpose).await.unwrap();
    let mut after = None;
    loop {
        let step = shell
            .account()
            .wallet_pair_status(&pairing.session, after)
            .await
            .unwrap();
        if step.state.ended() {
            break;
        }
        after = Some(step.step);
    }
    assert_eq!(
        shell.account().get().await.unwrap().kind,
        AccountKind::Wallet
    );
    let wallet = shell.wallet();
    assert!(wallet.get().await.unwrap().key_store.is_none());
    let id = wallet.asks().request(pay("1"), "Pay").await.unwrap();
    assert_eq!(code(wallet.approve(&id).await), ErrorCode::AccountRefused);
}

#[tokio::test]
async fn signing_out_declines_what_waits_and_forgets_the_rest() {
    let (engine, shell) = signed_in().await;
    let wallet = shell.wallet();
    let done = wallet.asks().request(pay("1"), "Tip").await.unwrap();
    let _sent = wallet.approve(&done).await.unwrap();
    let asker = studio(&engine).wallet();
    let id = asker.request(pay("1"), "Pay").await.unwrap();
    let waiting = tokio::spawn({
        let (asker, id) = (asker.clone(), id.clone());
        async move { asker.result(id).await }
    });
    while engine.wallet().waiting_results(&id) == 0 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let out = isonomic_proto::account::SignOut { keep_data: true };
    shell
        .call(isonomic_proto::Call::AccountSignOut(out))
        .await
        .unwrap();
    assert_eq!(code(waiting.await.unwrap()), ErrorCode::WalletDeclined);
    assert!(engine.wallet().requests().is_empty());
    // The next account sees nothing of the last one's.
    let kit = WalletCreate {
        kit_confirmed: true,
        ..Default::default()
    };
    shell.account().wallet_create(kit).await.unwrap();
    assert!(wallet.pending().await.unwrap().is_empty());
    assert!(wallet.activity().await.unwrap().is_empty());
    assert_eq!(code(asker.result(&id).await), ErrorCode::NotFound);
    assert_eq!(code(wallet.asks().result(&done).await), ErrorCode::NotFound);
}

#[test]
fn a_contract_call_that_sends_says_so() {
    let summary = isonomic_testkit::wallet_summary(&[ChainCall {
        to: SHOP.into(),
        value: "1500000000000000000".into(),
        data: "0x12345678".into(),
    }]);
    assert_eq!(summary, "Use the contract at 0x8c2f…5b62, sending 1.5 COIN");
}
