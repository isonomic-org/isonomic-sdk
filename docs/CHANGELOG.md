# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.

## Unreleased: `context_exceeded` for input over a model's context (needs-master)

**Additive.** Input over what a model takes had no code of its own and came back as `model_unavailable`, which reads as transient. New error code `context_exceeded`: the input (or the reply so far) is over the model's context or input limit; not retryable as is. A `models.stream` whose messages are over the context and a `models.embed` input over its limit answer it; a reply that runs past the context ends with a last chunk `stop: error` whose `error` has it. `too_large` keeps its meaning for a reply or chunk that does not fit one frame. A client from before this decodes the code as `unrecognized`. Three new fixture lines in `models.jsonl` (ids 240 and 241, and the chunk on subscription 40). The test engine gains `FakeModels::limit_input(model, Some(max_chars))`. In the client, the refusal is `ClientError::Engine` with code `ContextExceeded`; mid-stream, `ModelStream::next` returns `Ok(chunk)` with `chunk.error` set, and `ModelStream::text` turns that into `ClientError::Engine`.

- **Engine:** answer input over a model's context with `context_exceeded`, not `model_unavailable`: before the stream when it can tell, as the error chunk otherwise. **Window, apps:** treat `context_exceeded` as final for that input: shorten it (drop old turns, split the text) or offer a model with a larger context; do not retry as for `model_unavailable`.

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

Earlier entries: from the harness at 5418771 back to a stream from before a reconnect in `docs/CHANGELOG-archive-4.md`; older ones in `docs/CHANGELOG-archive-3.md`, `docs/CHANGELOG-archive-2.md` and `docs/CHANGELOG-archive.md`.
