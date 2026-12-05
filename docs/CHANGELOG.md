# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.










## Unreleased: test campaign generation 4, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture changes.

- **Client, a stream that held the last handle:** dropping a stream both asks for its close and, when it held the last `Client` handle, ends the client. The task took whichever it saw first, so about one time in two the connection closed with the `unsubscribe` or `cancel` unsent (`dropping_a_stream_cancels_it_at_the_engine` failed one run in three). Closes waiting when the last handle goes are now sent before the connection ends. This came in with generation 3's separate queue for closes.
- **Client, a close and the call after it:** a caller that dropped a stream and then made a call could have the call written first, so the subscription was still open when its answer came (`dropping_a_stream_unsubscribes_and_no_one_else_can` failed one run in three). Closes asked for before a call are now written before it.
- **Client, `Subscription`:** the raw stream that `Client::subscribe` and `AppClient::subscribe` return closes itself at the engine when dropped, by its own interface's method and under its caller's token. Before, only the typed streams did, and a raw one ran on at the engine unheard. A download's follower still closes nothing.
- **Client, a subscriber that leaves as its reply lands:** a subscribing call whose future was dropped after the reply was delivered and before it was read left the subscription open at the engine, with no stream to close it. It is closed now. (Generation 2 closed the case where the caller left before the reply.)
- **Client, status events:** `service_status` and `connection` events are folded into `live()` and `connections().changes()` only under the id the engine gave the client's status subscription. Before, such an event under any id nobody held was believed.
- **Client, `blobs().put`:** an acknowledgement for fewer bytes than were sent, for another handle, or for a blob of another size is `ClientError::UnexpectedReply`. Before, `put` returned the engine's `BlobInfo` as it came, so a blob stored in part looked stored.
- **Client, a runtime that goes away:** when the runtime under the background task is shut down, `live()` says not connected. Before, the view kept its last state, `connected: true` included, for ever.
- **Reports, `scrub::line`:** a line holding many ID prefixes (`isonomic:`, `did:iso:`) took time with the square of its length: 800 kB of them did not finish in a minute. The line is now read once.
- **Reports, `Report::to_json`:** the tab, the component's id and version, a service's name and a model server's model and runtime are scrubbed like every other text field (`docs/reports.md` said so; the code wrote them as given, so a model named by a path under the home folder put the folder's name in the report). The limits hold when written, whatever the report was handed: the first `backtrace::FRAMES` (40) frames, the newest `LOG_LINES` (50) log lines, each cut at `filter::LINE_LIMIT`.
- **Test engine, `system.retry`:** two retries of one degraded service at the same moment could both be accepted and recorded. One is; the other answers `not_degraded`.
- **Test engine, subscriptions:** a subscription ends only by its own interface's method. Before, `sql.unsubscribe` ended an event stream of the same app, and the shell's `system.unsubscribe` ended any subscription on the connection. Each now answers `unknown_subscription`.
- **Tests:** 27 new catalog entries as generation 4. `cargo xtask test-results` no longer reads what a failing test printed as results, never turns a recorded failure into a pass, and reads tests that must panic under their own names. `cargo xtask catalog` counts a test whose attribute follows a block comment ending on the same line. Two more bugs are open and their tests ignored (`tests/catalog/test-failures.md`): streams go on delivering after their token is revoked or their capability withdrawn, and a user-action token is printed by `Debug`.
- **Engine:** move `SDK_REF`. An engine should end a subscription only by its own interface's method, as the test engine now does. Scrubbed reports change as above; a report handed more than the limits is cut when written.
- **Window:** a raw `Subscription` no longer needs closing by hand. Scrubbed reports change as above.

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

Earlier entries: from the Windows transport for the client back to tool server connections in `docs/CHANGELOG-archive-3.md`; from the recovery kit (`identity.kit_*`) back to the model picker in `docs/CHANGELOG-archive-2.md`; from the agents interface back to S0 (`system.retry`, conformance, sql, events, blobs, the app crate, models, tokens) in `docs/CHANGELOG-archive.md`.
