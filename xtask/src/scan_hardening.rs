// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests the scan could miss, and so let run with no catalog entry: one
//! whose attribute has a block comment after it, one that is not plainly
//! `pub`. And tests it could count that never run: inside a block comment
//! that holds another.

use crate::scan::found_in;

/// Samples are written with `@` for `#`, so the scan of this very file
/// does not take them for tests of its own.
fn found(source: &str) -> Vec<(String, bool)> {
    found_in(&source.replace('@', "#"))
}

fn named(expected: &[(&str, bool)]) -> Vec<(String, bool)> {
    let owned = |(name, ignored): &(&str, bool)| (name.to_string(), *ignored);
    expected.iter().map(owned).collect()
}

#[test]
fn a_test_behind_a_trailing_block_comment_or_a_narrow_visibility_is_still_a_test() {
    let source = "\
@[test] /* why */
fn after_a_block_comment() {}

@[tokio::test(flavor = \"multi_thread\")] /* one */ /* two */
async fn after_two() {}

@[test]
pub(crate) fn for_the_crate() {}

@[tokio::test]
pub(super) async fn for_the_parent() {}

@[test]
pub(in crate::tests) fn for_a_path() {}

@[test]
@[ignore = \"see https://example.invalid/1\"] /* later */
fn ignored_with_a_comment() {}

@[ignore] /* for now */
@[test]
pub(crate) fn ignored_above() {}

@[test]
publish!(not_a_function);
fn public_but_not_a_test() {}
";
    let expected = [
        ("after_a_block_comment", false),
        ("after_two", false),
        ("for_the_crate", false),
        ("for_the_parent", false),
        ("for_a_path", false),
        ("ignored_with_a_comment", true),
        ("ignored_above", true),
    ];
    assert_eq!(found(source), named(&expected));
}

#[test]
fn a_test_inside_nested_block_comments_is_not_a_test() {
    let source = "\
/* switched off
/* an older note */
@[test]
fn hidden_after_an_inner_comment() {}
*/
@[test]
fn runs() {}

/* a /* b */ c */ @[test]
fn after_a_nested_comment() {}

/* one /* two /* three */
@[test]
fn hidden_at_depth_two() {}
*/ still inside */ @[test]
fn after_three_levels() {}

/* x */* y */
@[test]
fn after_a_star() {}
";
    let expected = [
        ("runs", false),
        ("after_a_nested_comment", false),
        ("after_three_levels", false),
        ("after_a_star", false),
    ];
    assert_eq!(found(source), named(&expected));
}
