# Copyright 2026 Anud Inc.
# SPDX-License-Identifier: GPL-3.0-or-later
"""Tests for blocked-names.py: python3 -I .github/scripts/blocked-names-test.py"""

import hashlib
import os
import pathlib
import subprocess
import sys
import tempfile

SCRIPT = pathlib.Path(__file__).resolve().with_name("blocked-names.py")
# A made-up name, hashed here, never stored as a digest.
NAME = "examplecorp"
SPEC = f"{len(NAME)} {hashlib.sha256(NAME.encode()).hexdigest()}\n"
failures = []


def git(repo, *args):
    subprocess.run(["git", "-C", repo, *args], check=True, capture_output=True,
                   env={**os.environ, "GIT_AUTHOR_NAME": "A", "GIT_AUTHOR_EMAIL": "a@a",
                        "GIT_COMMITTER_NAME": "A", "GIT_COMMITTER_EMAIL": "a@a"})


def repo_with(files, message="add files"):
    repo = tempfile.mkdtemp()
    git(repo, "init", "-q")
    for path, text in files.items():
        p = pathlib.Path(repo, path)
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(text if isinstance(text, bytes) else text.encode())
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--allow-empty", "-m", message)
    return repo


def run(repo, spec=SPEC, **env):
    full = {"PATH": os.environ["PATH"], "BLOCKED_NAMES": spec, **env}
    r = subprocess.run([sys.executable, "-I", str(SCRIPT)], cwd=repo, env=full,
                       capture_output=True, text=True)
    return r.returncode, r.stdout + r.stderr


def expect(label, result, code, needle):
    got, out = result
    if got != code or needle not in out or NAME in out.lower():
        failures.append(f"{label}: exit {got}, output:\n{out}")


clean = {"a.md": "nothing to see\n"}
expect("file", run(repo_with({"src/a.rs": "ok\n// Examplecorp here\n"})), 1,
       "file=src/a.rs,line=2::a blocked name of length 11")
expect("camel case", run(repo_with({"a.rs": "let fooExamplecorpBar = 1;\n"})), 1, "line=1")
expect("snake case", run(repo_with({"a.rs": "let foo_examplecorp = 1;\n"})), 1, "line=1")
expect("white space", run(repo_with({"a.md": "example\t  corp\n"}),
                          spec=f"12 {hashlib.sha256(b'example corp').hexdigest()}"), 1, "length 12")
expect("mid word", run(repo_with({"a.rs": "let fooexamplecorp = 1;\n"})), 0, "checking for 1")
expect("binary skipped", run(repo_with({"a.bin": b"\0examplecorp"})), 0, "checking for 1")
expect("exempt file", run(repo_with({"NOTICES.md": "examplecorp\n", "d/x.md": "examplecorp\n"}),
                          BLOCKED_NAMES_EXEMPT="NOTICES.md\nd/"), 0, "checking for 1")
expect("exempt spaces", run(repo_with({"NOTICES.md": "examplecorp\n", "d/x.md": "examplecorp\n"}),
                            BLOCKED_NAMES_EXEMPT="NOTICES.md d"), 0, "checking for 1")
expect("exempt is exact", run(repo_with({"dd/x.md": "examplecorp\n"}),
                              BLOCKED_NAMES_EXEMPT="d"), 1, "file=dd/x.md")
expect("commit", run(repo_with(clean, "Fix the ExampleCorp thing")), 1,
       "length 11 appears in the commit ")
expect("pr title", run(repo_with(clean), PR_TITLE="Add examplecorp support"), 1,
       "appears in the pull request title")
expect("pr body", run(repo_with(clean), PR_BODY="see\n\nexamplecorp"), 1, "pull request body")
expect("pr branch", run(repo_with(clean), PR_BRANCH="feat/examplecorp"), 1, "pull request branch")
expect("clean", run(repo_with(clean), PR_TITLE="Add support"), 0, "checking for 1")
expect("empty", run(repo_with({"a.md": "examplecorp\n"}), spec=""), 0,
       "::notice::the blocked-names input is empty")

if failures:
    print("\n".join(failures))
    sys.exit(1)
print("blocked-names: all tests passed")
