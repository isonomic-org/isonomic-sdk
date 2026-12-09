# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.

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

## Unreleased: the test engine's user-action tokens match the contract

**No wire change.** The test engine now mints a user-action token only for an approval that is pending in that session and that the named decider (the app, or the shell) can see; otherwise `approvals.user_action` answers `not_found`, as `docs/interfaces/agents.md` describes. Its tokens are opaque: one cannot be worked out from the app, session and approval ids, so only a token the window was given decides. A token is spent by the first decision it is good for, and every token for an approval is void once it is no longer pending, whether someone decided it or it ended with a cancel, a timeout or a purge. `FakeAgents::user_action` follows the same rules and returns a token that decides nothing when there is nothing to mint. `FakePermissions::user_action` tokens are opaque too.

- **Engine:** answer `approvals.user_action` with `not_found` for an approval that is not pending or that the named decider cannot see (fixture pair id 231 in `agents-2.jsonl`). **Window:** nothing to do. **Apps:** a test that minted for an approval before it was pending mints once it is.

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

Earlier entries: from SQL numbers staying exact back to a stream from before a reconnect in `docs/CHANGELOG-archive-4.md`; older ones in `docs/CHANGELOG-archive-3.md`, `docs/CHANGELOG-archive-2.md` and `docs/CHANGELOG-archive.md`.
