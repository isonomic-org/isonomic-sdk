# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.










## Unreleased: test campaign generation 3, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture changes. Two things are read more strictly (below): base64 that no encoder writes, and a response that is both a result and an error.

- **`WireError::new` cuts a message at `MAX_MESSAGE_CHARS`** (500 characters, then `…`). A refusal names what it refuses (`app … may not use model …`, `no blob …`), and the caller chose that name: a name nearly a frame long made an answer too large to frame. `proto::auth` refusals and every engine message built with `WireError::new` are covered. An error read off the wire is not cut.
- **Test engine, answers that do not fit a frame:** its writer stopped at the first message it could not frame, and the connection went silent for every app on it. Now such an answer is `too_large` under the same id, and such an event is not delivered (events are at most once). A shell publish exactly as large as a frame was enough: the event's envelope is longer than the request's once the subscription id has more digits.
- **Client, a stream dropped after a reconnect:** dropping a stream opened on an earlier connection sent its `unsubscribe` or `cancel` on the new one, where an engine that numbers subscriptions per connection has given the same id to another stream of the same app. That stream stopped, silently. A dropped stream is now closed only on the connection that opened it.
- **Client, many streams dropped at once:** closes went through the call queue without waiting and were lost when it was full (64): of 300 streams dropped together, 236 ran on at the engine. Closes now have their own queue with no limit.
- **Client, `blobs().get`:** a chunk with nothing in it before the blob's size is reached is `ClientError::UnexpectedReply`. Before, the bytes so far came back as the whole blob.
- **Proto, base64:** `blobs::decode` refuses text whose padding hides bits that are not zero (`aGl=` for `aGk=`): one byte string has one spelling. Every encoder writes the canonical one.
- **Proto, `lenient::decode_server`:** a response that names both `result` and `error`, or one of them twice, is `UnreadableResponse` for its id. Before, the first of the two was taken.
- **Reports, quote marks:** `scrub::quoted` knows the backtick and the typographic marks (`“ ”`, `„ “`, `‘ ’`, `« »`, `‹ ›`, `「 」`), listed in `scrub::MARKS`. A database or a system that speaks another language quotes values with them, and they came through.
- **Reports, the home folder:** it becomes `~` when given with a separator at its end, and where a line spells it with the other separator, the other drive-letter case, or `%20` for a space. Before, `/Users/ana/` as the home folder left `/Users/ana` in place.
- **Reports, the person's ID:** removed with its prefix in any case, and whole when it holds dots, colons or percent escapes.
- **Reports, `filter::database_log`:** `LOG` lines that carry a statement, its duration or who connected (`statement:`, `execute …:`, `duration:`, `connection authorized: user=…`, `disconnection:`) are dropped. A database set to log them put the person's statements and user name in the report.
- **Test engine, permissions:** one folder linked under several spellings (`Design/`, `./Design`) is one folder; and a folder linked while a manifest without the `files` kit is approved is never kept.
- **Conformance:** one new check, `wire.frame_sized_name` (`docs/conformance.md`).
- **Tests:** 39 new catalog entries as generation 3. `cargo xtask catalog` no longer counts a test inside a block comment, reports a test that is ignored without `known_failure` in its entry, and reads `retired` (`tests/catalog/README.md`). Three more bugs are open and their tests ignored (`tests/catalog/test-failures.md`): an integer past 64 bits is read as a float, manifest names the database or a path reads differently are accepted, and a key with few digits survives scrubbing.
- **Engine:** move `SDK_REF` and run the conformance checks. An engine that answers with `WireError::new` passes `wire.frame_sized_name` with no change; one that writes its own messages must keep them inside a frame, and must not stop writing when one message cannot be framed. Scrubbed reports change as above.
- **Window:** nothing to do. Scrubbed messages change as above.

## Unreleased: test campaign generation 2, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture changes.

- **Client, writing and reading at once:** the client kept its reader waiting while it wrote a call. An engine that answers what it has read before it reads on (the test engine does, once its queue is full) then waited on the client, and the client on it, for ever: a backlog of answers larger than the transport holds, and one call larger than its buffer, were enough. The client now routes answers while it writes.
- **Client, `Options::connect_timeout`** (new field, 10 s by default): how long one attempt may take to connect and be welcomed. An engine that accepted the connection and never answered `hello` held every call for ever; now calls fail with `Disconnected` when the limit runs out, and the client tries again. Code that builds `Options` with `Options::new` needs no change.
- **Client, abandoned subscriptions:** when a caller stops waiting for a call that opens a subscription (its future is dropped), the client now closes what the reply opened, with `events.unsubscribe`, `sql.unsubscribe`, `models.cancel`, `sessions.unsubscribe` or `system.unsubscribe`. Before, the subscription ran on at the engine with nobody listening: a model stream to its end. A download is left running, as before.
- **Client, the live view:** when the connection drops, the view says disconnected before the pending calls fail. Before, a caller could hear `Disconnected`, read a view that still said connected, try again at once and fail again.
- **Client, `blobs().get`:** a chunk that is not at the offset asked for, or that runs past the blob's size, is `ClientError::UnexpectedReply`. Before, the client joined whatever came and returned the wrong bytes. Artifacts already had this check.
- **Reports, `scrub::quoted`:** for each kind of quote mark, everything from the first on the line to the last is removed; marks are no longer paired up. Pairing left quoted text in a report when an apostrophe came before it (`can't read 'Lisbon'` kept `Lisbon`) or an escaped mark was inside it (a string printed with `{:?}`). Lines with one quoted value read as before; lines with several lose the text between them (`docs/reports.md`).
- **Reports, `filter::database_log`:** an indented line continues a statement and is dropped even where it reads like a severity (`\tdear diary ERROR:  …`).
- **Reports, `backtrace::short_path`:** a path with `\` separators is cut to its crate like any other; before, a Windows path came through whole, user folder included. Code kept in the home folder's own `src` (`/home/ana/src/x/build.rs`) no longer names the home folder.
- **Conformance:** three new checks, `wire.empty_frame`, `wire.escaped_id` and `wire.token_type` (`docs/conformance.md`).
- **Tests:** 57 new catalog entries as generation 2 (`tests/catalog/`). `cargo xtask catalog` now finds a test whose attribute has a comment after it. One more bug is open and its test ignored: a manifest name nobody can read is accepted (`tests/catalog/test-failures.md`).
- **Engine:** move `SDK_REF` and run the conformance checks; an engine that reads frames with `isonomic_proto::lenient` passes the new ones with no change. One that treats a `token` that is not text as no token fails `wire.token_type`. Scrubbed messages and backtraces change as above.
- **Window:** nothing to do. A view that drops a pending `subscribe`, `live` or `stream` call no longer leaves it running. Scrubbed messages change as above.

## Unreleased: test campaign generation 1, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture changes. What changes is how the shared reading code treats broken frames, and how the client treats a broken engine.

- **Proto, `io::read_frame`:** a stream that ends inside a frame's length prefix is now an `UnexpectedEof` error, as inside the body; only a close before the first byte is a clean `Ok(None)`.
- **Proto, `lenient::decode_client`:** when a request does not decode, its `type`, `id` and `method` are read alone and the rest is skipped unparsed. A request whose params nest past the parser's depth limit, or hold a number out of range or a lone surrogate, is now `Rejected` under its own id (`bad_request`) instead of `Garbage` under id 0, which left the caller waiting. A frame naming `id` or `method` twice is now `Garbage`, never answered under either id. `decode_server` does the same, so an unreadable response still fails its call.
- **Proto, floats:** serde_json's `float_roundtrip` is on, so an `f64` (a SQL value, a JSON payload number) reads back bit for bit; before, some read back one unit in the last place off.
- **Proto, `locate`:** the `/tmp` run directory of a deep root is the same for `/a/b`, `/a/b/` and `/a//b` (roots in normal form keep their directory). `engine_pipe` reads a verbatim `\\?\C:\…` or `\\?\UNC\…` root, as `std::fs::canonicalize` gives on Windows, as the plain root. Frozen names are unchanged.
- **Client:** a `welcome` for a version the client did not offer is refused, and the client tries again. A call too large to frame fails alone with `ClientError::Engine` code `too_large`; it used to drop the connection for every app. Dropping the last `Client` handle now closes the connection; the reader task used to keep it open.
- **Conformance:** five new checks, `wire.large_id`, `wire.pipelined`, `wire.split_frame`, `wire.deep_params` and `wire.ambiguous_id` (`docs/conformance.md`).
- **Tests:** the test catalog (`tests/catalog/`, one YAML per test) and `cargo xtask catalog`, run by CI. Two bugs are open and their tests ignored: `tests/catalog/test-failures.md`.
- **Engine:** move `SDK_REF` and run the conformance checks; an engine that reads frames with `isonomic_proto::io` and `lenient` passes the new ones with no change. One that answers a deeply nested request with id 0 fails `wire.deep_params`.
- **Window:** nothing to do. A call over the frame limit now fails with `too_large` instead of `Disconnected`.

## Unreleased: a Windows transport for the client

**Wire:** unchanged. Only how the bytes travel changes, and only on Windows.

- **Client:** `pipe_connector(name)`, behind `cfg(windows)`, connects over a named pipe and waits briefly while every pipe instance is busy. Before sending anything it checks that the pipe's server runs as the same user, and fails with `PermissionDenied` otherwise, since anyone on the machine can create a pipe name first. `unix_connector` is unchanged on macOS and Linux, and now exists only on Unix.
- **Proto:** `locate::engine_pipe(root)` names the pipe, `\\.\pipe\com.isonomic.engine-<hash>`, from the Capsule root (ASCII case ignored, `/` read as `\`, trailing separators dropped). Pure, so it builds and is tested on every platform; the name is frozen by a test.
- **Engine:** on Windows, listen on `engine_pipe(root)` with `tokio::net::windows::named_pipe::ServerOptions`: `first_pipe_instance(true)`, `reject_remote_clients(true)`, access limited to the user, and a new instance opened before each accepted one is served. No listener lives in this repo.
- **Window:** on Windows, connect with `pipe_connector(engine_pipe(root))`.

## Unreleased: ask widgets re-exported; harness at d9511fb (needs-master)

**Wire:** no new method, reply, event or field, and the protocol stays at version 0. An ask is a client tool: its call is a `tool.call` of kind `client`, and its answer is the `content` of `tools.result`. New fixture lines in `agents.jsonl` (ids 203 to 207) show an ask registered, called, answered, skipped, answered in text, unreadable (`ask.unreadable`) and refused (`ask.invalid`).

- **Harness:** `harness-core`, `harness-host` and `harness-toolkit` move to d9511fb (harness #67, ask widgets, and #68, the skills loader, which adds nothing to the SDK yet). The session event schema stays at revision 1; the `chat` preset is version 8 and lists four ask tools.
- **Proto:** `isonomic_proto::agents::ask` re-exports harness-core's `ASK_SPECS`, `AskSpec`, `ask_spec`, `ask_tool_spec`, `validate`, `validate_answer` and `AskError` (`docs/interfaces/agents.md`, Ask widgets). The answer has no Rust type in the harness: it is JSON, checked by `validate_answer`.
- **Chat and the window:** register the asks you can show from `ask_tool_spec` with `tools.register_client`; return the person's answer as one JSON text block. `ask_time_slot` takes `booked_minutes`; the three typed asks are answered typed or with `text`, never both.
- **Engine:** pin harness d9511fb with this SDK_REF. Nothing new to serve.

## Unreleased: Isonomic UI at cf92803 (the permission prompt's choices; #70)

**Wire:** no change.

**For Chat and the window:** move `../isonomic-ui` to `cf928039a3d50bc71a632a706765a7f13a4107b0`, the commit in `UI_REF`. All in `isonomic_app::extra`:
- `PermissionPrompt`: a this-chat choice (`PermissionScope::Chat`), `preview(PermissionPreview)` for long text shown whole with a `diff` slot, and `deliberate_allow`.
- `ApprovalCard` reads its shortcut hints for the running platform.
- New components `FormCard` and `RadialDotCycle`.

**Not purely additive**, all on the permission prompt:
- `PermissionScope` gains `Chat`, so a match that names every choice needs it.
- The default choices are once, this chat, timed and always. A prompt that never calls `.scopes(..)` now offers this chat and can answer with it.
- A risky or destructive prompt (risky is the default) is allowed only by the modified Enter, Command on a Mac and Control elsewhere. A plain Enter does nothing, also on a focused Allow button. `deliberate_allow(false)` brings the plain Enter back.
- The modified Enter allows from anywhere inside the prompt. Before, it was ignored.

No SDK code, test or example builds a permission prompt, so nothing here changed. hello-app and every test pass on it.

Earlier entries: from the permissions interface (#59) back to tool server connections in `docs/CHANGELOG-archive-3.md`; from the recovery kit (`identity.kit_*`) back to the model picker in `docs/CHANGELOG-archive-2.md`; from the agents interface back to S0 (`system.retry`, conformance, sql, events, blobs, the app crate, models, tokens) in `docs/CHANGELOG-archive.md`.
