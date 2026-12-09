# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.

## Unreleased: harness at 9de6d7e

**No wire change.** The harness pin moves from 78b8f36 to 9de6d7e. In the test engine: a message, an answer or a worded decision over 8 MiB of JSON, and a client tool list or preset text over that bound, answer `bad_request`; an engine tool call that never returns is given up when its turn is cancelled; a fork whose point is missing from its parent is refused rather than taking the whole parent; an attachment's owner is checked without reading its bytes.

- **Engine:** build on harness 9de6d7e, the same commit. Its blob store may implement `BlobStore::meta` (a default reads the blob); a store that only reads can run the files contract's reading rows (`contract::run_reads`); `ScopeResolver::may_save_skills(app)` decides whether an app's sessions are offered `skill_save` (default true) — answer it from the app's manifest once skills are on the wire. **Window, apps:** nothing beyond moving `SDK_REF`.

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

## Unreleased: a message over the frame limit no longer stops the connection

**No wire change.** In the test engine, one message over the frame limit (`MAX_FRAME_BYTES`, 1 MiB) used to stop the connection's writer for good: nothing more arrived, and no later call was answered. Now nothing over the limit is written and the frames after it still go (#78, in part). A reply that does not fit is answered with `too_large` and the request's id. A model chunk that does not fit ends its stream with a `stop: error` chunk whose error is `too_large`. A durable session event that does not fit (a 1.1 MB `assistant` reply) is left out, for now: the reader sees `SessionUpdate::Gap` at its seq and the stream goes on to the turn's end; every call after it is answered. Any other event that does not fit is dropped (deltas are lossy; a `rows_changed` is replaced by the next; the rest go stale until one fits). `sessions.list` ends a page before it would pass one frame, and `next` goes on from there, so no `limit` makes it `too_large`. `TestEngine::unsent()` (new, with `isonomic_testkit::Unsent`) lists each message left out or answered in its place. `docs/versioning.md` gains "Messages over the frame limit", what every engine must do; leaving out events is marked there as interim.

**Client behaviour change.** `SessionStream::next` used to stop at a gap: after `Gap { after, next }`, every later event came out as another gap, and subscribing again from `last_seq()` met the same gap for ever. Now the event at `next` follows the `Gap`, the stream goes on, and `last_seq()` moves past the gap. To try the missing events again, open a second stream from `after`.

- **Engine:** do the same in the connection writer: never end it on one message; answer a reply that does not fit with `too_large`; end a model stream with an error chunk; leave out a session event so the next shows a gap; page `sessions.list` by bytes as well as by count; log each. **Window, apps:** expect `too_large` from any call whose answer could be large. Show a session `Gap` as an event too large to show, and carry on reading; a code that resubscribed from `last_seq()` on a gap no longer re-reads the missing events (use `after`).

## Unreleased: test engine fix, slow calls, dropped apps and revoked streams

**No wire change.** Three places where the test engine behaved unlike an engine. A call on an interface slowed with `TestEngine::slow` is answered from a task of its own, so it holds only the calls behind it on the same interface; calls on one interface stay in order, and with nothing slowed every call on a connection is answered in the order sent. `go_offline` tells the agent host that each app on a dropped connection went, so an open client tool call leaves its session `awaiting_client`; the app is back with its first call on a new connection. `revoke_all` stops every stream its tokens opened: a model stream with a last chunk `stop: cancelled`, any other by sending no more events (the client sees no end for those today). `docs/interfaces/apps.md` and `docs/conformance.md` now say an engine stops a revoked token's streams, and that an app should treat a revoke as the end of what it opened.

- **Engine:** stop a token's streams when it is revoked, as above, and tell the session host an app went when its last connection drops. **Window, apps:** a test that slows one interface no longer waits on it for calls to others.

## Unreleased: reports scrub every field, secrets by name and shape

**No wire change.** `Report::to_json` now scrubs the whole document, `extra` and its nested values included, along with the component, tab, product and system fields; only `format`, `id`, numbers and commit pins stay as given. `extra` can no longer replace `format`, and supplies `id` only when the report has none. Whatever sits under a secret's name (`password`, `apiKey`, `X-Api-Key`, `Authorization`, `Set-Cookie`, `access_token`, `PIN`, `card_number`, `database_url`, …: any case, matched by word, look-alike letters included; `key`, `session`, `seed` and the like only as the whole name) becomes `[key removed]`, and a number or list there becomes that string. Every string also loses: PEM blocks (across lines of a list too), URL credentials and query values, the value after a secret's name in text, the rest of an `Authorization` or `Cookie` line, bearer keys, JWTs, app tokens (`tok-…`), user actions (`ua-…`), access key ids, long hex and mixed-case keys, emails (`[email removed]`), other home folders (`/home`, `/var/home`, `/root`, `C:\Users`), and the person's user name (`[name removed]`). Model names and token counts (`max_tokens`, `prompt_tokens`, …) stay readable; header lists (`["Cookie", "…"]`) and name-value objects lose secret values; `--password …`, `pin=…` and `mysql -p…` lose theirs; a home folder under a longer path (`/mnt/c/Users/<name>`, `\\?\C:\Users\<name>`) loses the user name. Field order is unchanged, and two names that scrub alike are both kept; a name is judged as written and once scrubbed, never by a marker. The rules repeat until nothing changes, so scrubbing is idempotent; text in any script is handled and time grows linearly. New public items: `secrets::{secret_key, token_count, digits, pairs, key_char, token_shaped, SECRET_WORDS, SECRET_PARTS, WHOLE_NAMES}`, `scrub::{value, object, PASSES, EMAIL_REMOVED, NAME_REMOVED}`, and the feature `preserve-order`. The rules are in `docs/reports.md`.

- **Window, engine:** nothing to do beyond moving `SDK_REF`; a report written before shows fewer values after. Code that put a value into `extra` expecting it written as given gets it scrubbed, and a number under a secret's name comes out as the string `[key removed]`.

## Unreleased: a named model no longer skips the preset's title model check

**No wire change; a call the rules already refused is now refused.** `sessions.create { model }` on a preset the app stored itself now also checks that preset's `title_model` against the manifest (a remote one only with `remote`; it must run too), as `sessions.create` without `model` always did. A named model replaces the preset's `[model] id`, which then never runs and is not checked, but the title step still runs on `title_model`; before, naming a model skipped that check, and the title step could run on a title model the manifest does not allow. A `title_model` is checked even on a hardware profile where the title step would not use it, since the profile can change. New: `proto::auth::session_models` lists every model a session may run on (the named model, or else the preset's `[model] id`, then its `title_model`), for the engine to check each with `authorize_model`. One new fixture pair, id 218 in `agents-2.jsonl`.

- **Engine:** before creating the session, check every model `session_models` lists with `authorize_model` (and that each runs), and refuse with `capability_denied`. Read the models from the same preset version the session is created on, so a `presets.put` in between cannot bring in an unchecked `title_model`. **Window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: calls time out, and an oversized call fails alone (client fix)

**Client only, no wire change.** A call over the frame limit (`MAX_FRAME_BYTES`, 1 MiB once encoded) used to close the connection: every stream ended, every call in flight failed `Disconnected`, and the client reconnected. It now fails alone with the new `ClientError::TooLarge { bytes, limit }`; nothing is written and the connection stays up (#83). A call whose reply never came used to wait for as long as the connection lasted. It now fails with the new `ClientError::TimedOut` after `Options::call_timeout`, 30 seconds by default (`DEFAULT_CALL_TIMEOUT`); `None` waits as before. Calls that may rightly take longer wait with no limit by default (`waits_long`): `models.stream`, `models.embed`, `models.download`, `models.provider_add`, `connections.add`, `identity.kit_export` and `identity.kit_restore`. `Client::with_call_timeout` and `AppClient::with_call_timeout` give a handle a timeout for every call through it, those included. A reply that arrives after the timeout is dropped; one that opens a subscription is closed again, as for a caller that gave up, if it comes within ten timeouts; after that the call is forgotten. Only the reply is timed: subscriptions never time out (#79). `Options` is now `#[non_exhaustive]`, with setters `with_reconnect_min`, `with_reconnect_max` and `with_call_timeout`.

- **Engine:** nothing to do; a reply that takes longer than 30 seconds now reaches a client with the default options as `TimedOut`. **Window, apps:** build `Options` with `Options::new(name)` and the setters; a struct literal no longer compiles. Expect `TooLarge` and `TimedOut` where `ClientError` is matched; make a call known to take long, such as a large query, through `with_call_timeout`.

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

Earlier entries: from the harness at 91b1c17 back to a stream from before a reconnect in `docs/CHANGELOG-archive-4.md`; older ones in `docs/CHANGELOG-archive-3.md`, `docs/CHANGELOG-archive-2.md` and `docs/CHANGELOG-archive.md`.
