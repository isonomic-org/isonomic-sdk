# Changelog, earlier entries (6)

Moved from `docs/CHANGELOG.md` to keep it under the size limit. Newest first. Older still: `docs/CHANGELOG-archive-5.md`.

## Unreleased: more conformance checks (#153)

**No wire change.** Eleven new checks in `isonomic-conformance`: `wire.oversize_reply` (a reply over one frame is `too_large` under its request's id, and the connection goes on), `wire.in_flight` (24 requests in flight on one connection, each answered once under its own id), `system.subscribe`, `models.embed`, `blobs.wrong_offset`, `blobs.resume` (a blob's `written` after its writer's connection is gone, and the rest taken from another), `blobs.incomplete`, `events.ordered`, `agents.rename_archive`, `agents.fork` (its refusals) and `agents.presets_put`. `docs/conformance.md` lists each, and the parts still without a check (a fork that succeeds, the order of `system.subscribe` events).

- **Engine:** run the new checks with a default embeddings model the engine can run; `models.embed` is called without naming one. **Window, apps:** nothing beyond moving `SDK_REF`.

## Unreleased: harness at 2a3109c

**No wire change.** The harness pin moves from 9de6d7e to 2a3109c. The files tools now ask whether a change can be undone at each place it touches, so a change the file service cannot undo there asks as one that cannot be undone instead of being refused. The in-memory host can withhold `skill_save` per app (`MemoryScopes::allow_skill_save`); the test engine does not set it yet.

- **Engine:** build on harness 2a3109c, the same commit; its file service may answer `FileSystem::reversible_at(place)` (a default gives the folder's answer). **Window, apps:** nothing beyond moving `SDK_REF`.

## Unreleased: harness at 9de6d7e

**No wire change.** The harness pin moves from 78b8f36 to 9de6d7e. In the test engine: a message, an answer, a worded decision or a client tool's error over 8 MiB of JSON answers `bad_request`; a client tool list over that bound answers `invalid_tools`, and preset text (or the prompt it composes) over it `invalid_preset`; an engine tool call stops when its turn is cancelled, a budget stops it, or the session fails or shuts down, and one that passes the watchdog's hang time is given up with a `tool.timeout` error while the session goes on; a fork whose point is missing from its parent's log no longer loads (`internal`) instead of taking the whole parent; an attachment's owner is checked without reading its bytes. The test engine's notes moved to `docs/interfaces/agents-testing.md`.

- **Engine:** build on harness 9de6d7e, the same commit. Its blob store may implement `BlobStore::meta` (a default reads the blob); a store that only reads can run the files contract's reading rows (`contract::run_reads`); `ScopeResolver::may_save_skills(app)` decides whether an app's sessions are offered `skill_save` (default true): answer it from the app's manifest once skills are on the wire. **Window, apps:** nothing beyond moving `SDK_REF`.

## Unreleased: shared UI QA workflow (CI)

**No code or wire change.** New reusable workflow `.github/workflows/ui-qa-shared.yml` runs a caller-given UI QA command on Linux, and on macOS and Windows when the caller sets `macos` or `windows` (runner labels are inputs, for runners of a repository's own), optionally under `xvfb-run`, and uploads a caller-given path as `ui-qa-<os>` whatever the result. An optional `QA_EXTRA_KEY` secret turns on one extra command, the only step it is given to (code from the commit under test can still reach it, so pass it only from trusted triggers); without it that step is skipped with a notice. Checks read `ui-qa / linux` and so on. `docs/ci-ui-qa.md` has the caller and every input.

- **Window, apps:** to use it, add a `ci-ui-qa.yml` from the template. **Engine:** nothing to do.

Earlier entries: from reports fix, the same field order in every build (#139) in `docs/CHANGELOG-archive-5.md`, then `docs/CHANGELOG-archive-4.md`, `docs/CHANGELOG-archive-3.md`, `docs/CHANGELOG-archive-2.md` and `docs/CHANGELOG-archive.md`.
