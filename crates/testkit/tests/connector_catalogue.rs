// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `connections.catalogue` and `makers.get` against the in-memory engine,
//! checked against the frozen fixtures of `connections-2.jsonl` and
//! `makers.jsonl`.

use isonomic_client::ClientError;
use isonomic_proto::connections::{CatalogueConnector, ListCatalogue};
use isonomic_proto::makers::{GetMaker, Link, LogoPermission, Maker, MakerLogo};
use isonomic_proto::{Call, Capabilities, Manifest};
use isonomic_testkit::TestEngine;
use serde_json::Value;

/// The frozen fixture response with this id, from `file`.
fn fixture(file: &str, id: u64) -> Value {
    file.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|value| value["type"] == "response" && value["id"] == id)
        .unwrap_or_else(|| panic!("no fixture response {id}"))
}

const CATALOGUE: &str = include_str!("../../proto/fixtures/v0/connections-2.jsonl");
const MAKERS: &str = include_str!("../../proto/fixtures/v0/makers.jsonl");

fn test_lab() -> Maker {
    let mut maker = Maker::new("test-lab", "Test Lab");
    maker.parent = Some("test-group".into());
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

fn hello() -> Manifest {
    Manifest {
        id: "com.isonomic.hello".into(),
        name: "Hello".into(),
        version: "0.0.1".into(),
        icon: "hand".into(),
        capabilities: Capabilities::default(),
        schemas: vec![],
    }
}

/// An app's call is refused as the fixture response with this id says.
async fn denied(engine: &TestEngine, call: Call, file: &str, id: u64) {
    let Err(ClientError::Engine(error)) = engine.app_client(&hello()).call(call).await else {
        panic!("an app reached a shell-only call");
    };
    assert_eq!(
        serde_json::to_value(&error).unwrap(),
        fixture(file, id)["error"]
    );
}

#[tokio::test]
async fn the_catalogue_lists_what_the_test_set_in_order() {
    let engine = TestEngine::new();
    let connections = engine.client().connections();
    assert!(connections.catalogue().await.unwrap().is_empty());
    let wanted = fixture(CATALOGUE, 950)["result"]["connectors"].clone();
    let set: Vec<CatalogueConnector> = serde_json::from_value(wanted.clone()).unwrap();
    engine.connections().set_catalogue(set);
    let listed = connections.catalogue().await.unwrap();
    assert_eq!(serde_json::to_value(&listed).unwrap(), wanted);
    assert!(listed[0].availability.is_available());
    assert!(!listed[1].availability.is_available());
}

#[tokio::test]
async fn one_maker_answers_both_calls() {
    let engine = TestEngine::new();
    engine.models().add_maker(test_lab());
    let client = engine.client();
    let maker = client.makers().get("test-lab").await.unwrap();
    assert_eq!(
        serde_json::to_value(&maker).unwrap(),
        fixture(MAKERS, 952)["result"]["maker"]
    );
    assert_eq!(client.models().maker("test-lab").await.unwrap(), maker);
}

#[tokio::test]
async fn an_unknown_maker_is_not_found() {
    let engine = TestEngine::new();
    let result = engine.client().makers().get("no-such-lab").await;
    let Err(ClientError::Engine(error)) = result else {
        panic!("expected an engine error, got {result:?}");
    };
    assert_eq!(
        serde_json::to_value(&error).unwrap(),
        fixture(MAKERS, 953)["error"]
    );
}

#[tokio::test]
async fn no_app_may_read_the_catalogue_or_a_maker() {
    let engine = TestEngine::new();
    engine.models().add_maker(test_lab());
    let catalogue = Call::ConnectionsCatalogue(ListCatalogue {});
    denied(&engine, catalogue, CATALOGUE, 951).await;
    let maker = Call::MakersGet(GetMaker {
        id: "test-lab".into(),
    });
    denied(&engine, maker, MAKERS, 954).await;
}
