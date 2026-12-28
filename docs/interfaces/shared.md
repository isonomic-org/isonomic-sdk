# `shared` interface

A view's `shared` scope: one store per artifact, the same for every viewer of it and kept live between them. Each viewer holds a copy, as Isonomic Views' `SyncedStore` does (its `docs/spec/runtime-shared.md`): the copy opens the artifact's state, takes in every write that still counts, sends its own writes and hears the others'. The engine keeps the writes, settles crossing writes by the same rules every copy uses, and gives each copy a replica number of its own. Every example is a frozen fixture in `crates/proto/fixtures/v0/shared.jsonl`.

## Methods

| Method | Who | Params | Reply |
| --- | --- | --- | --- |
| `shared.open` | Shell; an app | `{ app?, artifact }` | `shared { subscription, replica, writes }`: this copy's number, every write that still counts (oldest first), and `shared_writes` events from now on |
| `shared.write` | The copy's opener | `{ subscription, writes }` | `done {}`. All of them are kept, or none |
| `shared.close` | The copy's opener | `{ subscription }` | `unsubscribed {}` |

```json
{"type":"request","id":1000,"token":"tok-views-1","method":"shared.open","params":{"artifact":"r-1"}}
{"type":"response","id":1000,"result":{"shared":{"subscription":61,"replica":3,"writes":[{"path":[],"value":{"names":[],"seats":4},"kind":"fill","stamp":{"clock":1,"replica":1}},{"path":["seats"],"value":3,"kind":"set","stamp":{"clock":2,"replica":2}}]}}}
{"type":"request","id":1001,"token":"tok-views-1","method":"shared.write","params":{"subscription":61,"writes":[{"path":["names"],"value":["Ana"],"kind":"set","stamp":{"clock":3,"replica":3}}]}}
{"type":"event","subscription":62,"event":"shared_writes","data":{"writes":[{"path":["names"],"value":["Ana"],"kind":"set","stamp":{"clock":3,"replica":3}}]}}
{"type":"event","subscription":62,"event":"subscription_ended","data":{"reason":"behind"}}
```

## Shapes

- **`artifact`**: the id the app gave the artifact, 1 to 128 bytes (`MAX_ARTIFACT_BYTES`; else `bad_request`). An artifact no copy has opened starts empty. One app keeps at most 1,024 artifacts' state (`MAX_ARTIFACTS`): opening one more is `too_large`.
- **A write** (`StateWrite`): `path` (field names from the root of `shared`, empty for the whole record; at most 32 deep, each 1 to 256 bytes), `value` (any JSON), `kind` and `stamp`.
- **`kind`**: `set` replaces the value at the path; `fill` (a viewer's starting record) adds the fields of a record that are missing, at any depth, and is only at the root. A newer kind decodes as `unrecognized` and is refused.
- **`stamp`**: `{ clock, replica }`, ordered by clock, then replica. A copy's clock moves past every stamp it has seen, and one step for each write of its own; it is 1 to `MAX_CLOCK` (half of `u64::MAX`), and at most `MAX_CLOCK_STEP` (2^20) past the greatest clock the engine has kept for the artifact, so a broken copy cannot push every copy's clock to the end.
- **`replica`**: the engine gives each `shared.open` of an artifact a number it never gives out again for that artifact, so no two copies' writes share a stamp.
- **`shared_writes`**: `{ writes }`, writes another copy made that the engine kept, oldest first. A copy never hears its own.

## Rules

- **Whose artifacts.** As for settings: an app reaches its own artifacts and needs **no capability**; the shell's own are the window's. Only the shell names an app (`app`), to open that app's artifact; an app naming another app is refused with `capability_denied` by `proto::auth`. The same id in two apps is two artifacts. Write and close name a subscription: only the token that opened it, on the same connection, reaches it (`unknown_subscription` otherwise).
- **The merge rules**, the same in the engine and in every copy (`proto::shared_state::Store`): of two writes to the same path the greater stamp wins; a `set` hides every write at or under its path with a smaller stamp, and a later write under it stays on top; a `fill` never undoes a write; a write heard twice, or one a later write hides, changes nothing. So copies that have heard the same writes hold the same value, in whatever order they heard them.
- **What the engine keeps.** Only the writes that still count, so a late copy gets a bounded record, not the history. It passes on only the writes it kept: one a later write already hides goes to no one.
- **What the engine checks** (`proto::shared_state::check_writes`, then `Store::apply`): each write carries the copy's own replica number, a clock from 1 to `MAX_CLOCK`, a known kind, a `fill` only as a record at the root, a path within the limits (all `bad_request`); one call at most 64 KiB encoded (`MAX_WRITE_BYTES`), and the kept state at most 256 KiB (`MAX_STATE_BYTES`), so `shared.open` always fits one frame (both `too_large`). A clock too far past the others' is `bad_request` (`Store::apply`). A refused call keeps none of its writes in the engine; the copy that sent them has taken them in already, so it now holds what no other copy does: drop it, open again and rebuild it from the new copy's `writes`.
- **Falling behind.** A copy the engine cannot keep up with ends with `subscription_ended` (`behind`): open again, and give the new copy a fresh store under its new replica number (`SyncedStore::new(copy.replica())`) that takes in its `writes`; the old number is no longer this copy's. The test engine ends a copy that is 256 write calls on its artifact behind, its own calls included. A revoked token ends it with `revoked`, a shutdown with `engine_shutdown` (`docs/interfaces/subscriptions.md`).
- **Device link.** Not on it: a view's shared state stays with the windows of this computer (`proto::remote`, `Never`).

## The client

`Client::shared()` (the window's own artifacts; `Shared::of(app)` for an app's) and `AppClient::shared()`. `Shared::open(artifact)` gives a `SharedCopy`: `replica()`, `writes()` (take them in first), `write(writes)`, `next()` for the others' writes (`None` once the stream ended; `ended()` says why, `overflowed()` when the client's own queue overflowed), `close()`. Dropping a copy closes it, and so does the client when the copy's queue overflows.

A Views host gives each viewer a `SyncedStore::new(copy.replica())`, `receive`s `copy.writes()` and every batch `next()` gives, and sends `take_outgoing()` with `write`, turning its values into JSON and back.

## Testing

The test engine keeps each artifact's state with `proto::shared_state::Store`. `TestEngine::shared_writes(app, artifact)` gives what a copy opening it now would get, `shared_copies(app, artifact)` how many copies are open. Conformance: `shared.live` and `shared.scoped`.

Not here yet: saving shared state with a backup or across restarts (the engine's), and workspaces. A later `workspace` on `shared.open`, which the window alone would send, would name the workspace an artifact lives in; nothing here assumes there is only one.
