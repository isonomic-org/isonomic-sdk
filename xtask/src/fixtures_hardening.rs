// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Ways a change could take a fixture line away while the frozen-fixtures
//! gate prints nothing: moving the file, making git take it for binary,
//! a setting that changes what git prints. Each runs against a small
//! repository made under the temporary directory.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::fixtures::{removed_lines, removed_since, FIXTURES};

/// A git repository under the temporary directory. Removed when dropped.
struct Repo(PathBuf);

impl Repo {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("isonomic-fixtures-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let repo = Self(root);
        repo.git(&["init", "--quiet"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let identity = [
            "-c",
            "user.name=Fixture Test",
            "-c",
            "user.email=fixtures@isonomic.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.autocrlf=false",
        ];
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.0)
            .args(identity)
            .args(args)
            .output()
            .expect("git runs");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {stderr}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Write `text` to `path`; a path without a folder is a fixture file.
    fn write(&self, path: &str, text: &str) {
        let path = match path.contains('/') || path.starts_with('.') {
            true => self.0.join(path),
            false => self.0.join(FIXTURES).join("v0").join(path),
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn commit(&self) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "--message", "step"]);
    }

    /// What the gate reports for the newest commit.
    fn removed(&self) -> Vec<String> {
        removed_since(&self.0, "HEAD~1", "HEAD").expect("the gate reads the change")
    }

    /// A repository whose first commit holds two fixture files.
    fn with_fixtures(name: &str) -> Self {
        let repo = Self::new(name);
        repo.write("sql.jsonl", SQL);
        repo.write("blobs.jsonl", BLOBS);
        repo.commit();
        repo
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SQL: &str =
    "{\"method\":\"sql.query\"}\n{\"method\":\"sql.execute\"}\n{\"method\":\"sql.batch\"}\n";
const BLOBS: &str = "{\"method\":\"blobs.put\"}\n{\"method\":\"blobs.get\"}\n";
const EXECUTE: &str = "-{\"method\":\"sql.execute\"}";

fn fixture(repo: &Repo, name: &str) -> PathBuf {
    repo.0.join(FIXTURES).join("v0").join(name)
}

#[test]
fn a_fixture_file_moved_or_renamed_still_counts_its_lines() {
    // Moved to another version's folder: version 0 lost every line.
    let moved = Repo::with_fixtures("moved");
    let v1 = moved.0.join(FIXTURES).join("v1");
    std::fs::create_dir_all(&v1).unwrap();
    std::fs::rename(fixture(&moved, "sql.jsonl"), v1.join("sql.jsonl")).unwrap();
    moved.commit();
    assert_eq!(moved.removed().len(), 3, "{:?}", moved.removed());

    // Renamed in place, and renamed with one line edited on the way.
    let renamed = Repo::with_fixtures("renamed");
    let to = fixture(&renamed, "queries.jsonl");
    std::fs::rename(fixture(&renamed, "sql.jsonl"), &to).unwrap();
    renamed.commit();
    assert_eq!(renamed.removed().len(), 3);
    std::fs::rename(&to, fixture(&renamed, "sql.jsonl")).unwrap();
    renamed.write("sql.jsonl", &SQL.replace("execute", "run"));
    renamed.commit();
    assert!(renamed.removed().contains(&EXECUTE.to_string()));

    // Two files that trade places lose all five lines.
    let traded = Repo::with_fixtures("traded");
    traded.write("sql.jsonl", BLOBS);
    traded.write("blobs.jsonl", SQL);
    traded.commit();
    assert_eq!(traded.removed().len(), 5, "{:?}", traded.removed());

    // A copy takes nothing away, and neither does a new file.
    let copied = Repo::with_fixtures("copied");
    copied.write("crates/proto/fixtures/v1/sql.jsonl", SQL);
    copied.write("events.jsonl", "{\"method\":\"events.publish\"}\n");
    copied.commit();
    assert_eq!(copied.removed(), Vec::<String>::new());
}

#[test]
fn a_change_git_takes_for_binary_is_still_read() {
    let edited = SQL.replace("execute", "run");

    // A NUL byte makes git call the file binary and print no line.
    let nul = Repo::with_fixtures("nul");
    nul.write("sql.jsonl", &SQL.replace("execute", "exe\0cute"));
    nul.commit();
    assert_eq!(nul.removed(), [EXECUTE]);

    // The change itself brings the attributes that say so.
    for (case, attributes) in [
        ("binary", "*.jsonl binary\n"),
        ("nodiff", "*.jsonl -diff\n"),
        ("notext", "* -text -diff\n"),
    ] {
        let repo = Repo::with_fixtures(case);
        repo.write(".gitattributes", attributes);
        repo.write("sql.jsonl", &edited);
        repo.commit();
        assert_eq!(repo.removed(), [EXECUTE], "{case}");

        // And in the fixtures' own folder.
        let inside = Repo::with_fixtures(&format!("{case}-inside"));
        inside.write("crates/proto/fixtures/.gitattributes", attributes);
        inside.write("sql.jsonl", &edited);
        inside.commit();
        assert_eq!(inside.removed(), [EXECUTE], "{case} inside");
    }

    // A diff driver that turns every file into the same text.
    let driver = Repo::with_fixtures("driver");
    driver.git(&["config", "diff.same.textconv", "git hash-object --stdin <"]);
    driver.git(&["config", "diff.same.binary", "true"]);
    driver.write(".gitattributes", "*.jsonl diff=same\n");
    driver.write("sql.jsonl", &edited);
    driver.commit();
    assert_eq!(driver.removed(), [EXECUTE]);
}

#[test]
fn no_git_setting_hides_a_changed_line() {
    let settings: &[&[(&str, &str)]] = &[
        &[("color.diff", "always")],
        &[("color.ui", "always")],
        &[("diff.noprefix", "true")],
        &[("diff.mnemonicPrefix", "true")],
        &[("diff.renames", "copies")],
        &[("diff.algorithm", "patience")],
        &[("diff.algorithm", "histogram")],
        &[("diff.context", "7"), ("diff.interHunkContext", "9")],
        &[("diff.external", "git --version")],
        &[("diff.wsErrorHighlight", "all"), ("color.diff", "always")],
        &[("diff.colorMoved", "zebra"), ("color.ui", "always")],
        &[("diff.suppressBlankEmpty", "true")],
        &[("core.quotePath", "false"), ("diff.statGraphWidth", "1")],
    ];
    for (n, setting) in settings.iter().enumerate() {
        let repo = Repo::with_fixtures(&format!("setting-{n}"));
        for (key, value) in *setting {
            repo.git(&["config", key, value]);
        }
        // Lines only added: nothing is taken away.
        repo.write(
            "sql.jsonl",
            &format!("{{\"first\":1}}\n{SQL}{{\"last\":1}}\n"),
        );
        repo.commit();
        assert_eq!(repo.removed(), Vec::<String>::new(), "{setting:?}");
        // One line edited, one file gone.
        repo.write("sql.jsonl", &SQL.replace("execute", "run"));
        std::fs::remove_file(fixture(&repo, "blobs.jsonl")).unwrap();
        repo.commit();
        let removed = repo.removed();
        for line in [EXECUTE, "-{\"first\":1}", "-{\"method\":\"blobs.get\"}"] {
            assert!(
                removed.contains(&line.to_string()),
                "{setting:?}: {removed:?}"
            );
        }
        assert_eq!(removed.len(), 5, "{setting:?}: {removed:?}");
    }
}

#[test]
fn a_removed_line_that_starts_with_dashes_is_counted() {
    // As git prints them: the dash of the removal, then the line's own.
    let diff = "\
diff --git a/x.jsonl b/x.jsonl
index 1..2 100644
--- a/x.jsonl
+++ b/x.jsonl
@@ -1,3 +0,0 @@
--- a/x.jsonl
---
-+++ b/x.jsonl
diff --git a/y.jsonl b/y.jsonl
deleted file mode 100644
--- a/y.jsonl
+++ /dev/null
@@ -1 +0,0 @@
--- gone
";
    let expected = ["--- a/x.jsonl", "---", "-+++ b/x.jsonl", "--- gone"];
    assert_eq!(removed_lines(diff), expected);

    // And through git itself.
    let repo = Repo::new("dashes");
    repo.write("notes.jsonl", "-- a/x\n--\n+++ b/x\n@@ -1 +1 @@\nkept\n");
    repo.commit();
    repo.write("notes.jsonl", "kept\n");
    repo.commit();
    let expected = ["--- a/x", "---", "-+++ b/x", "-@@ -1 +1 @@"];
    assert_eq!(repo.removed(), expected);
}

/// A small generator: the same sequence on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }

    /// A fixture file's lines, from so few that many repeat; or no file.
    fn file(&mut self) -> Option<Vec<&'static str>> {
        const LINES: [&str; 5] = ["{\"a\":1}", "{\"b\":2}", "{\"a\":1} ", "{}", "-{\"a\":1}"];
        if self.below(7) == 0 {
            return None;
        }
        let len = self.below(9);
        Some((0..len).map(|_| LINES[self.below(LINES.len())]).collect())
    }
}

/// How many of `old`'s lines `new` cannot keep in order: the length of
/// `old` less the longest common subsequence.
fn lost(old: &[&str], new: &[&str]) -> usize {
    let mut longest = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    for (i, a) in old.iter().enumerate() {
        for (j, b) in new.iter().enumerate() {
            longest[i + 1][j + 1] = match a == b {
                true => longest[i][j] + 1,
                false => longest[i][j + 1].max(longest[i + 1][j]),
            };
        }
    }
    old.len() - longest[old.len()][new.len()]
}

fn write_files(repo: &Repo, files: &[Option<Vec<&str>>]) {
    for (n, file) in files.iter().enumerate() {
        let name = format!("f{n}.jsonl");
        match file {
            Some(lines) => {
                let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
                repo.write(&name, &text);
            }
            None => {
                let _ = std::fs::remove_file(fixture(repo, &name));
            }
        }
    }
}

#[test]
fn the_gate_reports_exactly_the_lines_a_change_loses() {
    let repo = Repo::new("law");
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut old: Vec<Option<Vec<&str>>> = (0..3).map(|_| random.file()).collect();
    write_files(&repo, &old);
    repo.commit();
    for case in 0..90 {
        let new: Vec<Option<Vec<&str>>> = (0..3).map(|_| random.file()).collect();
        write_files(&repo, &new);
        repo.commit();
        let expected: usize = old
            .iter()
            .zip(&new)
            .map(|(old, new)| {
                let none = Vec::new();
                lost(old.as_ref().unwrap_or(&none), new.as_ref().unwrap_or(&none))
            })
            .sum();
        let removed = repo.removed();
        assert_eq!(
            removed.len(),
            expected,
            "case {case}: {old:?} to {new:?}: {removed:?}"
        );
        old = new;
    }
}

/// The repository this crate lives in.
fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

#[test]
fn files_compared_by_bytes_are_checked_out_with_line_feeds_everywhere() {
    // A checkout that turns line ends into CR LF would change the bytes
    // of the word list (held to a digest) and of every fixture line.
    let paths = [
        "crates/proto/fixtures/v0/sql.jsonl",
        "crates/words/src/english.txt",
        "tests/catalog/README.md",
        "crates/proto/src/lib.rs",
        "Cargo.toml",
    ];
    let output = Command::new("git")
        .arg("-C")
        .arg(repository())
        .args(["check-attr", "eol", "--"])
        .args(paths)
        .output()
        .expect("git runs");
    assert!(output.status.success());
    let answer = String::from_utf8_lossy(&output.stdout);
    for path in paths {
        assert!(repository().join(path).exists(), "{path}");
        let pinned = format!("{path}: eol: lf");
        assert!(
            answer.lines().any(|line| line == pinned),
            "{path}: {answer}"
        );
    }
    // And none holds a carriage return now.
    for path in paths {
        let bytes = std::fs::read(repository().join(path)).unwrap();
        assert!(!bytes.contains(&b'\r'), "{path} holds a carriage return");
    }
}
