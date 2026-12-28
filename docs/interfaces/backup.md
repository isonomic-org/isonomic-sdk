# `backup` interface

Snapshots of the whole Capsule at a destination the person picks (a folder, or the account's Cloud Vault), and a restore on another computer, opened by an approval from a computer of the account or by the owner phone wallet. Shell only: an app is refused every method with `capability_denied`, and another device over the device link with `device_not_allowed`. Every example is a frozen fixture in `crates/proto/fixtures/v0/backup.jsonl`. The engine side is isonomic-capsule's `crates/archive` (`docs/archive.md` there); the request is isonomic-capsule#256. Cloud Vault stores that archive as it is (isonomic-sdk#195).

## What a snapshot holds

The person's chats, memory, settings, automations, stored files, the apps' database and the vector store, encrypted. Models are not in it: they are downloaded again. This computer's Isonomic ID, its app tokens, its sign-ins, its connections and its linked folders are not in it either: a computer a backup is restored on keeps its own, and the person links folders and connects tools again there. Automations come back turned off.

A destination sees how many packs there are, their sizes and when they come, never a name or a word of what is in them.

## The key

The key never crosses the wire, and no service holds it, sealed or not. Each Capsule has one backup key, kept in the computer's key store. Beside the snapshots the engine keeps a public list of **wraps**: the key sealed to each party that may open it. A party is either a computer of the account (sealed to its encryption key in the account's key log) or the owner phone wallet (sealed to a key derived from one fixed wallet signature). A computer opens a backup if a wrap names it, or if the owner wallet signs the fixed message again on it. Nothing else opens it. The wraps list holds no secret; the format and its checks are the engine's and the account service's (isonomic-research `architect/backup-restore.md`, sections 3 and 8).

`Backup.openers` is that list as the window shows it:

| Field | Meaning |
| --- | --- |
| `computers [{ id, name, this }]` | The computers the key is sealed to: the established computers of the account, and every computer one of them approved. `id` is the one `account.devices` lists; `this` marks the computer answering. A computer of the account that is not listed opens nothing until it is approved |
| `wallet? { address, key }` | The owner phone wallet, once `backup.wallet_link` sealed the key to it; `key` is the number of the key it signed for (1 until the wallet is replaced or the key turned) |
| `only_this_computer` | Only this computer can open the backup, and no wallet. Say so on the Backups page, and before turning backups on: "Only this computer can open these backups. If you lose it, nobody can open them, not even us. Connect a phone wallet or add a second computer so you can.", with Connect phone wallet (`backup.wallet_link`) and Add a computer |

An engine older than this leaves `openers` out; show no who-can-open row then.

Who can open a backup when a computer is lost:

| Account | Another computer left | No computer left |
| --- | --- | --- |
| A phone wallet is the owner wallet | Yes: the old computer approves, or the wallet signs | Yes: the wallet signs on the new computer |
| Email only | Yes: the old computer approves | No. The backup is lost, and the app said so before |
| The built-in wallet | Yes: the old computer approves | No: its key lives in the lost computer's chip |

**The wallet.** `backup.wallet_link` asks the owner phone wallet to sign the fixed message twice and compares the two. A contract wallet, or one whose two signatures differ, cannot open backups (`backup_wallet_unsupported`: "This wallet can't open your backups. Add a second computer instead."), and nor can an account with no phone wallet: link one with `account.wallet_pair_begin { purpose: link }` first. A wallet other than the account's owner wallet is `backup_wallet_mismatch`. Once it signs, the engine seals the backup key to it and records that, signed by this computer; the answer is the backup with `openers.wallet` set. A computer that joined in the last 30 days may not do this (`account_refused`), so a newcomer cannot plant its own wallet. Anyone who gets the wallet to sign that exact message can open the backups; the message says so, and the window shows it only inside Isonomic.

**Approving a computer.** When a computer joins the account (an `account_change` with `device_joined`), it gets no wrap until a computer that opens the backups approves it: show "<Computer> joined your account. Let it open your backups?", and on yes call `backup.approve { device }`. The engine asks for the Mac's password or Touch ID first, then seals each backup key it holds to the newcomer; the answer lists it in `openers.computers`. The approval is asked every time a computer joins. A computer that joined in the last 30 days cannot approve one (`account_refused`); a computer that is not in the account is `not_found`, and this computer itself `bad_request`. A computer removed from the account is dropped from the wraps at each computer's next save; old snapshots it could read stay readable to it.

**The phone, while it is asked.** `backup.wallet_link`, and a restore with `wallet: true`, wait while the phone pairs and signs (`waits_long`). Meanwhile `Backup.signing` shows where it stands, on every `backup_change`: `pairing` (the same `{ session, uri, expires_at, computer_name, fingerprint }` a sign-in pairing shows: draw `uri` as a QR code), the flat `step` and `state` of an account pairing (`waiting`, then `connected { wallet, wallet_name }`, then `signing`), and `signature` (0 before the phone is asked, then 1, and 2 while `wallet_link` asks again to compare). The call's answer or error ends it, and `signing` is then gone. The window stops it with `account.wallet_pair_cancel { session }`, as it stops a sign-in pairing; the call then answers `wallet_declined`, as it does when the person refuses on the phone or the pairing runs out. While "Only this device" is on, both are `remote_disabled`; one phone signing at a time, another is `backup_running`.

## Types

All in `isonomic_proto::backup`. Times are Unix seconds; sizes are bytes.

| Type | Fields |
| --- | --- |
| `Backup` | `destination?`, `automatic`, `every`, `last?` (the last snapshot saved from here), `next_at?` (when the next one runs on its own), `running?`, `problem?` (why the last save failed; cleared by one that succeeds), `restore?` (a fetched restore waiting for the engine's restart), `vault?` (while the destination is Vault, once the engine has heard from it), `openers?` (who can open this Capsule's backup, above), `signing?` (the phone wallet while a call waits on it, above) |
| `Destination` | `{kind: "folder", path}`: a full path, on this computer or a disk plugged into it. `{kind: "vault"}`: the Cloud Vault of the account this computer is in. A kind from a newer engine decodes as `unrecognized` |
| `Vault` | `plan` (`testing`: free while Cloud Vault is tested; a plan from a newer engine decodes as `unrecognized`), `used` (bytes this account's snapshots take there, of every computer) |
| `Every` | `hourly`, `daily` (the default), `weekly` |
| `Snapshot` | `backup` (the name a destination keeps one Capsule's snapshots under: 1 to 128 ASCII letters and digits; send it back as given), `number` (1 for the first, one more for each), `made_at` (by the clock of the computer that made it), `bytes`, `computer?` (a name to show) |
| `Running` | `what` (`saving`, `fetching`), `done` (sent again as it grows, at most a few times a second), `total?` (for a save, only what is new since the last snapshot) |
| `Problem` | `code` (an error code below), `message` (plain words), `at` |
| `RestoreReady` | `snapshot`, `files` |
| `Openers` | `computers [Opener { id, name, this }]`, `wallet? WalletOpener { address, key }`, `only_this_computer` |
| `WalletSigning` | `pairing` (`account::WalletPairing`), flattened `account::PairingStep` (`step`, `state`, ...), `signature` |

A folder must be a full path (`/…`, or `X:\…` on Windows) with no `..`, at most 4,096 bytes; a backup's name must be as listed; an `every` of a kind the engine does not know is refused; a list names a folder or Vault, not both, and a restore exactly one; an approval names a computer id of 1 to 256 bytes of printable ASCII. Each is `bad_request` before the engine keeps or reads anything (`backup::check_configure`, `check_list`, `check_restore`, `check_approve`, which `proto::auth` runs on the shell's calls). In Rust, build a list with `ListSnapshots::of(place)` and a restore with `Restore::of(place, snapshot)` (and `.with_wallet()` to open it with the wallet), where a place is a `Destination`; one of a kind this build does not know is `bad_request` before anything is sent.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `backup.get` | `{}` | `backup` |
| `backup.configure` | `{ destination?, automatic?, every? }`: a field left out stays as it is | `backup` as it now stands. Turning `automatic` on with no destination is `backup_no_destination`. A new destination clears `last` and `problem`: the next save there starts from what that destination holds. A new destination while a save runs is `backup_running` |
| `backup.now` | `{ after? }` | `snapshot`, once it is saved. The client waits with no call timeout (`waits_long`) |
| `backup.snapshots` | `{ folder?, vault? }` | `snapshots { items, as_of? }`, newest first: this Capsule's at its destination, or with `folder` every Capsule's in that folder, or with `vault: true` every Capsule's of the account in Vault. No destination and neither field answers no items |
| `backup.restore` | `{ folder? or vault?, backup, number, wallet? }`: where it was listed; `wallet: true` opens it with the owner phone wallet | `restore_ready`, once it is fetched (`waits_long`). A backup no wrap opens for this computer is `backup_needs_approval`, `backup_needs_wallet` or `backup_locked` (below) |
| `backup.restore_cancel` | `{}` | `done`: a running fetch stops (its `backup.restore` answers `backup_cancelled`), and so does a wallet restore while the phone is asked, or a fetched restore that is not in place is thrown away. While a save runs, `backup_running` |
| `backup.wallet_link` | `{}` | `backup` with `openers.wallet` set, once the owner phone wallet signed twice (`waits_long`; `signing` meanwhile) |
| `backup.approve` | `{ device }`: a computer of the account, by its `account.devices` id | `backup` with the computer in `openers.computers`, after the Mac's password or Touch ID (`waits_long`) |

Every change of the backup reaches the shell as a `backup_change` event, the whole `Backup`, on its status subscription (`system.subscribe`): a setting changed, a save or fetch started, its progress, its end, a failure. The client keeps the latest (`BackupCalls::changes`).

## Saving

`backup.now` saves only what is new since the last snapshot: a second save of an unchanged Capsule is small. A save cut short leaves the last snapshot as it was, and a save is not stopped once it runs. One save or fetch runs at a time; another is `backup_running`.

A snapshot is of still files, so the engine may pause its own services while it reads them (the apps' database above all). Calls that need a paused service wait or answer as they do while that service restarts (`docs/interfaces/system.md`); the status subscription shows it. How long a pause lasts is the engine's to keep short.

Two computers of one account may back up to the same folder. A save never writes over another computer's snapshot:

- `backup_conflict`: a snapshot of this Capsule's backup was saved there since the last one this computer knows of: another computer's, or this computer's own when the answer to its last save was lost (`snapshot.computer` shows which). The error's `snapshot` is that one, to show (its computer and date) and to choose over: `backup.now { after: snapshot.number }` saves on top of it, and only that one; leaving it is also a choice.
- `backup_went_back`: the folder no longer has the last snapshot saved from here, so it lost or hides one. Nothing is written; tell the person.

A folder that is not there (a disk not plugged in) is `backup_unreachable`. Anything else that stops a save (a full disk, a write the disk refused, data that could not be read whole, an earlier restore not finished, a Capsule too large for the format) is `backup_failed`, in plain words. Each of these is also kept as the backup's `problem` until a save succeeds.

## Cloud Vault

Vault keeps the engine's own snapshots, the same packs and head a folder holds, encrypted with the same key. It stores them and never opens them: a snapshot in Vault is opened, like one in a folder, only by a computer a wrap names or by the owner wallet. Vault keeps each backup's wraps list beside its snapshots, and keeps a list only when its writer and every computer it names are in the account's key log. It is the account's, so every computer in the account sees the same snapshots there, and the conflict rules above apply as they do to a shared folder.

- Vault needs the network. While "Only this device" is on (the remote switch), choosing it, listing it, saving to it and restoring from it are `remote_disabled`, kept as `problem` for a save. A Vault the network does not reach is `backup_unreachable`, on each of these calls: the engine reaches Vault before it keeps it as the destination.
- An engine older than this ignores `vault` on a list and answers its own destination's snapshots. Offer Vault only with an engine at this SDK version or later (the window and its engine ship together).
- The calls that name Vault and answer at once (`backup.configure` to it, `backup.snapshots { vault }`) are timed as calls that reach a service (`Options::service_call_timeout`); a save and a restore wait with no limit, as they do for a folder. The client cannot tell that `backup.snapshots {}` reaches Vault when it is the destination, so that list waits the default call timeout; `{ vault: true }` (every Capsule's there) waits the service one.
- On a new computer, sign in to the account first (`account.sign_in_*`): until then this computer is an account of its own, and its Vault is empty.
- `as_of` is left out until Vault's statements are on a chain: tell the person a snapshot's age and computer before a restore, as for a folder.
- The plan is `testing` while Vault is tested: nothing is owed. Paid plans, and the calls to choose one, come before launch as new `plan` kinds and calls; nothing here changes for them.

## Restoring on another computer

1. On a new computer, sign in to the account first (`account.sign_in_*`, or the phone wallet with `account.wallet_pair_begin { purpose: join }`). The account admits the computer; it is on probation for 30 days and gets no backup key without an approval.
2. `backup.snapshots { folder }` lists what is in the folder the person points at (or `{ vault: true }`, what the account keeps in Vault). A folder cannot prove that the newest snapshot there is the newest one made (`as_of` is left out), so show each snapshot's age and computer before the person picks one.
3. `backup.restore { folder, backup, number }` (or `{ vault: true, backup, number }`). The engine opens the backup with this computer's own wrap first. With none, it answers who else can open it, and nothing is fetched:
   - `backup_needs_approval`: another computer of the account opens the backup and can let this one in. Tell the person to approve this computer there (the other computer shows the approval; its `backup.approve`), then restore again. The error's `wallet` is set when the owner wallet can open the backup too: offer both.
   - `backup_needs_wallet`: no computer is left that can approve, but the backup is sealed to the owner wallet, whose address is the error's `wallet`. Restore again with `wallet: true`: the engine pairs the phone (`signing` on `backup_change`), asks it to sign the fixed message once, checks the signer is the owner wallet (`backup_wallet_mismatch` if not), opens the backup and fetches it.
   - `backup_locked`: no computer or wallet left can open it. Say: "Your earlier backups were locked to computers that are no longer in your account. They can't be opened. Your new backup starts now.", and start a fresh backup (`backup.configure`, `backup.now`). The old snapshots stay listed until the person deletes them or a lost computer returns.
4. Once it is fetched the call answers `restore_ready`. The engine may keep running meanwhile; nothing in use changes yet.
5. The window restarts the engine. On its next start, before anything opens the Capsule's data, the engine puts the restore in place and sets what was there aside. `backup.get` then shows no `restore`.

A restore never merges: on a computer that already holds chats, memory, automations or files it is `backup_not_fresh`, checked before the phone is asked. A snapshot that is not there is `not_found`. A fetch that cannot finish for another reason (a full disk, say) is `backup_failed`, and changes nothing in use. A backup the engine will not use (damaged, made by a newer version) is `backup_refused`, with plain words that say which. `backup_key_missing` comes only from an engine older than this SDK; treat it as `backup_locked`.

## Not in this slice

Restoring one app or one document, a paid Vault plan and the calls to choose one, a "checked" date per snapshot, and dropping old snapshots. Wraps given on their own once a computer's 30 days of probation end, turning the key number, replacing the owner wallet, and marking each listed snapshot as one this computer can or cannot open. Desktop keeps 7 daily, 4 weekly and 12 monthly snapshots as a fixed rule; until the engine drops old ones it keeps them all, and nothing on the wire changes when it starts to.

## Test engine

`TestEngine::backup()` (`FakeBackup`): saves and fetches end at once unless held (`hold`, `release`, `progress`); a held fetch stops on `backup.restore_cancel`; `unplug` and `plug` a folder or Vault (each place is a `&Destination`); `seed`, `other_computer_saves` and `lose_newest`, each of which sends a `backup_change`; `set_used`, `set_key` (whether a wrap names this computer, on at first), `set_now`; `start_again` puts a fetched restore in place. Who opens: `openers` start as this computer alone (`COMPUTER_ID`); `set_approver(Some(name))` leaves another computer that can approve this one, `seal_to_wallet(true)` seals the account's backups to the owner wallet (`PHONE_WALLET`), `set_probation(true)` makes this computer a newcomer, and `set_phone(Phone::Other | Contract | Unsteady | Declines)` scripts the phone (another wallet, `OTHER_WALLET`; a contract wallet; two signatures that differ; a refusal). `backup.approve` takes a computer `FakeAccount::device_joins` added. A phone signing runs through at once; while held it waits at `waiting` until `release`, and `account.wallet_pair_cancel` with its session stops it. The test engine does not ask for Touch ID, and does not check that the account has a phone wallet. Vault follows the remote switch (`FakeModels::set_remote_enabled`, off at first) and is on the `testing` plan. This Capsule's snapshots go under `BACKUP_NAME`, made by `COMPUTER`; another computer is `OTHER_COMPUTER`. `fail_next("backup.restore", ..)` scripts any other refusal. A refusal scripted that way is not kept as `problem`. The test engine does not model an earlier restore not finished: a second fetch replaces a waiting restore. Each fetch has its own number, so a cancel stops only the fetch it was sent for.
