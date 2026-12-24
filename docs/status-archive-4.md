# SDK: status, earlier entries (4)

Moved from `docs/status.md` to keep it under the size limit. Newest first. Older still: `docs/status-archive-3.md`.

## 2026-12-09 · Provider test and edit, projects, remote usage and the remote switch (#159)

- Five shell-only `models` calls (`provider_test`, `provider_edit`, `usage`, `remote`, `remote_state`) and an optional `project` on `models.stream` and `sessions.create`, with types, client methods, the test engine, fixtures, two conformance checks and `docs/interfaces/models-remote.md` (the remote providers section moved there from `models.md`).
- Decisions: a failed provider test is an answer (`state: failed`), not an error. A provider edit is all or nothing and keeps `id`, `key` and `format`. A usage row's `app` is absent for the window's own replies. `project` is at most 128 bytes of plain text, checked before a model is chosen. The switch changes only whether remote models can be used: they stay in `models.list`, providers stay connected, and a remote stream it cuts ends with `stop: cancelled`, so the switch needs no other end-of-subscription signal.
- Open: what a session on a remote model does while the switch is off, and whether anything clears usage (`models-remote.md`, Open points).

## 2026-12-09 · Changes in linked folders, and their undo

- New `files` interface: `files.changes` lists what sessions changed in linked folders, `files.undo` (the window's alone) takes one change back, and a `file_change` event keeps the window's list live. The test engine reads the list from the session logs and undoes through the files kit's in-memory store, so an undo out of order behaves as the kit's does; it also refuses an undo over a place changed since (`undo_conflict`) unless the window overwrites, which the store serves too, moving what is there to the Trash. Open: a field naming the change an undo waits for, and an undo started by an app (`docs/interfaces/files.md`).

## 2026-12-09 · A query on a listed schema runs read-only

- `proto::auth` gains `SchemaAccess`, `schema_access` and `authorize_read`: a `sql.query` or `sql.subscribe` on a schema the app lists but does not own must be one plain read (`proto::sql::is_plain_read`), else `capability_denied`. The test engine and the `sql.schemas` conformance check refuse such a query; two fixture lines (id 78).
- The contract states the engine's side: every app call under the app's own role as one prepared statement, session state reset between calls, and every read-only call (each live-query re-run too) in its own `BEGIN READ ONLY` transaction.

## 2026-12-09 · Harness at 25a19d8

- The harness pin moves from ffbc903 to 25a19d8: `FileSystem::undo_with(.., overwrite)` lets an undo the person confirmed put its places back over an outside change, moving what is there now to the Trash, all or nothing. No SDK code changed.

## 2026-12-09 · Harness at ffbc903

- The harness pin moves from 2a3109c to ffbc903: each file change is told its own call's answer on whether it can be undone, and an undo whose places were changed another way since is refused with `files.undo_conflict`. No SDK code changed; the test engine will map that code when the files interface is on the wire.

## 2026-12-09 · Harness at 2a3109c

- The harness pin moves from 9de6d7e to 2a3109c: file changes that cannot be undone at a place ask instead of being refused, and the in-memory host can withhold `skill_save` per app. No SDK code changed; the test engine sets that per-app switch with skills on the wire.

## 2026-12-09 · Harness at 9de6d7e

- The harness pin moves from 78b8f36 to 9de6d7e. No SDK code changed. The test engine does not answer `ScopeResolver::may_save_skills` yet: the harness's in-memory host builds its own scope resolver (always true). It could build its own host with a wrapping resolver; the simpler way, a setter on the in-memory scopes, is expected from the harness, and per-app skill saving is wired then, with skills on the wire.

## 2026-12-09 · A message over the frame limit no longer stops the connection

- The test engine's writer no longer ends on one message over `MAX_FRAME_BYTES`: a reply is answered `too_large`, a model stream ends with an error chunk, a session event is left out (for now) so the reader sees a gap and the client's stream goes on past it, and `sessions.list` pages by bytes as well as by count (#78, in part). `docs/versioning.md` states what every engine must do. Open: reading a durable event larger than one frame needs a wire addition. Two ways to add it are compared in `docs/large-events.md` (recommended: an `omitted` marker block and a chunked `sessions.read_block`); it waits for a wire decision.

## 2026-12-09 · Harness at 78b8f36

- The harness pin moves from 5418771 to 78b8f36: only a caller that may decide answers a question, a session answer covers the same tool only, and a cancelled model stream always ends. No SDK code changed; docs follow.

## 2026-12-09 · Harness at 5418771

- The harness pin moves from 91b1c17 to 5418771: a session's row is written before its events reach a subscriber, and title replies are cleaned before they become titles. No SDK code changed; the test engine follows.

## 2026-12-09 · Harness at 91b1c17; the shell's purge restarts an app's meter

- The harness pin moves from d9511fb to 91b1c17. Its host refuses an app's own purge, and the shell's purge clears the app's usage meter and record with its sessions. Revoking a grant clears the session approvals that rested on it; a saved skill's name is unique across apps; a command holding hidden or display-changing characters is refused. The host's new `InvalidInput` error (an empty message, a bad title) is `bad_request` on the wire.
- `FakeAgents::set_app_token_limit` sets a per-app token limit in the test engine; `agents_budget.rs` shows the meter stopping an app's turns, the app's own purge giving nothing back and the shell's purge restarting it. This closes the open item of 2026-12-06.

## 2026-12-09 · Isonomic UI at 07898bc

`UI_REF` moves to 07898bc: press states for every pressable (`PressableExt`, `PressTintExt`), underlines and strikes over text ranges, an invalid state on number input, select and date picker, and new `extra` components (`docs/CHANGELOG.md`). No SDK code changed; clippy and every test pass on it.

## 2026-12-07 · Public repository: what an outside reader can build

- This repository and `isonomic-harness` are both public. `harness-core`, `harness-host` and `harness-toolkit` are fetched from `https://github.com/isonomic-org/isonomic-harness.git` at the pinned commit, so anyone can build and test `proto`, `client`, `testkit` and `conformance` with no key. `crates/app` and `examples/` also need the `isonomic-ui` sibling checkout (`../isonomic-ui` at the commit in `UI_REF`), which CI still fetches with a key. The harness commit is unchanged (d9511fb).
- CI no longer sets up a key for the harness, and the shared workflow's `harness` input is gone. Its `sdk` input checks this repository out without a key.
- **Open, for every repository that builds with the SDK:** use the same HTTPS URL for the harness when moving `SDK_REF` past this change, and take the same edit to its copy of `rust-ci.yml` (drop `harness: true` from its `ci.yml`).
