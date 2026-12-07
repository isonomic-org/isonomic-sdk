// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The catalog scan where the formatter does not reach. Inside a macro
//! (`proptest!`, a `macro_rules!` body) attributes and the function may
//! share a line, and the scan reads line by line: a test must be found
//! there too, with its ignored state, and its neighbours must not be
//! taken for it. And a fingerprint is not new because two of its words
//! were joined.

use crate::catalog::check;
use crate::scan::found_in;

/// `@` for `#`, so the scan of this file finds no test in the samples.
fn found(text: &str) -> Vec<(String, bool)> {
    found_in(&text.replace('@', "#"))
}

fn named(names: &[(&str, bool)]) -> Vec<(String, bool)> {
    let names = names
        .iter()
        .map(|(name, ignored)| (name.to_string(), *ignored));
    names.collect()
}

#[test]
fn a_test_sharing_a_line_with_its_attributes_is_found_with_its_ignored_state() {
    let text = "\
proptest! {
    @[test] fn on_one_line(x in 0u8..3) {}
    fn helper_after() {}
    @[test] @[ignore] fn ignored_on_one_line() {}
    @[ignore] @[test] fn ignored_before() {}
    @[allow(dead_code)] @[test]
    fn after_another_attribute() {}
    @[test] @[should_panic(expected = \"] fn decoy() {\")] fn after_a_string() {}
    @[tokio::test(flavor = \"multi_thread\")] @[ignore = \"slow\"] async fn awaited() {}
    @[test] pub(crate) fn visible() {} @[test] fn second_on_the_line() {}
    @[cfg_attr(feature = \"x\", test)] fn conditional() {}
    @[test]
    fn plain() {} @[ignore]
    fn not_a_test() {}
    @[test] /* why */ @[ignore] /* more */ fn commented() {}
}
";
    let want = [
        ("on_one_line", false),
        ("ignored_on_one_line", true),
        ("ignored_before", true),
        ("after_another_attribute", false),
        ("after_a_string", false),
        ("awaited", true),
        ("visible", false),
        ("second_on_the_line", false),
        ("conditional", false),
        ("plain", false),
        ("commented", true),
    ];
    assert_eq!(found(text), named(&want));
    // Attributes that are not on functions, and marks that open none,
    // hide nothing and invent nothing.
    let text = "\
@![allow(dead_code)]
macro_rules! cases { ($(@[$meta:meta])* $name:ident) => { $(@[$meta])* fn $name() {} }; }
fn index(v: &[u8]) -> u8 { v[0] } @[test] fn after_code() {}
@[derive(Debug)] struct S { @[allow(unused)] field: [u8; 2] }
@[test]
fn last() {}
";
    assert_eq!(
        found(text),
        named(&[("after_code", false), ("last", false)])
    );
}

#[test]
fn a_test_name_is_read_whole_whatever_letters_it_holds() {
    let text = "\
@[test]
fn größe_stimmt() {}
@[test]
fn größe_stimmt_nicht() {}
@[test]
fn 名前() {}
@[test]
fn plain_1() {}
";
    let want = ["größe_stimmt", "größe_stimmt_nicht", "名前", "plain_1"];
    let names: Vec<String> = found(text).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, want);
}

#[test]
fn a_fingerprint_with_words_joined_or_split_is_the_same_fingerprint() {
    let root = std::env::temp_dir().join(format!("isonomic-joined-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let catalog = root.join(crate::catalog::CATALOG);
    let tests = root.join("crates/x/tests");
    std::fs::create_dir_all(&catalog).unwrap();
    std::fs::create_dir_all(&tests).unwrap();
    let prints = [
        ("first", "read frame | stream ends at eof | io error"),
        ("joined", "readframe | stream ends at eof | io error"),
        ("split", "read frame | stream ends at e of | i o error"),
        ("moved", "read fra | me stream ends at eof | io error"),
        ("other", "read frames | stream ends at eof | io error"),
        ("order", "read frame | io error | stream ends at eof"),
    ];
    let mut source = String::new();
    for (test, print) in prints {
        let entry = format!(
            "id: x.a.{test}\nlayer: unit\nplatforms: [linux]\n\
             test: crates/x/tests/t.rs::{test}\ngiven: \"g\"\nwhen: \"w\"\nthen: \"t\"\n\
             fingerprint: \"{print}\"\ngeneration: 3\njob: \"j\"\n"
        );
        std::fs::write(catalog.join(format!("x.a.{test}.yaml")), entry).unwrap();
        source.push_str(&format!("@[test]\nfn {test}() {{}}\n"));
    }
    std::fs::write(tests.join("t.rs"), source.replace('@', "#")).unwrap();
    let problems = check(&root);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(problems.len(), 1, "{problems:#?}");
    let problem = &problems[0];
    for id in ["x.a.first", "x.a.joined", "x.a.split", "x.a.moved"] {
        assert!(problem.contains(id), "{problem}");
    }
    assert!(
        !problem.contains("x.a.other") && !problem.contains("x.a.order"),
        "{problem}"
    );
}
