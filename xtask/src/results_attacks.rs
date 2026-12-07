// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Results read for the wrong test, or not read at all: two tests of one
//! name in one binary, a test in a module shared between test binaries,
//! and output cargo was told to colour.

use crate::catalog::Entry;
use crate::results::{judge, owner, parse, Line};

fn entry(id: &str, test: &str) -> Entry {
    let text = format!(
        "id: {id}\nlayer: unit\nplatforms: [linux]\ntest: {test}\ngiven: g\nwhen: w\n\
         then: t\nfingerprint: \"{id}\"\ngeneration: 8\njob: j\n"
    );
    serde_yaml::from_str(&text).unwrap()
}

/// The id of the entry a result line is read for.
fn read_for(entries: &[Entry], binary: &str, path: &str) -> Option<String> {
    let line = Line {
        binary: binary.to_string(),
        path: path.to_string(),
        outcome: "ok".to_string(),
    };
    let own: Vec<&Entry> = entries.iter().collect();
    owner(&line, "crates/x", &own).map(|entry| entry.id.clone())
}

/// One package holds a function named `frozen` in eight places. Each
/// result line is read for the entry of the file the test is in, however
/// the files are named: a failure in one is never recorded as another's,
/// and none is left without a result.
#[test]
fn tests_of_one_name_in_one_package_each_get_their_own_result() {
    let files = [
        ("x.a.top", "src/a.rs"),
        ("x.a.nested", "src/b/a.rs"),
        ("x.a.folder", "src/c/mod.rs"),
        ("x.a.deep", "src/c/a.rs"),
        ("x.a.lib", "src/lib.rs"),
        ("x.a.main", "src/main.rs"),
        ("x.a.edges", "tests/edges.rs"),
        ("x.a.other", "tests/other.rs"),
        ("x.a.shared", "tests/common/mod.rs"),
        ("x.a.suite", "tests/suite/main.rs"),
        ("x.a.suite_part", "tests/suite/part.rs"),
    ];
    let entries: Vec<Entry> = files
        .iter()
        .map(|(id, file)| entry(id, &format!("crates/x/{file}::frozen")))
        .collect();
    let lines = [
        ("src/lib.rs", "a::tests::frozen", "x.a.top"),
        ("src/lib.rs", "a::frozen", "x.a.top"),
        ("src/lib.rs", "b::a::tests::frozen", "x.a.nested"),
        ("src/lib.rs", "c::tests::frozen", "x.a.folder"),
        ("src/lib.rs", "c::a::tests::frozen", "x.a.deep"),
        ("src/lib.rs", "tests::frozen", "x.a.lib"),
        ("src/lib.rs", "frozen", "x.a.lib"),
        ("src/main.rs", "tests::frozen", "x.a.main"),
        ("src/main.rs", "a::tests::frozen", "x.a.top"),
        ("tests/edges.rs", "frozen", "x.a.edges"),
        ("tests/other.rs", "frozen", "x.a.other"),
        // An inline module of a test binary named like another binary.
        ("tests/edges.rs", "other::frozen", "x.a.edges"),
        ("tests/edges.rs", "common::frozen", "x.a.shared"),
        ("tests/other.rs", "common::frozen", "x.a.shared"),
        ("tests/suite/main.rs", "frozen", "x.a.suite"),
        ("tests/suite/main.rs", "part::frozen", "x.a.suite_part"),
    ];
    for (binary, path, id) in lines {
        let read = read_for(&entries, binary, path);
        assert_eq!(read.as_deref(), Some(id), "{binary} {path}");
    }

    // A test with no entry of its own is nobody's: its result is not
    // lent to an entry for the same name elsewhere.
    let few = [
        entry("x.b.edges", "crates/x/tests/edges.rs::lonely"),
        entry("x.b.unit", "crates/x/src/a.rs::lonely"),
        entry("y.b.unit", "crates/y/src/lib.rs::lonely"),
    ];
    assert_eq!(read_for(&few, "tests/other.rs", "lonely"), None);
    assert_eq!(read_for(&few, "tests/other.rs", "edges::lonely"), None);
    assert_eq!(
        read_for(&few, "tests/edges.rs", "lonely").as_deref(),
        Some("x.b.edges")
    );
    // A module kept where its name does not say is still found when it
    // holds the only function of that name under `src/`.
    assert_eq!(
        read_for(&few, "src/lib.rs", "moved::tests::lonely").as_deref(),
        Some("x.b.unit")
    );
}

/// Cargo told to always colour, and a terminal's line ends: the same
/// lines are read as from plain output, under the same binaries.
#[test]
fn coloured_output_reads_as_plain_output() {
    let plain = "\
   Compiling x v0.0.1
     Running unittests src/lib.rs (target/debug/deps/x-1)

running 2 tests
test locate::tests::frozen ... ok
test tests::slow ... FAILED

failures:

---- tests::slow stdout ----
test tests::slow ... ok

failures:
    tests::slow

test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
     Running tests/edges.rs (target/debug/deps/edges-2)
test known ... ignored, known bug
test boom - should panic ... ok
   Doc-tests x
test src/lib.rs - (line 10) ... ok
";
    let green = "\u{1b}[1m\u{1b}[32m";
    let red = "\u{1b}[31m";
    let reset = "\u{1b}[0m";
    let coloured = plain
        .replace("     Running", &format!("{green}     Running{reset}"))
        .replace("   Compiling", &format!("{green}   Compiling{reset}"))
        .replace("   Doc-tests", &format!("{green}   Doc-tests{reset}"))
        .replace("... ok", &format!("... {green}ok{reset}"))
        .replace("... FAILED", &format!("... {red}FAILED{reset}"))
        .replace("... ignored", &format!("... \u{1b}[33mignored{reset}"))
        .replace("result: FAILED", &format!("result: {red}FAILED{reset}"));
    assert_ne!(coloured, plain);
    let expected = parse(plain);
    assert_eq!(expected.len(), 4, "{expected:?}");
    assert_eq!(expected[1].outcome, "FAILED");
    assert_eq!(parse(&coloured), expected);
    assert_eq!(parse(&coloured.replace('\n', "\r\n")), expected);
    assert_eq!(parse(&plain.replace('\n', "\r\n")), expected);
}

/// Every outcome a test can have, for an entry that is plain, a known
/// failure, retired, or for another platform: what the run reports and
/// whether it may end clean. A known failure that passes is a bug fixed
/// with its entry left behind, and nothing else would ever say so.
#[test]
fn a_known_failure_that_passes_does_not_leave_the_run_clean() {
    let plain = entry("x.a.plain", "crates/x/src/a.rs::t");
    let mut known = plain.clone();
    known.known_failure = Some("tests/catalog/test-failures.md#xaplain".into());
    let mut retired = plain.clone();
    retired.retired = Some("removed".into());
    let mut elsewhere = plain.clone();
    elsewhere.platforms = vec!["windows".into()];
    let mut known_elsewhere = known.clone();
    known_elsewhere.platforms = vec!["windows".into()];
    let cases = [
        (&plain, Some("ok"), ("pass", true)),
        (&plain, Some("FAILED"), ("fail", false)),
        (&plain, Some("ignored"), ("not_run", false)),
        (&plain, None, ("not_run", false)),
        (&known, Some("ok"), ("pass", false)),
        (&known, Some("FAILED"), ("fail", true)),
        (&known, Some("ignored"), ("not_run", false)),
        (&known, None, ("not_run", false)),
        (&retired, Some("ok"), ("retired", true)),
        (&retired, Some("FAILED"), ("retired", true)),
        (&retired, None, ("retired", true)),
        (&elsewhere, None, ("skipped_platform", true)),
        (&elsewhere, Some("ok"), ("pass", true)),
        (&elsewhere, Some("FAILED"), ("fail", false)),
        (&known_elsewhere, None, ("skipped_platform", true)),
        (&known_elsewhere, Some("ok"), ("pass", false)),
    ];
    for (entry, outcome, want) in cases {
        assert_eq!(
            judge(entry, outcome, "linux"),
            want,
            "{} {outcome:?}",
            entry.id
        );
    }
}
