// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Ways a test could stop running while the catalog still counts it:
//! commented out, ignored without a word, or retired without a reason.

use std::path::PathBuf;

use crate::catalog::{check, CATALOG};
use crate::scan::found_in;

/// A repository with a catalog and one test file, under the system's
/// temporary directory. Removed when dropped.
struct Tree(PathBuf);

impl Tree {
    /// `source` is written with `@` for `#`, so the scan of this very
    /// file does not take the samples for tests of its own.
    fn new(name: &str, entries: &[String], source: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("isonomic-hardening-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(CATALOG)).unwrap();
        std::fs::create_dir_all(root.join("crates/x/tests")).unwrap();
        for text in entries {
            let id = text.lines().next().unwrap().trim_start_matches("id: ");
            std::fs::write(root.join(CATALOG).join(format!("{id}.yaml")), text).unwrap();
        }
        let source = source.replace('@', "#");
        std::fs::write(root.join("crates/x/tests/t.rs"), source).unwrap();
        Self(root)
    }

    fn problems(&self) -> Vec<String> {
        check(&self.0)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn entry(test: &str, extra: &str) -> String {
    let words = test.replace('_', " ");
    format!(
        "id: x.a.{test}\nlayer: unit\nplatforms: [linux]\ntest: crates/x/tests/t.rs::{test}\n\
         given: \"g\"\nwhen: \"w\"\nthen: \"t\"\nfingerprint: \"subject | {words} | expectation\"\n\
         generation: 3\njob: \"j\"\n{extra}"
    )
}

#[test]
fn a_test_inside_a_block_comment_is_not_a_test() {
    let source = "\
@[test]
fn runs() {}

/* switched off for now
@[test]
fn commented_out() {}
*/

/* one line */
@[test]
fn after_a_one_line_comment() {}

    /*
    @[tokio::test]
    async fn indented_and_commented_out() {}
    */
let pattern = \"crates/*/tests\";
@[test]
fn after_a_glob_in_a_string() {}
"
    .replace('@', "#");
    let names: Vec<String> = found_in(&source).into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        [
            "runs",
            "after_a_one_line_comment",
            "after_a_glob_in_a_string"
        ]
    );
    // An entry for the commented-out test covers nothing, and says so.
    let tree = Tree::new(
        "commented",
        &[entry("runs", ""), entry("commented_out", "")],
        "@[test]\nfn runs() {}\n/*\n@[test]\nfn commented_out() {}\n*/\n",
    );
    assert_eq!(
        tree.problems(),
        ["x.a.commented_out: no test crates/x/tests/t.rs::commented_out exists"]
    );
}

#[test]
fn a_test_ignored_without_a_reason_in_its_entry_is_reported() {
    let source = "\
@[test]
@[ignore]
fn after() {}

@[ignore = \"slow\"]
@[tokio::test]
async fn before() {}

@[test]
@[ignore = \"known bug\"] // why
fn known() {}

@[ignore]
fn helper() {}
@[test]
fn runs() {}

@[test]
@[cfg_attr(windows, ignore)]
fn ignored_elsewhere() {}
";
    let found = found_in(&source.replace('@', "#"));
    let ignored: Vec<&str> = found
        .iter()
        .filter(|(_, ignored)| *ignored)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(ignored, ["after", "before", "known"]);
    assert_eq!(found.len(), 5);

    let known = "known_failure: \"tests/catalog/test-failures.md#x\"\n";
    let entries = [
        entry("after", ""),
        entry("before", ""),
        entry("known", known),
        // Says it is a known failure, yet the test runs.
        entry("runs", known),
        entry("ignored_elsewhere", ""),
    ];
    let problems = Tree::new("ignored", &entries, source).problems();
    let expected = [
        "x.a.after: crates/x/tests/t.rs::after is ignored; its entry needs known_failure or retired",
        "x.a.before: crates/x/tests/t.rs::before is ignored; its entry needs known_failure or retired",
        "x.a.runs: known_failure or retired is set, but crates/x/tests/t.rs::runs is not ignored",
    ];
    assert_eq!(problems, expected);
}

#[test]
fn a_retired_entry_keeps_its_id_and_fingerprint_and_needs_a_reason() {
    let retired = "retired: \"the interface it tested was removed\"\n";
    let source = "@[test]\nfn runs() {}\n\n@[test]\n@[ignore = \"retired\"]\nfn kept() {}\n";
    // Retired with its test gone, and with its test kept but ignored.
    let sound = [
        entry("runs", ""),
        entry("gone", retired),
        entry("kept", retired),
    ];
    assert_eq!(
        Tree::new("retired", &sound, source).problems(),
        Vec::<String>::new()
    );

    // The fingerprint of a retired test is still taken.
    let reused = entry("runs", "").replace("subject | runs |", "subject | gone |");
    let problems = Tree::new("reused", &[reused, entry("gone", retired)], source).problems();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("is shared by x.a.gone, x.a.runs")),
        "{problems:?}"
    );

    // No reason, or a test that still runs, is not a retirement.
    let blank = [
        entry("runs", ""),
        entry("gone", "retired: \" \"\n"),
        entry("kept", retired),
    ];
    let problems = Tree::new("blank", &blank, source).problems();
    assert_eq!(problems, ["x.a.gone: retired needs its reason"]);
    let running = [entry("runs", retired), entry("kept", retired)];
    let problems = Tree::new("running", &running, source).problems();
    assert_eq!(
        problems,
        ["x.a.runs: known_failure or retired is set, but crates/x/tests/t.rs::runs is not ignored"]
    );
}

#[test]
fn a_test_after_a_comment_that_ends_on_its_line_is_still_a_test() {
    let source = "\
/* why */ @[test]
fn after_a_comment() {}

/* one */ /* two */ @[tokio::test]
async fn after_two() {}

/* opens
   and closes */ @[test]
fn after_a_closing_line() {}

/*/ not closed by its own slash
@[test]
fn hidden() {}
*/
/* off */ // @[test]
fn not_a_test() {}

/**/ @[test]
@[ignore = \"known failure\"]
fn after_an_empty_comment() {}
";
    let found = found_in(&source.replace('@', "#"));
    let expected = [
        ("after_a_comment", false),
        ("after_two", false),
        ("after_a_closing_line", false),
        ("after_an_empty_comment", true),
    ];
    let expected: Vec<(String, bool)> = expected
        .iter()
        .map(|(name, ignored)| (name.to_string(), *ignored))
        .collect();
    assert_eq!(found, expected);

    // So the check asks for an entry for each: none runs uncounted.
    let problems = Tree::new("same-line", &[entry("after_two", "")], source).problems();
    for name in [
        "after_a_comment",
        "after_a_closing_line",
        "after_an_empty_comment",
    ] {
        let asked = problems
            .iter()
            .any(|p| p.contains(&format!("t.rs::{name}")));
        assert!(asked, "{name} needs no entry: {problems:?}");
    }
    assert!(
        !problems.iter().any(|p| p.contains("hidden")),
        "{problems:?}"
    );
}
