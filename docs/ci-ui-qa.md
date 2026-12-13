<!--
Copyright 2026 Anud Inc.
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Shared UI QA

Repositories with a window run their UI QA (screenshots, interaction tests, reports) through one reusable workflow, [`.github/workflows/ui-qa-shared.yml`](../.github/workflows/ui-qa-shared.yml) in this repository. It runs a command the caller gives on Linux, and on macOS and Windows when the caller asks, and uploads what the command wrote. The caller keeps only a short `ci-ui-qa.yml` that calls it at a fixed commit.

## Check names

The caller's job must be named `ui-qa` and must call the shared workflow itself. The checks are then `ui-qa / linux`, `ui-qa / macos` and `ui-qa / windows` (only the systems chosen), plus a small `ui-qa / plan` that picks them. Artifacts are uploaded as `ui-qa-linux`, `ui-qa-macos` and `ui-qa-windows`.

## Runners and minutes

GitHub-hosted macOS and Windows runners are used only by public repositories; macOS minutes cost about ten times as much as Linux. Private repositories keep the default, Linux only, or run macOS and Windows on runners of their own through `macos-runner` and `windows-runner`. Nothing in the workflow turns macOS or Windows on by itself: the caller sets `macos: true` or `windows: true`.

## Caller template

```yaml
name: ci-ui-qa

on:
  workflow_dispatch:
  schedule:
    - cron: "17 3 * * *" # nightly

concurrency:
  group: ci-ui-qa-${{ github.ref }}
  cancel-in-progress: false

permissions:
  contents: read

jobs:
  ui-qa:
    # A full commit of isonomic-sdk main. Move it by hand after reading what
    # changed in the shared workflow.
    uses: isonomic-org/isonomic-sdk/.github/workflows/ui-qa-shared.yml@<40-character commit>
    # Pass only the secrets this repository keeps, by name (not `secrets: inherit`).
    secrets:
      SDK_DEPLOY_KEY: ${{ secrets.SDK_DEPLOY_KEY }}
      UI_DEPLOY_KEY: ${{ secrets.UI_DEPLOY_KEY }}
      # HARNESS_DEPLOY_KEY: ${{ secrets.HARNESS_DEPLOY_KEY }}
      # QA_EXTRA_KEY: ${{ secrets.QA_EXTRA_KEY }}  # only for extra-command
    with:
      command: cargo xtask ui-qa      # required
      artifacts: target/ui-qa         # screenshots and reports
      virtual-display: true           # Linux under xvfb-run
      # toolchain: "1.98"             # default: stable
      # linux: true                   # default
      # macos: true                   # public repositories only, or with macos-runner
      # windows: true                 # public repositories only, or with windows-runner
      # linux-runner: ubuntu-latest   # default; a label or a JSON list of labels
      # macos-runner: '["self-hosted", "macOS"]'  # default: macos-latest
      # windows-runner: ""            # default: windows-latest
      # linux-gui-libs: true          # default
      # apt-packages: "imagemagick"
      # sdk: true                     # ../isonomic-sdk at SDK_REF
      # ui: true                      # isonomic-ui-kit in ../isonomic-ui at UI_REF, or the SDK's
      # harness: true                 # cargo fetches isonomic-harness over SSH
      # extra-command: cargo xtask ui-qa-extra  # runs only when QA_EXTRA_KEY is passed
      # retention-days: 14            # default
      # timeout-minutes: 60           # default, per system
```

The same job can sit in a `ci.yml` that runs on pull requests; nothing in the workflow depends on the event.

## Inputs

| Input | Type | Default | What it does |
| --- | --- | --- | --- |
| `command` | string | required | Shell command that runs the QA, under `bash -eo pipefail`, in the repository's directory. |
| `linux` | boolean | `true` | Run on Linux. |
| `macos` | boolean | `false` | Run on macOS. |
| `windows` | boolean | `false` | Run on Windows. |
| `linux-runner` | string | `ubuntu-latest` | Runner label, or a JSON list of labels, for Linux and for the `plan` job. |
| `macos-runner` | string | empty | Runner label or JSON list for macOS; empty means `macos-latest`. |
| `windows-runner` | string | empty | Runner label or JSON list for Windows; empty means `windows-latest`. |
| `toolchain` | string | `stable` | Rust toolchain. |
| `virtual-display` | boolean | `false` | On Linux, install Xvfb and run `command` and `extra-command` under `xvfb-run` (a 1920×1080, 24-bit screen). |
| `linux-gui-libs` | boolean | `true` | Install the system libraries the UI framework needs on Linux (the same list as the shared Rust CI). |
| `apt-packages` | string | empty | Extra Linux packages, space separated. |
| `sdk` | boolean | `false` | Check out isonomic-sdk next to the repository at `SDK_REF`. |
| `ui` | boolean | `false` | Check out isonomic-ui-kit into `../isonomic-ui` at `UI_REF`, or the SDK checkout's `UI_REF`. |
| `harness` | boolean | `false` | Let cargo fetch isonomic-harness over SSH; needs `HARNESS_DEPLOY_KEY`. |
| `artifacts` | string | empty | Path, relative to the repository, uploaded when the job ends whatever its result; empty uploads nothing. |
| `retention-days` | number | `14` | Days to keep the artifacts. |
| `extra-command` | string | empty | Shell command run after `command` when `QA_EXTRA_KEY` is passed. |
| `timeout-minutes` | number | `60` | Time limit for each system's job. |

`sdk`, `ui` and `harness` work as in the [shared Rust CI](ci.md): with a sibling checked out, the repository sits in a directory of its own name next to it and every command, and the `artifacts` path, start there. On runners of a caller's own, the Linux steps use `sudo apt-get`; the disk clean-up runs on hosted runners only.

## Secrets

`SDK_DEPLOY_KEY`, `UI_DEPLOY_KEY` and `HARNESS_DEPLOY_KEY` are as in the shared Rust CI; all optional.

`QA_EXTRA_KEY` (optional) turns on the extra step. A step first checks whether it was passed, without showing it; when it is empty (not passed, or a pull request from a fork) the extra step is skipped with a notice and the job still passes. When it is there, `extra-command` runs with it in the environment variable `QA_EXTRA_KEY`; only that step, and the check that it is set, receive it. Code from the commit under test runs earlier in the same job and can reach it (for example through the job's environment files), so pass it only from trusted triggers (manual, scheduled, same-repository pushes), never from `pull_request_target`. Never print it from the command.
