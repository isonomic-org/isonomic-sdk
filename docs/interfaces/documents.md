# `documents` interface

Shared documents: an app opens a document as a replica of its own, edits it there, and keeps it in step with every other replica open on the same document. Editor pages first (isonomic-sdk#71). Every example is a frozen fixture in `crates/proto/fixtures/v0/documents.jsonl`.

Needs the `documents` capability, and `blobs` with it: snapshots travel as blobs (`Manifest::validate` refuses `documents` without `blobs`: `invalid_manifest`). A document belongs to the app that created it: another app gets `unknown_document` for it, as if it did not exist. The shell reaches every document. No documents call crosses the device link. No workspace is named yet; when documents move into workspaces, a document's id stays as it is.

## What the engine keeps

The engine never reads what a document holds. Per document it keeps, as opaque bytes in the app's own replicated format:

- **The snapshot**: the whole document as a replica last saved it. `through` is the last update it holds.
- **The log**: every update appended since, numbered `seq` from 1, one more for each. A save folds the updates up to its `through` into the snapshot and drops them from the log.
- **Checkpoints**: named versions, in the app's own bytes, with the `seq` they were written at.

While a replica is open the engine also relays, to every other open replica of the document, each update as it is logged and each **frame** a replica sends: the bytes of the replicas' own sync protocol (acknowledgements, presence, a caret). Frames are not kept. Nothing comes back to the replica that sent it.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `documents.create` | `{ kind }` | `document_info DocumentInfo`, empty |
| `documents.list` | `{ kind?, after? }` | `document_list { documents: [DocumentInfo], more? }`, a page |
| `documents.open` | `{ id }` | `document_opened { subscription, document, snapshot? }` |
| `documents.updates` | `{ id, after? }` | `document_updates { updates: [{seq, data}], more? }`, a page |
| `documents.append` | `{ subscription, data }` | `document_appended { seq }` |
| `documents.send` | `{ subscription, data }` | `published {}` |
| `documents.save` | `{ id, blob, through }` | `document_info DocumentInfo` |
| `documents.checkpoint` | `{ id, name, version }` | `document_checkpoint Checkpoint` |
| `documents.checkpoints` | `{ id, after? }` | `document_checkpoints { checkpoints: [Checkpoint], more? }`, a page |
| `documents.close` | `{ subscription }` | `unsubscribed {}` |
| `documents.delete` | `{ id }` | `deleted {}` |

`DocumentInfo` is `{ id, kind, size, through, seq }`: the snapshot's bytes, the last update it holds, and the last update logged (all `0` for a new document). `kind` is the app's word for what the bytes are (`page`): lowercase letters, digits, dots, dashes and underscores, at most 64 bytes (`documents::MAX_KIND`). `data` and `version` are base64.

**Pages.** `list`, `updates` and `checkpoints` answer oldest first, a page at a time: as many entries as fit in 768 KiB once encoded as JSON (`documents::PAGE_BYTES`), and always at least one when any is left. `more` says more follow; ask again with `after` set to the last entry's id (`list`), `seq` (`updates`) or `number` (`checkpoints`). `after` is `0`, or absent for `list`, to start from the oldest. `documents::page` pages the same way for any engine. A `list` whose `after` names no document id is `unknown_document`; one naming a deleted document still pages from where it stood.

**Open.** One call opens the subscription and says where to start, so no update falls between the two. `snapshot`, when the document has one, is a blob the engine made for the caller holding the snapshot as it was at the open: read it with `blobs.get` and delete it. Then read the log with `documents.updates` from `after: document.through`, a page at a time while `more` is set. Events on `subscription` carry every update logged after the open. A page can reach past the open; an event for an update already read is skipped by its `seq`.

**Updates and frames.** `documents.append` logs `data` and relays it to the other replicas as a `document_update`; `documents.send` relays it as a `document_frame`. Both name the replica by its `subscription`, on the connection and under the token that opened it, and carry at most `MAX_PART` (512 KiB) of raw bytes, which keeps every frame under the 1 MiB limit. An empty update is `bad_request`. An edit reaches the other replicas only through the log, never through a save, so an update over `MAX_PART` must be split into several appends.

**Save.** `blob` is a complete blob of the caller's holding the whole document; a save that succeeds takes it and the handle is gone; a refused save leaves it with the caller, who deletes it. (`Documents::save` does that; a snapshot whose upload fails part way leaves its incomplete blob with the app.) `through` is the last update the snapshot holds, with every update before it: never below the document's `through` (`document_stale`: a newer snapshot holds updates this one may lack) and never above its `seq` (`bad_request`). A snapshot is as large as the app's blobs may be (`blobs.max_bytes`, when set). A document that outgrows it can still be edited, since the log keeps every update, but not saved: an app that sets `max_bytes` sets it above its largest document. A replica's `through` is the highest `seq` such that it has imported that update and every one before it, its own appends included; a replica that has not heard of an update yet must not save past it.

```json
{"type":"request","id":964,"token":"tok-editor","method":"documents.open","params":{"id":"doc-2"}}
{"type":"response","id":964,"result":{"document_opened":{"subscription":7,"document":{"id":"doc-2","kind":"page","size":2048,"through":3,"seq":5},"snapshot":{"handle":"blob-9","content_type":"application/octet-stream","size":2048,"written":2048}}}}
{"type":"request","id":967,"token":"tok-editor","method":"documents.updates","params":{"id":"doc-2","after":3}}
{"type":"response","id":967,"result":{"document_updates":{"updates":[{"seq":4,"data":"AQID"},{"seq":5,"data":"BAUG"}]}}}
{"type":"request","id":970,"token":"tok-editor","method":"documents.append","params":{"subscription":7,"data":"BwgJ"}}
{"type":"response","id":970,"result":{"document_appended":{"seq":6}}}
{"type":"request","id":974,"token":"tok-editor","method":"documents.save","params":{"id":"doc-2","blob":"blob-10","through":6}}
{"type":"response","id":974,"result":{"document_info":{"id":"doc-2","kind":"page","size":4096,"through":6,"seq":6}}}
```

**Checkpoints.** `name` is the person's words, not blank and at most 256 bytes; `version` is the app's own bytes for the version (the editor's checkpoint), at most 64 KiB. The engine numbers each from 1 (`number`) and stamps it with the document's `seq` and the time (`at`, Unix seconds). A `Checkpoint` is `{ number, name, version, seq, at }`. Checking a version out or restoring it is the app's work on its replica.

## Events

On the subscription `documents.open` answered:

| Event | Data | When |
| --- | --- | --- |
| `document_update` | `{ document, seq, data }` | Another replica appended an update |
| `document_frame` | `{ document, data }` | Another replica sent a frame |
| `subscription_ended` | `{ reason }` | `behind`: the replica read too slowly and the engine dropped what it could not hold. `access_lost`: the document was deleted. Or any reason in `docs/interfaces/subscriptions.md` |

After `behind`, open the document again: the log has every update it missed. A frame missed is gone, which the replicas' protocol must allow for.

```json
{"type":"event","subscription":7,"event":"document_update","data":{"document":"doc-2","seq":7,"data":"CgsM"}}
{"type":"event","subscription":7,"event":"document_frame","data":{"document":"doc-2","data":"AQ=="}}
{"type":"event","subscription":7,"event":"subscription_ended","data":{"reason":"behind"}}
```

## Errors

| Code | When |
| --- | --- |
| `capability_denied` | No `documents` capability |
| `unknown_document` | No such document for this caller, or deleted |
| `document_compacted` | `documents.updates` with `after` below the document's `through`: a save folded those updates away. Open it again |
| `document_stale` | `documents.save` with `through` below the document's: nothing was replaced. Open it again, merge, and save that |
| `unknown_subscription` | `append`, `send` or `close` naming no replica the caller has open on this connection |
| `unknown_blob`, `incomplete` | `documents.save` with a blob that is not the caller's, or not complete |
| `too_large` | An update or frame over `MAX_PART`; a checkpoint name or version over its limit |
| `bad_request` | A bad `kind`; an empty update or checkpoint name; a save `through` past the last update |

`proto::documents::check` makes the checks on kinds, sizes and names; an engine runs it before it looks at a document.

## The client

`AppClient::documents()` (and `Client::documents()` for the shell) gives `Documents`: `create`, `list`, `open`, `save(id, snapshot, through)`, `checkpoint`, `checkpoints` and `delete`. `Documents::open` reads the snapshot blob, deletes it, and reads the log; if a save folds the log away meanwhile it opens again, up to three times. It returns an `OpenDocument`:

- `take_start()`: the snapshot and the updates after it, to import in order.
- `append(update)` answers the update's `seq`; `send(frame)` relays a frame. `FRAME_BUDGET` is the most either carries.
- `next()`: the next `Incoming::Update` or `Incoming::Frame` from the others, `None` once the stream ends (`ended()` says why).
- `through()`: the `seq` a snapshot of this replica holds once it imported everything it was handed: its start, what `next` gave, and its own appends. `save(snapshot)` saves through it.

Dropping an `OpenDocument` closes the replica, and so does the client when its queue overflows. An open whose answer comes after the call timed out is closed too, but the snapshot blob it named stays with the app until it deletes it. The app crate re-exports these types as `isonomic_app::editor` (feature `editor`). The SDK links no editor code: the adapter that makes an `OpenDocument` the editor's transport lives with the code that links both.

## Testing

`TestEngine::documents()` keeps documents in memory. `set_feed(n)` sets how many events an open replica may have waiting before it is behind (256 by default, `DEFAULT_FEED`); `hold(true)` keeps every replica's events in the engine, as a slow reader would, until `hold(false)`. `set_now` sets the checkpoints' clock. `snapshot(id)`, `logged(id)` (the sequence numbers still in the log) and `replicas(id)` read back what the engine holds. `TestEngine::slow(Interface::Documents, delay)`, `fail` and `recover` act on every documents call, as for any interface.
