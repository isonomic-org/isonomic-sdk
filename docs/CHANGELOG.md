# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.










## Unreleased: client fix, an unread stream holds a bounded amount (#81)

**No wire change.** Every subscription's events waited in an unbounded queue, so a stream nobody read (a thread in a background tab) held every event of its session. Each stream now holds at most `MAX_QUEUED` (4,096) unread events and `MAX_QUEUED_BYTES` (4 MiB) of their frames, a bound per stream. When one more does not fit: a newer `rows_changed` or download progress replaces the unread ones that are not final; a `live_delta` is dropped; any other event first drops queued deltas, rows and progress. A stream's last event (a `stop` chunk, a download's outcome, `session_ended`) is then kept even over the bound; any other event that still does not fit makes the client close the subscription on the engine. A `SessionStream` then delivers what it holds, `SessionUpdate::Gap { after, next }` with `after` equal to `last_seq()`, and `None`; subscribing again from `last_seq()` reads on with nothing durable lost. An `EventStream` ends with `overflowed()` true; a `ModelStream` is cancelled and ends with the new `ClientError::Overflowed`. New: `Subscription::overflowed`, `queued` and `queued_bytes`, and `SessionStream::queued` and `queued_bytes`.

- **Window, apps:** a `match` on `ClientError` gains `Overflowed` (the enum is non-exhaustive). Treat a `Gap` that ends a session stream like any other gap: subscribe again from `last_seq()`. **Engine:** nothing to do beyond moving `SDK_REF`.

## Unreleased: client fix, every dropped stream is closed (#80)

**No wire change.** Dropping a `SessionStream`, `EventStream`, `LiveQuery` or unfinished `ModelStream` queued its close on the client's 64-place request queue and lost it when the queue was full, so of 300 streams dropped at once only about a hundred were closed on the engine; the rest went on sending events nobody read. A drop's close now goes on a queue of its own that never fills and never blocks the drop, and it is sent before any call made after the drop, so 2,000 streams dropped together send 2,000 unsubscribes. Closes go out even when the dropped streams held the last client handle. In the test engine, `TestEngine::wait_for_calls(method, count)` waits until that many calls of a method have arrived.

- **Engine, window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: harness at 78b8f36

**No wire change.** The harness pin moves from 5418771 to 78b8f36. The host now refuses `questions.answer` from a caller that may not decide (a View or third-party code) with `not_allowed_to_decide` and writes nothing (the test engine treats every app as first-party, so it does not produce this); in the test engine an "allow for this session" answer covers the same tool acting the same way on the same place only, and never comes back after its grant is revoked; a cancelled model stream ends even if it never yields.

- **Engine:** build on harness 78b8f36, the same commit; its grants service must pass the grants contract, where the empty session id answers from the standing grants alone. **Window, apps:** an app that answers questions keeps working; a View or third-party caller gets `not_allowed_to_decide`.

## Unreleased: a grant is judged under the current manifest

**No wire change.** The `permissions` contract now states that a grant's kit check and what it records happen together, under the manifest that is current all the while, and that approving a new manifest and dropping what it no longer names happen together too. In the test engine a `permissions.grant` (a folder link or the `web` switch) made while the shell approves a manifest without that kit no longer leaves the app holding a folder, a switch or host grants for the dropped kit: the grant either lands first and is dropped with the kit, or comes after and answers `capability_denied`. Two approvals of one app at the same time also drop kits in the order they were approved.

- **Engine:** make the kit check and the link or switch one step with respect to a manifest's replacement and narrowing (one lock, or re-check under the lock that records the grant). **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: harness at 5418771

**No wire change.** The harness pin moves from 91b1c17 to 5418771. In the test engine a session's row is written before its events reach a subscriber, so a session that just started is listed and opens; and a title step's reply is cleaned before it becomes the title (a turn header, a thinking block, a `Title:` label, quotes and list marks are dropped and one line kept, the first or the one after a lead-in ending in `:`; nothing left gives the heuristic title). A session purged while its row is being written gets none of that batch's events.

- **Engine:** build on harness 5418771, the same commit. **Window, apps:** nothing to do beyond moving `SDK_REF`.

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
