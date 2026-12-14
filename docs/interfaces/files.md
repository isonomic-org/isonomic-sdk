# `files` interface

The changes agent sessions made in linked folders, and taking one back. Every change a files tool makes (`write_file`, `edit_file`, `move_path`, `trash_path`) is one entry, tied to the session and the tool call that made it. The window lists them for a session or a folder and offers an undo; an app lists its own. Linking folders is `docs/interfaces/permissions.md`; the tools and the approval a change asks for are in `docs/interfaces/agents.md`. Every example is a frozen fixture in `crates/proto/fixtures/v0/files.jsonl`.

## Methods

| Method | Who | Params | Reply |
| --- | --- | --- | --- |
| `files.changes` | An app for itself; the shell for any app | `{ app?, session?, folder?, cursor?, limit? }` | `file_changes { items: [FileChange], next? }`: one page, newest first |
| `files.undo` | Shell only | `{ app, change, overwrite? }` | `undone FileChange`: the change as it now stands |

```json
{"type":"request","id":400,"method":"files.changes","params":{"app":"com.isonomic.chat","folder":"folder-1","limit":4}}
{"type":"response","id":400,"result":{"file_changes":{"items":[{"id":"change-9","app":"com.isonomic.chat","session":"s-2","call":"c-4","folder":"folder-1","path":"Design/old-icons","kind":"trash","at":1765300000000,"reversible":true,"undone":false},{"id":"change-8","app":"com.isonomic.chat","session":"s-1","call":"c-12","folder":"folder-1","path":"Design/export.bin","kind":"write","at":1765299000000,"reversible":false,"undone":false},{"id":"change-7","app":"com.isonomic.chat","session":"s-1","call":"c-11","folder":"folder-1","path":"Design/notes.md","to":"Design/archive/notes.md","kind":"move","at":1765298000000,"reversible":true,"undone":false},{"id":"change-6","app":"com.isonomic.chat","session":"s-1","call":"c-9","folder":"folder-1","path":"Design/tokens.css","kind":"edit","at":1765297000000,"reversible":true,"undone":true}],"next":"change-6"}}}
{"type":"request","id":401,"method":"files.changes","params":{"app":"com.isonomic.chat","folder":"folder-1","cursor":"change-6","limit":4}}
{"type":"request","id":402,"token":"tok-chat-1","method":"files.changes","params":{"session":"s-2"}}
{"type":"request","id":406,"method":"files.undo","params":{"app":"com.isonomic.chat","change":"change-9"}}
{"type":"response","id":406,"result":{"undone":{"id":"change-9","app":"com.isonomic.chat","session":"s-2","call":"c-4","folder":"folder-1","path":"Design/old-icons","kind":"trash","at":1765300000000,"reversible":true,"undone":true}}}
```

## Shapes

- **`FileChange`**: `id`, `app`, `session`, `call`, `folder`, `path`, `to?`, `kind`, `at`, `reversible`, `undone`.
- **`id`** is the engine's, for `files.undo`. It is opaque: never take it apart, and never build one.
- **`session`, `call`** name the tool call that made the change: `call` is the `call` of that session's `tool.call` and `tool.result` events, so a transcript can put an undo next to the call.
- **`folder`** is the linked folder's id, as `permissions.list` gives it. **`path`** is the place as the person and the model name it: the folder's name, then the path inside it (`Design/notes.md`). **`to`** is where a move went, named the same way; absent for every other kind.
- **`kind`**: `write` (a file created or replaced, or text added to its end), `edit` (one place in a file's text replaced), `move` or `trash`. A newer value decodes as `unrecognized`: list it by its paths.
- **`at`**: when it was made, in milliseconds since the Unix epoch.
- **`reversible`**: whether the engine holds what an undo needs. It is `false` for a change the engine could not keep the earlier state of (a file over the size it keeps, a folder where it keeps nothing: the approval for such a change said `reversible: false` too) and for every change in a folder that is no longer linked. List such a change, and offer no undo for it.
- **`overwrite`** on `files.undo`: put the earlier state back even where a place was changed since. Absent means `false`. See Rules.
- **`undone`**: whether it was undone. Offer an undo when `reversible && !undone` (`FileChange::can_undo`). There is no redo.
- **`session`, `folder`** on `files.changes` narrow the list; both may be given, and neither means every change of the app's sessions. **`limit`** is the page size: 0 or absent means 50, and no page is longer than 200. **`next`** is absent on the last page; pass it as `cursor` for the page after it. A page may hold fewer than `limit` and still have a `next` (a page never exceeds one frame): only an absent `next` ends the list. A change made meanwhile is never on a later page: it would have come first. A cursor whose change is gone (its app was purged between pages) is `bad_request`: list again from the start.

## Rules

- **Only the window undoes.** `proto::auth` refuses `files.undo` to every app token with `capability_denied`, whatever its manifest says: an undo changes the person's files, so the window calls it after the person acts, as it does `permissions.grant`. An app that wants to offer an undo asks the window to.
- **An app sees only its own.** An app lists the changes of its own sessions, and only when its manifest names the `files` kit; naming another app is `capability_denied`. The shell must name the app (`bad_request` otherwise). A session or change id that is not that app's, and a folder id that was never linked to it, is `not_found`, as is an app the engine never approved.
- **An undo puts back only what its change touched.** The places the change touched are as they were just before it: the file a write or an edit changed; both ends of a move; a trashed file or folder, with everything under it, back from the Trash. Nothing else in the folder moves, so another session's change elsewhere in it stays. A folder a change had to make goes once nothing is left in it: with the last change in it to be undone.
- **An undo never replaces a later change the engine recorded.** While a later change in the same linked folder that is not undone touched any of the same places (one path at or under the other), the undo is refused with `changed_since` and changes nothing. Undo the later change first; then the earlier one goes through. The error's message names the place the later change touched. So changes on the same place are undone newest first, and changes on different places in any order: undoing an older change after newer ones never loses a file a session wrote. The later change counts whichever of the app's sessions made it. In the examples here `change-10` wrote `Design/notes.md` after `change-7` moved it away, so `change-7` waits.
- **An undo never goes over an edit made since.** Before it writes anything, the engine checks that every place the change touched still holds exactly what the change left: the same content for a file it wrote or edited (compared by a hash taken when the change was made); for a move, nothing where the file was and the same content where it went; for a trash, nothing at the place. For a folder that was moved or trashed, the check covers everything under it: the same names, each with the same content. Every folder above a place must still be there, as a folder. If any place differs, whatever changed it (the person's own edit, another program, another app through its own link to the same folder), the undo is refused with `undo_conflict`, the message names the place, and nothing is written.
- **Only the person overrides that.** On `undo_conflict` the window shows the person that the file was changed since and that undoing replaces what is there now; if they confirm, it sends the undo again with `overwrite: true`. The places are then put back over what is there: what is there now (an edited file, a file or folder added since) goes to the Trash, never away, and a folder above what comes back that was removed is made again. It is all or nothing: every place, both ends of a move and every folder above them, is checked before anything is written or moved, and if one fails the undo is refused and nothing changes. `overwrite` lifts only the check that a place holds what the change left. Everything else still refuses: a later recorded change answers `changed_since`, the folder no longer linked or not writable answers as without `overwrite`, and a folder above a place that is now a file still answers `undo_conflict`. So the window can get `undo_conflict` after the person confirmed; it then tells them the undo cannot go through until that file is moved.
- **`changed_since` or `undo_conflict`.** `changed_since` is a later change the engine recorded in the same linked folder: there is something to undo first. `undo_conflict` is a place that does not match and no such change: only the person can decide. A linked folder is one app's, with its own id, so a change another app made to the same file through its own link is not a recorded later change here; it shows as `undo_conflict`.
- **A purge takes the undo with it.** `sessions.purge` deletes an app's sessions and what the engine kept for their undo; the files stay as they are, and the app's changes leave the list.
- **`reversible: true` is not a promise.** It says the engine holds the earlier state, not that the undo goes through now: it may wait for a later change, or stop at a place changed since, as above.
- **An unlinked folder's changes stay listed** under their sessions with `reversible: false`, and an undo there is `folder_not_linked`: the engine no longer reaches the folder. Linking the path again is a new folder with a new id; it brings no undo back. A folder narrowed to `read` takes no undo: `capability_denied`, with a message that names the folder ("Design is linked for reading only."), and nothing changes. Its changes stay listed as they were, and widening the folder again lets the undo through; the window confirms an undo with the person first. A folder that was unlinked still filters `files.changes` by its id.
- **Once.** An undone change answers `already_undone`.

```json
{"type":"event","subscription":7,"event":"file_change","data":{"id":"change-10","app":"com.isonomic.chat","session":"s-2","call":"c-6","folder":"folder-1","path":"Design/notes.md","kind":"write","at":1765301000000,"reversible":true,"undone":false}}
{"type":"request","id":407,"method":"files.undo","params":{"app":"com.isonomic.chat","change":"change-7"}}
{"type":"response","id":407,"error":{"code":"changed_since","message":"A later change touched Design/notes.md. Undo that change first."}}
{"type":"request","id":408,"method":"files.undo","params":{"app":"com.isonomic.chat","change":"change-8"}}
{"type":"response","id":408,"error":{"code":"not_undoable","message":"Nothing was kept to undo this change with."}}
{"type":"request","id":413,"method":"files.undo","params":{"app":"com.isonomic.chat","change":"change-5"}}
{"type":"response","id":413,"error":{"code":"undo_conflict","message":"Design/tokens.css was changed since. Nothing was undone."}}
{"type":"request","id":414,"method":"files.undo","params":{"app":"com.isonomic.chat","change":"change-5","overwrite":true}}
{"type":"request","id":412,"token":"tok-chat-1","method":"files.undo","params":{"app":"com.isonomic.chat","change":"change-9"}}
{"type":"response","id":412,"error":{"code":"capability_denied","message":"app com.isonomic.chat may not call files.undo"}}
```

## Events

The shell hears of changes on its status subscription (`system.subscribe`), as it does of connections: one `file_change` carrying the whole `FileChange` when a change is made, and again whenever it reads differently (it was undone, or `reversible` turned `false` because its folder was unlinked). The newest event for an `id` replaces what the window held. No event says a change is gone: after `sessions.purge` of an app, drop that app's changes. Nothing on the wire tells the window that an app was removed either; drop its changes when the window removes it. An event over the frame limit is dropped (`docs/versioning.md`): the window's view is stale until it lists again. An app gets no event; its sessions' `tool.result` events already tell it of each change.

```json
{"type":"event","subscription":7,"event":"file_change","data":{"id":"change-10","app":"com.isonomic.chat","session":"s-2","call":"c-6","folder":"folder-1","path":"Design/notes.md","kind":"write","at":1765301000000,"reversible":true,"undone":false}}
```

In the client, `client.files().announced()` is a watch of the newest state per id since it connected; await `changed()`, never poll. It is empty after a reconnect: list again. A purge made through the same client drops the app's entries from it.

## Errors

| Code | When |
| --- | --- |
| `capability_denied` | An app token called `files.undo`; an app named another app; an app whose manifest does not name the `files` kit, or without the `agents` capability |
| `bad_request` | The shell's `files.changes` without an app; a `cursor` that is no page's `next`, or whose change is gone |
| `not_found` | No such app; no such session or change for that app; a folder id never linked to it |
| `already_undone` | `files.undo` of a change that was undone |
| `folder_not_linked` | `files.undo` of a change in a folder no longer linked to the app |
| `not_undoable` | `files.undo` of a change with `reversible: false` in a folder that is still linked |
| `changed_since` | `files.undo` while a later change that is not undone touched one of the same places. Nothing was changed |
| `undo_conflict` | `files.undo` without `overwrite` where a place the change touched no longer holds what the change left, or a folder above one was removed or is no longer a folder; with `overwrite`, only a folder above that is now a file. Nothing was written; the message names the place |
| `internal` | The file service failed part-way (the disk refused a write, say). The change stays not undone; the message says what failed |

For `files.undo`, apart from `internal`, they are checked in that order, so an undone change in an unlinked folder is `already_undone`.

## What an engine does

The list is the engine's own record; the undo is its file service's (`harness_toolkit::files::FileSystem`).

- **Record each change** when a files tool's result says one was made: the session and call (together the service's `ChangeId`), and from the result's `meta` the folder (`scope`), `path`, `to`, and whether `pre_image` is there, which is `reversible`. A call that failed, or an edit that found nothing to change, made no change. The result does not say so outright: `pre_image` is there only when something changed and can be undone, so a result without it is either no change or a change nothing was kept for. An engine tells the two apart from what it knows of the call (the test engine reads the result's text, which starts with "No change").
- **Undo** with `FileSystem::undo_with(app, ChangeId { session, call }, overwrite)`, and answer its `files.changed_since` as `changed_since` and its `files.undo_conflict` as `undo_conflict`. The service answers "done" for a change it does not know and for one it kept nothing for, so check the record first: the id, `undone`, the folder still linked, `reversible`.
- **The file service makes the check against edits made since**, inside its undo: it notes what each change left as the change is made (for a moved or trashed folder, every name under it and each one's content; that a place is empty, after a move or a trash) and refuses, writing nothing, where a place holds anything else or a folder above it was removed or is no longer a folder. A service of the engine's own does the same, comparing content by a hash, under one lock with the write.
- **`overwrite: true`** is the service's too: `undo_with(.., true)` moves what is there now to the Trash, makes a removed folder above again, notes that the undo overwrote and what it moved, and checks every place before it changes anything. A service that refuses with `files.undo_conflict` must implement `undo_with` itself: the default calls `undo`, drops `overwrite`, and fails the files contract's overwrite row (`files::contract`). A service that wraps another passes `overwrite` on.
- **Purge**: `FileSystem::forget` already drops what was kept; drop the record's entries too.
- **Tell the shell** with a `file_change` on every status subscription.
- Keep `id` stable for as long as the change is listed, and page by position in the record, not by time: two changes may share an `at`.

## Open points

- **Whether a result made a change.** A flag in the files tool result's `meta` saying a change was made would replace the inference above.
- **Which change an undo waits for.** A window learns that an undo waits only by trying it. An optional field naming the later change would let it say so before; the file service has no call that answers this without undoing.
- **A change the service can no longer undo** (what it kept was dropped for space or age) has no way to turn `reversible` to `false`: the service does not tell the engine.
- **An undo an app starts.** It would carry the person's user-action token, as `approvals.decide` does; how such a token is minted outside an approval is not decided (the same open point as `permissions.request`).

## Test engine

`TestEngine::files()` reaches the in-memory folders the files kit works on; name a folder by its id.

- `put(folder, path, text)` puts a file there with no change recorded, as the person's own edit would (over a file a session changed, that change's undo then answers `undo_conflict`); `read` and `snapshot` read it back, for comparing a folder before and after.
- `keep_nothing(folder)`: changes there from now on ask as ones that cannot be undone and list with `reversible: false`.
- The list is read from the session logs, and the undo is the kit's own in-memory store's: the store decides every undo, both its `changed_since` and its `undo_conflict`, so the rules above are the kit's. Each link has its own in-memory folder, so two apps never share a file.
- An undo with `overwrite: true` is the store's too (`undo_with`): what was there goes to the store's Trash, which `trashed(folder)` lists, as paths inside the folder; `overwritten()` lists each undo told to overwrite that went past the check, by change `id`, with what it moved (none, where what the change left was only removed).
- A change's `id` is made of its session and call. Changes list in the order they were made, whatever the clock says; only changes that two sessions make within one call to the engine fall back to their time, then their session.
- `file_change` events follow every call that may have made or altered a change, and `agents().advance`.
