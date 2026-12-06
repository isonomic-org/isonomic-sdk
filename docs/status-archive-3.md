# SDK: status, earlier entries (3)

Moved from `docs/status.md` to keep it under the size limit. Newest first. Older still: `docs/status-archive-2.md`.

## 2026-12-05 · Test campaign, generation 3

- **Catalog:** 379 entries: 39 new tests as generation 3, on top of generation 2 (57), generation 1 (60) and generation 0 (223). No id or fingerprint repeats; `cargo xtask catalog` passes. This work sits on generations 1 and 2 (`test/campaign-20261205-06`), which were not yet in main when it started.
- **New tests:** the client where something runs out (`client/tests/exhaustion.rs`); values that are nearly right, and every fixture with bytes edited (`proto/tests/strict_values.rs`); reports written with other marks, by a database that logs statements, or with the home folder spelled another way (`reports/tests/other_marks.rs`); the test engine at the frame limit from its own side (`testkit/tests/frame_limits.rs`), streams across a reconnect and under floods (`stream_lifetimes.rs`), permissions under attack (`permission_attacks.rs`) and many callers at once (`racing_callers.rs`); word entry fuzzed (`words/tests/fuzz.rs`); the catalog check itself (`xtask/src/catalog_hardening.rs`); one conformance check, `wire.frame_sized_name`.
- **Fixed** (`docs/CHANGELOG.md`): a refusal quoted a name of any length, so one long name made an answer no frame could carry, and the test engine's connection then went silent for every app on it (`WireError::new` now cuts at 500 characters; the test engine answers `too_large` or drops the event); a stream dropped after a reconnect closed a newer stream with the same subscription id; streams dropped many at once were not all closed at the engine; `blobs().get` returned part of a blob when chunks ran dry; base64 with stray bits under its padding was read; a response that was both a result and an error was read as the first; typographic quote marks and backticks, a home folder spelled another way, an ID in another case, and a database's statement and connection lines came through report scrubbing; the test engine linked one folder twice under two spellings.
- **Catalog check:** a test inside a block comment is no longer counted; a test ignored without `known_failure` in its entry is reported; an entry can be `retired` with a reason, keeping its id and fingerprint taken (`tests/catalog/README.md`).
- **Open,** tests ignored (`tests/catalog/test-failures.md`, to be filed as `test-failure` issues): the three from generations 1 and 2, and three new ones: an integer past 64 bits is read as a float (`proto.sql.integer_outside_i64`), manifest names the database or a path reads differently are accepted (`proto.manifest.names_read_differently`), and a random key with few digits survives scrubbing (`reports.scrub.key_with_few_digits`).
- **Needs the owner:** this touches `isonomic-proto` (the message limit, base64 and response reading), so its pull request carries needs-master. Engines must not stop writing when one message cannot be framed; `wire.frame_sized_name` checks it.
- **Not done:** the open `test-failure` issues on the hosting service could not be read from this session (no credentials), and none was filed; the list above is the catalog's own. Nothing was run on macOS or Windows. The race in `testkit.permissions.narrowed_mid_link` was closed by reading the manifest under the lock, but 400 rounds never hit it before the fix, so that test guards the invariant more than it proves the fix.

Older entries: test campaign generations 2 and 1, and 4 Dec back to 25 Nov, in `docs/status-archive-3.md`; 16 Nov in `docs/status-archive-2.md`; 15 Nov and S0 in `docs/status-archive.md`.

## 2026-12-05 · Test campaign, generation 2

- **Catalog:** 340 entries: 57 new tests as generation 2, on top of generation 1 (60) and generation 0 (223). No id or fingerprint repeats; `cargo xtask catalog` passes. This work sits on `test/campaign-gen1`, which was not yet in main when it started.
- **New tests:** the client under backpressure, abandoned calls, a silent engine and wrong blob chunks (`client/tests/backpressure.rs`), stream routing (`client/tests/stream_routing.rs`), envelope attacks and every fixture cut short, widened or with a param replaced (`proto/tests/envelope_attacks.rs`), `proto::auth` over every fixture and any capabilities (`proto/tests/auth_invariants.rs`), laws of the pure functions (`proto/tests/laws.rs`), report leaks (`reports/tests/leaks.rs`), word entry (`words/tests/entry.rs`), the test engine under attack and under floods (`testkit/tests/engine_attacks.rs`, `connection_floods.rs`), the catalog check itself, and three conformance checks (`wire.empty_frame`, `wire.escaped_id`, `wire.token_type`).
- **Fixed** (`docs/CHANGELOG.md`): the client and an engine could each wait for the other to read, for ever; an engine that never answered `hello` held every call for ever (`Options::connect_timeout`, new); a subscription whose caller stopped waiting ran on at the engine; a caller could hear `Disconnected` while the live view still said connected; `blobs().get` joined chunks from the wrong offset or past the size; quoted text survived scrubbing after an apostrophe or around an escaped mark; an indented database log line that read like a severity was kept; a Windows backtrace path, or code under the home folder's `src`, kept the user's folder; the catalog scan missed a test whose attribute had a comment after it.
- **Found, not a bug:** an unknown field is refused in the six objects whose only key names a variant (`result`, a permission's `grant`, and so on); a second key there would be ambiguous. The list is pinned by a test.
- **Open,** tests ignored (`tests/catalog/test-failures.md`, to be filed as `test-failure` issues): the two from generation 1, and a manifest name nobody can read (zero-width, control or direction characters) is accepted.
- **Not done:** the open `test-failure` issues on the hosting service could not be read from this session (no credentials); the list above is the catalog's own. Nothing was run on macOS or Windows.
- **Changelog and status:** entries from harness at d7d8ab6 down moved to `docs/CHANGELOG-archive-3.md`; status entries from the recovery kit down moved to `docs/status-archive-2.md`.

## 2026-12-05 · Test campaign, generation 1

- **Catalog:** `tests/catalog/` holds one YAML per test (schema in its README): 283 entries, 223 existing tests as generation 0 and 60 new ones as generation 1. `cargo xtask catalog` runs in CI after the tests (Linux only). It fails on a repeated id, fingerprint or test, on an entry whose test does not exist, and on a test with no entry. `cargo xtask test-results <out>` writes pass or fail per id.
- **New tests:** hostile and truncated frames (`proto/tests/hostile_frames.rs`), property and fuzz tests with proptest (`proto/tests/properties.rs`), socket and pipe naming (`proto/tests/locate_edges.rs`), the client against a scripted engine that misbehaves (`client/tests/hostile_engine.rs`), engine invariants over every fixture request (`testkit/tests/wire_invariants.rs`), and five conformance checks (`wire.large_id`, `wire.pipelined`, `wire.split_frame`, `wire.deep_params`, `wire.ambiguous_id`).
- **Fixed** (`docs/CHANGELOG.md`): a close inside a length prefix read as a clean close; a request too deep or odd to parse was answered under id 0, so its caller waited; a frame naming its id twice was answered under the last one; floats read back off by one unit in the last place; a deep root's `/tmp` run directory depended on a trailing `/`; a canonical (`\\?\`) Windows root named another pipe; the client accepted a `welcome` for a version it never offered; one call over the frame limit dropped the connection for every app; dropping the last `Client` left the connection open.
- **Open,** tests ignored (`tests/catalog/test-failures.md`, to be filed as `test-failure` issues): a NaN SQL parameter is sent as `null`; pipe names ignore case only in ASCII.
- **Left out:** transport tests on a real Unix socket or named pipe, which rule 4 forbids here; the client's two Windows-only pipe tests still have not run on Windows.

Older entries: 4 Dec to 29 Nov, from the client on Windows back to Isonomic UI at cf92803, and 28 to 25 Nov, from permissions and kits on the wire back to Isonomic UI at 6e0c4a5, in `docs/status-archive-3.md`; 16 Nov, from the recovery kit on the wire back to the model picker, in `docs/status-archive-2.md`; 15 Nov and S0 (requests, Isonomic UI through the SDK, installing models, the agents interface and its testkit host, system.retry, conformance, sql, events, blobs, the app crate, models, tokens) in `docs/status-archive.md`.
## 2026-12-04 · The client builds on Windows

- `isonomic-client` used a Unix socket only, so it did not build for Windows. It now has `pipe_connector` (named pipe) behind `cfg(windows)`; `unix_connector` stays as it was on macOS and Linux. `locate::engine_pipe(root)` gives the engine and the window the same pipe name.
- Review fixes: the connector refuses a pipe served by another user (pipe names are machine-wide, so one could be squatted to collect tokens), and the pipe name no longer depends on `/` versus `\` or a trailing separator. The connector has two Windows-only tests (a same-user pipe carries bytes; a missing pipe fails), not yet run on Windows.
- `cargo check --target x86_64-pc-windows-gnu` passes for proto, client, testkit and conformance, and their test binaries link. They were not run on Windows: this session had no Windows runner. The app crate and examples do not build for Windows yet, because Isonomic UI's GPUI build script fails there.
- **Open, for the engine:** a named-pipe listener on Windows (the changelog entry says how). None exists in this repo, which holds no engine code.
- **Open:** `locate::default_root` has no Windows branch yet (it gives the Linux path), so on Windows the engine and the window should pass the root explicitly or set `ISONOMIC_CAPSULE_DIR` until one is agreed.
## 2026-11-29 · Ask widgets re-exported; harness at d9511fb (needs-master)

- Harness moves to d9511fb (harness #67, ask widgets, and #68, the skills loader; schema revision 1). The skills loader needed no SDK change and no skills surface is added here: the test engine's host has no skill store, so it offers none. `isonomic_proto::agents::ask` is the one place apps read the ask specs, register them from and check answers with. No wire shape was added: an ask is a client tool, and its answer rides on `tools.result`. Five fixture exchanges and tests in proto and the test engine cover it.
- The harness has no Rust types for answers (they are JSON under each spec's answer schema), so none is re-exported and none was made here.
- Labelled needs-master: it moves the pinned harness.
## 2026-11-29 · Isonomic UI at cf92803 (#70)

`UI_REF` moves to cf92803, asked for by Chat for its scoped approvals: the permission prompt gains a this-chat choice, a full preview with a diff slot and a deliberate allow key, the approval card reads its shortcut hints for the running platform, and `FormCard` and `RadialDotCycle` are new. Not purely additive on the permission prompt: `PermissionScope::Chat` is a new variant and one of the default choices, and a risky or destructive prompt is allowed only by the modified Enter (`docs/CHANGELOG.md`). Nothing in the SDK builds a permission prompt, so no SDK code changed, and every test passes on it. It rides on #59.
## 2026-11-28 · Permissions, remembered approvals and kits on the wire; harness at 67c2c14 (#59, needs-master)

Issue 2 of the tool kits build ("Tool kits: architecture v0.3"). Differences from the design are in `docs/kits-deviations.md`.

- **Built:** the `permissions` interface (grant, list, revoke, request), `remember` on `approvals.decide`, `kits` in the manifest's agents capability checked by `proto::auth`, the code `not_linkable`, `isonomic_proto::agents::kits` with the files kit specs, the client's `permissions()`, the test engine's in-memory grants with a scratch root, and three conformance checks with the token-stripping canary.
- **After review:** a manifest approved again with fewer kits drops what the app held for them (test engine, and the rule in the interface doc for the engine); `remember: session` is shown reaching the host, covering the next call in that session only; the grant's end time is `expires_at`; `agents.kits` is validated; a remembered approval without `effect` or `scope` still decodes.
- **Harness** moves to 67c2c14 (harness #61 and #62, the files kit). Schema revision stays 1. The test engine's host carries the files kit over an in-memory store: its tests show an app is offered the files tools only when its manifest names the kit and a folder is linked.
- **Waiting on a decision:** the conformance checks `permissions.revoked`, `kits.remember` and `kits.offered`. Each needs a turn in a session, and no conformance check sends input today.
- **Open, for the owner:** the design does not say how the window learns that an app called `permissions.request`, nor how the window mints the user-action token for it (`approvals.user_action` is bound to a session and an approval). Neither was invented here. The test engine records requests for tests to read and mints the token from its scripting handle.
- Labelled needs-master: it adds to the wire and moves the pinned harness.
## 2026-11-28 · Display widgets re-exported; harness at 982d9fa (#55)

- Harness moves to 982d9fa (harness #58, display widgets, schema revision 1). `isonomic_proto::agents::display` is the one place apps read the specs. The test engine answers `tools.result` on a display call `not_found`, and `FakeAgents::set_profile` tests the profile gate.
- Labelled needs-master: it moves the pinned session event schema.
## 2026-11-28 · An app asks the window for the person's token (#64)

- `AppContext::user_action(session, approval)` over a window-supplied `UserActionSource`; `ShellUserActions` for the window; the test host answers it and can refuse. Stable refusal codes `no_user_input`, `unavailable`, `engine` (with the engine's `ErrorCode`), `disconnected`. No wire change.
- The window decides at the moment of the call, so an app must call it inside the input handler and await afterwards. A kit that calls it inside a future started later will be refused in the window.
- Labelled needs-master: it is the approvals policy surface between app and window, though the wire is unchanged.
## 2026-11-27 · Harness at d7d8ab6

- Harness moves to d7d8ab6 (harness #56): a tool can decline a new session (`Tool::offered`), and the connected-app tools decline an app with nothing connected (`Connections::offered`, true by default). No harness-core change, no SDK type or wire change. Engines and windows must pin this same rev.
## 2026-11-27 · Connections follow-ups from the independent review; harness at ef14f17

- `connections().remove(id)` takes the id out of `changes()` on `done`.
- The test engine's status stream survives a lagged receiver.
- `docs/interfaces/connections.md`: credentials go only in `secret`.
- Harness moves to ef14f17 (harness #55): the connected-app tools live in harness-toolkit, and the chat preset allows them instead of `app_read` and `app_act`, which the engine was to build itself against the plan. No SDK type changes.
## 2026-11-27 · Tool server connections and the model setup (needs-master)

The orchestrator's three asks, in one change: the `connections` interface, `models.catalogue` with `models.remove`, and harness at 077909e.

- **`connections`**, shell only for every call: `list`, `add`, `sign_in`, `remove`, `tools`, the `connection` event, and the codes `connection_not_found` and `sign_in_failed`.
- **The event's subscription.** The ask said to send `connection` "on the same subscription the shell uses for `download_progress`". A download's progress comes on the subscription its own `models.download` opens, and `sign_in`'s reply opens none. So the event goes on the shell's status subscription (`system.subscribe`), the one the client always holds. Changes then reach the window whatever caused them, not only a sign-in. The client folds them into `Connections::changes()`, a watch of the newest state per id, emptied on disconnect.
- **The secret.** `ConnectionSecret` follows `RecoveryWords`: `Debug` prints `[secret]`, `Deserialize` refuses in fixed text, and `Serialize` stays transparent. `words_never_echo.rs` also sends broken `connections.add` frames holding a secret.
- **Unknown kinds.** `Server` and `ConnectionState` are `#[non_exhaustive]`, with `Unrecognized` for a newer engine's kind, so `connections.list` never fails over one.
- **`models.catalogue` and `models.remove`** are window-only calls, like the install calls. `remove` adds the codes `not_installed` and `download_running`. A remote model answers `unsupported`.
- **Harness** moves to 077909e: the chat preset allows `app_read` and `app_act`. No SDK test depended on the preset's tool list.
- **Conformance:** `connections.round_trip`, `connections.unknown_id`, `models.catalogue_local` and `models.remove_unknown`. `tokens.shell_only` and `tokens.every_interface` read the new fixtures.
- **Changelog:** the entries from stricter scrubbing back to the model picker moved to `docs/CHANGELOG-archive-2.md`, to keep the changelog under the size limit.

Not merged here: it waits for the independent reviewer.
## 2026-11-25 · Isonomic UI at 6e0c4a5

`UI_REF` moves to 6e0c4a5: the stopped run status draws a filled stop, and `ThinkingIndicator` gains `elapsed`, `finished`, `reasoning` (a keyboard disclosure), `default_expanded` and `on_toggle`. Additive only. Nothing in the SDK uses them, and every test passes on it.
