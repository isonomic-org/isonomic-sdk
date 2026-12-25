// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The catalogue's facts (kind, jobs, maker, links, licence terms,
//! languages, release date) and `models.maker` against the in-memory
//! engine, checked against the frozen fixtures of `models-2.jsonl`.

use isonomic_client::ClientError;
use isonomic_proto::manifest::ModelAccess;
use isonomic_proto::models::{
    Commercial, GetMaker, LicenceTerms, Link, LogoPermission, Maker, MakerLogo,
};
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest};
use isonomic_testkit::{CatalogueFacts, TestEngine};
use serde_json::Value;

/// The `result` or `error` of the frozen fixture response with this id.
fn fixture(id: u64) -> Value {
    include_str!("../../proto/fixtures/v0/models-2.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|value| value["type"] == "response" && value["id"] == id)
        .unwrap_or_else(|| panic!("no fixture response {id}"))
}

fn test_lab() -> Maker {
    let mut maker = Maker::new("test-lab", "Test Lab");
    maker.parent = Some("Test Group".into());
    maker.links = vec![
        Link::new("website", "https://lab.example"),
        Link::new("code", "https://code.example/test-lab"),
        Link::new("hub", "https://models.example/test-lab"),
    ];
    maker.logo = Some(MakerLogo {
        permission: LogoPermission::OpenTerms,
        terms: Some("https://lab.example/brand".into()),
    });
    maker
}

fn chat_facts() -> CatalogueFacts {
    let mut terms = LicenceTerms::new("Test License", Commercial::Limits);
    terms.url = Some("https://licences.example/test".into());
    terms.conditions = Some("Name the model in what you publish.".into());
    terms.excluded_regions = vec!["Nowhere Land".into()];
    CatalogueFacts {
        kind: Some("text".into()),
        jobs: vec!["chat".into()],
        maker: Some("test-lab".into()),
        links: vec![
            Link::new("model_card", "https://models.example/test-lab/chat-small"),
            Link::new("paper", "https://papers.example/chat-small"),
        ],
        licence_terms: Some(terms),
        languages: vec!["en".into(), "fr".into()],
        released: Some("2026-03-02".into()),
    }
}

#[tokio::test]
async fn the_catalogue_carries_the_facts_set_and_nothing_else() {
    let engine = TestEngine::new();
    engine.models().catalogue_facts("chat-small", chat_facts());
    let entries = engine.client().models().catalogue().await.unwrap();
    let small = &entries[0];
    assert_eq!(small.detail.info.id, "chat-small");
    let wanted = &fixture(850)["result"]["catalogue"][0];
    for field in [
        "kind",
        "jobs",
        "maker",
        "links",
        "licence_terms",
        "languages",
        "released",
    ] {
        assert_eq!(
            serde_json::to_value(small).unwrap()[field],
            wanted[field],
            "{field}"
        );
    }
    let embed = &entries[1];
    assert_eq!(embed.detail.info.id, "embed-small");
    assert!(embed.kind.is_none() && embed.jobs.is_empty() && embed.maker.is_none());
    assert!(embed.links.is_empty() && embed.licence_terms.is_none());
    assert!(embed.languages.is_empty() && embed.released.is_none());
}

#[tokio::test]
async fn a_maker_answers_as_the_fixture_says() {
    let engine = TestEngine::new();
    engine.models().add_maker(test_lab());
    let models = engine.client().models();
    let maker = models.maker("test-lab").await.unwrap();
    assert!(maker.shows_logo());
    assert_eq!(
        serde_json::to_value(&maker).unwrap(),
        fixture(851)["result"]["maker"]
    );
    let mut refused = test_lab();
    refused.logo.as_mut().unwrap().permission = LogoPermission::Refused;
    engine.models().add_maker(refused);
    assert!(!models.maker("test-lab").await.unwrap().shows_logo());
}

#[tokio::test]
async fn an_unknown_maker_is_not_found() {
    let engine = TestEngine::new();
    let result = engine.client().models().maker("no-such-lab").await;
    let Err(ClientError::Engine(error)) = result else {
        panic!("expected an engine error, got {result:?}");
    };
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(serde_json::to_value(&error).unwrap(), fixture(853)["error"]);
}

#[tokio::test]
async fn no_app_may_ask_for_a_maker() {
    let engine = TestEngine::new();
    engine.models().add_maker(test_lab());
    let manifest = Manifest {
        id: "com.isonomic.hello".into(),
        name: "Hello".into(),
        version: "0.0.1".into(),
        icon: "hand".into(),
        capabilities: Capabilities {
            models: Some(ModelAccess {
                any: true,
                remote: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    };
    let app = engine.app_client(&manifest);
    let call = Call::ModelsMaker(GetMaker {
        id: "test-lab".into(),
    });
    let Err(ClientError::Engine(error)) = app.call(call).await else {
        panic!("an app reached models.maker");
    };
    assert_eq!(error.code, ErrorCode::CapabilityDenied);
    assert_eq!(error.message, fixture(854)["error"]["message"]);
}
