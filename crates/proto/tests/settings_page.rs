// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The page format kept still: a page written for format 1 must read, and
//! write back the same, in every later build.

use isonomic_proto::settings_page::{PageData, RowData};
use serde_json::Value as Json;

const V1: &str = include_str!("data/settings-page-v1.json");

#[test]
fn a_format_1_page_reads_and_writes_back_the_same() {
    let page = PageData::from_json(V1).unwrap();
    assert!(page.rows().iter().all(|row| **row != RowData::Unknown));
    assert_eq!(page.rows().len(), 12);
    let again: Json = serde_json::from_str(&page.to_json()).unwrap();
    let kept: Json = serde_json::from_str(V1).unwrap();
    assert_eq!(again, kept);
}

#[test]
fn a_format_1_page_with_a_row_from_a_later_build_still_reads() {
    let mut kept: Json = serde_json::from_str(V1).unwrap();
    let rows = kept["groups"][0]["rows"].as_array_mut().unwrap();
    rows.insert(
        0,
        serde_json::json!({ "kind": "colour", "key": "ink", "title": "Ink" }),
    );
    let page = PageData::from_json(&kept.to_string()).unwrap();
    assert_eq!(page.groups[0].rows[0], RowData::Unknown);
    assert_eq!(page.rows().len(), 13);
}
