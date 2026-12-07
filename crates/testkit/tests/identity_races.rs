// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's ID and recovery kit under racing windows and a damaged
//! kit file. An ID is made once however many windows ask first; a kit
//! is spent by exactly one restore however many arrive together; and a
//! kit document that was edited anywhere either restores what the
//! untouched one would, or is refused and changes nothing.

use std::time::Duration;

use isonomic_client::ClientError;
use isonomic_proto::identity::{KitRestore, KitRestored};
use isonomic_proto::ErrorCode;
use isonomic_testkit::{kit_words, TestEngine, DEFAULT_IDENTITY as DEFAULT_ID};
use proptest::prelude::*;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(30);
const PERSON: &str = "isonomic:racing-person-7";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_id_asked_for_first_by_many_windows_at_once_is_made_once() {
    let engine = TestEngine::new();
    let windows: Vec<_> = (0..4).map(|_| engine.client()).collect();
    for round in 0..40 {
        engine.identity().forget();
        let mut asking = Vec::new();
        for caller in 0..16 {
            let window = windows[caller % windows.len()].clone();
            asking.push(tokio::spawn(async move { window.identity().await }));
        }
        let mut made = 0;
        for task in asking {
            let identity = timeout(LIMIT, task).await.unwrap().unwrap().unwrap();
            assert_eq!(identity.id, DEFAULT_ID, "round {round}");
            made += identity.created as usize;
        }
        assert_eq!(made, 1, "round {round}: made by one call and one only");
        assert!(!windows[0].identity().await.unwrap().created);
    }
}

/// The kit of a fresh engine whose person is [`PERSON`].
async fn exported() -> (String, u64) {
    let engine = TestEngine::new();
    engine.identity().set_id(PERSON);
    engine.identity().set_now(1_700_000_123);
    let kit = engine.client().kit_export(true).await.unwrap();
    assert_eq!(kit.id, PERSON);
    (kit.kit, 1_700_000_123)
}

fn restore(kit: &str, generation: u32) -> KitRestore {
    KitRestore {
        kit: kit.to_string(),
        words: kit_words(generation),
        replace_unused: true,
    }
}

/// Twelve restores of one kit at once: the one that was taken.
async fn race(engine: &TestEngine, kit: &str, generation: u32) -> KitRestored {
    let windows: Vec<_> = (0..4).map(|_| engine.client()).collect();
    let mut restoring = Vec::new();
    for caller in 0..12 {
        let window = windows[caller % windows.len()].clone();
        let restore = restore(kit, generation);
        restoring.push(tokio::spawn(
            async move { window.kit_restore(restore).await },
        ));
    }
    let mut taken = Vec::new();
    for task in restoring {
        match timeout(LIMIT, task).await.unwrap().unwrap() {
            Ok(restored) => taken.push(restored),
            Err(ClientError::Engine(error)) => {
                assert_eq!(error.code, ErrorCode::RecoveryRefused);
                assert!(error.message.contains("Nothing was changed"), "{error:?}");
            }
            Err(other) => panic!("{other:?}"),
        }
    }
    assert_eq!(taken.len(), 1, "a kit is spent by one restore");
    taken.remove(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kit_restored_by_many_windows_at_once_is_spent_once() {
    let (kit, made) = exported().await;
    for _ in 0..10 {
        let engine = TestEngine::new();
        let first = race(&engine, &kit, 0).await;
        assert_eq!((first.id.as_str(), first.kit_made), (PERSON, made));
        assert_eq!(first.words, kit_words(1));
        assert_eq!(engine.identity().kit_generation(), 1);
        // The kit that replaced it is spent the same way, once.
        let second = race(&engine, &first.kit, 1).await;
        assert_eq!(second.words, kit_words(2));
        assert_eq!(engine.identity().kit_generation(), 2);
        let identity = engine.client().identity().await.unwrap();
        assert_eq!((identity.id.as_str(), identity.created), (PERSON, false));
        // Neither spent kit comes back.
        for (old, generation) in [(&kit, 0), (&first.kit, 1)] {
            let again = engine.client().kit_restore(restore(old, generation)).await;
            assert!(matches!(again, Err(ClientError::Engine(_))), "{again:?}");
        }
        assert_eq!(engine.identity().kit_generation(), 2);
    }
}

#[derive(Debug, Clone)]
enum Edit {
    /// Put this character over the one at a place.
    Over(usize, char),
    Insert(usize, char),
    Remove(usize),
    /// Write the bytes from one place to another a second time.
    Repeat(usize, usize),
}

fn edit() -> impl Strategy<Value = Edit> {
    let character = prop_oneof![
        proptest::char::range(' ', '~'),
        Just('\n'),
        Just('\u{feff}'),
        Just('é'),
    ];
    prop_oneof![
        (0..400usize, character.clone()).prop_map(|(at, c)| Edit::Over(at, c)),
        (0..400usize, character).prop_map(|(at, c)| Edit::Insert(at, c)),
        (0..400usize).prop_map(Edit::Remove),
        (0..400usize, 1..60usize).prop_map(|(at, len)| Edit::Repeat(at, len)),
    ]
}

fn edited(kit: &str, edits: &[Edit]) -> String {
    let mut text: Vec<char> = kit.chars().collect();
    for edit in edits {
        let place = |at: usize| at % text.len().max(1);
        match *edit {
            Edit::Over(at, c) if !text.is_empty() => {
                let at = place(at);
                text[at] = c;
            }
            Edit::Insert(at, c) => text.insert(at % (text.len() + 1), c),
            Edit::Remove(at) if !text.is_empty() => drop(text.remove(place(at))),
            Edit::Repeat(at, len) if !text.is_empty() => {
                let from = place(at);
                let to = (from + len).min(text.len());
                let again: Vec<char> = text[from..to].to_vec();
                text.splice(to..to, again);
            }
            _ => {}
        }
    }
    text.into_iter().collect()
}

/// Restore `kit` on a computer with no ID: either it restores what the
/// untouched kit holds, or it is refused in words that quote none of it
/// and nothing is changed.
async fn restores_the_same_or_nothing(kit: &str, made: u64) {
    let engine = TestEngine::new();
    match engine.client().kit_restore(restore(kit, 0)).await {
        Ok(restored) => {
            assert_eq!(restored.id, PERSON, "{kit}");
            assert_eq!(restored.kit_made, made, "{kit}");
            assert_eq!(restored.words, kit_words(1), "{kit}");
        }
        Err(ClientError::Engine(error)) => {
            assert_eq!(error.code, ErrorCode::RecoveryRefused, "{kit}");
            assert!(error.message.len() < 200 && !error.message.contains('{'));
            for word in ["racing", "abandon", "isonomic-test-kit"] {
                assert!(!error.message.contains(word), "{}", error.message);
            }
            assert!(!engine.identity().made(), "{kit}");
            assert_eq!(engine.identity().kit_generation(), 0, "{kit}");
            let status = engine.client().kit_status().await.unwrap();
            assert_eq!((status.saved_at, status.exported_at), (None, None));
            let identity = engine.client().identity().await.unwrap();
            assert_eq!((identity.id.as_str(), identity.created), (DEFAULT_ID, true));
        }
        Err(other) => panic!("{kit}: {other:?}"),
    }
}

#[test]
fn an_edited_kit_document_restores_what_the_whole_one_holds_or_nothing() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (kit, made) = runtime.block_on(exported());
    runtime.block_on(restores_the_same_or_nothing(&kit, made));
    // A second value for a key, before or after the first, with the
    // values a person's file would not hold.
    let fields = [
        "\"id\":\"isonomic:someone-else\"",
        "\"id\":null",
        "\"generation\":7",
        "\"generation\":0.0",
        "\"made\":1",
        "\"made\":\"1700000123\"",
        "\"version\":2",
        "\"format\":\"other\"",
        "\"check\":\"\"",
        "\"check\":null",
        "\"body\":{\"id\":\"isonomic:someone-else\"}",
        "\"extra\":[1,2,3]",
    ];
    let inner = kit.trim().trim_start_matches('{').trim_end_matches('}');
    for field in fields {
        for written in [
            format!("{{{field},{inner}}}"),
            format!("{{{inner},{field}}}"),
            format!("[{kit}]"),
            format!("{kit}{kit}"),
            format!("{{\"kit\":{kit},{field}}}"),
        ] {
            runtime.block_on(restores_the_same_or_nothing(&written, made));
        }
    }
    let config = ProptestConfig {
        cases: 600,
        failure_persistence: None,
        ..ProptestConfig::default()
    };
    let mut runner = proptest::test_runner::TestRunner::new(config);
    let edits = proptest::collection::vec(edit(), 1..4);
    let outcome = runner.run(&edits, |edits| {
        runtime.block_on(restores_the_same_or_nothing(&edited(&kit, &edits), made));
        Ok(())
    });
    outcome.unwrap();
}
