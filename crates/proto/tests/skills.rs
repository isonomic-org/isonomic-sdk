// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The skills interface under `proto::auth`: an app reads what is enabled
//! for it only when its manifest asks for skills, proposes only when the
//! manifest allows it, and never changes a kept skill. Every refusal the
//! fixtures freeze is the one `authorize` gives.

use isonomic_proto::agents::UserActionToken;
use isonomic_proto::auth::{authorize, authorize_skill_save, authorize_skills, Caller};
use isonomic_proto::manifest::{AgentsAccess, SkillsAccess};
use isonomic_proto::skills::{
    ApproveSkill, EnableSkill, GetSkill, ListSkills, MintSkillAction, PinSkill, PutSkill,
    RemoveSkill, SkillAction,
};
use isonomic_proto::{Call, Capabilities, ClientMessage, ErrorCode, Manifest};
use isonomic_proto::{Outcome, ServerMessage};

const CHAT: &str = "com.isonomic.chat";

/// `skills`: `None` for no `agents.skills`, else its `save`.
fn manifest(id: &str, agents: bool, skills: Option<bool>) -> Manifest {
    Manifest {
        id: id.into(),
        name: "App".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: agents.then(|| AgentsAccess {
                skills: skills.map(|save| SkillsAccess { save }),
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn as_app(manifest: &Manifest, call: &Call) -> Result<(), ErrorCode> {
    let caller = Caller::App {
        id: &manifest.id,
        capabilities: &manifest.capabilities,
    };
    authorize(caller, call).map_err(|e| e.code)
}

fn list(app: Option<&str>) -> Call {
    Call::SkillsList(ListSkills {
        app: app.map(Into::into),
    })
}

fn get() -> Call {
    Call::SkillsGet(GetSkill {
        name: "tidy-notes".into(),
        root: None,
    })
}

fn put() -> Call {
    Call::SkillsPut(PutSkill {
        name: "tidy-notes".into(),
        description: "Tidy notes.".into(),
        text: "Steps.".into(),
        user_action: Some(UserActionToken::new("ua-1")),
    })
}

fn changes() -> [Call; 4] {
    let name = || "tidy-notes".to_string();
    [
        Call::SkillsApprove(ApproveSkill {
            name: name(),
            user_action: Some(UserActionToken::new("ua-1")),
        }),
        Call::SkillsEnable(EnableSkill {
            name: name(),
            root: None,
            on: false,
        }),
        Call::SkillsPin(PinSkill {
            name: name(),
            root: None,
            pinned: true,
        }),
        Call::SkillsRemove(RemoveSkill { name: name() }),
    ]
}

#[test]
fn an_app_token_never_changes_a_kept_skill() {
    let app = manifest(CHAT, true, Some(true));
    let mint = Call::SkillsUserAction(MintSkillAction {
        skill: "tidy-notes".into(),
        action: SkillAction::Approve,
        app: None,
    });
    for call in changes().into_iter().chain([mint]) {
        assert!(call.window_only(), "{}", call.method());
        assert_eq!(as_app(&app, &call), Err(ErrorCode::CapabilityDenied));
        assert!(authorize(Caller::Shell, &call).is_ok());
    }
    for call in [list(None), get(), put()] {
        assert!(!call.window_only(), "{}", call.method());
    }
}

#[test]
fn an_app_reaches_skills_only_as_its_manifest_says() {
    let denied = Err(ErrorCode::CapabilityDenied);
    // No agents capability, and agents without skills: nothing.
    for none in [manifest(CHAT, false, None), manifest(CHAT, true, None)] {
        for call in [list(None), get(), put()] {
            assert_eq!(as_app(&none, &call), denied, "{}", call.method());
        }
        assert!(authorize_skills(&none).is_err());
    }
    // Skills without `save`: reads its own, proposes nothing.
    let reader = manifest(CHAT, true, Some(false));
    assert_eq!(as_app(&reader, &list(None)), Ok(()));
    assert_eq!(as_app(&reader, &list(Some(CHAT))), Ok(()));
    assert_eq!(as_app(&reader, &get()), Ok(()));
    assert_eq!(as_app(&reader, &put()), denied);
    assert_eq!(as_app(&reader, &list(Some("com.isonomic.notes"))), denied);
    assert!(authorize_skills(&reader).is_ok());
    assert!(authorize_skill_save(&reader).is_err());
    let writer = manifest(CHAT, true, Some(true));
    assert_eq!(as_app(&writer, &put()), Ok(()));
    assert!(authorize_skill_save(&writer).is_ok());
    assert_eq!(as_app(&writer, &list(Some("com.isonomic.notes"))), denied);
}

#[test]
fn the_shell_reaches_every_skill() {
    for call in [list(None), list(Some(CHAT)), get(), put()] {
        assert!(authorize(Caller::Shell, &call).is_ok(), "{}", call.method());
    }
}

#[test]
fn a_manifest_without_skills_keeps_its_bytes() {
    for old in [
        r#"{"id":"com.isonomic.chat","name":"Chat","version":"0.1.0","icon":"chat","capabilities":{"agents":{}}}"#,
        r#"{"id":"com.isonomic.chat","name":"Chat","version":"0.1.0","icon":"chat","capabilities":{"agents":{"kits":["files"]}}}"#,
    ] {
        let manifest: Manifest = serde_json::from_str(old).unwrap();
        let agents = manifest.capabilities.agents.as_ref().unwrap();
        assert_eq!(agents.skills, None);
        assert_eq!(serde_json::to_string(&manifest).unwrap(), old);
    }
    let asks = r#"{"id":"com.isonomic.chat","name":"Chat","version":"0.1.0","icon":"chat","capabilities":{"agents":{"skills":{}}}}"#;
    let manifest: Manifest = serde_json::from_str(asks).unwrap();
    let agents = manifest.capabilities.agents.as_ref().unwrap();
    assert_eq!(agents.skills, Some(SkillsAccess { save: false }));
    assert_eq!(serde_json::to_string(&manifest).unwrap(), asks);
    assert_eq!(manifest.validate(), Ok(()));
}

/// Every `capability_denied` in the skills fixtures is what `authorize`
/// answers the fixture's request, word for word, under the manifest the
/// token in it stands for.
#[test]
fn the_refusal_fixtures_are_what_authorize_answers() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/v0/skills.jsonl");
    let text = std::fs::read_to_string(path).unwrap();
    let apps = [
        ("tok-chat-1", manifest(CHAT, true, Some(true))),
        (
            "tok-notes-1",
            manifest("com.isonomic.notes", true, Some(false)),
        ),
        ("tok-hello-1", manifest("com.isonomic.hello", false, None)),
    ];
    let mut asked = std::collections::HashMap::new();
    let mut checked = 0;
    for line in text.lines() {
        if let Ok(ClientMessage::Request { id, token, call }) = serde_json::from_str(line) {
            asked.insert(id, (token, call));
            continue;
        }
        let Ok(ServerMessage::Response { id, outcome }) = serde_json::from_str(line) else {
            continue;
        };
        let (token, call) = asked.get(&id).expect("a response follows its request");
        let caller = token.as_ref().map(|token| {
            let known = apps.iter().find(|(t, _)| *t == token.as_str());
            &known.expect("a token the fixtures grant").1
        });
        let verdict = match caller {
            None => authorize(Caller::Shell, call),
            Some(m) => authorize(
                Caller::App {
                    id: &m.id,
                    capabilities: &m.capabilities,
                },
                call,
            ),
        };
        match outcome {
            Outcome::Error(error) if error.code == ErrorCode::CapabilityDenied => {
                assert_eq!(verdict, Err(error), "request {id}");
                checked += 1;
            }
            // What the engine itself answers passed the token check.
            _ => assert_eq!(verdict, Ok(()), "request {id}"),
        }
    }
    assert_eq!(checked, 8);
}
