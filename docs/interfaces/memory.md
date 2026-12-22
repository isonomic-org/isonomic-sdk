# `memory` interface

The short, person-readable things the person asked Isonomic to remember ("Is vegetarian", "Answer briefly"), kept by the engine and placed in agent sessions by its host. The window's editor lists, searches, edits and forgets every memory; an app reaches its own scope, and the person's when its manifest asks for it. Every example is a frozen fixture in `crates/proto/fixtures/v0/memory.jsonl`.

A model saves a memory only through the host's memory tools, which check the person's own words in the session as evidence. Those tools are never on this wire: nothing here lets a model, or an app relaying one, write memory without the person.

## Methods

| Method | Who | Params | Reply |
| --- | --- | --- | --- |
| `memory.list` | Shell; an app | `{ scope?, kind?, query?, after?, limit? }` | `memories { items, next? }`. Newest change first; with `query`, best match first. `limit` defaults to 50, at most 200 |
| `memory.get` | Shell; an app | `{ id }` | `memory_detail { memory, revisions }`: every revision still kept, oldest first |
| `memory.add` | Shell; an app with a user-action token | `{ text, kind, scope, user_action? }` | `memory Memory`, origin `person`. The same text in the same scope answers that memory, its kind revised if it differs |
| `memory.edit` | Shell; an app with a user-action token | `{ id, text?, kind?, user_action? }` | `memory Memory`: a new revision, or the same one when nothing changed |
| `memory.forget` | Shell; an app with a user-action token | `{ id, user_action? }` | `done {}` |
| `memory.reset` | Shell; an app for its own scope, with a user-action token | `{ scope, user_action? }` | `forgotten { count }` |
| `memory.resolve` | Shell; an app | `{ ref: {id, revision, hash} }` | `resolved { text, current }`: the text a session's `memory_ref` names |
| `memory.subscribe` | Shell; an app | `{ scope? }` | `memory_stream { subscription }`; `memory_changed` events follow, and `memory_behind` ends a stream that fell behind |
| `memory.unsubscribe` | The subscriber | `{ subscription }` | `unsubscribed {}` |
| `memory.export` | Shell only | `{ scope?, after? }` | `memory_export { items, next? }`: whole memories with their revisions, 50 a page |
| `memory.settings` | Shell only | `{}` | `memory_settings { enabled }` |
| `memory.configure` | Shell only | `{ enabled? }` | `memory_settings { enabled }` after the change |
| `memory.user_action` | Shell only | `{ app }` | `user_action { token }`: one memory write by `app` |

```json
{"type":"request","id":601,"token":"tok-chat-1","method":"memory.list","params":{"scope":{"kind":"user"},"kind":"fact","query":"dinner vegetarian","limit":20}}
{"type":"request","id":606,"method":"memory.add","params":{"text":"Lives in Buffalo","kind":"fact","scope":{"kind":"user"}}}
{"type":"response","id":606,"result":{"memory":{"id":"m-3","revision":1,"hash":"0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0","text":"Lives in Buffalo","kind":"fact","scope":{"kind":"user"},"origin":"person","created_at":1765600009000,"updated_at":1765600009000}}}
{"type":"request","id":607,"token":"tok-chat-1","method":"memory.add","params":{"text":"Prefers metric units","kind":"preference","scope":{"kind":"app","container":"project-1"},"user_action":"ua-90"}}
{"type":"request","id":616,"token":"tok-chat-1","method":"memory.resolve","params":{"ref":{"id":"m-2","revision":1,"hash":"7a6b5c4d3e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b1c0d9e8f7a6b"}}}
{"type":"response","id":616,"result":{"resolved":{"text":"Answer briefly","current":false}}}
{"type":"event","subscription":41,"event":"memory_changed","data":{"op":"deleted","id":"m-3","scope":{"kind":"user"}}}
{"type":"event","subscription":41,"event":"memory_behind","data":{}}
```

## Shapes

- **`Memory`**: `id`, `revision` (from 1), `hash`, `text`, `kind`, `scope`, `origin`, `created_at`, `updated_at` (milliseconds since the Unix epoch) and `source`. `Memory::reference()` is the `memory_ref` a session records for that revision.
- **`kind`**: `fact` (true about the person), `preference` (how they like things done; placed ahead of facts in a session) or `instruction` (a standing instruction). A newer value decodes as `unrecognized`.
- **`scope`**: `{ kind, app?, container? }`. `kind` is harness-core's open enum: `user` (about the person, shared by the window and every app whose manifest asks for it), `app` (one app's own) or `agent` (not on the wire yet); a newer value decodes as `Other`. In a call, an app's `{"kind":"app"}` is its own scope, and only the shell names `app`. In a reply an app scope always names its `app`. `container` splits an app's scope (a project, say); an app scope without one takes in all of its containers. `Scope::check` is the shape rule: a container only in an app scope, never blank or over 128 bytes, and no `app` in the person's scope; else `bad_request`.
- **`origin`**: `model` (the host's memory tools, on the person's words) or `person` (the window's editor, or an app's own controls). It is who wrote the current revision. A newer value decodes as `unrecognized`.
- **`source`**: `{ session, seq }`, the `user` event whose words a model saved, kept across edits. Purging that session keeps the memory; opening the source then answers `not_found`.
- **`hash`**: SHA-256 over the revision's random salt and its text, in lowercase hex, as in a `memory_ref` block. Forgetting deletes every revision with its salt, so a hash left in a session log cannot confirm a guess at the text.
- **`revisions`**: `{ revision, hash, text, recorded_at }`, oldest first; the last is the current one.
- **`memory_changed`**: `{ op, id, scope, memory? }`. `op` is harness-core's `MemoryOp`: `created`, `revised` or `deleted` (a newer value decodes as `Other`). `memory` is the memory as it now is, absent for `deleted`. A reset sends one `deleted` per memory.
- **`memory_behind`**: `{}`, a stream's last event. The engine dropped changes this subscriber had not taken yet, so the stream ends: list again, then subscribe again.
- **`next` and `after`**: an opaque cursor. Pass a page's `next` as the next call's `after`; the last page has none.
- **Limits**: text at most 2,048 bytes (`MAX_TEXT_BYTES`), a query at most 256 (`MAX_QUERY_BYTES`): over either is `too_large`. Blank text is `bad_request`. `proto::memory::check_text`, `check_query`, `page_size` and `normalized` are the engine's rules as code.

## Rules

- **The capability.** An app makes no memory call without `memory` in its approved manifest (`capability_denied`, "may not use memory"). `MemoryAccess {}` is its own scope; `MemoryAccess { user: true }` adds the person's. The person grants it by approving the manifest. `proto::auth::authorize` refuses an app naming another app's scope, the person's without `user`, or the `agent` scope, with `capability_denied`.
- **What a caller reaches.** `proto::auth::memory_reaches(caller, stored)` decides it: the shell every memory, an app its own scope and the person's with `user`. The engine asks before it answers any call naming an id (`get`, `edit`, `forget`, `resolve`), and before it lists or streams a memory. A memory the caller does not reach answers `not_found`, the same as one that never existed. `proto::auth::memory_scope` turns an app's own `{"kind":"app"}` into its stored form.
- **An app's writes need the person.** `memory.add`, `edit`, `forget` and `reset` under an app token need a user-action token the window minted for that app with `memory.user_action`; without one, or with one already spent or minted for another app, the engine answers `missing_user_action` and changes nothing. A token is spent by the first write that carries it and passes the capability check, whatever its outcome. The shell needs none: the window acts for the person.
- **Reset is narrow for apps.** An app resets only its own scope, or one container of it (`capability_denied` for the person's scope). The shell's `add` and `reset` in an app scope name the app (`bad_request` otherwise), and its `add` there an app the engine approved (`not_found` otherwise).
- **One memory per text.** `memory.add` of text that `normalized` makes equal to a memory already in exactly that scope answers the existing memory and adds nothing; with another `kind` it revises that memory's kind instead (a `revised` change). `memory.edit` to text `normalized` makes equal to another memory in the same scope answers `bad_request` ("another memory in that scope already says this") and changes nothing. `memory.edit` that changes neither text nor kind adds no revision.
- **Some things are never kept.** The engine runs the host's never-store detectors on every `add` and `edit`, the window's included: passwords, keys, card and bank numbers, government ids, recovery phrases and one-time codes answer `memory_refused`, and nothing is kept. The message names what the text looked like, never the text.
- **Resolve within scope.** `memory.resolve` answers the text of a kept revision whose `hash` matches, with `current` saying whether it is still the latest. A forgotten memory, a revision no longer kept, a wrong hash and a memory outside the caller's scopes all answer `not_found`: render it as "memory deleted".
- **Changes are pushed.** A subscriber gets a `memory_changed` for every change it reaches in its `scope` (every scope it reaches when absent), whoever made it: a session's memory tools, the window, an app. Each event is checked against the subscriber's grant as it is when the change happens, not when it subscribed: `apps.grant` may narrow an app's manifest while its token and stream stay open, and from then on the stream carries only what the new manifest reaches (none at all without `memory`). A stream whose token is revoked ends with `subscription_ended` (`revoked`), which `MemoryStream::ended()` reports. There is no polling: list once, then follow the stream. A subscriber the engine cannot keep up with gets `memory_behind`, and the stream ends; the client's `MemoryStream::overflowed()` is then true, as it is when the client's own queue overflowed. After either, or after the connection drops, subscribe and list again.
- **The switch.** `memory.configure { enabled: false }` turns memory off for every agent session: no memory in context and no memory tools. It keeps what is saved, and every call here still works, so the person can still read, edit and forget.
- **Purge keeps memories.** `sessions.purge` deletes sessions, never the memories saved from them.

```json
{"type":"request","id":608,"token":"tok-chat-1","method":"memory.add","params":{"text":"Prefers metric units","kind":"preference","scope":{"kind":"app"}}}
{"type":"response","id":608,"error":{"code":"missing_user_action","message":"Saving to memory from an app needs a user action."}}
{"type":"request","id":609,"method":"memory.add","params":{"text":"My card is 4111 1111 1111 1111","kind":"fact","scope":{"kind":"user"}}}
{"type":"response","id":609,"error":{"code":"memory_refused","message":"That looks like a card or account number, which is never saved to memory."}}
{"type":"request","id":615,"token":"tok-chat-1","method":"memory.reset","params":{"scope":{"kind":"user"},"user_action":"ua-93"}}
{"type":"response","id":615,"error":{"code":"capability_denied","message":"app com.isonomic.chat may not reset the person's memory"}}
```

## Errors

| Code | When |
| --- | --- |
| `capability_denied` | No `memory` capability; another app's scope; the person's scope without `user`; the `agent` scope; an app's reset of the person's scope; an app calling `export`, `settings`, `configure` or `user_action` |
| `missing_user_action` | An app's write without a token minted for it, or with a spent one |
| `memory_refused` | Text the engine never stores |
| `not_found` | No such memory for this caller, a revision or hash that does not match, an app the engine never approved |
| `bad_request` | Blank text, an edit to another memory's words in its scope, a scope of the wrong shape, a cursor from elsewhere, the shell's `add` or `reset` in an app scope without the app |
| `too_large` | Text or a query over its limit |
| `unsupported` | A scope kind the engine does not keep (`agent`) |

## What the engine and its host provide

- **The engine** keeps the store beside its session log: memories, revisions with their salts, and a text index for `query`, all in one transaction per change, persisted before any `memory_changed` is sent. It serves every call here, runs `proto::auth::authorize`, `memory_reaches` and `memory_scope`, mints and spends the user-action tokens, and keeps the switch. Before it sends each `memory_changed`, it runs `memory_reaches` again with the subscriber's manifest as approved at that moment, never one kept from subscribe time, so a narrowed grant stops the person's changes at once. A subscriber's buffer has a bound; when changes for it are dropped, it sends `memory_behind` and ends that subscription rather than skipping on.
- **The host** offers sessions the memory tools, places memories in a session's context, records `memory` events and `memory_ref` blocks, and provides the never-store detectors. It writes through the same store, so each of its changes reaches subscribers with origin `model` and its `source`. It honours the switch, and redacts a forgotten memory in history.

## Open points

- **The app side of the token.** The window mints with `memory.user_action`, but `isonomic-app` offers apps only `AppContext::user_action` for approvals; an app cannot ask the window for a memory token yet.
- **Not on the wire yet:** the `agent` scope, import, sensitive and other-people classes, dates a memory holds until, the "memory used" marker on a reply, and turning memory off for one session.

## Test engine

`TestEngine::memory()`:

- One in-memory store shared by every connection, with the same checks as the engine through `proto::auth`. Its clock starts at `DEFAULT_MEMORY_NOW` and moves 1 ms per write; `advance(ms)` moves it on.
- `save(scope, kind, text, source)` saves as the host's memory tools would for a model (origin `model`), and every subscriber who reaches it under its current grant is told. Each stream holds 256 changes not yet sent; past that it sends `memory_behind` and ends. `all()` is every memory with its revisions.
- `user_action(app)` mints the person's token for one write by `app`, as `memory.user_action` does.
- Its never-store stand-in refuses a run of twelve or more digits (spaces and dashes apart) as a card or account number; the engine runs the host's own detectors.
- `query` matches when every word is in the text, case aside, newest first; the engine ranks by relevance. `enabled()` reads the switch, which changes nothing else here.
