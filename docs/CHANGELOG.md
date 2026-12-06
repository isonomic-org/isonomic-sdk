# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.










## Unreleased: test campaign generation 6, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture changes. `isonomic-proto` gained tests only. One conformance check is stricter (`wire.pipelined`), and the client refuses four kinds of answer it used to take.

- **Conformance, `wire.pipelined`:** each of the 32 answers must be the answer to its own request (the status for an even id, the profile for an odd one). Before, any response under each id passed, so an engine that handed one request's answer to another, or refused them all, passed. `crates/conformance/tests/vacuity.rs` now runs every check against an engine that never refuses and one that never agrees: no check on a response passes against both.
- **Client, an answer about something else:** `grant` answered with a token for another app, `models().info` and `models().download` answered about another model, `permissions().grant` and `permissions().list(Some(app))` answered with another app's permissions, and `agents().open` answered with another session's snapshot are `ClientError::UnexpectedReply`. Before, each was handed to the caller: a window would have run one app under another app's token. `logs` is not held to its service name.
- **Reports, every text field is bounded:** a backtrace frame is cut at `backtrace::FRAME_LIMIT` (500 characters), and the tab, the component's id and version, a service's name, version and `last_exit`, and a model's id, runtime and `last_exit` are cut at `filter::LINE_LIMIT` (200), each after scrubbing. Before, only the message, the number of frames and the log lines were limited, so one long frame or name made a report of any size.
- **Test engine, another app's display call:** `tools.result` naming a display call in a session of another app answered `not_found` with words of its own ("… is a display call, which the host answers"), which told the caller that the session and the call exist. It now answers exactly as for a session that does not exist; only a caller that reaches the session is told.
- **Test engine, a title model behind a named model:** `sessions.create { model }` on an app's own preset checked the named model and nothing else, so the preset's `title_model` ran even when the manifest did not allow it. The named model replaces the reply model only; the title model is now held to the manifest as it is without a named model (`capability_denied`).
- **`cargo xtask catalog`, the scan:** a test whose attribute has a block comment after it (`#[test] /* why */`) and a test function that is `pub(crate)`, `pub(super)` or `pub(in …)` were not seen, so they could run with no catalog entry. A test inside a block comment was counted once a nested comment had closed. All three are read as the compiler reads them.
- **Tests:** 25 new catalog entries as generation 6, most of them on the agents interface of the test engine (isolation between apps, user-action tokens, racing inputs, purge, paging, resuming a stream). One more bug is open and its test ignored: a session made on a named model goes on running it after the app is approved again without that model (`testkit.agents.session_outlives_model_grant`).
- **Engine:** move `SDK_REF`. Run the stricter `wire.pipelined`. Answer `tools.result` for a display call of a session the caller does not reach as for any session it does not reach, and hold an own preset's `title_model` to the manifest when `sessions.create` names a model. Decide what a session does when its app loses the model it was made on (`tests/catalog/test-failures.md`).
- **Window:** `Client::grant`, `models().info`, `models().download`, `permissions()` and `agents().open` can now answer `UnexpectedReply` where they answered with the wrong thing. A report's frames and names may end in the cut mark.

## Unreleased: test campaign generation 5, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture changes. One thing is read more strictly: a number past the range of a 32-bit float in `temperature` (`models.stream`) or in an embedding (`models.embed`'s reply) is refused. Inside a frame it used to be read as an infinity, which then had no JSON form to be written in.

- **`isonomic-proto`, 32-bit floats:** `lenient::decode_client` answers such a request `bad_request` under its id, and `lenient::decode_server` reads such a reply as unreadable for its id. Every finite 32-bit float still crosses bit for bit. Conformance check `wire.float_range` holds engines to it.
- **Client, `agents().artifact`:** a chunk with nothing in it before the body's size was reached ended the read, and the part read so far came back as the artifact. It is `ClientError::UnexpectedReply` now, and so is a chunk of another artifact or version than was asked for, or one that says something else of the artifact (its size, say) than the first chunk did.
- **Client, `blobs().get` and `blobs().info`:** a chunk of another blob, of a blob the engine holds only part of, or giving another size than the chunk before it, is `UnexpectedReply`; so is `info` answered about another blob. Before, another blob's bytes came back under the handle asked for.
- **Client, `models().embed`:** an answer with fewer or more vectors than inputs is `UnexpectedReply`. Before, the caller got them as they came, with nothing to match them to its inputs by.
- **Client, `events().subscribe`:** a reply that opens a subscription of another kind is `UnexpectedReply`, and that subscription is closed by its own method, as every other typed call already did. Before, it was taken for an event stream and closed with `events.unsubscribe`.
- **Client, the status call answered twice:** only the first answer to the client's own `system.subscribe` sets `live()` and the subscription whose events are believed. Before, a second answer replaced both.
- **Client, a removed connection:** the id leaves `connections().changes()` when the engine answers `connections.remove` with `done` (for a raw `Client::call` too), and stays out until the engine connection is a new one. Before, a `connection` event made just before the removal and arriving after its answer (a sign-in ending as the person removes the server) put the connection back in the view for good.
- **Test engine, a subscriber that falls behind:** a status subscription or a live query that lost changes (more than its stream holds arrived before it ran) went on with later ones only, so a service, a connection or a query whose last change was among the lost stayed wrong in the client's view until the next reconnect. A status subscription is now told where every service and connection stands, and a live query reads its result again.
- **Test engine, changes at the same moment:** a service or connection change is told to subscribers under the lock it is applied under, so two changes made at once arrive in the order they were applied, and `set_state` reads and writes the service in one step.
- **Tests:** 24 new catalog entries as generation 5. `cargo xtask catalog` also fails when an entry's `known_failure` and its section of `tests/catalog/test-failures.md` do not name each other. One more bug is open and its test ignored: a model stream or download whose last event this build cannot read never ends (`client.models.unreadable_last_chunk`).
- **Engine:** move `SDK_REF`. Refuse the out-of-range floats above (reading frames with `lenient::decode_client` does it), and send nothing about a connection after answering its removal. A subscriber that falls behind must still end up with the newest state: send it again rather than dropping what was missed.
- **Window:** nothing to change. `connections().remove` no longer needs a `list()` afterwards to be rid of a ghost.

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

Earlier entries: test campaign generations 2 and 1 in `docs/CHANGELOG-archive-4.md`; from the Windows transport for the client back to tool server connections in `docs/CHANGELOG-archive-3.md`; from the recovery kit (`identity.kit_*`) back to the model picker in `docs/CHANGELOG-archive-2.md`; from the agents interface back to S0 (`system.retry`, conformance, sql, events, blobs, the app crate, models, tokens) in `docs/CHANGELOG-archive.md`.
