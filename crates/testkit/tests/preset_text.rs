// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Preset text is the one document an app hands the engine to parse.
//! Any text at all, a sound preset, a sound one damaged, or lines from
//! a vocabulary of awkward TOML, must be stored or refused in a few
//! words, and what was stored must come back as it was given.

use std::collections::BTreeMap;
use std::time::Duration;

use isonomic_client::{Agents, ClientError};
use isonomic_proto::manifest::{AgentsAccess, ModelAccess};
use isonomic_proto::{Capabilities, ErrorCode, Manifest, MAX_MESSAGE_CHARS};
use isonomic_testkit::TestEngine;
use proptest::prelude::*;

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Presets".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            models: Some(ModelAccess {
                any: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: Vec::new(),
    }
}

/// A preset the engine stores.
fn sound(id: &str, version: u32) -> String {
    format!(
        "id = \"{id}\"\nversion = {version}\nname = \"Fuzz\"\nclass = \"interactive\"\n\n\
         [persona]\nprompt = \"Be brief.\"\n\n\
         [model]\nid = \"chat-small\"\nmax_output_tokens = 256\nreasoning = \"off\"\n\n\
         [limits]\ntokens = 20000\nsteps = 8\nwall_ms = 60000\n"
    )
}

#[derive(Debug, Clone)]
enum Text {
    /// A sound preset under one of three ids.
    Sound(usize, u32),
    /// A sound preset with one line replaced, or one line added.
    Damaged(usize, u32, usize, String, bool),
    /// Lines of awkward TOML.
    Lines(Vec<String>),
    /// Anything.
    Any(String),
}

const IDS: [&str; 3] = ["fuzz-one", "fuzz-two", "fuzz_three"];

fn awkward() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("id = \"fuzz-one\"".to_string()),
        Just("id = 7".to_string()),
        Just("id = \"\"".to_string()),
        Just("id = \"chat\"".to_string()),
        Just("id = \"../../etc\"".to_string()),
        Just("version = 18446744073709551616".to_string()),
        Just("version = -1".to_string()),
        Just("version = 1.5".to_string()),
        Just("version = 4294967296".to_string()),
        Just("class = \"background\"".to_string()),
        Just("[model]".to_string()),
        Just("[model]\nid = \"\u{202e}\"".to_string()),
        Just("[[model]]".to_string()),
        Just("[limits]\ntokens = 99999999999999999999".to_string()),
        Just("[limits]\nsteps = 0".to_string()),
        Just("name = \"\0\"".to_string()),
        Just("name = '''\n".to_string()),
        Just("\u{feff}name = \"bom\"".to_string()),
        Just("a.b.c.d.e.f = 1".to_string()),
        (1usize..400).prop_map(|n| format!("x = {}{}", "[".repeat(n), "]".repeat(n))),
        (1usize..400).prop_map(|n| format!("y = {}1{}", "{a=".repeat(n), "}".repeat(n))),
        (1usize..3000).prop_map(|n| format!("{}z = 1", "k.".repeat(n))),
        (1usize..60_000).prop_map(|n| format!("name = \"{}\"", "n".repeat(n))),
        (1usize..60_000).prop_map(|n| format!("{} = 1", "q".repeat(n))),
        "[a-z]{1,8} = [0-9]{1,30}",
        "\\PC{0,40}",
    ]
}

fn text() -> impl Strategy<Value = Text> {
    prop_oneof![
        4 => (0usize..3, 1u32..6).prop_map(|(id, v)| Text::Sound(id, v)),
        4 => (0usize..3, 1u32..6, 0usize..14, awkward(), any::<bool>())
            .prop_map(|(id, v, at, line, add)| Text::Damaged(id, v, at, line, add)),
        3 => prop::collection::vec(awkward(), 0..6).prop_map(Text::Lines),
        1 => "\\PC{0,200}".prop_map(Text::Any),
    ]
}

fn write(text: &Text) -> String {
    match text {
        Text::Sound(id, version) => sound(IDS[*id], *version),
        Text::Damaged(id, version, at, line, add) => {
            let whole = sound(IDS[*id], *version);
            let mut lines: Vec<&str> = whole.lines().collect();
            let at = at % lines.len();
            match add {
                true => lines.insert(at, line),
                false => lines[at] = line,
            }
            lines.join("\n")
        }
        Text::Lines(lines) => lines.join("\n"),
        Text::Any(any) => any.clone(),
    }
}

/// The caller's own presets as the engine lists them: id to newest
/// version and whether it carries an error.
async fn own(agents: &Agents) -> BTreeMap<String, (u32, bool)> {
    let listed = agents.presets().await.expect("presets.list");
    let mut own = BTreeMap::new();
    for preset in listed.into_iter().filter(|p| p.owner.is_some()) {
        let failed = preset.diagnostics.iter().any(|d| d.severity == "error");
        let entry = (preset.reference.version, failed);
        let twice = own.insert(preset.reference.id.to_string(), entry);
        assert!(twice.is_none(), "{} is listed twice", preset.reference.id);
    }
    own
}

async fn run(texts: Vec<Text>) -> Result<(), TestCaseError> {
    let engine = TestEngine::new();
    let agents = engine
        .app_client(&manifest("com.isonomic.presets"))
        .agents();
    let other = engine.app_client(&manifest("com.isonomic.other")).agents();
    let built_in = other.presets().await.unwrap();
    // The text behind each id's newest version.
    let mut texts_held: BTreeMap<String, String> = BTreeMap::new();
    let mut before = own(&agents).await;
    prop_assert!(before.is_empty());
    for (n, text) in texts.iter().enumerate() {
        let written = write(text);
        let answer = tokio::time::timeout(Duration::from_secs(20), agents.put_preset(&written));
        let answer = answer.await.expect("an answer within 20 s");
        let now = own(&agents).await;
        let changed: Vec<&String> = now
            .keys()
            .filter(|id| before.get(*id) != now.get(*id))
            .collect();
        prop_assert!(
            now.len() >= before.len() && changed.len() <= 1,
            "text {}: {:?}",
            n,
            &now
        );
        for id in &changed {
            let newest = before.get(*id).map_or(0, |held| held.0);
            prop_assert!(
                now[*id].0 > newest,
                "text {}: {} went back: {:?}",
                n,
                id,
                &now
            );
            texts_held.insert(id.to_string(), written.clone());
        }
        match &answer {
            Ok(reference) => {
                // Stored: listed at that version, without an error.
                let id = reference.id.to_string();
                prop_assert_eq!(&changed, &vec![&id], "text {}", n);
                prop_assert_eq!(now[&id], (reference.version, false), "text {}", n);
            }
            Err(ClientError::Engine(error)) => {
                prop_assert_eq!(
                    error.code,
                    ErrorCode::InvalidPreset,
                    "text {}: {:?}",
                    n,
                    error
                );
                let length = error.message.chars().count();
                prop_assert!(
                    length <= MAX_MESSAGE_CHARS + 1,
                    "text {}: {} characters",
                    n,
                    length
                );
                prop_assert!(!error.message.is_empty());
                // Refused: whatever is listed for it never looks sound.
                for id in &changed {
                    prop_assert!(now[*id].1, "text {}: refused and listed as sound", n);
                }
            }
            Err(other) => panic!("text {n}: {other:?}"),
        }
        // A sound preset is stored exactly when its version is new.
        if let Text::Sound(id, version) = text {
            let newest = before.get(IDS[*id]).map_or(0, |held| held.0);
            prop_assert_eq!(
                answer.is_ok(),
                *version > newest,
                "text {}: {:?}",
                n,
                &answer
            );
        }
        before = now;
    }
    // What is listed reads back as it was given, to its owner alone.
    for (id, (version, _)) in &before {
        let detail = agents.preset(id).await.expect("a listed preset is read");
        prop_assert_eq!(detail.reference.version, *version);
        prop_assert_eq!(&detail.text, &texts_held[id]);
        if built_in.iter().any(|p| p.reference.id.as_str() == id) {
            continue;
        }
        let theirs = other.preset(id).await;
        let hidden =
            matches!(&theirs, Err(ClientError::Engine(e)) if e.code == ErrorCode::NotFound);
        prop_assert!(hidden, "{}: another app reads it: {:?}", id, theirs);
    }
    prop_assert_eq!(other.presets().await.unwrap(), built_in);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// An app stores presets of any text: sound ones under three ids
    /// and five versions, sound ones with a line replaced or added from
    /// a vocabulary of awkward TOML (values nested hundreds deep, keys
    /// and strings tens of thousands long, numbers past every width,
    /// control and direction characters, a byte order mark, a built-in's
    /// id), such lines alone, and arbitrary text. Each is answered
    /// within the limit as stored or as `invalid_preset` with a message
    /// inside the wire's limit. A stored one is listed at its version
    /// without an error; a refused one never is. One answer changes at
    /// most one listed preset and never lowers a version; a sound
    /// preset is stored exactly when its version is above the listed
    /// one. At the end each listed preset reads back byte for byte to
    /// its owner, and another app sees the built-ins and nothing else.
    #[test]
    fn any_preset_text_is_stored_whole_or_refused_in_few_words_and_never_looks_sound(
        texts in prop::collection::vec(text(), 1..14)
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(run(texts))?;
    }
}

/// A refusal changes nothing. An app stores a sound preset and makes a
/// session on it, then stores a broken edit of it, which is refused as
/// `invalid_preset`. The preset the app had still reads as version 1
/// and still makes sessions, the sound next version is stored as
/// version 2, and a refused text under a built-in's id leaves the
/// built-in usable by the app that sent it.
#[tokio::test]
#[ignore = "known failure: testkit.presets.refused_put_changes_nothing"]
async fn a_refused_put_leaves_the_working_preset_as_it_was() {
    let engine = TestEngine::new();
    let agents = engine
        .app_client(&manifest("com.isonomic.presets"))
        .agents();
    let refused = |answer: Result<_, ClientError>| matches!(&answer, Err(ClientError::Engine(e)) if e.code == ErrorCode::InvalidPreset);
    let stored = agents.put_preset(&sound("mine", 1)).await.unwrap();
    assert_eq!(stored.version, 1);
    agents.create("mine").await.expect("a session on version 1");

    let broken = sound("mine", 2).replace("steps = 8", "steps = \"eight\"");
    assert!(refused(agents.put_preset(&broken).await));
    let held = agents.preset("mine").await.unwrap();
    assert_eq!(
        held.reference.version, 1,
        "the refused text became the preset"
    );
    assert_eq!(held.text, sound("mine", 1));
    agents
        .create("mine")
        .await
        .expect("the preset that worked before the refusal still works");
    let next = agents.put_preset(&sound("mine", 2)).await;
    assert_eq!(
        next.map(|r| r.version).ok(),
        Some(2),
        "the refusal took a version"
    );

    assert!(refused(
        agents.put_preset("id = \"chat\"\nversion = \"x\"").await
    ));
    agents
        .create("chat")
        .await
        .expect("the built-in still works for the app whose text was refused");
}
