# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.










## Unreleased: blocked-name check and size exemptions in the shared Rust CI (CI only)

**No code or wire change.** `rust-ci-shared.yml` takes a new optional input `size-exempt`: shell globs of files the size limit skips, such as generated ABIs; names are still checked (#121). The `ui` checkout now names the repository by its current name, `isonomic-ui-kit`, still into `../isonomic-ui`. It also takes two optional inputs, `blocked-names` and `blocked-names-exempt`. The job `rust / file sizes and names` gets a step, "No blocked names in files, commits or the pull request", that fails when a listed name appears in a tracked text file, a commit or the pull request's title, body or branch; the list holds only each name's length and SHA-256 (format in `docs/ci.md`). With `blocked-names` empty, the default, the step prints a notice and passes, so callers that pass neither input see no change. The comment on the rust-toolchain pin now gives that commit's real date; the pin is unchanged.

- **Engine, window, apps:** nothing to do; to use the check, move the pin in `ci.yml` to this commit and pass `blocked-names`.

## Unreleased: harness at 91b1c17; the shell's purge restarts an app's meter

**No wire change.** The harness pin moves from d9511fb to 91b1c17. In the test engine the shell's purge now also restarts the app's usage meter and clears its record, revoking a grant clears the session approvals that rested on it, a client tool result that arrives before its call is dispatched is now taken rather than dropped, and the host's new invalid-input refusal (an empty message, a bad title) answers `bad_request`. A client tool call other than an ask now times out after the preset's `client_timeout_ms` (60000 by default) even while the app is connected, and a later `tools.result` is dropped; `tools.register_client` also refuses names kept for computer control; a model name over 200 bytes or holding a control character answers `model_unavailable`. New: `FakeAgents::set_app_token_limit` sets a per-app token limit.

- **Engine:** build on harness 91b1c17, the same commit, so harness-core is loaded once; its file service must pass the files contract's new `changed_since` row. The re-exported `agents::Access` gains a field `also: Vec<Scope>`; code that builds it with a struct literal adds `also: vec![]`. **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: fixture files are size-checked and may be split (#94)

**No wire change.** The size check in `rust-ci-shared.yml` now covers `*.jsonl`. `agents.jsonl` was over the 20 KB limit, so its lines from id 123 on moved, unchanged and in order, to `agents-2.jsonl`; a full fixture file goes on as `<interface>-2.jsonl`. `cargo xtask frozen-fixtures` now compares the fixture lines themselves rather than a diff: every line of the `*.jsonl` files directly in each `fixtures/v<N>/` at the base must still be in that folder's `*.jsonl` files, byte for byte (a `\r` included) and as often as before, so a line may move between files there and nothing else. It reads files as stored, whatever `.gitattributes` says, and counts only regular files. A test keeps the fixture folder to `*.jsonl` files only, and the conformance token check and the ask test read every agents file.

- **Engine, window:** code that reads `agents.jsonl` by name reads `agents-2.jsonl` too. **Other repositories:** the shared size check covers `*.jsonl` from this commit on, once they move their pin.

## Unreleased: the test engine links Windows folders and refuses ended subscriptions (test engine fix)

**Test engine only, no wire change.**

- `permissions.grant` linked no folder on Windows, because every absolute Windows path starts with its drive. A leading drive is now accepted; the folder must still be strictly inside the scratch root, with no `.` or `..`.
- Unsubscribing from a subscription that had already ended on its own, such as a session stream after the shell purged its session, answered `unsubscribed`. It now answers `unknown_subscription`, as the interface says.
- **Engine, window:** nothing to do. **Apps:** a test that unsubscribed from an ended stream and expected success now gets `unknown_subscription`.

## Unreleased: a short artifact read is refused (client fix)

**Client only, no wire change.** `Agents::artifact` returned what it had read when a chunk came back empty before `meta.bytes`. It now fails with `UnexpectedReply`, as `Blobs::get` does; an empty artifact still reads as empty.

- **Engine:** answer `artifacts.get` with bytes until `meta.bytes`. **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: shared Rust CI as one reusable workflow (CI only)

**No code or wire change.** The shared checks move to `.github/workflows/rust-ci-shared.yml`, which other repositories call at a fixed commit of this repository instead of keeping a copy of `rust-ci.yml`; this repository calls it directly and drops its `rust-ci.yml`. Check names stay `rust / fmt, clippy, test (ubuntu-latest)`, `rust / file sizes and names` and `rust / dependency licences`. Callers pass each deploy key by name, and every key is optional. The input `id` is now `account`: it checks out isonomic-account into `../isonomic-id` at `ID_REF`. The caller template and migration steps are in `docs/ci.md`.

- **Engine, window, apps:** replace `ci.yml` with the template in `docs/ci.md` and delete `rust-ci.yml`, in its own change; nothing to do when moving `SDK_REF`.

## Unreleased: dropping the last client closes the connection (client fix)

**Client only, no wire change.** When the last `Client` handle was dropped, the client let go of the write half of the connection but its reader kept the read half, so the connection stayed open, with its subscriptions, until the engine next sent something. The reader now stops with the connection, and the engine sees it close at once.

- **Engine:** nothing to do; a connection's subscriptions end when it closes, as before. **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: SQL numbers stay exact or are refused (#91, needs-master)

**Proto and client.** `SqlValue` no longer changes a number on the way through. A whole number from 2^63 up to 2^64 - 1 used to decode as a rounded `Float`; it now fails to decode. A NaN or infinite `Float` used to encode as `null`; it now fails to encode, and the client answers that call with the new `ClientError::Unencodable`, sends nothing and keeps the connection. A live-query update carrying an out-of-range integer is skipped, not delivered. Every other value, and every fixture line, encodes and decodes as before. The doc rule on floats now says what is written: a decimal point or an exponent (`1e+20`).

`ClientError` is now `#[non_exhaustive]`, so later variants do not break callers; a `match` on it needs a `_` arm.

- **Engine (and any app that writes SQL values itself, chat included):** send a SQL number outside the signed 64-bit range (a large `numeric` or an unsigned value) as text, and never NaN or infinity. **Window, apps:** add a `_` arm where `ClientError` is matched, and expect `ClientError::Unencodable` from a call whose params hold NaN or infinity.

## Unreleased: Isonomic UI at 07898bc (press states, text lines, invalid fields)

**Wire:** no change.

**For Chat and the window:** move `../isonomic-ui` to `07898bc54e36dcbf703e6081809970738764e209`, the commit in `UI_REF`. Isonomic UI is now GPL-3.0-or-later, like this repository. New for apps, through `isonomic_app::ui` and `isonomic_app::extra`:
- Hover and press states and the pointing-hand cursor on every pressable control. Your own pressables get them with `base::PressableExt` (with `pressable_cursor` and `grab_cursor`) and `component::PressTintExt` (with `press_fills`).
- Underlines (solid, dotted, wavy) and strikes over byte ranges of a text leaf, each in its own colour: `base::text::editor_host::collect_leaf_geometry_with_lines` with `TextLine` and `TextLineKind`. `collect_leaf_geometry` is unchanged and draws none.
- `.invalid(bool)` on number input, select and date picker, as on input and textarea.
- Spell checking in inputs, textareas and the editor; suggestions under a text field; whole-line decorations and a gutter style in the code editor; selection across blank lines.
- Many new components in `extra` (agent diagrams, run cards, charts, chat thread and conversation list, gallery screens).

No SDK code, test or example needed a change. hello-app and every test pass on it.

## Unreleased: a short or misplaced blob read is refused (client fix)

**Client only, no wire change.** `Blobs::get` returned whatever it had read when a chunk came back empty, even short of the blob's `size`, and did not check that a reply was for the offset it asked, so an engine that ignored `offset` gave repeated bytes as success. It now fails with `UnexpectedReply` when a reply's `offset` differs from the one asked, its bytes would run past `size`, or the read ends short. The offset and overrun checks match reading an artifact.

- **Engine:** answer `blobs.get` from the `offset` asked, with bytes until `size`. **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: schema names are checked, and a schema has one owner (behaviour change for manifests)

**No wire change.** `Manifest::validate` now also refuses, with `invalid_manifest`: a schema name that does not start with a lowercase letter or is over 63 bytes; a name the engine keeps for itself (`public`, `information_schema`, `isonomic`, and anything starting `pg_` or `isonomic_`); the same schema declared twice; and any of these in `capabilities.sql.schemas`. The new `Manifest::check_owners(granted)` refuses a manifest that declares a schema another app already owns; granting the same app again is unaffected. `proto::auth::authorize_schema` answers `bad_request` when the shell names a malformed schema. The test engine applies all of this in `apps.grant`.

- **Engine:** call `check_owners` with every granted manifest before `apps.grant` issues a token, and keep the first owner of each schema. **Window, apps:** check that your manifests' schema names still pass `validate`.

## Unreleased: a welcome for another version is refused (client fix)

**Client only, no wire change.** The client offers version 0 in `hello` but accepted a `welcome` naming any version. It now treats a `welcome` for a version it did not offer as a failed attempt: it does not report connected, and retries with its usual backoff.

- **Engine:** answer `welcome` only with a version from `hello`. **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: the Unix connector checks who serves the socket (client)

**Client only, no wire change.** `unix_connector` now checks, before sending anything, that the process serving the engine socket runs as the same user, and refuses the connection with `PermissionDenied` otherwise, as `pipe_connector` already does on Windows. The socket can live in a shared temporary directory when the engine's root is deep.

- **Engine:** run as the person's own user. **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: the handshake has a time limit (client fix)

**Client only, no wire change.** An engine that accepted the connection and never answered `hello` (starting, hung, or not an engine) held every call for ever. Connecting and the handshake now get five seconds; after that the attempt counts as failed, waiting calls fail with `Disconnected`, and the client retries with its usual backoff.

- **Engine:** answer `hello` within five seconds of accepting. **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: only status events reach the live view (client fix)

**Client only, no wire change.** An event for a subscription the client did not know (a stream already dropped, a cancelled subscribe, one it never opened) was taken for a status event: `service_status` changed `Live.system`, and `connection` was written into `connections().changes()`, which could bring back a connection that `remove` had just taken out. The client now keeps the status subscription's id from its `subscribed` reply and drops events for any other unknown id.

- **Engine:** send status events under the subscription id named in the `subscribed` reply, as the interface already says. **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: a subscribe given up on is closed on the engine (client fix)

**Client only, no wire change.** When the caller of a subscribing call gave up after the request was sent (a `timeout`, a `select!`, a view closed while it loads), the engine still opened the subscription and nothing ever closed it, so a live query kept running for the life of the connection. The client now closes it as soon as the reply arrives: `events.unsubscribe`, `sql.unsubscribe`, `sessions.unsubscribe`, `system.unsubscribe` or `models.cancel`, under the same token. Downloads are left running, as before: the engine owns them.

- **Engine, window, apps:** nothing to do beyond moving `SDK_REF`. An engine may see an unsubscribe right after the subscribe it answered.

## Unreleased: a stream from before a reconnect no longer ends a newer one (client fix)

**Client only, no wire change.** Subscription ids are numbered per connection, so after a reconnect a new stream can get the id an old one had. Dropping the old `EventStream`, `LiveQuery`, `SessionStream` or `ModelStream`, or calling `ModelStream::cancel` on it, sent its unsubscribe or cancel on the new connection and ended the new stream, which on the window's shared connection could be another app's. Each subscription now remembers the connection it was opened on, and its unsubscribe or cancel is sent only there; once that connection is gone the call is dropped (`cancel` answers `Disconnected`). This also covers an unsubscribe queued while the client was reconnecting.

- **Engine, window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: session purge is the shell's alone (behaviour change for apps)

**Behaviour change, version 0:** an app can no longer purge its own sessions, and so can no longer reset its own budget.

**Wire (no shape changed):** `sessions.purge` is now refused to every app token with `capability_denied`, whether it names no app, the app itself or another one. Before, an app could purge its own sessions. A purge also clears the app's usage meter and the record of what it did, so an app that could purge itself could reset its own budget; only the window purges now, naming the app. There is no separate budget-reset call: the purge is the reset. Four new fixture lines in `agents.jsonl` (lines 123-126, ids 208 and 209) show the refusal. **Superseded:** the id 89 pair (lines 19-20, an app-token purge answered with `purged`) stays byte for byte, since fixture lines are frozen, but lines 123-126 supersede it: an engine now refuses that request.

- **Proto:** `Call::window_only()` includes `sessions.purge`, so `proto::auth::authorize` refuses it for `Caller::App`. The shell must still name the app (`bad_request` otherwise).
- **Client:** `Agents::purge(app)` is for the shell: `client.agents().purge(Some(app))`. On an app's client it now answers `capability_denied`.
- **Test engine:** refuses it through the same check. Its pinned host does not yet restart the usage meter on a purge; the reset is the engine's to do. Tests purge with `engine.client().agents().purge(Some(app))`.
- **Conformance:** `tokens.shell_only` now holds the `agents` capability too and sends `sessions.purge` with no app, its own name and another app's; `agents.purge_own` is renamed `agents.purge_shell_only` and expects the app's own purge refused and the shell's to work; every `agents.` check cleans up through the shell. New: `agents.purge_names_app` sends the shell's `sessions.purge {}` and expects `bad_request`.
- **Engine:** refuse `sessions.purge` to app tokens (`proto::auth` does it) and purge only for the shell, with the harness host that makes purge shell only (harness #72). Run `tokens.shell_only`, `agents.purge_shell_only` and `agents.purge_names_app`.
- **Window:** call `sessions.purge { app }` yourself when the person removes an app or clears its history. **Chat and other apps:** drop any call to `agents().purge`; ask the window instead.

## Unreleased: the harness is fetched over HTTPS

- **Build:** `harness-core`, `harness-host` and `harness-toolkit` now come from `https://github.com/isonomic-org/isonomic-harness.git`, at the same commit as before (d9511fb). No key is needed to build. No type or wire change.
- **Engine, window and apps:** when moving `SDK_REF` to this commit, spell the harness URL the same way in your own `Cargo.toml`. A different spelling makes cargo build two copies of `harness-core`, whose types do not match.
- **CI:** the shared workflow has no `harness` input any more, and its `sdk` input needs no secret.

## Unreleased: remote model providers with the person's own key (needs-master)

**Wire:** additive; the protocol stays at version 0. Three `models` methods, shell only: `models.providers {}` answers `providers [ModelProvider]`; `models.provider_add { name, key?, format, url, secret }` answers `provider ModelProvider`; `models.provider_remove { id }` answers `done {}`. `format` is `chat` or `messages`. New error codes `provider_not_found` and `provider_refused`. New fixture lines in `models.jsonl` (ids 210 to 217). See `docs/interfaces/models.md`, Remote providers.

- **Proto:** `isonomic_proto::providers` (`ModelProvider`, `AddProvider`, `RemoveProvider`, `ProviderFormat`, `ProviderState`). The key travels as a `ConnectionSecret`: redacted `Debug`, fixed-text decode errors. `Call::installs_models` covers the three calls, so `proto::auth` refuses them to every app token.
- **Client:** `client.models().providers()`, `add_provider(..)`, `remove_provider(id)`.
- **Test engine:** keeps providers in memory and calls nothing; one added is `ready` with the remote model `<id>/chat-remote`, and remote models are on from then.
- **Conformance:** `models.provider_unknown`.
- **Engine:** answer the three methods. Check the key by listing the provider's models, keep it in the key store only, list the models as `remote` under `<provider id>/<model id>`, and serve `models.stream` and sessions on them for callers whose manifest has `remote: true`.
- **The window:** Settings lists providers, adds one (a name, a format, a base URL and the pasted key) and removes one. Show `provider_refused` messages as given. Never keep or log the key.
- **Chat and other apps:** nothing to call. With `remote: true` in the `models` capability, `models.list` carries the remote models; name one in `sessions.create { model }` or `models.stream`.

## Unreleased: a Windows transport for the client

**Wire:** unchanged. Only how the bytes travel changes, and only on Windows.

- **Client:** `pipe_connector(name)`, behind `cfg(windows)`, connects over a named pipe and waits briefly while every pipe instance is busy. Before sending anything it checks that the pipe's server runs as the same user, and fails with `PermissionDenied` otherwise, since anyone on the machine can create a pipe name first. `unix_connector` is unchanged on macOS and Linux, and now exists only on Unix.
- **Proto:** `locate::engine_pipe(root)` names the pipe, `\\.\pipe\com.isonomic.engine-<hash>`, from the Capsule root (ASCII case ignored, `/` read as `\`, trailing separators dropped). Pure, so it builds and is tested on every platform; the name is frozen by a test.
- **Engine:** on Windows, listen on `engine_pipe(root)` with `tokio::net::windows::named_pipe::ServerOptions`: `first_pipe_instance(true)`, `reject_remote_clients(true)`, access limited to the user, and a new instance opened before each accepted one is served. No listener lives in this repo.
- **Window:** on Windows, connect with `pipe_connector(engine_pipe(root))`.
