// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The context under many threads at once: reports racing through its
//! clones, a window that panics while asked, and settings under ids and
//! keys that nearly collide. Apart from `context.rs` only for its size.

use std::sync::Arc;

use isonomic_app::{AppContext, MemorySettings};
use isonomic_proto::Token;
use isonomic_testkit::TestEngine;

/// Sixteen threads report through clones of one context at the same
/// moment, to a window that takes its time: one report reaches it. A
/// window that panics while it is asked uses up nothing and locks
/// nothing: the next report is taken.
#[tokio::test(flavor = "multi_thread")]
async fn reports_racing_through_clones_reach_the_window_once_and_a_panic_locks_nothing() {
    use isonomic_app::{Problem, RecordedRequests, WindowRequest, WindowRequests};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let engine = TestEngine::new();
    let store = Arc::new(MemorySettings::default());
    let client = engine.client().scoped(Token::new("t"));
    let problem = |summary: String| Problem {
        summary,
        detail: None,
    };

    /// Takes every request, slowly, and counts the reports.
    #[derive(Default)]
    struct Slow(AtomicUsize);
    impl WindowRequests for Slow {
        fn request(&self, _app: &str, request: WindowRequest) -> bool {
            std::thread::sleep(std::time::Duration::from_millis(2));
            if matches!(request, WindowRequest::Report(_)) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
            true
        }
    }
    for round in 0..20 {
        let window = Arc::new(Slow::default());
        let (notes, _) = AppContext::new("com.isonomic.notes", client.clone(), store.clone());
        let notes = notes.with_window(window.clone());
        let start = Arc::new(std::sync::Barrier::new(16));
        let threads: Vec<_> = (0..16)
            .map(|n| {
                let (cx, start) = (notes.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    cx.report(problem(format!("failure {n}")))
                })
            })
            .collect();
        let taken = threads.into_iter().filter_map(|t| t.join().ok());
        assert_eq!(taken.filter(|taken| *taken).count(), 1, "round {round}");
        assert_eq!(window.0.load(Ordering::SeqCst), 1, "round {round}");
    }

    /// Panics on the first report it is handed, then records.
    #[derive(Default)]
    struct Faulty(AtomicUsize, RecordedRequests);
    impl WindowRequests for Faulty {
        fn request(&self, app: &str, request: WindowRequest) -> bool {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("the window fell over");
            }
            self.1.request(app, request)
        }
    }
    let window = Arc::new(Faulty::default());
    let (files, _) = AppContext::new("com.isonomic.files", client, store);
    let files = files.with_window(window.clone());
    let fell = {
        let cx = files.clone();
        std::thread::spawn(move || cx.report(problem("first".into()))).join()
    };
    assert!(fell.is_err(), "the window's panic is the caller's");
    assert!(
        files.report(problem("second".into())),
        "locked, or the minute used up"
    );
    assert!(!files.report(problem("third".into())));
    let seen: Vec<String> = (window.1.reports().into_iter())
        .map(|(_, problem)| problem.summary)
        .collect();
    assert_eq!(seen, ["second"]);
}

/// App ids and keys that would run into each other if a store joined
/// them with any separator, set from eight threads at once: each app
/// reads back its own value under each key, and removing one touches no
/// other.
#[tokio::test(flavor = "multi_thread")]
async fn settings_under_ids_and_keys_that_nearly_collide_stay_apart() {
    let engine = TestEngine::new();
    let store = Arc::new(MemorySettings::default());
    let client = engine.client().scoped(Token::new("t"));
    let ids = ["a", "a.b", "a:b", "a/b", "a\u{0}b", "", "a.b.c", " a"];
    let keys = ["c", "b.c", "b:c", "b/c", "b\u{0}c", "", ".c", "c "];
    let contexts: Vec<AppContext> = ids
        .iter()
        .map(|id| AppContext::new(id, client.clone(), store.clone()).0)
        .collect();
    let threads: Vec<_> = (contexts.iter().cloned().enumerate())
        .map(|(n, cx)| {
            std::thread::spawn(move || {
                for round in 0..200 {
                    for key in keys {
                        cx.settings().set(key, &format!("{n}/{key}/{round}"));
                    }
                }
            })
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    for (n, cx) in contexts.iter().enumerate() {
        for key in keys {
            let held = cx.settings().get::<String>(key);
            assert_eq!(held, Some(format!("{n}/{key}/199")), "{:?} {key:?}", ids[n]);
        }
    }
    contexts[1].settings().remove("c");
    contexts[0].settings().remove("b.c");
    for (n, cx) in contexts.iter().enumerate() {
        for key in keys {
            let gone = (n, key) == (1, "c") || (n, key) == (0, "b.c");
            let held = cx.settings().get::<String>(key);
            assert_eq!(held.is_none(), gone, "{:?} {key:?}", ids[n]);
        }
    }
}
