# `backup` interface

Snapshots of the whole Capsule at a destination the person picks (a folder, or the account's Cloud Vault), and a restore on another computer. Shell only: an app is refused every method with `capability_denied`, and another device over the device link with `device_not_allowed`. Every example is a frozen fixture in `crates/proto/fixtures/v0/backup.jsonl`. The engine side is isonomic-capsule's `crates/archive` (`docs/archive.md` there); the request is isonomic-capsule#256. Cloud Vault stores that archive as it is (isonomic-sdk#195).

## What a snapshot holds

The person's chats, memory, settings, automations, stored files, the apps' database and the vector store, encrypted. Models are not in it: they are downloaded again. This computer's Isonomic ID, its app tokens, its sign-ins, its connections and its linked folders are not in it either: a computer a backup is restored on keeps its own, and the person links folders and connects tools again there. Automations come back turned off.

A destination sees how many packs there are, their sizes and when they come, never a name or a word of what is in them.

## The key

The key never crosses the wire. The engine keeps it, and a computer that restores needs the person's recovery kit to open it (the Settings line "Backups are encrypted. To restore on another computer you need your recovery kit."). A restore on a computer that does not hold the key yet answers `backup_key_missing`: restore the kit with `identity.kit_restore`, then try again. Where the engine keeps the key, and how the kit opens it, is the engine's to decide.

## Types

All in `isonomic_proto::backup`. Times are Unix seconds; sizes are bytes.

| Type | Fields |
| --- | --- |
| `Backup` | `destination?`, `automatic`, `every`, `last?` (the last snapshot saved from here), `next_at?` (when the next one runs on its own), `running?`, `problem?` (why the last save failed; cleared by one that succeeds), `restore?` (a fetched restore waiting for the engine's restart), `vault?` (while the destination is Vault, once the engine has heard from it) |
| `Destination` | `{kind: "folder", path}`: a full path, on this computer or a disk plugged into it. `{kind: "vault"}`: the Cloud Vault of the account this computer is in. A kind from a newer engine decodes as `unrecognized` |
| `Vault` | `plan` (`testing`: free while Cloud Vault is tested; a plan from a newer engine decodes as `unrecognized`), `used` (bytes this account's snapshots take there, of every computer) |
| `Every` | `hourly`, `daily` (the default), `weekly` |
| `Snapshot` | `backup` (the name a destination keeps one Capsule's snapshots under: 1 to 128 ASCII letters and digits; send it back as given), `number` (1 for the first, one more for each), `made_at` (by the clock of the computer that made it), `bytes`, `computer?` (a name to show) |
| `Running` | `what` (`saving`, `fetching`), `done` (sent again as it grows, at most a few times a second), `total?` (for a save, only what is new since the last snapshot) |
| `Problem` | `code` (an error code below), `message` (plain words), `at` |
| `RestoreReady` | `snapshot`, `files` |

A folder must be a full path (`/…`, or `X:\…` on Windows) with no `..`, at most 4,096 bytes; a backup's name must be as listed; an `every` of a kind the engine does not know is refused; a list names a folder or Vault, not both, and a restore exactly one. Each is `bad_request` before the engine keeps or reads anything (`backup::check_configure`, `check_list`, `check_restore`, which `proto::auth` runs on the shell's calls). In Rust, build a list with `ListSnapshots::of(place)` and a restore with `Restore::of(place, snapshot)`, where a place is a `Destination`; one of a kind this build does not know is `bad_request` before anything is sent.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `backup.get` | `{}` | `backup` |
| `backup.configure` | `{ destination?, automatic?, every? }`: a field left out stays as it is | `backup` as it now stands. Turning `automatic` on with no destination is `backup_no_destination`. A new destination clears `last` and `problem`: the next save there starts from what that folder holds. A new destination while a save runs is `backup_running` |
| `backup.now` | `{ after? }` | `snapshot`, once it is saved. The client waits with no call timeout (`waits_long`) |
| `backup.snapshots` | `{ folder?, vault? }` | `snapshots { items, as_of? }`, newest first: this Capsule's at its destination, or with `folder` every Capsule's in that folder, or with `vault: true` every Capsule's of the account in Vault. No destination and neither field answers no items |
| `backup.restore` | `{ folder? or vault?, backup, number }`: where it was listed | `restore_ready`, once it is fetched (`waits_long`) |
| `backup.restore_cancel` | `{}` | `done`: a running fetch stops (its `backup.restore` answers `backup_cancelled`), or a fetched restore that is not in place is thrown away. While a save runs, `backup_running` |

Every change of the backup reaches the shell as a `backup_change` event, the whole `Backup`, on its status subscription (`system.subscribe`): a setting changed, a save or fetch started, its progress, its end, a failure. The client keeps the latest (`BackupCalls::changes`).

## Saving

`backup.now` saves only what is new since the last snapshot: a second save of an unchanged Capsule is small. A save cut short leaves the last snapshot as it was, and a save is not stopped once it runs. One save or fetch runs at a time; another is `backup_running`.

A snapshot is of still files, so the engine may pause its own services while it reads them (the apps' database above all). Calls that need a paused service wait or answer as they do while that service restarts (`docs/interfaces/system.md`); the status subscription shows it. How long a pause lasts is the engine's to keep short.

Two computers of one account may back up to the same folder. A save never writes over another computer's snapshot:

- `backup_conflict`: a snapshot of this Capsule's backup was saved there since the last one this computer knows of: another computer's, or this computer's own when the answer to its last save was lost (`snapshot.computer` shows which). The error's `snapshot` is that one, to show (its computer and date) and to choose over: `backup.now { after: snapshot.number }` saves on top of it, and only that one; leaving it is also a choice.
- `backup_went_back`: the folder no longer has the last snapshot saved from here, so it lost or hides one. Nothing is written; tell the person.

A folder that is not there (a disk not plugged in) is `backup_unreachable`. Anything else that stops a save (a full disk, a write the disk refused, data that could not be read whole, an earlier restore not finished, a Capsule too large for the format) is `backup_failed`, in plain words. Each of these is also kept as the backup's `problem` until a save succeeds.

## Cloud Vault

Vault keeps the engine's own snapshots, the same packs and head a folder holds, encrypted with the same key. It stores them and never opens them: a snapshot in Vault is restored, like one in a folder, only with the recovery kit. It is the account's, so every computer in the account sees the same snapshots there, and the conflict rules above apply as they do to a shared folder.

- Vault needs the network. While "Only this device" is on (the remote switch), choosing it, listing it, saving to it and restoring from it are `remote_disabled`, kept as `problem` for a save. A Vault the network does not reach is `backup_unreachable`, on each of these calls: the engine reaches Vault before it keeps it as the destination.
- An engine older than this ignores `vault` on a list and answers its own destination's snapshots. Offer Vault only with an engine at this SDK version or later (the window and its engine ship together).
- The calls that name Vault and answer at once (`backup.configure` to it, `backup.snapshots { vault }`) are timed as calls that reach a service (`Options::service_call_timeout`); a save and a restore wait with no limit, as they do for a folder. The client cannot tell that `backup.snapshots {}` reaches Vault when it is the destination, so that list waits the default call timeout; `{ vault: true }` (every Capsule's there) waits the service one.
- On a new computer, sign in to the account first (`account.sign_in_*`): until then this computer is an account of its own, and its Vault is empty.
- `as_of` is left out until Vault's statements are on a chain: tell the person a snapshot's age and computer before a restore, as for a folder.
- The plan is `testing` while Vault is tested: nothing is owed. Paid plans, and the calls to choose one, come before launch as new `plan` kinds and calls; nothing here changes for them.

## Restoring on another computer

1. `backup.snapshots { folder }` lists what is in the folder the person points at (or `{ vault: true }`, what the account keeps in Vault). A folder cannot prove that the newest snapshot there is the newest one made (`as_of` is left out), so show each snapshot's age and computer before the person picks one.
2. `backup.restore { folder, backup, number }` (or `{ vault: true, backup, number }`) fetches it into the Capsule and answers `restore_ready`. The engine may keep running meanwhile; nothing in use changes yet.
3. The window restarts the engine. On its next start, before anything opens the Capsule's data, the engine puts the restore in place and sets what was there aside. `backup.get` then shows no `restore`.

A restore never merges: on a computer that already holds chats, memory, automations or files it is `backup_not_fresh`. A snapshot that is not there is `not_found`. A fetch that cannot finish for another reason (a full disk, say) is `backup_failed`, and changes nothing in use. A backup the engine will not use (the wrong key, damaged, made by a newer version) is `backup_refused`, with plain words that say which.

## Not in this slice

Restoring one app or one document, a paid Vault plan and the calls to choose one, a "checked" date per snapshot, and dropping old snapshots. Desktop keeps 7 daily, 4 weekly and 12 monthly snapshots as a fixed rule; until the engine drops old ones it keeps them all, and nothing on the wire changes when it starts to.

## Test engine

`TestEngine::backup()` (`FakeBackup`): saves and fetches end at once unless held (`hold`, `release`, `progress`); a held fetch stops on `backup.restore_cancel`; `unplug` and `plug` a folder or Vault (each place is a `&Destination`); `seed`, `other_computer_saves` and `lose_newest` send a `backup_change`; `other_computer_saves`, `lose_newest`, `seed`; `set_used`, `set_key`, `set_now`; `start_again` puts a fetched restore in place. Vault follows the remote switch (`FakeModels::set_remote_enabled`, off at first) and is on the `testing` plan. This Capsule's snapshots go under `BACKUP_NAME`, made by `COMPUTER`; another computer is `OTHER_COMPUTER`. `fail_next("backup.restore", ..)` scripts any other refusal. A refusal scripted that way is not kept as `problem`. The test engine does not model an earlier restore not finished: a second fetch replaces a waiting restore. Each fetch has its own number, so a cancel stops only the fetch it was sent for.
