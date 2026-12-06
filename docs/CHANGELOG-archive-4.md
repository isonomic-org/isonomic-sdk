# Changelog, earlier entries (4)

Moved from `docs/CHANGELOG.md` to keep it under the size limit. Newest first. Older still: `docs/CHANGELOG-archive-3.md`.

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
