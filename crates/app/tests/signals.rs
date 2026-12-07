// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The two signals an app sends its window, attention and the sidebar,
//! as the window hears them: woken once for each change and never for
//! a value it already has, however many threads and clones set it.

use std::sync::Arc;

use isonomic_app::shell::Sidebar;
use isonomic_app::{AppContext, Attention, MemorySettings};
use isonomic_proto::Token;
use isonomic_testkit::TestEngine;

/// An app that sets its attention on every render (the same value, from
/// every clone and thread it has) must not wake the window each time:
/// the window draws the rail when it is woken. Any run of values wakes
/// it exactly where the value differs from the one before, and what it
/// reads is always the newest.
#[tokio::test(flavor = "multi_thread")]
async fn the_window_is_woken_once_for_each_change_of_attention_and_sidebar() {
    let engine = TestEngine::new();
    let store = Arc::new(MemorySettings::default());
    let client = engine.client().scoped(Token::new("t"));
    let (cx, mut attention) = AppContext::new("com.isonomic.notes", client, store);
    let mut sidebar = cx.sidebar_changes();

    // The value the window already has, set again by sixteen threads.
    cx.set_attention(Attention::Count(3));
    cx.set_sidebar(Sidebar::Collapsed);
    assert_eq!(*attention.borrow_and_update(), Attention::Count(3));
    assert_eq!(*sidebar.borrow_and_update(), Sidebar::Collapsed);
    let threads: Vec<_> = (0..16)
        .map(|_| {
            let cx = cx.clone();
            std::thread::spawn(move || {
                for _ in 0..500 {
                    cx.set_attention(Attention::Count(3));
                    cx.set_sidebar(Sidebar::Collapsed);
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert!(!attention.has_changed().unwrap(), "woken for no change");
    assert!(!sidebar.has_changed().unwrap(), "woken for no change");

    // A run of values with repeats: woken where the value changes.
    let run = [
        Attention::Count(3),
        Attention::Count(4),
        Attention::Count(4),
        Attention::Dot,
        Attention::Dot,
        Attention::None,
        Attention::Count(0),
        Attention::Count(0),
        Attention::Count(u32::MAX),
        Attention::None,
        Attention::None,
    ];
    let mut last = Attention::Count(3);
    for (step, value) in run.into_iter().enumerate() {
        cx.clone().set_attention(value);
        assert_eq!(
            attention.has_changed().unwrap(),
            value != last,
            "step {step}: {last:?} then {value:?}"
        );
        assert_eq!(*attention.borrow_and_update(), value);
        assert_eq!(cx.attention(), value);
        last = value;
    }

    // Threads that disagree: the window is woken, and ends on what the
    // context holds, with nothing left to wake it afterwards.
    let threads: Vec<_> = (0..8u32)
        .map(|n| {
            let cx = cx.clone();
            std::thread::spawn(move || {
                for round in 0..300 {
                    cx.set_attention(Attention::Count(n + round % 2));
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert!(attention.has_changed().unwrap());
    assert_eq!(*attention.borrow_and_update(), cx.attention());
    cx.set_attention(cx.attention());
    assert!(!attention.has_changed().unwrap());

    // A window that came late hears the next change, not the past.
    let mut late = cx.sidebar_changes();
    assert!(!late.has_changed().unwrap());
    cx.set_sidebar(Sidebar::Expanded);
    assert!(late.has_changed().unwrap());
    assert_eq!(*late.borrow_and_update(), Sidebar::Expanded);
}
