# Copyright 2026 Anud Inc.
# SPDX-License-Identifier: GPL-3.0-or-later
"""Fail when a blocked name appears in tracked files, commits or the pull request.

Run by the "file sizes and names" job of rust-ci-shared.yml, at the top of the
checked-out repository, as `python3 -I blocked-names.py`. Reads:

  BLOCKED_NAMES         lines "<length> <sha256>"; the digest is of the name
                        lower-cased, with "-" for "_" and one space for any run
                        of white space. Empty skips the check.
  BLOCKED_NAMES_EXEMPT  files or folders to skip, separated by new lines or spaces.
  PR_TITLE, PR_BODY, PR_BRANCH
                        the pull request's text, empty outside pull requests.

A name matches where a word starts, camel case included. A match is reported by
place and length only, never by the text that matched.
"""

import hashlib
import os
import re
import subprocess
import sys

# A name starts a word: after the start of the text or a character that is not
# a letter or a digit.
STARTS = re.compile(r"(?<![a-z0-9])[a-z0-9]")
CAMEL = re.compile(r"(?<=[a-z0-9])(?=[A-Z])")


def norm(text):
    return re.sub(r"\s+", " ", text.lower().replace("_", "-"))


def parse(spec):
    blocked = {}
    for line in spec.split("\n"):
        if line.strip():
            size, digest = line.split()
            blocked.setdefault(int(size), set()).add(digest.lower())
    return blocked


def found_in(text, blocked):
    """The length of the first blocked name in normalised text, or None."""
    sizes = sorted(blocked)
    for m in STARTS.finditer(text):
        at = m.start()
        for size in sizes:
            part = text[at:at + size]
            if len(part) == size and hashlib.sha256(part.encode()).hexdigest() in blocked[size]:
                return size
    return None


def found(text, blocked):
    # A name may also start inside a word written in camel case.
    hit = found_in(norm(text), blocked)
    if hit is None:
        split = CAMEL.sub(" ", text)
        if split != text:
            hit = found_in(norm(split), blocked)
    return hit


def exempted(path, exempt):
    return any(path == p or path.startswith(p.rstrip("/") + "/") for p in exempt)


def scan(blocked, exempt, pull_request):
    """Every match as (place, length); pull_request maps a label to its text."""
    hits = []
    listed = subprocess.run(["git", "ls-files", "-z"], capture_output=True, check=True).stdout
    for raw in listed.split(b"\0"):
        if not raw:
            continue
        path = raw.decode("utf-8", "replace")
        if exempted(path, exempt):
            continue
        try:
            with open(raw, "rb") as f:
                data = f.read()
        except (IsADirectoryError, FileNotFoundError):
            continue
        if b"\0" in data[:8000]:
            continue
        text = data.decode("utf-8", "replace")
        if found(text, blocked) is None:
            continue
        for number, line in enumerate(text.splitlines(), 1):
            size = found(line, blocked)
            if size is not None:
                hits.append((f"file={path},line={number}", size))

    log = subprocess.run(["git", "log", "--format=%x00%H%n%an <%ae>%n%s%n%b"],
                         capture_output=True, check=True).stdout.decode("utf-8", "replace")
    for entry in log.split("\0"):
        sha, _, rest = entry.partition("\n")
        if sha:
            size = found(rest, blocked)
            if size is not None:
                hits.append((f"commit {sha}", size))

    for label, text in pull_request.items():
        size = found(text or "", blocked)
        if size is not None:
            hits.append((label, size))
    return hits


def main():
    blocked = parse(os.environ.get("BLOCKED_NAMES", ""))
    if not blocked:
        print("::notice::the blocked-names input is empty; the check is skipped")
        return 0
    print(f"checking for {sum(map(len, blocked.values()))} blocked names")
    exempt = os.environ.get("BLOCKED_NAMES_EXEMPT", "").split()
    pull_request = {
        "pull request title": os.environ.get("PR_TITLE", ""),
        "pull request body": os.environ.get("PR_BODY", ""),
        "pull request branch": os.environ.get("PR_BRANCH", ""),
    }
    hits = scan(blocked, exempt, pull_request)
    for place, size in hits:
        if place.startswith("file="):
            print(f"::error {place}::a blocked name of length {size} appears here")
        else:
            print(f"::error::a blocked name of length {size} appears in the {place}")
    return 1 if hits else 0


if __name__ == "__main__":
    sys.exit(main())
