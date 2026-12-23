# Versioning

## The wire

- **Protocol version 0** is spoken today. The first message, `hello`, lists the versions a client speaks; `welcome` names the one chosen. The engine supports the current version and the previous one.
- **Every message shape is frozen** by a fixture: one line of JSON in `crates/proto/fixtures/v<version>/<interface>.jsonl` (or `<interface>-2.jsonl` and on, once a file nears the 20 KB limit), exactly as it travels. A line may move unchanged from one file to another in the same `v<version>` folder; `cargo xtask frozen-fixtures` accepts that and nothing else. The folder holds only `<stem>.jsonl` files, the stem lower-case letters, digits and dashes. Refer to a fixture line by its id, not its line number. A test decodes and re-encodes every line and requires the same bytes. The device link's own frames (`net.*`, `proto::link`) are frozen the same way, in `link.jsonl` and change shape only with a protocol version bump, like the wire's.
- **Additive by default.** New methods, replies, events, error codes and optional fields are added without a version bump. New fixture lines may be added freely.
- **Unknown is not fatal.** Unknown fields are ignored. An unknown error code decodes as `unrecognized`, and a tagged shape of a kind it does not know (a connection's `server`, say) as its `Unrecognized` variant; a client never sends such a value back, since it no longer holds what it stood for. A client skips an event kind it does not know; a reply kind it does not know fails only that call. An engine answers a method it does not know with `unknown_method` and the request's own id (`proto::lenient`).
- **A shape change is a version bump.** CI refuses any edit to an existing fixture line. To change a shape: raise `PROTOCOL_VERSION`, add `fixtures/v<new>/`, keep the old version decodable in the engine, and announce it in the changelog.

## Messages over the frame limit

A frame holds at most `MAX_FRAME_BYTES` (1 MiB) of JSON. No single message may stop a connection: what does not fit is never written, and the frames after it still go.

- **A call** that does not fit fails alone in the client (`ClientError::TooLarge`); nothing is sent.
- **A reply** that does not fit is answered with the error `too_large`, the request's own id, and a message giving the size. Lists are paged so a page always fits: `sessions.list` ends a page early and `next` goes on from there.
- **A model chunk** that does not fit ends its stream with a last chunk `stop: error` whose `error` is `too_large`.
- **A durable session event** that does not fit is left out, for now (an interim rule (#138), until the wire can mark an event too large and let it be read in parts). The reader gets `SessionUpdate::Gap` at its seq, then the event after it, and the stream goes on: the turn's later events arrive and `last_seq()` moves past the gap. The gap is permanent: a stream opened again from before it meets the same gap and goes on in the same way. A window shows it as an event too large to show, and carries on.
- **A `live_delta`** that does not fit is dropped: deltas are lossy, and the `assistant` event replaces them.
- **Any other event** that does not fit (`rows_changed`, `app_event`, `connection`, `file_change`, `download_progress`, `service_status`) is dropped, also for now: no event says so, so what it would have changed goes stale until the next one that fits. For `rows_changed` the next result replaces the whole of it; for the others nothing may come (after a dropped `file_change` the window's list of changes is stale until it calls `files.changes` again). An engine that cannot serve such a stream any more ends it with `subscription_ended` and reason `other` (`docs/interfaces/subscriptions.md`): that is the end a reader gets, and it opens the stream again for the current state.

An engine logs every message it left out or answered in place. The test engine records each in `TestEngine::unsent()`.

## The Rust API

- `Call`, `Reply`, `Event`, `ErrorCode` and `auth::Interface` are `#[non_exhaustive]`: a `match` on them needs a `_` arm, so new variants do not break consumers.
- A change that does break Rust code (a new field on a struct a consumer builds by hand, say) is listed under **Breaking for Rust** in the changelog, with the fix.

## Releases

Every merged change that other repos see gets a `CHANGELOG.md` entry naming the commit to put in `SDK_REF`.
