<!--
Copyright 2026 Anud Inc.
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Shared Rust CI

Every Isonomic Rust repository runs the same checks: fmt, clippy and test, the dependency licence check, and the file size and name check. They live in one reusable workflow, [`.github/workflows/rust-ci-shared.yml`](../.github/workflows/rust-ci-shared.yml) in this repository. Each repository keeps only a short `ci.yml` that calls it at a fixed commit and says where it differs from the defaults.

## Check names

The caller's job must be named `rust` and must call the shared workflow itself. The required status checks are then:

- `rust / fmt, clippy, test (ubuntu-latest)`
- `rust / file sizes and names`
- `rust / dependency licences` (unless `licences: false`)

The licence check refuses any dependency whose licence is not on the allow-list in the shared workflow. It looks only at the platforms Isonomic builds for (Linux, macOS and Windows, on x86_64 and aarch64), so a crate that comes in only for another target, such as WebAssembly in a browser, does not count.

A workflow in between (a `ci.yml` that calls a local file that calls the shared one) adds its own job name to every check, as `rust / <job> / file sizes and names`, and the required checks no longer match. macOS runs only on manual and scheduled runs, as `rust / fmt, clippy, test (macos-latest)`; a caller that wants them adds `workflow_dispatch:` (and a `schedule:` if wanted) to its `on:`.

## Caller template

```yaml
name: ci

on:
  pull_request:
  push:
    branches: [main]

concurrency:
  group: ci-${{ github.ref }}
  cancel-in-progress: ${{ github.event_name == 'pull_request' }}

permissions:
  contents: read

jobs:
  rust:
    # A full commit of isonomic-sdk main. Move it by hand after reading what
    # changed in the shared workflow.
    uses: isonomic-org/isonomic-sdk/.github/workflows/rust-ci-shared.yml@<40-character commit>
    # Pass only the keys this repository has; every one is optional. The
    # sibling repositories are public, so the job's token reads them when no
    # key is passed. Delete the lines for keys you do not keep.
    secrets:
      SDK_DEPLOY_KEY: ${{ secrets.SDK_DEPLOY_KEY }}
      UI_DEPLOY_KEY: ${{ secrets.UI_DEPLOY_KEY }}
      HARNESS_DEPLOY_KEY: ${{ secrets.HARNESS_DEPLOY_KEY }}
      INFERENCE_DEPLOY_KEY: ${{ secrets.INFERENCE_DEPLOY_KEY }}
      CHAT_DEPLOY_KEY: ${{ secrets.CHAT_DEPLOY_KEY }}
      ID_DEPLOY_KEY: ${{ secrets.ID_DEPLOY_KEY }} # for the account checkout
    # Only where this repository differs from the defaults.
    with:
      toolchain: "1.98"           # default: stable
      # os: '["ubuntu-latest"]'   # default: Linux; Linux and macOS on manual and scheduled runs
      # features: --all-features  # default; passed to clippy and test
      # linux-gui-libs: true      # system libraries the UI framework needs
      # apt-packages: "protobuf-compiler"
      # sdk: true                 # ../isonomic-sdk at SDK_REF
      # ui: true                  # isonomic-ui-kit in ../isonomic-ui at UI_REF, or the SDK's
      # harness: true             # cargo fetches isonomic-harness over SSH (needs HARNESS_DEPLOY_KEY)
      # inference: true           # ../isonomic-inference at INFERENCE_REF
      # chat: true                # ../isonomic-chat at CHAT_REF
      # account: true             # isonomic-account in ../isonomic-id at ID_REF
      # xtask: frozen-fixtures    # cargo xtask commands run on Linux after the tests
      # artifacts: target/reports # uploaded after the xtask commands
      # max-file-bytes: 20480     # default
      # size-exempt: "contracts/deployments/abi/*.json"  # globs the size limit skips
      # name-scan: true           # default
      # blocked-names: |          # default: empty, no check; one "<length> <sha256>" per line
      #   11 <64 hex digits>
      # blocked-names-exempt: |   # files or folders the blocked-name check skips
      #   THIRD_PARTY_NOTICES.md
      # licences: true            # default
      # rust-cache: false         # default: true; false skips cache restore and save
      # timeout-minutes: 20       # default: 45; limit for each fmt, clippy and test job
```

When any sibling is checked out, the calling repository is checked out in a directory of its own name next to them, and every command runs there; otherwise it runs at the top of the workspace. Inside the shared workflow every checkout without a repository, and `github.event.repository.name`, refer to the calling repository.

## Size limit

`size-exempt` takes shell globs, separated by spaces or new lines, matched against each tracked path (`*` also crosses `/`); a matching file is skipped by the size limit only, and the name checks still read it. Use it for generated files such as contract ABIs.

## Blocked names

`blocked-names` lists names that no tracked text file, commit (author, subject and body) or pull request title, body and branch may hold. Each line is `<length> <sha256>`: the length of the name and the SHA-256 of the name lower-cased, with `-` for every `_` and one space for every run of white space, so the list never holds a name itself. For example, `printf '%s' 'example corp' | sha256sum`. A name matches where a word starts, and where a lower-case letter or digit meets an upper-case one, so `fooExampleCorp` and `foo_examplecorp` match but `fooexamplecorp` does not. Binary files, and the files and folders in `blocked-names-exempt` (separated by spaces or new lines), are skipped. A failure names the file and line, commit or pull request field and the length that matched, never the text. With `blocked-names` empty the step prints a notice and passes. The check runs `.github/scripts/blocked-names.py` from the commit of this repository the caller pins; `python3 -I .github/scripts/blocked-names-test.py` tests it.

## Moving a repository to it

Delete the repository's own `.github/workflows/rust-ci.yml` and replace its `ci.yml` with the template above: keep its `with:` values, set the pin to a commit of isonomic-sdk `main`, and pass each deploy key it keeps by name under `secrets:` (not `secrets: inherit`). The input `id` is now `account`: it checks out `isonomic-org/isonomic-account`, still into `../isonomic-id` and still at the commit in `ID_REF`, so Cargo paths, the ref file and the `ID_DEPLOY_KEY` secret stay as they are, and the key is no longer required. In isonomic-desktop, `packaging/ci/prepare.sh` and `xtask/src/ci_scripts/prepare.rs` also name `isonomic-id`; update them in the same change as its caller. To move the pin later, change the commit after `@` to a newer commit of isonomic-sdk `main`, in its own pull request, after reading the changes to `rust-ci-shared.yml` since the old one.

## UI QA

Repositories with a window run their UI QA through a second reusable workflow, [`.github/workflows/ui-qa-shared.yml`](../.github/workflows/ui-qa-shared.yml): a caller-given command on Linux by default, and on macOS and Windows only when the caller asks, with optional `xvfb-run`, artifact upload and an extra step behind an optional secret. GitHub-hosted macOS and Windows runners are for public repositories only; macOS minutes cost about ten times Linux. [`docs/ci-ui-qa.md`](ci-ui-qa.md) has the caller template (`ci-ui-qa.yml`, run by hand and nightly), every input and the secret. `.github/workflows/ui-qa-selftest.yml` runs it here by hand, on Linux only.
