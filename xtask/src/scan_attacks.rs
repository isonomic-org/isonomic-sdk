// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests the scan could miss and so let run with no catalog entry: under
//! a test attribute it did not know, after a literal that reads like the
//! start of a comment, in a module named like a build directory. And
//! text it could take for a test: source kept in a string.
//!
//! The samples are plain source in raw strings. The scan of this very
//! file must take none of them for tests of its own.

use crate::scan::{found_in, scan};

fn names(source: &str) -> Vec<String> {
    found_in(source).into_iter().map(|(name, _)| name).collect()
}

/// A function is a test under any attribute the compiler or a macro
/// crate takes for one, not only the two spellings written most.
#[test]
fn a_test_attribute_under_any_path_is_a_test() {
    let source = r##"
#[ui::test]
fn under_a_macro_crate(cx: &mut Context) {}

#[::core::prelude::v1::test]
fn under_the_full_path() {}

#[std::prelude::rust_2021::test]
fn under_the_std_path() {}

#[cfg_attr(all(), test)]
fn applied_by_a_condition() {}

#[cfg_attr(feature = "rt", tokio::test(flavor = "multi_thread"), allow(dead_code))]
async fn applied_with_arguments() {}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(unused), test)]
pub(crate) fn applied_last() {}

#[tokio::test(
    flavor = "multi_thread",
    worker_threads = 4
)]
#[ignore = "slow"]
async fn over_several_lines() {}

#[cfg(test)]
fn only_compiled_for_tests() {}

#[cfg_attr(test, derive(Debug))]
fn given_a_derive_under_test() {}

#[cfg_attr(test, allow(unused))]
fn test_is_the_condition() {}

#[test_case]
fn another_attribute() {}

#[testing::attested]
fn a_longer_name() {}

#[derive(test)]
fn inside_another_attribute() {}

#[doc = "#[test]"]
fn named_in_a_document() {}
"##;
    let found = found_in(source);
    let expected = [
        ("under_a_macro_crate", false),
        ("under_the_full_path", false),
        ("under_the_std_path", false),
        ("applied_by_a_condition", false),
        ("applied_with_arguments", false),
        ("applied_last", false),
        ("over_several_lines", true),
    ];
    let expected: Vec<(String, bool)> = (expected.iter())
        .map(|(name, ignored)| (name.to_string(), *ignored))
        .collect();
    assert_eq!(found, expected);
}

/// What a string or a character holds is text: it opens no comment that
/// would hide the tests after it, and source kept in it is not a test.
#[test]
fn what_a_literal_holds_is_neither_a_comment_nor_a_test() {
    let source = r####"
const OPENS: &str = "
/* opened in a string";
#[test]
fn after_a_comment_opened_in_a_string() {}

const SAMPLE: &str = "
#[test]
fn kept_in_a_string() {}
";
const RAW: &str = r#"
/* "quoted" and never closed
#[test]
fn kept_in_a_raw_string() {}
"#;
const DEEPER: &[u8] = br##"
"# not the end
#[tokio::test]
async fn kept_in_a_byte_string() {}
"##;
#[test]
fn after_raw_strings() {}

fn marks<'a>(text: &'a str) -> (char, char, u8, &'a str) {
    let (quote, tick, byte) = ('"', '\'', b'"');
    /* a comment with a " mark
    #[test]
    fn hidden_in_a_comment() {}
    */
    (quote, tick, byte, text) // and a " here
}
#[test]
fn after_character_literals() {}

fn escapes() -> &'static str {
    let r#type = "ends with a backslash \\";
    "an escaped \" mark, then
/* still the string"
}
#[test]
fn after_escapes() {}

const SLASHES: &str = "https://example.invalid/*";
#[test] // "
fn after_a_mark_in_a_line_comment() {}
"####;
    assert_eq!(
        names(source),
        [
            "after_a_comment_opened_in_a_string",
            "after_raw_strings",
            "after_character_literals",
            "after_escapes",
            "after_a_mark_in_a_line_comment",
        ]
    );
    // Cut anywhere, the sample is still read to its end without a panic.
    for (cut, _) in source.char_indices() {
        let _ = found_in(&source[..cut]);
    }
}

/// A module may be named `target`. Only a directory cargo built into is
/// left out.
#[test]
fn a_module_named_like_the_build_directory_is_scanned() {
    let root = std::env::temp_dir().join(format!("isonomic-scan-target-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let test = |name: &str| format!("#[test]\nfn {name}() {{}}\n");
    write("crates/x/src/target/mod.rs", &test("in_a_module"));
    write("crates/x/tests/target/deeper/case.rs", &test("in_a_folder"));
    write("crates/x/src/lib.rs", &test("beside"));
    write("crates/x/target/debug/build/out/made.rs", &test("built"));
    write(
        "crates/x/target/CACHEDIR.TAG",
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    );
    let found: Vec<(String, String)> = (scan(&root).into_iter())
        .map(|found| (found.file, found.name))
        .collect();
    let _ = std::fs::remove_dir_all(&root);
    let expected = [
        ("crates/x/src/lib.rs", "beside"),
        ("crates/x/src/target/mod.rs", "in_a_module"),
        ("crates/x/tests/target/deeper/case.rs", "in_a_folder"),
    ];
    let expected: Vec<(String, String)> = (expected.iter())
        .map(|(file, name)| (file.to_string(), name.to_string()))
        .collect();
    assert_eq!(found, expected);
}
