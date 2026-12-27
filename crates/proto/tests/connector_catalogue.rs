// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The connector catalogue decodes from a newer engine, whose words this
//! build does not know, and one maker type serves models and connectors.

use isonomic_proto::connections::{
    Availability, CatalogueConnector, ConnectorFacts, Region, Server,
};
use isonomic_proto::{makers, models};
use serde_json::Value;

/// The `result` of the frozen fixture response with this id.
fn result(file: &str, id: u64) -> Value {
    file.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|value| value["type"] == "response" && value["id"] == id)
        .unwrap_or_else(|| panic!("no fixture response {id}"))["result"]
        .clone()
}

fn connectors() -> Vec<Value> {
    let catalogue = result(include_str!("../fixtures/v0/connections-2.jsonl"), 950);
    catalogue["connectors"].as_array().unwrap().clone()
}

#[test]
fn a_connector_without_facts_decodes_with_none() {
    let plain: CatalogueConnector = serde_json::from_value(connectors()[1].clone()).unwrap();
    assert_eq!(plain.key, "notes");
    assert_eq!(plain.facts, ConnectorFacts::default());
    assert_eq!(plain.transport, None);
    assert!(matches!(
        plain.availability,
        Availability::ComingSoon { .. }
    ));
}

#[test]
fn a_newer_engines_words_still_decode() {
    let mut newer = connectors()[0].clone();
    newer["kind"] = "partner".into();
    newer["sign_in"] = "passkey".into();
    newer["transport"] = "carrier-pigeon".into();
    newer["links"][0]["type"] = "status_page".into();
    newer["availability"] = serde_json::json!({"state": "waitlist", "until": "2027"});
    newer["product_logo"]["permission"] = "on_tuesdays".into();
    newer["new_field"] = true.into();
    let connector: CatalogueConnector = serde_json::from_value(newer).unwrap();
    assert_eq!(connector.facts.kind.as_deref(), Some("partner"));
    assert_eq!(connector.facts.sign_in.as_deref(), Some("passkey"));
    assert_eq!(connector.facts.links[0].link_type, "status_page");
    assert_eq!(connector.availability, Availability::Unrecognized);
    assert!(!connector.availability.is_available());
    let logo = connector.facts.product_logo.unwrap();
    assert_eq!(logo.permission, makers::LogoPermission::Unrecognized);
}

#[test]
fn a_connector_with_regions_names_each() {
    let mut regional = connectors()[0].clone();
    regional["regions"] = serde_json::json!([
        {"name": "US", "url": "https://tracker.example/mcp"},
        {"name": "EU", "url": "https://eu.tracker.example/mcp"}
    ]);
    let connector: CatalogueConnector = serde_json::from_value(regional.clone()).unwrap();
    assert_eq!(connector.regions[1].name, "EU");
    let first = Region {
        name: "US".into(),
        url: "https://tracker.example/mcp".into(),
    };
    assert_eq!(connector.regions[0], first);
    assert_eq!(serde_json::to_value(&connector).unwrap(), regional);
    // One without regions says none.
    let plain: CatalogueConnector = serde_json::from_value(connectors()[1].clone()).unwrap();
    assert!(plain.regions.is_empty());
}

#[test]
fn a_newer_server_kind_still_decodes() {
    let mut newer = connectors()[1].clone();
    newer["server"] = serde_json::json!({"kind": "satellite", "orbit": 7});
    let connector: CatalogueConnector = serde_json::from_value(newer).unwrap();
    assert_eq!(connector.server, Server::Unrecognized);
}

#[test]
fn an_older_engines_model_maker_is_the_shared_maker() {
    let older = result(include_str!("../fixtures/v0/models-2.jsonl"), 851);
    let maker: makers::Maker = serde_json::from_value(older["maker"].clone()).unwrap();
    // The models interface names the same type, so one record serves both.
    let same: models::Maker = maker.clone();
    assert_eq!(same.id, "test-lab");
    let shared = result(include_str!("../fixtures/v0/makers.jsonl"), 952);
    assert_eq!(serde_json::to_value(&maker).unwrap(), shared["maker"]);
}
