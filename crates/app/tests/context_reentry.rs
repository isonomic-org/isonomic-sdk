// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A window that calls back into the app's context from inside its
//! answer to a report. Apart from `context.rs` only for its size.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use isonomic_app::{AppContext, MemorySettings, Problem, WindowRequest, WindowRequests};
use isonomic_proto::Token;
use isonomic_testkit::TestEngine;

/// Records every request. While it answers a report it reports again and
/// asks for a model through the same app's context, as a window does
/// whose notice fails to draw and reports that in turn.
#[derive(Default)]
struct Reentrant {
    cx: OnceLock<AppContext>,
    takes: AtomicBool,
    seen: Mutex<Vec<String>>,
    inner: Mutex<Vec<bool>>,
}

impl WindowRequests for Reentrant {
    fn request(&self, _app: &str, request: WindowRequest) -> bool {
        let WindowRequest::Report(problem) = request else {
            self.seen.lock().unwrap().push("install".into());
            return true;
        };
        self.seen.lock().unwrap().push(problem.summary.clone());
        if !problem.summary.starts_with("inner") {
            let cx = self.cx.get().expect("the context");
            let again = cx.report(Problem {
                summary: format!("inner of {}", problem.summary),
                detail: None,
            });
            let asked = cx.clone().request(WindowRequest::InstallModel {
                model: "chat-small".into(),
            });
            self.inner.lock().unwrap().extend([again, asked]);
        }
        self.takes.load(Ordering::SeqCst)
    }
}

/// The report made from inside the window's answer is refused at once:
/// it does not wait for the report it is inside of, it does not reach
/// the window a second time, and the minute is counted as before.
#[tokio::test(flavor = "multi_thread")]
async fn a_window_that_reports_again_while_it_is_asked_is_refused_not_waited_for() {
    let engine = TestEngine::new();
    let client = engine.client().scoped(Token::new("t"));
    let store = Arc::new(MemorySettings::default());
    let window = Arc::new(Reentrant::default());
    let (cx, _) = AppContext::new("com.isonomic.notes", client, store);
    let cx = cx.with_window(window.clone());
    assert!(window.cx.set(cx.clone()).is_ok());
    let problem = |summary: &str| Problem {
        summary: summary.into(),
        detail: None,
    };

    // On a thread of its own: a context that waits for itself never
    // returns, and the test must still end.
    let (done, outcome) = std::sync::mpsc::channel();
    let worker = {
        let (cx, window) = (cx.clone(), window.clone());
        std::thread::spawn(move || {
            // A window that refuses: nothing is used up, twice over.
            let refused = [cx.report(problem("first")), cx.report(problem("second"))];
            window.takes.store(true, Ordering::SeqCst);
            let taken = [cx.report(problem("third")), cx.report(problem("fourth"))];
            let _ = done.send((refused, taken));
        })
    };
    let (refused, taken) = outcome
        .recv_timeout(Duration::from_secs(20))
        .expect("a report made inside the window's answer waited for itself");
    worker.join().unwrap();
    assert_eq!(refused, [false, false]);
    assert_eq!(
        taken,
        [true, false],
        "one a minute once the window takes it"
    );
    // Each outer report reached the window once, its inner report never,
    // and the inner request for a model each time.
    assert_eq!(
        *window.seen.lock().unwrap(),
        ["first", "install", "second", "install", "third", "install"]
    );
    let inner = window.inner.lock().unwrap().clone();
    assert_eq!(inner, [false, true, false, true, false, true]);
}
