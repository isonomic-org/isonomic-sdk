// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine passes the `sign_in` group, and fails it when its
//! service forgets an account or sends no code.

use std::future::Future;
use std::pin::Pin;

use isonomic_conformance::{run_sign_in, TestSignIn, SIGN_IN_EMAIL};
use isonomic_proto::account::OneTimeCode;
use isonomic_testkit::{TestEngine, ACCOUNT_CODE};

/// The test engine's sign-in service: every code is `ACCOUNT_CODE`, and
/// its clock moves on when asked. `codes: false` reads no code.
struct Service<'a> {
    engine: &'a TestEngine,
    codes: bool,
}

impl TestSignIn for Service<'_> {
    fn code(&self, email: &str) -> Option<OneTimeCode> {
        let sent = self.engine.account().emails();
        let sent = sent.contains(&(email.to_string(), "code".to_string()));
        (self.codes && sent).then(|| OneTimeCode::new(ACCOUNT_CODE))
    }

    fn allow_resend<'a>(
        &'a self,
        _email: &'a str,
        resend_at: u64,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        self.engine.account().set_now(resend_at);
        Box::pin(async {})
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_test_engine_passes_the_sign_in_group() {
    let engine = TestEngine::new();
    let service = Service {
        engine: &engine,
        codes: true,
    };
    let report = run_sign_in(engine.connector(), &service).await;
    println!("{report}");
    report.assert_passed();
    // "Only this device" is back as it was, and the engine signed out.
    let shell = engine.client();
    assert!(!shell.models().remote().await.unwrap());
    let account = shell.account().get().await.unwrap();
    assert!(!account.signed_in());
}

#[tokio::test(flavor = "multi_thread")]
async fn no_code_and_a_known_email_fail_it() {
    let engine = TestEngine::new();
    let silent = Service {
        engine: &engine,
        codes: false,
    };
    let report = run_sign_in(engine.connector(), &silent).await;
    assert!(!report.passed());

    let engine = TestEngine::new();
    engine.account().existing(SIGN_IN_EMAIL, "0x7c1d");
    let service = Service {
        engine: &engine,
        codes: true,
    };
    let report = run_sign_in(engine.connector(), &service).await;
    let failures = report.failures();
    assert!(
        failures[0].1.contains("known to the test service"),
        "{report}"
    );
}
