# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.

## Unreleased: components on `sessions.create`, the rules for choosing them, and a selection set

**Wire, additive (needs-master).** `sessions.create` gains the optional `components`: the app's catalog text for the model, at most 4,096 bytes; longer is `invalid_preset` with `components: too long`. The engine adds it to the session's system text as the section `components`, only where display tools are offered. `presets.put` refuses a preset with a `[[prompt]]` section of the id `components` with `invalid_preset` (`prompt[i].id: components is reserved`, `components::check_sections`). New fixture lines 232 to 234 in `agents-2.jsonl`. New module `isonomic_proto::agents::components`: the seven rules (`RULES`, by `Place`), when each show and ask component fits (`ENTRIES`, with countable bounds), `catalog(names)` to build the text, `check`, `offered`, the caps on what is always offered (5 show tools, 4 ask widgets, the engine's own ask cap: `within_caps`), and the per-turn limits (3 shows, 2 asks: `TurnLimits`, with `display.limit` and `ask.limit`). `components::selection` holds the selection set (`crates/proto/selection/cases.jsonl`, 34 cases, 14 words only) and its `Score`. The test engine checks and keeps the text (`FakeAgents::components`); the test engine refuses the reserved section id on `presets.put`; the conformance check `agents.components` refuses text over the limit and the reserved section id. `selection::Case::check` refuses a `count` with no bound to hold it to. `docs/interfaces/agents-components.md` has the whole contract.

- **Engine:** take `components` on `sessions.create`, refuse it over 4,096 bytes with `invalid_preset` before making a session, and pass it to the host's session creation once the harness takes it; until then, keep it and add it to the system text as the section `components` where `display_capable` holds. Refuse a preset with a `components` prompt section on `presets.put` (`components::check_sections`) before storing it. Hold every turn to `TurnLimits` once the harness loop has them. Run `agents.components`.
- **Window, Chat:** build the text with `components::catalog` for the show and ask components the session is offered (or write it within the limit), and pass it on `sessions.create`. Put `components::tools_rules()` in the tools section of the presets the app stores. Run the selection set against each supported model when the catalog or a spec changes.
- **Breaking for Rust:** `CreateSession` has the new field `components`. Code that builds one by hand adds `components: None`, or starts from `CreateSession::new(preset)`.

## Unreleased: settings kept by the engine (#122)

**Wire, additive.** New `settings` interface (`docs/interfaces/settings.md`): `settings.get`, `list`, `set`, `remove`, `subscribe` and `unsubscribe`, with the `setting_changed` event. Each scope holds keys with JSON values: the window's own (the shell naming no app) and each app's own, which needs no capability. Only the shell names another app's scope; `proto::auth` refuses the rest with `capability_denied`. Keys and values are checked by `proto::settings` (`check_key`, `check_value`). New fixture file `settings.jsonl` (ids 700 to 716). Client: `Client::settings()`, `Settings::of(app)`, `AppClient::settings()`, `SettingsStream`. Test engine: `TestEngine::settings()`. Conformance: `settings.round_trip` (including `too_large` for a value over `MAX_VALUE_BYTES`), `settings.scoped`, `settings.subscribe`.

- **Engine:** serve the interface, keeping every scope with the person's other data, and tell subscribers once a change is stored. **Window:** keep Settings, each app's settings, the window's size and the setup marker through `settings.*` instead of files in the Capsule directory, and draw from `settings.subscribe`. **Apps:** keep preferences through `AppClient::settings()`.

## Unreleased: the account, its computers and email sign-in

**Wire, additive.** New shell-only `account` interface (`docs/interfaces/account.md`): `account.get`, `devices`, `rename_device`, `remove_device`, `add_device_begin`, `add_device_finish`, `methods`, `email_begin`, `email_verify`, `email_create`, `email_join`, `email_change_begin`, `email_change_finish`, `email_remove`, `email_strict`, `sign_out`, `close_begin`, `close_finish` and `export`. Changes arrive as `account_change` events on the shell's status subscription. New error codes `code_wrong`, `code_expired`, `rate_limited`, `service_unreachable` and `account_refused`; an older client decodes them as `unrecognized`. `proto::account` gains `check` (run first on every call), `needs_network`, `check_email`, `check_code` and `check_device_name`; a typed code is a `OneTimeCode`, whose `Debug` is redacted. New fixture file `account.jsonl` (ids 730 to 759). Client: `Client::account()` (`AccountCalls`, with `changes()`); the identity calls moved to `crates/client/src/identity.rs`, unchanged. Test engine: `TestEngine::account()` (`FakeAccount`) with a scripted sign-in service. Conformance: `account.local`, `account.checked`; `tokens.shell_only` and `tokens.every_interface` cover the new calls from their fixtures.

- **Engine:** answer `account.get` from the local identity until the person signs in; serve the email calls through the sign-in service's client, only while "Only this device" is off; keep device names in the account's records; send `account_change`. **Window:** build Account and Devices on these calls; an engine without them answers `unknown_method`, so show sign-in as not available yet there.

## Unreleased: "Only this device" is announced

**Wire, additive.** New event `remote_state { on }` on the shell's status subscription each time the person turns the remote switch ("Only this device" on is `on: false`). The client keeps the latest in `Client::remote_state()`. The test engine sends it from `FakeModels::set_remote_enabled` and when `models.add_provider` turns the switch on, and its account follows the same switch. One fixture line in `account.jsonl`.

- **Engine:** send `remote_state` each time the switch turns, including when connecting a provider turns it on. **Window:** draw "Only this device" from `Client::remote_state()` once announced; pause the account's checks while only this device is used.

## Unreleased: `context_exceeded` for input over a model's context

**Additive.** Input over what a model takes had no code of its own and came back as `model_unavailable`, which reads as transient. New error code `context_exceeded`: the input (or the reply so far) is over the model's context or input limit; not retryable as is. A `models.stream` whose messages are over the context and a `models.embed` input over its limit answer it; a reply that runs past the context ends with a last chunk `stop: error` whose `error` has it. `too_large` keeps its meaning for a reply or chunk that does not fit one frame. A client from before this decodes the code as `unrecognized`. Three new fixture lines in `models.jsonl` (ids 240 and 241, and the chunk on subscription 40). The test engine gains `FakeModels::limit_input(model, Some(max_chars))`. In the client, the refusal is `ClientError::Engine` with code `ContextExceeded`; mid-stream, `ModelStream::next` returns `Ok(chunk)` with `chunk.error` set, and `ModelStream::text` turns that into `ClientError::Engine`.

- **Engine:** answer input over a model's context with `context_exceeded`, not `model_unavailable`: before the stream when it can tell, as the error chunk otherwise. **Window, apps:** treat `context_exceeded` as final for that input: shorten it (drop old turns, split the text) or offer a model with a larger context; do not retry as for `model_unavailable`.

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

Earlier entries: from harness at 2a3109c in `docs/CHANGELOG-archive-6.md`, then `docs/CHANGELOG-archive-5.md`, `docs/CHANGELOG-archive-4.md`, `docs/CHANGELOG-archive-3.md`, `docs/CHANGELOG-archive-2.md` and `docs/CHANGELOG-archive.md`.
