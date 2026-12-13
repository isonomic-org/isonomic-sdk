# Durable events larger than one frame (proposal)

Status: proposed, not implemented. A wire addition; it needs sign-off before any code.

## The problem

A frame holds at most `MAX_FRAME_BYTES` (1 MiB). A durable session event can be larger: a model reply of 1.1 MB, a long tool result. Today an engine leaves such an event out (`docs/versioning.md`, "Messages over the frame limit"): the reader sees `SessionUpdate::Gap` at its seq, and subscribing again meets the same gap. The connection keeps working, but the event itself can never be read. `sessions.open` and every other reader of the log have the same limit.

## Option 1: an event in parts

A new event kind, `session_event_part { seq, part, of, data }`, carries one slice (at most `CHUNK_BYTES`) of the event's encoded JSON. The client joins the parts of one `seq` in order and decodes the whole as a `session_event`.

- Good: no extra call; the event arrives in its place in the stream, in order.
- Costly: the client holds every part until the last arrives, so it needs its own bound on a whole event; a reconnect mid-event starts that event over. While the parts are written every other stream on the connection waits behind them. A reader that only lists or previews a session still receives the whole event.
- Older clients skip the unknown event kind and see the gap they see today.

## Option 2: a marker block, read in chunks

The event is sent whole, but each block too large to fit is replaced by a marker block, for example `{"type":"omitted","bytes":1100000,"block":0}`, until the event fits. A new call, `sessions.read_block { session, seq, block, offset?, length? }`, answers at most `CHUNK_BYTES` of that block from `offset`, as `artifacts.get` and `blobs.get` already do; the client gains a reader that joins the chunks, with the same checks as `Agents::artifact`.

- Good: the event keeps its seq, so there is no gap and the stream moves on; the turn's events and the session's state are complete. A reader fetches a large body only when it shows it. Reuses the chunked-read pattern and its offset checks. Works for `sessions.open` and any other reply that carries events.
- Costly: one more method; the marker is a block type in the session event schema, so the schema gains it as well as the wire. A reader that wants the body makes extra calls.
- Older clients decode the marker as an unknown block and show it generically; they no longer see a gap.

## Recommendation

Option 2. It degrades better for older clients (an unknown block instead of a gap), never blocks other streams behind one large event, lets a reader skip bodies it does not show, and uses a pattern the protocol already has twice. An engine replaces the largest blocks first, so as much of the event as possible arrives inline.

## What implementing it takes

- Session event schema: the `omitted` block type (`bytes`, `block`).
- Wire: `sessions.read_block` and its reply `block_data { total, offset, data }`, modelled on the answer to `blobs.get` (`blob_data { info, offset, data }`) with the block's whole size `total` in place of `info` (`data` base64, at most `CHUNK_BYTES` raw bytes from `offset`, so a chunk fits in one frame); error `not_found` for an unknown seq or block, `bad_request` for an offset at or past the end. Fixtures in `crates/proto/fixtures/v0/agents*.jsonl`; additive, no version bump.
- Client: `Agents::read_block`, reading every chunk and refusing replies that do not match what it asked for.
- Test engine: replace blocks over the limit with markers when sending; answer `sessions.read_block` from the log.
- Conformance: a block over the limit arrives as a marker and reads back whole.
