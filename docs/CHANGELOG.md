# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.

## Unreleased: the device link, first slice: two computers on one network find each other and connect

**Wire, additive; new crate.** `docs/interfaces/link.md` has it all. Another of the person's computers on the same local network is found by its transport key and connects to this engine over QUIC, dialled by key, with no server, relay or router port mapping. Role `control` only; approvals stay at the host; no pairing yet (both devices must already share the person's key log).

- **`proto::link`:** the handshake frames `net.hello`, `net.log`, `net.ready`, `net.refuse` and the stream opener `net.open` (services `wire`, `roster`), with `RefuseCode`, `PeerKind`, `LogTip`, `ALPN` (`com.isonomic.link/0`) and `LINK_VERSIONS`. Fixture lines in `link.jsonl`; the fixture test decodes `net.*` lines as `LinkFrame`.
- **`proto::remote` and `proto::auth`:** `Caller::Remote { device, roles }`, `Role` (`control`), the allow-list `remote::rule` (every call placed, no catch-all) and `remote::authorize`; `authorize` sends a remote caller there, and `authorize_model` refuses it a remote model. New error codes `device_not_allowed` and `model_not_local`; `remote::token_refused` for a request on the link that carries an app token.
- **`isonomic-device-link` (new crate):** `Node` (connect, accept, the handshake, `disconnect` for a removed device, limits, `nearby` and `connected` watches), `Link` (`open`, `next`, `wire_connector` for the client), the `Transport`/`Connection` seam, the `Membership` and `Access` traits the engine implements, `quic::QuicTransport` (feature `quic`, on by default) and `fake::{FakeNetwork, FakeRoster}` for tests. Nothing else in this repository depends on it.
- **Test engine:** `TestEngine::serve_remote(stream, RemotePeer)` serves a `wire` stream as a remote caller; `TestEngine::remote_connector(RemotePeer)` reaches it as a device without a link. Each connection acts as the app its own `RemotePeer` names, so two connections from one device may drive different apps. **Conformance:** `run_remote(connector, roles)`, the `remote` group.
- **Engine:** see "What the engine and the identity library owe" in `docs/status.md`: hold the transport key, implement `Membership` on the identity library and `Access` on the registry, own the transport (open only while connections are on), serve each `wire` stream through the broker as `Caller::Remote`, refuse tokens there, close a removed device's connections with `Node::disconnect`, and pass `run_remote`.
- **Window:** nothing yet; the Connections settings are wired with the `devices` interface, which comes with pairing.
- **Breaking for Rust, once:** `auth::Caller` gains `Remote`: an exhaustive match on it needs an arm. Treat it as neither the shell nor an app.
## Unreleased: user-action tokens no longer appear in `Debug` output

**No wire change**: a user-action token is still a plain string, and every fixture line reads and writes as before. In Rust every user-action token is now one type, `agents::UserActionToken`, whose `Debug` prints `UserActionToken(..)`, so a logged reply, request or frame never shows one. Its `==` compares two tokens of one length without stopping at the first differing byte.

**Breaking for Rust:** build a token with `UserActionToken::new`, read it with `.as_str()` (or `.into_string()`).

- `Reply::UserAction { token }` holds a `UserActionToken`.
- `DecideApproval.user_action` and `RequestPermission.user_action` are `Option<UserActionToken>`.
- Client: `Agents::user_action` returns a `UserActionToken`; `Agents::decide` and `Permissions::request` take `Option<&UserActionToken>`.
- App crate: `AppContext::user_action` (`UserActionFuture`) yields a `UserActionToken`.
- Testkit: `FakeAgents::user_action` and `FakePermissions::user_action` return a `UserActionToken`.

What to do:

- **Engine (isonomic-capsule):** build `Reply::UserAction` with `UserActionToken::new(..)`; read incoming tokens with `.as_str()`.
- **Window (isonomic-desktop) and apps:** pass the token from `user_action` straight to `decide` / `request` as `Some(&token)`; drop any `.as_str()` or `String` conversion in between.

## Unreleased: the memory a model that does not fit needs, in the catalogue (#147)

**Wire, additive.** `CatalogueEntry` gains the optional `required_bytes`: with `fits: false` because of memory, the memory the model needs, in bytes, so the window can show it beside this machine's. Absent when the model fits, when it is unknown, or when memory is not the reason. `docs/interfaces/models.md` now says the catalogue is also the first run's list to install from (every local model, `recommended` marking the one to start with; `models.list` answers installed models only). New fixture lines 219. The test engine sets it from the memory gate's refusal (`refuse`), with a `fit_reason` naming the memory the gate found free, or from the file size when that is over the machine's total memory; the conformance check `models.catalogue_local` refuses it on a model that fits, and refuses 0.

- **Engine:** serve `models.catalogue` (shell only) if not yet, and set `required_bytes` where `fits` is false for memory.
- **Window:** list the first run's models from `models.catalogue`; show `required_bytes` beside the memory `fit_reason` names where present, `fit_reason` as given otherwise.
- **Breaking for Rust, once:** `CatalogueEntry` is now `#[non_exhaustive]`, so later fields do not break callers again. Code that builds one by hand calls `CatalogueEntry::new(detail, fits)` and sets `about`, `publisher`, `fit_reason` and `required_bytes` after.

## Unreleased: the test engine's user-action tokens match the contract

**No wire change.** The test engine now mints a user-action token only for an approval that is pending in that session and that the named decider (the app, or the shell) can see; otherwise `approvals.user_action` answers `not_found`, as `docs/interfaces/agents.md` describes. Its tokens are opaque: one cannot be worked out from the app, session and approval ids, so only a token the window was given decides. A token is spent by the first decision it is good for, and every token for an approval is void once it is no longer pending, whether someone decided it or it ended with a cancel, a timeout or a purge. `FakeAgents::user_action` follows the same rules and returns a token that decides nothing when there is nothing to mint. `FakePermissions::user_action` tokens are opaque too.

- **Engine:** answer `approvals.user_action` with `not_found` for an approval that is not pending or that the named decider cannot see (fixture pair id 231 in `agents-2.jsonl`). **Window:** nothing to do. **Apps:** a test that minted for an approval before it was pending mints once it is.

## Unreleased: changes in linked folders, and their undo

**Wire, additive.** A new `files` interface (`docs/interfaces/files.md`). `files.changes { app?, session?, folder?, cursor?, limit? }` answers `file_changes { items, next? }`: the changes sessions made in linked folders with the files tools, newest first, each with its `id`, `app`, `session`, `call`, `folder`, `path`, `to?`, `kind`, `at`, `reversible` and `undone`. `files.undo { app, change, overwrite? }` answers `undone` with the change as it then stands. An app lists its own changes when its manifest names the `files` kit; the shell lists any app's and is the only caller of `files.undo`. A `file_change` event tells the shell, on its status subscription, of each new change and of one that was undone or can no longer be. New error codes: `not_undoable`, `already_undone`, `changed_since`, `folder_not_linked`, `undo_conflict`. An undo puts back only the places its change touched. It is refused with `changed_since`, changing nothing, while a later recorded change that is not undone touched one of them, and with `undo_conflict`, writing nothing, when a place no longer holds what the change left (an edit made outside the app, say) unless the window sends `overwrite: true` after the person confirmed; then what is there goes to the Trash, all or nothing. No protocol version bump: an older client skips the event and reads the new codes as `unrecognized`.

- **Engine:** answer the two calls from a record of the files tools' changes and `FileSystem::undo_with`; map the file service's `files.undo_conflict` to `undo_conflict`, and serve `overwrite: true` through `FileSystem::undo_with(.., true)`, which can still answer `undo_conflict` for a folder above a place that is now a file; a file service that refuses with `files.undo_conflict` must implement `undo_with`, or it fails the harness files contract's overwrite row; send `file_change` to shell status subscriptions; refuse `files.undo` to app tokens through `proto::auth`. "What an engine does" in the interface doc lists each step.
- **Window:** list with `client.files().changes(..)`, undo with `.undo(app, id)`, and follow `client.files().announced()`; offer an undo where `FileChange::can_undo()`; on `changed_since` tell the person to undo the later change first; on `undo_conflict` show that the file changed since and, if the person confirms, call `.undo_overwriting(app, id)`. Confirm every undo with the person.
- **Apps:** `app.files().changes(..)` lists the app's own changes. Nothing else changes.
- **Rust:** `Interface::Files`, `Call::FilesChanges`, `Call::FilesUndo`, `Reply::FileChanges`, `Reply::Undone`, `Event::FileChange` and five `ErrorCode` variants are new; all of these enums are `#[non_exhaustive]`. Test engine: `TestEngine::files()`. Conformance: `files.scoped`.

## Unreleased: a query on a listed schema runs read-only

**Contract change, no shape change.** A schema an app lists under `capabilities.sql.schemas` but does not own is now read-only whatever the method: besides `sql.execute` and `sql.batch`, a `sql.query` or `sql.subscribe` there must be one plain read, else `capability_denied` ("may not write to <schema>"). New in `proto::auth`: `SchemaAccess` (`ReadWrite`, `ReadOnly`), `schema_access` (`authorize_schema` plus the access level; `authorize_schema` is unchanged) and `authorize_read`, the check for `sql.query` and `sql.subscribe`. New in `proto::sql`: `is_plain_read`, a conservative check for one select-family statement with no write, `into` or row lock, and an `explain` only of a read with unquoted options other than `analyze`, reading literals and comments as the database does and refusing what it cannot read for sure (any backslash in a standard string, so its answer does not hang on `standard_conforming_strings`; a letter right after a number; a NUL byte). Two fixture lines (id 78). The test engine and the `sql.schemas` conformance check refuse such a query.

- **Engine:** take the schema and access from `schema_access` (for `sql.execute`/`sql.batch`) or `authorize_read` (for `sql.query`/`sql.subscribe`, including each re-run of a live query). Run every app call under the app's own database role, as one prepared statement (never several in one string), resetting the session's state between calls; open every `ReadOnly` call's transaction with `BEGIN READ ONLY`, and run each re-run of a live query on a `ReadOnly` schema in its own `BEGIN READ ONLY` transaction, under the app's role, as one prepared statement. Refuse SQL that holds a NUL byte. The contract assumes PostgreSQL 15 or later. **Window, apps:** a query on a listed schema that writes, locks rows or holds several statements is now refused; send only plain reads there.

## Unreleased: harness at 25a19d8

**No wire change.** The harness pin moves from ffbc903 to 25a19d8. `FileSystem::undo_with(app, by, overwrite)` (by default `undo`) is for an undo the person confirmed after `files.undo_conflict`: with `overwrite` the places are put back over what was changed outside the engine since. What is there now goes to the Trash, never away; a removed folder above what comes back is made again; and the service notes that the undo overwrote, with what it moved. All or nothing: every place, both ends of a move and every folder above, is checked before anything changes. `files.changed_since`, every permission check, and the refusal for a folder above a place that is now a file all stay.

- **Engine:** build on harness 25a19d8, the same commit; its file service must pass the files contract's overwrite row and pass `overwrite` on if it wraps another service. **Window, apps:** nothing beyond moving `SDK_REF`.

## Unreleased: harness at ffbc903

**No wire change.** The harness pin moves from 2a3109c to ffbc903. Each file change is now told its own call's answer on whether it can be undone (`FileSystem::write_with`, `rename_with`, `trash_with` with `keep`; their defaults call `write`, `rename` and `trash`). `FileSystem::undo` is refused with the new kit error `files.undo_conflict` (`files_errors::UNDO_CONFLICT`), changing nothing, while a place the change touched no longer holds what it left there, or a folder above it is no longer a folder; the in-memory host does this, and keeps a folder a change made when a later change emptied it.

- **Engine:** build on harness ffbc903, the same commit; its file service must pass the files contract's new undo-conflict row, and may take `keep` through the `_with` methods. **Window, apps:** nothing beyond moving `SDK_REF`.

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

## Unreleased: reports fix, the same field order in every build (#139)

**No wire change.** A report's fields came out in the documented order (`format`, `kind`, `component`, …) only when `serde_json`'s `preserve_order` was on somewhere in the build; the reports crate built on its own wrote them sorted. `Report::document(&build, &system, home, unix_secs)` now returns a `Document` that writes its top-level fields in a fixed order in every build: `format`, `kind`, `component`, `product`, `system`, `when`, `message`, `backtrace`, `log_tail`, `tab`, `id`, then `service` or `model`, then `extra` in its own order (sorted unless `preserve_order` is on). `component`, `product` and its `pins`, `system`, `when`, `service` and `model` keep their documented order too; other nested objects follow `serde_json`'s map type. A field `extra` sets again keeps the report's place for it. What is scrubbed, and how, is unchanged; two top-level names that scrub alike are now numbered in the written order in every build. `Document` serializes with serde (any `serde_json` writer), and has `to_string()` (compact), `to_pretty()`, `fields()`, `get(name)` and `to_value()`. The feature `preserve-order` is gone.

- **Window, engine:** write reports with `Report::document(…)` (`to_pretty()`, or `serde_json::to_writer_pretty(file, &doc)`) instead of serializing `Report::to_json`'s `Value`. `Report::to_json` still returns the same `Value` but is deprecated, which fails a build that treats warnings as errors (`-D warnings`): switch to `document` when you move `SDK_REF`. Drop `isonomic-reports/preserve-order` from any feature list.

## Unreleased: models that always reason, on a machine where reasoning is off (docs)

**No code or wire change.** `docs/interfaces/models.md` gains a section on models that always reason, on a machine where the engine never runs reasoning: they are never picked as a default, `models.list` leaves them out, `models.catalogue` lists only an installed one (with `fits: false` and a `fit_reason`), and `models.download`, `models.stream`, `models.embed` and `sessions.create` refuse them with `unsupported` (before `model_unavailable`). The test engine does not model this.

- **Engine:** as documented. **Window:** nothing new beyond showing `unsupported` and `fit_reason` messages as given.

## Unreleased: client fix, an unread stream holds a bounded amount (#81)

**No wire change.** Every subscription's events waited in an unbounded queue, so a stream nobody read (a thread in a background tab) held every event of its session. Each stream now holds at most `MAX_QUEUED` (4,096) unread events and `MAX_QUEUED_BYTES` (4 MiB) of their frames, a bound per stream. When one more does not fit: a newer `rows_changed` or download progress replaces the unread ones that are not final; a `live_delta` is dropped; any other event first drops queued deltas, rows and progress. A stream's last event (a `stop` chunk, a download's outcome, `session_ended`) is then kept even over the bound; any other event that still does not fit makes the client close the subscription on the engine. A `SessionStream` then delivers what it holds, the new `SessionUpdate::Behind { after }` with `after` equal to `last_seq()`, and `None`; subscribing again from `after` reads on with nothing durable lost. `Gap` keeps its meaning. An `EventStream` ends with `overflowed()` true; a `ModelStream` is cancelled and ends with the new `ClientError::Overflowed`. New: `Subscription::overflowed`, `queued` and `queued_bytes`, and `SessionStream::queued` and `queued_bytes`.

- **Window, apps:** answer `SessionUpdate::Behind { after }` by subscribing again from `after`. A `match` on `ClientError` gains `Overflowed` (the enum is non-exhaustive).
- **Breaking for Rust:** `SessionUpdate` is now non-exhaustive: a `match` on it needs a `_` arm, and should handle `Behind { after }`.
- **Engine:** nothing to do beyond moving `SDK_REF`.

## Unreleased: client fix, every dropped stream is closed (#80)

**No wire change.** Dropping a `SessionStream`, `EventStream`, `LiveQuery` or unfinished `ModelStream` queued its close on the client's 64-place request queue and lost it when the queue was full, so of 300 streams dropped at once only about a hundred were closed on the engine; the rest went on sending events nobody read. A drop's close now goes on a queue of its own that never fills and never blocks the drop, and it is sent before any call made after the drop, so 2,000 streams dropped together send 2,000 unsubscribes. Closes go out even when the dropped streams held the last client handle. In the test engine, `TestEngine::wait_for_calls(method, count)` waits until that many calls of a method have arrived.

- **Engine, window, apps:** nothing to do beyond moving `SDK_REF`.

Earlier entries: from a message over the frame limit no longer stops the connection in `docs/CHANGELOG-archive-5.md`, then `docs/CHANGELOG-archive-4.md`, `docs/CHANGELOG-archive-3.md`, `docs/CHANGELOG-archive-2.md` and `docs/CHANGELOG-archive.md`.
