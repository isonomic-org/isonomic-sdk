# `account` interface

The person's Isonomic Account: what it is, the computers in it, signing in on the sign-in page (by email or with a wallet) or with an email code, the passkey, signing out and closing. Every example is a frozen fixture in `crates/proto/fixtures/v0/account.jsonl`.

**Shell only.** `proto::auth` refuses every `account.*` call to every app token with `capability_denied`.

## What an account is

- **An account is optional.** Everything local works without one. Every engine has a local identity from its first run (`docs/interfaces/identity.md`), and `account.get` answers it as an account of kind `local`: not signed in is a normal state, not an error.
- **A computer is a key in the account**, not a session. There is no password, no passphrase and no list of sessions.
- **Signing in on the page puts the account at the wallet's address** (below). **Signing in with an email code keeps the local identity's address.** For a new email the account is made from this computer's identity. For an email that has an account, the code alone brings this computer in (unless the account's strict mode is on); every computer already in it is told, and the person gets an email saying a new computer signed in.
- **The engine talks to Isonomic's sign-in service**; the window and apps never do. The service keeps the email and the address it points to, nothing else.
- **The recovery kit** stays on `identity.kit_*`: export, restore, saved and status.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `account.get` | `{}` | `account Account` |
| `account.devices` | `{}` | `devices [Device]`, this computer first |
| `account.rename_device` | `{ device, name }` | `devices [Device]` |
| `account.remove_device` | `{ device }` | `devices [Device]`; another computer only |
| `account.add_device_begin` | `{}` | `pairing { code, expires_at }`: a code to show for a joining computer |
| `account.add_device_finish` | `{ code }` | `account Account`, on the joining computer |
| `account.methods` | `{}` | `sign_in_methods { email?, wallet?, managed, strict }` |
| `account.email_begin` | `{ email }` | `challenge { challenge, email, expires_at, resend_at }` |
| `account.email_verify` | `{ challenge, code }` | `email_verified { challenge, outcome, address? }` |
| `account.email_create` | `{ challenge }` | `account Account`, after `outcome: new` |
| `account.email_join` | `{ challenge }` | `account Account`, after `outcome: existing` |
| `account.email_change_begin` | `{ email }` | `challenge`: codes to the new address and the current one |
| `account.email_change_finish` | `{ challenge, code, old_code }` | `sign_in_methods` |
| `account.email_remove` | `{}` | `sign_in_methods`; only with a linked wallet |
| `account.email_strict` | `{ on }` | `sign_in_methods` |
| `account.email_add_begin` | `{ email }` | `challenge`: a code to an email for an account that has none |
| `account.email_add_finish` | `{ challenge, code }` | `sign_in_methods` |
| `account.sign_out` | `{ keep_data }` | `account Account`: local again |
| `account.close_begin` | `{}` | `challenge`: a code for an email account, none for a wallet account |
| `account.close_finish` | `{ challenge, code?, person_confirmed }` | `account Account`: local again |
| `account.export` | `{}` | `account_export { file }` |
| `account.sign_in_begin` | `{ method }` | `sign_in_page { session, url, code, expires_at }` |
| `account.sign_in_finish` | `{ session }` | `signed_in { account, method, wallet, email? }`, once the person finishes on the page |
| `account.sign_in_cancel` | `{ session }` | `done` |
| `account.passkey` | `{}` | `passkey { set_up, added? }` |
| `account.wallet_create` | `{ email_challenge?, kit_confirmed? }` | `account Account`: the built-in wallet |
| `account.wallet_pair_begin` | `{ purpose }` | `wallet_pairing { session, uri, expires_at, computer_name, fingerprint }` |
| `account.wallet_pair_status` | `{ session, after? }` | `pairing_step { step, state, ... }` |
| `account.wallet_pair_cancel` | `{ session }` | `done` |

The built-in wallet and a phone wallet paired by QR code, with no browser: `docs/interfaces/account-wallet.md`.

## Shapes

- **`Account`**: `address` (opaque: show it as given), `kind` (`local`, `email`, `wallet`, `isonomic_wallet` for the built-in wallet), `deployed` (whether it exists on the chain), `anchor`, `created` (Unix seconds). `Account::signed_in()` is any kind but `local`.
- **`anchor`**: `not_anchored` (shown as "Not on the chain yet": an ordinary state, and the only one before a network is live), `anchored`, `behind` (a change is waiting to reach the chain), `checking`, `fork` (the chain holds a key change this computer did not make: the window raises it), `paused` ("Only this device" is on).
- **`Device`**: `id`, `name` (the person's, kept in the account's records on the person's computers, never on the chain), `kind` (`laptop`, `desktop`, `other`), `added`, `fingerprint`, `key_store?` (`secure_chip`, `system`), `this`, `pending` (a key change for it is waiting to reach the chain). A name is 1 to 64 bytes of plain text.
- **`SignInMethods`**: `email?`, `wallet?` (a linked wallet's address), `managed` (the service holds a key of the account, so an email code alone brings a computer in) and `strict`.
- **Codes** are six digits (`proto::account::check_code`); `OneTimeCode`'s `Debug` is redacted. An email address is checked by `check_email`; its refusal never repeats the address.
- A kind, state or outcome from a newer engine decodes as `unrecognized`.

## Signing in on the sign-in page

The way Desktop signs in. `method` is `email` (a code sent to the person's email, typed on the page) or `wallet` (a signature from a wallet the person connects on the page).

1. `sign_in_begin` asks the sign-in service for a page. The window opens `url` in the person's browser as given (it is opaque: never parse or build one) and shows `code` beside it; the page shows the same code, so the person can see it is the page this computer asked for. The code is not a secret and is never typed.
2. `sign_in_finish` waits until the person finishes on the page (the client sets no call timeout on it), then answers `signed_in`: the account now, the `method`, the `wallet` that signed this computer in and, for `email`, the `email`. An `account_change` with `signed_in` follows, as for every sign-in.
3. `sign_in_cancel` stops a sign-in, as when the person closes the window's dialog: a waiting `sign_in_finish` answers `sign_in_declined`. A connection that drops while its `sign_in_finish` waits cancels the sign-in the same way: nothing signs in that nobody is waiting for. Cancelling a page that already ended, or an unknown one, is `done` too.

- **Two addresses.** `account.address` is the account's address; `wallet` is the wallet's. They are the same today: the account lives at the wallet's address, for both methods (for `email`, the wallet the sign-in service keeps for that email). They may differ later. Show each as given and never derive one from the other.
- **The page ends** by `expires_at`. A page the person declined (a wallet signature refused, the page closed) is `sign_in_declined`; one that expired, as when a wallet never answered, or an unknown session, is `code_expired`. A page that ended once answers one finish; another finish for it is `code_expired`. If "Only this device" turns on, or the service goes, while the person is on the page, the finish answers `remote_disabled` or `service_unreachable`. Nothing changes in any of these; start again with `sign_in_begin`.
- **A first sign-in** makes the account at the wallet's address with this computer in it (`deployed: false`, `not_anchored` until the chain holds it). **An account that already has computers** follows the rules of `email_join`: a computer with data under its own identity is `account_refused`, and so is an `email` sign-in to an account in strict mode. A wallet's signature is the owner's own, so strict mode does not stop `wallet`.
- `sign_in_begin` on a computer that is signed in is `account_refused`; a `method` this engine does not know, or an empty session, is `bad_request`.

```json
{"type":"request","id":840,"method":"account.sign_in_begin","params":{"method":"email"}}
{"type":"response","id":840,"result":{"sign_in_page":{"session":"si-1","url":"https://sign-in.example.com/p/7Q2M","code":"WDJB-MJHT","expires_at":1794850900}}}
{"type":"request","id":841,"method":"account.sign_in_finish","params":{"session":"si-1"}}
```

## Passkey

`account.passkey` reads whether the person has a passkey for signing in, and when it was added. The person adds and removes it on the sign-in page, only once signed in: a passkey never makes an account, so a `local` account always reads `set_up: false`. The read works offline, from what the engine last learned from the service.

## Signing in with email

The email code flow, without the page. Its calls stay as they are.

1. `email_begin` sends a code. A code lasts until `expires_at`; the same call sends a new one from `resend_at` on (`rate_limited` before, with the wait in its message).
2. `email_verify` checks it. `outcome: new` means the email has no account; `existing` gives the account's `address`. A wrong code is `code_wrong`, whose message may say how many tries are left; the service decides how many it takes, then ends the challenge with `code_expired`.
3. `email_create` (for `new`) or `email_join` (for `existing`) finishes and spends the challenge. Calling the other one is `bad_request`.

```json
{"type":"request","id":732,"method":"account.email_begin","params":{"email":"name@example.com"}}
{"type":"response","id":732,"result":{"challenge":{"challenge":"ch-1","email":"name@example.com","expires_at":1794850600,"resend_at":1794850030}}}
{"type":"request","id":734,"method":"account.email_verify","params":{"challenge":"ch-1","code":"482913"}}
{"type":"response","id":734,"result":{"email_verified":{"challenge":"ch-1","outcome":"new"}}}
{"type":"request","id":735,"method":"account.email_create","params":{"challenge":"ch-1"}}
```

- **Strict mode** (`email_strict`, off by default): an email code alone brings no computer in. `email_join` is then `account_refused`; another computer of the account (`add_device_*`) or the recovery kit brings it in.
- **A computer with data under its own identity** (apps and chats) cannot join another account yet: `email_join` and `add_device_finish` answer `account_refused`, as `identity.kit_restore` does. Where that data would go is not settled.
- **Changing the email** sends a code to the new address and one to the current one; `email_change_finish` takes both.
- **Removing the email** is refused while it is the account's only way to sign in.

## Adding an email

An account with no email (a wallet account, or one whose email was removed) adds one with the same code step as signing in: `email_add_begin` sends a code to the address, and `email_add_finish` checks it and answers the account's `sign_in_methods`, now with the `email` and `managed: true`. From then on the email brings the account to a new computer, as for an email account; the account's address does not change. An `account_change` with `method_changed` follows.

- `email_add_begin` on a computer that is not signed in, or on an account that already has an email, is `account_refused` (the email changes with `email_change_*`). An email that has an account of its own is `account_refused` at the finish.
- Codes, expiry, resending and wrong codes work as for signing in. A challenge from another call is `code_expired`, and so is one this computer opened before it signed out: signing out ends the account's open challenges.
- Once the code is right, the challenge is spent, whether the email is added or refused.

```json
{"type":"request","id":760,"method":"account.email_add_begin","params":{"email":"name@example.com"}}
{"type":"request","id":761,"method":"account.email_add_finish","params":{"challenge":"ch-6","code":"482913"}}
{"type":"response","id":761,"result":{"sign_in_methods":{"email":"name@example.com","wallet":"0x3b7e9d1c5a2f48e06d9c1b7a4e3f2d8c6a5b0e19","managed":true,"strict":false}}}
```

## Computers

`add_device_begin` on a computer in the account shows a code; the joining computer types it into `add_device_finish`. `remove_device` takes another computer out; this computer leaves with `sign_out`, and naming it is `bad_request`. An unknown id is `not_found`.

## Signing out and closing

- **`sign_out`** works with no network; the change reaches the chain when the computer is next online. `keep_data: true` keeps chats, files, memory, models and connectors working here; `false` deletes everything the engine holds for the person on this computer. The window asks each time and never saves the choice. It works on the only computer of an account too, whether or not a recovery kit was ever saved: an email account signs in again with its email, a wallet account with its wallet. (The `account_refused` reply at id 756 in `account.jsonl` is frozen as a shape only; no engine refuses a sign-out for a missing kit now.) Signing out of a local computer, not signed in, is `account_refused`.
- **`close_begin`** then **`close_finish`** close the account: every computer is signed out and the service deletes the email and what it held. `person_confirmed` is true only once the person typed the confirmation; otherwise `account_refused`. An email account's close needs its code. The address and the dates its keys changed stay on the chain.
- **`export`** is one file's text (the account record, its key log and its sign-in methods; no private key, no chats or files). Save it as given; never parse it.

## "Only this device"

While the person has "Only this device" on (the remote switch is off), the calls that reach the network answer `remote_disabled` and `anchor` reads `paused`. Those calls are `add_device_*`, `email_*`, `close_*`, `sign_in_begin` and `sign_in_finish` (`proto::account::needs_network`). Reading the account, its computers, its methods and its passkey, renaming or removing a computer, signing out, exporting and `sign_in_cancel` work offline. A malformed call is `bad_request` first, whatever the switch (`proto::account::check`). The window offers to turn the switch off for the one step.

The engine announces each turn of the switch to the shell as a `remote_state { on }` event on its status subscription (`system.subscribe`): `on` is whether remote models and the account's network side may be used. The switch turns whichever way it is turned: from Settings (`models.remote`), or on when the person connects a model provider (`models.provider_add`) while the switch has never been set, which ends "Only this device" and is announced the same way. Once the person has set the switch, connecting a provider leaves it as it is (`models-remote.md`). The client keeps the latest in `Client::remote_state()`.

## Events

Every change is an `account_change` event on the shell's status subscription: `what` (`signed_in`, `signed_out`, `device_joined`, `device_left`, `method_changed`, `anchor_changed`, `closed`), `device?` (the computer that joined or left) and the `account` after it. A computer joining from elsewhere is told this way, so the window can raise a notice. The client keeps the latest in `AccountCalls::changes()`; on a change, re-read what the view shows.

```json
{"type":"event","subscription":1,"event":"account_change","data":{"what":"signed_in","account":{"address":"0x5a1e7d2c9b40f3e6a8d1c7b2e9f04a3d6c8b1e27","kind":"email","deployed":false,"anchor":"not_anchored","created":1794850000}}}
{"type":"event","subscription":1,"event":"remote_state","data":{"on":false}}
```

## In the client and the test engine

`Client::account()` gives `AccountCalls`, one method per call. The test engine (`TestEngine::account()`) starts local at `LOCAL_ADDRESS`, sends every code as `ACCOUNT_CODE` and shows `PAIRING_CODE`; five wrong codes end a challenge, a code lasts ten minutes and may be resent after thirty seconds. `existing(email, address)` gives an email an account with one other computer, `set_strict`, `set_reachable(false)` (then `service_unreachable`), `offer_pairing`, `device_joins`, `set_anchor` and `set_now` script the rest; `emails()` lists what the service sent and `sign_outs()` each sign-out's `keep_data`. Every sign-in page opens at `SIGN_IN_PAGE_URL`, shows `PAGE_CODE`, and finishes at once as `PAGE_EMAIL` (whose wallet is `EMAIL_WALLET`) or with `WALLET_ADDRESS`; `set_page_email` and `set_page_wallet` change who signs in. `hold_pages(true)` makes later pages wait for `finish_page`, `decline_page` or `expire_page` (the clock alone never ends a waiting page), and `open_pages()` lists those still waiting; `existing_wallet(address)` gives a wallet an account with one other computer; `set_passkey(Some(added))` gives the person a passkey. Its network side follows `FakeModels::set_remote_enabled`, off by default as for remote models.

## What the engine must do

Answer `account.get` from the local identity until the person signs in; for `sign_in_begin`, start the sign-in service's sign-in for this computer and answer its page, then answer `sign_in_finish` when the person ends it there or by `expires_at`, checking the switch and the service again, once per page, and cancelling it when its connection drops; reach the sign-in service only for the calls of `needs_network`, and only while the switch is on; check every call with `proto::account::check` first; keep device names in the account's records; send `account_change` once a change is stored and `remote_state` when the switch turns. It must pass the `account.` conformance checks.

## Errors

| Code | When |
| --- | --- |
| `bad_request` | A malformed email, code or name; this computer named in `remove_device`; `email_create` after `existing` or `email_join` after `new` |
| `code_wrong` | A code that is not the one sent. The message is plain words and may give the tries left; it never repeats the code |
| `code_expired` | The code or its challenge expired, or ended after too many wrong codes; a sign-in page expired, or its session is unknown: start again |
| `sign_in_declined` | `sign_in_finish`: the person declined on the page, or the window called `sign_in_cancel`. Nothing changed |
| `rate_limited` | A new code asked for too soon, or too many emails: the message says when to try again |
| `service_unreachable` | The sign-in service or the network could not be reached. Nothing changed |
| `remote_disabled` | A network call while "Only this device" is on |
| `account_refused` | Strict mode, the last sign-in method, an email to add to an account that has one or to add that has an account of its own, a sign-out on a local computer, a computer with data joining, a close without the person's confirmation, a call that needs a sign-in on a local computer. The message is plain words to show as written; nothing changed |
| `not_found` | No computer with that id |
| `capability_denied` | An app token, on any `account` method |

**An older engine** answers `unknown_method`; the window then shows sign-in as not available yet. **An older client** decodes the new error codes as `unrecognized`.

## Not on the wire yet

- Unlinking a wallet from an account (#169). A wallet is linked with `wallet_pair_begin { purpose: link }` (`account-wallet.md`).
- `account.sign` (a signature verifiable against the account, with the person present) and `account.sponsorship` (what the network paid for) (#170).
- Self-custody: leaving the managed key with the recovery kit.
- Joining an account from a computer that holds data under its own identity.
- What happens to grants signed under an account when a computer signs out.
