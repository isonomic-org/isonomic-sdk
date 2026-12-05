// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's recovery kit against a model of its rules: after any
//! sequence of calls and scripted changes, the engine is where a small
//! reference model says, and each call was allowed exactly when the model
//! allows it.

use isonomic_client::ClientError;
use isonomic_proto::identity::{KitRestore, RecoveryWords};
use isonomic_proto::ErrorCode;
use isonomic_testkit::{kit_words, TestEngine, DEFAULT_IDENTITY};
use proptest::prelude::*;

fn code<T: std::fmt::Debug>(result: &Result<T, ClientError>) -> Option<ErrorCode> {
    match result {
        Ok(_) => None,
        Err(ClientError::Engine(error)) => Some(error.code),
        Err(other) => panic!("not an engine error: {other:?}"),
    }
}

#[derive(Debug, Clone)]
enum Source {
    /// The newest kit this engine gave out.
    Newest,
    /// The first kit this engine gave out.
    First,
    /// A kit made by another engine, for another ID.
    Foreign,
    /// The newest kit with its ID edited and its check left as it was.
    Edited,
    Garbage(String),
}

#[derive(Debug, Clone, Copy)]
enum Words {
    Right,
    /// Valid words, of the kit after this one.
    NextKit,
    /// One word short.
    Short,
    None,
}

#[derive(Debug, Clone)]
enum Step {
    Get,
    Export(bool),
    Saved,
    Status,
    Restore(Source, Words, bool),
    Forget,
    Now(u64),
    InUse(bool),
    Refuse(bool),
}

fn step() -> impl Strategy<Value = Step> {
    let source = prop_oneof![
        3 => Just(Source::Newest),
        2 => Just(Source::First),
        2 => Just(Source::Foreign),
        1 => Just(Source::Edited),
        1 => "\\PC{0,40}".prop_map(Source::Garbage),
    ];
    let words = prop_oneof![
        5 => Just(Words::Right),
        1 => Just(Words::NextKit),
        1 => Just(Words::Short),
        1 => Just(Words::None),
    ];
    prop_oneof![
        2 => Just(Step::Get),
        3 => any::<bool>().prop_map(Step::Export),
        2 => Just(Step::Saved),
        1 => Just(Step::Status),
        6 => (source, words, any::<bool>()).prop_map(|(s, w, r)| Step::Restore(s, w, r)),
        1 => Just(Step::Forget),
        1 => (1u64..1_000_000).prop_map(Step::Now),
        1 => any::<bool>().prop_map(Step::InUse),
        1 => any::<bool>().prop_map(Step::Refuse),
    ]
}

/// A kit document and what the model knows of it.
#[derive(Debug, Clone)]
struct Kit {
    document: String,
    id: String,
    generation: u32,
}

/// What the engine's kit state must be, kept beside it.
#[derive(Debug, Clone)]
struct Model {
    made: bool,
    id: String,
    generation: u32,
    exported_at: Option<u64>,
    saved_at: Option<u64>,
    now: u64,
    in_use: bool,
    refusing: bool,
}

const FOREIGN_ID: &str = "isonomic:another-person";

async fn foreign_kit() -> Kit {
    let other = TestEngine::new();
    other.identity().set_id(FOREIGN_ID);
    let kit = other.client().kit_export(true).await.unwrap();
    Kit {
        document: kit.kit,
        id: FOREIGN_ID.into(),
        generation: 0,
    }
}

fn words_for(kind: Words, generation: u32) -> RecoveryWords {
    match kind {
        Words::Right => kit_words(generation),
        Words::NextKit => kit_words(generation + 1),
        Words::Short => RecoveryWords::new(kit_words(generation).reveal()[1..].to_vec()),
        Words::None => RecoveryWords::new(Vec::new()),
    }
}

/// No refusal may hold a word that was sent.
fn quotes_no_word(result: &Result<impl std::fmt::Debug, ClientError>, sent: &RecoveryWords) {
    if let Err(ClientError::Engine(error)) = result {
        let said: Vec<&str> = error.message.split(|c: char| !c.is_alphabetic()).collect();
        for word in sent.reveal() {
            assert!(
                !said.contains(&word.as_str()),
                "{} quotes {word}",
                error.message
            );
        }
    }
}

async fn run_kit(steps: Vec<Step>) {
    let engine = TestEngine::new();
    let client = engine.client();
    let identity = engine.identity();
    let foreign = foreign_kit().await;
    let mut kits: Vec<Kit> = Vec::new();
    let mut model = Model {
        made: false,
        id: DEFAULT_IDENTITY.into(),
        generation: 0,
        exported_at: None,
        saved_at: None,
        now: isonomic_testkit::DEFAULT_KIT_NOW,
        in_use: false,
        refusing: false,
    };
    for (at, step) in steps.into_iter().enumerate() {
        let refused = |c: Option<ErrorCode>| {
            assert_eq!(c, Some(ErrorCode::IdentityUnavailable), "step {at}");
        };
        match step.clone() {
            Step::Forget => {
                identity.forget();
                model.made = false;
                model.generation = 0;
                model.exported_at = None;
                model.saved_at = None;
                model.in_use = false;
                model.now = isonomic_testkit::DEFAULT_KIT_NOW;
                kits.clear();
            }
            Step::Now(now) => {
                identity.set_now(now);
                model.now = now;
            }
            Step::InUse(in_use) => {
                identity.set_in_use(in_use);
                model.in_use = in_use;
            }
            Step::Refuse(on) => {
                match on {
                    true => identity.refuse("The key store said no."),
                    false => identity.recover(),
                }
                model.refusing = on;
            }
            Step::Get => {
                let got = client.identity().await;
                match model.refusing {
                    true => refused(code(&got)),
                    false => {
                        let got = got.unwrap();
                        assert_eq!(
                            (got.id.as_str(), got.created),
                            (model.id.as_str(), !model.made)
                        );
                        model.made = true;
                    }
                }
            }
            Step::Export(asked) => {
                let got = client.kit_export(asked).await;
                match (model.refusing, asked) {
                    (true, _) => refused(code(&got)),
                    (false, false) => assert_eq!(code(&got), Some(ErrorCode::RecoveryRefused)),
                    (false, true) => {
                        let kit = got.unwrap();
                        assert_eq!(kit.id, model.id);
                        assert_eq!(kit.words, kit_words(model.generation));
                        model.made = true;
                        model.exported_at = Some(model.now);
                        kits.push(Kit {
                            document: kit.kit,
                            id: model.id.clone(),
                            generation: model.generation,
                        });
                    }
                }
            }
            Step::Saved => {
                let got = client.kit_saved().await;
                match (model.refusing, model.exported_at) {
                    (true, _) => refused(code(&got)),
                    (false, None) => assert_eq!(code(&got), Some(ErrorCode::RecoveryRefused)),
                    (false, Some(_)) => {
                        got.unwrap();
                        model.saved_at = Some(model.now);
                    }
                }
            }
            Step::Status => {
                if model.refusing {
                    refused(code(&client.kit_status().await));
                }
            }
            Step::Restore(source, words, replace_unused) => {
                let kit = match &source {
                    Source::Newest => kits.last().cloned(),
                    Source::First => kits.first().cloned(),
                    Source::Foreign => Some(foreign.clone()),
                    Source::Edited => kits.last().map(|kit| Kit {
                        document: kit.document.replace(&kit.id, "isonomic:someone-else"),
                        ..kit.clone()
                    }),
                    Source::Garbage(_) => None,
                };
                let sound = !matches!(source, Source::Edited | Source::Garbage(_));
                let document = match (&source, &kit) {
                    (Source::Garbage(text), _) => text.clone(),
                    (_, Some(kit)) => kit.document.clone(),
                    (_, None) => String::new(),
                };
                let generation = kit.as_ref().map_or(0, |k| k.generation);
                let sent = words_for(words, generation);
                let got = client
                    .kit_restore(KitRestore {
                        kit: document,
                        words: sent.clone(),
                        replace_unused,
                    })
                    .await;
                quotes_no_word(&got, &sent);
                let superseded = |kit: &Kit| {
                    model.made && model.id == kit.id && model.generation > kit.generation
                };
                let allowed = match &kit {
                    Some(kit) if sound && matches!(words, Words::Right) => {
                        !superseded(kit) && (!model.made || (replace_unused && !model.in_use))
                    }
                    _ => false,
                };
                match (model.refusing, allowed) {
                    (true, _) => refused(code(&got)),
                    (false, false) => {
                        assert_eq!(code(&got), Some(ErrorCode::RecoveryRefused), "step {at}")
                    }
                    (false, true) => {
                        let kit = kit.unwrap();
                        let restored = got.unwrap_or_else(|e| panic!("step {at}: {e:?}"));
                        model.made = true;
                        model.id = kit.id.clone();
                        model.generation = kit.generation + 1;
                        model.exported_at = Some(model.now);
                        model.saved_at = None;
                        assert_eq!(restored.id, model.id);
                        assert_eq!(restored.words, kit_words(model.generation));
                        // The new kit is the newest; the spent one stays in
                        // the list to be tried again.
                        kits.push(Kit {
                            document: restored.kit,
                            id: model.id.clone(),
                            generation: model.generation,
                        });
                    }
                }
            }
        }
        // The engine is where the model is, after every step; a refused
        // call changed nothing.
        assert_eq!(identity.made(), model.made, "step {at}: {step:?}");
        assert_eq!(
            identity.kit_generation(),
            model.generation,
            "step {at}: {step:?}"
        );
        if !model.refusing {
            let status = client.kit_status().await.unwrap();
            let stands = (status.exported_at, status.saved_at);
            assert_eq!(
                stands,
                (model.exported_at, model.saved_at),
                "step {at}: {step:?}"
            );
        }
    }
}

fn block_on(future: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn any_sequence_of_kit_calls_leaves_the_engine_where_the_model_is(
        steps in prop::collection::vec(step(), 1..40),
    ) {
        block_on(run_kit(steps));
    }
}
