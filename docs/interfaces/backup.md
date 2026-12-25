# `backup` interface

Snapshots of the whole Capsule at a destination the person picks, and a restore on another computer. Shell only: an app is refused every method with `capability_denied`, and another device over the device link with `device_not_allowed`. Every example is a frozen fixture in `crates/proto/fixtures/v0/backup.jsonl`. The engine side is isonomic-capsule's `crates/archive` (`docs/archive.md` there); the request is isonomic-capsule#256.

## What a snapshot holds

The person's chats, memory, settings, automations, stored files, the apps' database and the vector store, encrypted. Models are not in it: they are downloaded again. This computer's Isonomic ID, its app tokens, its sign-ins, its connections and its linked folders are not in it either: a computer a backup is restored on keeps its own, and the person links folders and connects tools again there. Automations come back turned off.

A destination sees how many packs there are, their sizes and when they come, never a name or a word of what is in them.

## The key

The key never crosses the wire. The engine keeps it, and a computer that restores needs the person's recovery kit to open it (the Settings line "Backups are encrypted. To restore on another computer you need your recovery kit."). A restore on a computer that does not hold the key yet answers `backup_key_missing`: restore the kit with `identity.kit_restore`, then try again. Where the engine keeps the key, and how the kit opens it, is the engine's to decide.

## Types

All in `isonomic_proto::backup`. Times are Unix seconds; sizes are bytes.

| Type | Fields |
| --- | --- |
| `Backup` | `destination?`, `automatic`, `every`, `last?` (the last snapshot saved from here), `next_at?` (when the next one runs on its own), `running?`, `problem?` (why the last save failed; cleared by one that succeeds), `restore?` (a fetched restore waiting for the engine's restart) |
| `Destination` | `{kind: "folder", path}`: a full path, on this computer or a disk plugged into it. A kind from a newer engine decodes as `unrecognized` |
| `Every` | `hourly`, `daily` (the default), `weekly` |
| `Snapshot` | `backup` (the opaque name a destination keeps one Capsule's snapshots under; send it back as given), `number` (1 for the first, one more for each), `made_at` (by the clock of the computer that made it), `bytes`, `computer?` (a name to show) |
| `Running` | `what` (`saving`, `fetching`), `done`, `total?` |
| `Problem` | `code` (an error code below), `message` (plain words), `at` |
| `RestoreReady` | `snapshot`, `files` |

A folder must be a full path with no `..`, at most 4,096 bytes; anything else is `bad_request` before the engine keeps it or looks in it (`backup::check_folder`, which `proto::auth` runs on the shell's calls).

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `backup.get` | `{}` | `backup` |
| `backup.configure` | `{ destination?, automatic?, every? }`: a field left out stays as it is | `backup` as it now stands. Turning `automatic` on with no destination is `backup_no_destination` |
| `backup.now` | `{ after? }` | `snapshot`, once it is saved. The client waits with no call timeout (`waits_long`) |
| `backup.snapshots` | `{ folder? }` | `snapshots { items, as_of? }`, newest first: this Capsule's at its destination, or with `folder` every Capsule's in that folder. No destination and no folder answers no items |
| `backup.restore` | `{ folder, backup, number }` | `restore_ready`, once it is fetched (`waits_long`) |
| `backup.restore_cancel` | `{}` | `done`: a fetched restore that is not in place is thrown away |

Every change of the backup reaches the shell as a `backup_change` event, the whole `Backup`, on its status subscription (`system.subscribe`): a setting changed, a save or fetch started, its progress, its end, a failure. The client keeps the latest (`BackupCalls::changes`).

## Saving

`backup.now` saves only what is new since the last snapshot: a second save of an unchanged Capsule is small. A save cut short leaves the last snapshot as it was. One save or fetch runs at a time; another is `backup_running`, and so is `restore_cancel` while one runs.

Two computers of one account may back up to the same folder. A save never writes over another computer's snapshot:

- `backup_conflict`: another computer saved a snapshot of this Capsule's backup there since the last one from here. The message names its number. The person chooses: `backup.now { after: <that number> }` saves on top of it, and only that one; leaving it is also a choice.
- `backup_went_back`: the folder no longer has the last snapshot saved from here, so it lost or hides one. Nothing is written; tell the person.

A folder that is not there (a disk not plugged in) is `backup_unreachable`. Each of these, when a save fails, is also kept as the backup's `problem` until a save succeeds.

## Restoring on another computer

1. `backup.snapshots { folder }` lists what is in the folder the person points at. A folder cannot prove that the newest snapshot there is the newest one made (`as_of` is left out), so show each snapshot's age and computer before the person picks one.
2. `backup.restore { folder, backup, number }` fetches it into the Capsule and answers `restore_ready`. The engine may keep running meanwhile; nothing in use changes yet.
3. The window restarts the engine. On its next start, before anything opens the Capsule's data, the engine puts the restore in place and sets what was there aside. `backup.get` then shows no `restore`.

A restore never merges: on a computer that already holds chats, memory, automations or files it is `backup_not_fresh`. A snapshot that is not there is `not_found`. A backup the engine will not use (the wrong key, damaged, made by a newer version) is `backup_refused`, with plain words that say which.

## Not in this slice

Restoring one app or one document, a cloud destination (a new `kind`), a "checked" date per snapshot, and dropping old snapshots. Desktop keeps 7 daily, 4 weekly and 12 monthly snapshots as a fixed rule; until the engine drops old ones it keeps them all, and nothing on the wire changes when it starts to.

## Test engine

`TestEngine::backup()` (`FakeBackup`): saves and fetches end at once unless held (`hold`, `release`); `unplug` and `plug` a folder; `other_computer_saves`, `lose_newest`, `seed`; `set_used`, `set_key`, `set_now`; `start_again` puts a fetched restore in place. This Capsule's snapshots go under `BACKUP_NAME`, made by `COMPUTER`; another computer is `OTHER_COMPUTER`. `fail_next("backup.restore", ..)` scripts any other refusal.
