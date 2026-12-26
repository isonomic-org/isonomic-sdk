# `account` interface: signing in with a wallet, no browser

Two ways to have a wallet, both inside the window: **Isonomic's built-in wallet**, which is the person's account itself, signed for by this computer's own key, and **a phone wallet paired by QR code**, for people who already keep a wallet on their phone. The calls are part of the `account` interface (`docs/interfaces/account.md`) and follow its rules: **shell only** (`proto::auth` refuses every app token with `capability_denied`), never over the device link, and an account change arrives as `account_change`. Every example is a frozen fixture in `crates/proto/fixtures/v0/account.jsonl`.

They replace `account.sign_in_begin` with `method: wallet` in the window. The sign-in page calls stay for test builds until the QR code works.

| Method | Params | Reply |
| --- | --- | --- |
| `account.wallet_create` | `{ email_challenge?, kit_confirmed? }` | `account Account`, of kind `isonomic_wallet` |
| `account.wallet_pair_begin` | `{ purpose }` | `wallet_pairing { session, uri, expires_at, computer_name, fingerprint }` |
| `account.wallet_pair_status` | `{ session, after? }` | `pairing_step { step, state, ... }`, waiting for a state after `after` |
| `account.wallet_pair_cancel` | `{ session }` | `done` |

## The built-in wallet

`wallet_create` makes the person's account with this computer's key as its signing key, in its secure chip where it has one (`Device.key_store`). The answer is the account: `kind: isonomic_wallet`, at the address its first record gives (the local identity's today; opaque, show it as given), `deployed: false` and `not_anchored` (`paused` while "Only this device" is on, as `account.get` reads). Nothing goes to the chain to make it, so it works before any network is live, and the address can receive at once.

It needs **a way back** from the start, so a lost computer doesn't lose the wallet:

- `email_challenge`: a challenge `email_verify` answered with `outcome: new`. The email can bring the account to a new computer, as for an email account (`account.methods` then reads the email, `managed: true`). This needs the network and the sign-in service: `remote_disabled` while "Only this device" is on, `service_unreachable` when the service can't be reached. A challenge for an email that already has an account is `bad_request`, as for `email_create`, and the challenge is spent once used.
- `kit_confirmed: true`: the person confirmed saving the recovery kit. The engine checks that `identity.kit_saved` was recorded, and answers `account_refused` until it was. This alone works offline.

Both may be given. Neither is `bad_request`. A computer that is signed in is `account_refused`. An `account_change` with `signed_in` follows.

The wallet itself (address, balance, sending, an app's request to sign) is the `wallet` interface, still to come.

## A phone wallet, paired by QR code

1. `wallet_pair_begin` makes a pairing. `purpose` is `sign_up` (a new account at the wallet's address, with this computer in it), `join` (this computer joins the account at the wallet's address) or `link` (add the wallet to the account this computer is in, which has none yet; the wallet then brings computers in, as the email does). The window draws `uri` as a QR code and offers to copy it, as given: it is opaque, so never parse or build one. Beside it the window shows `computer_name` and `fingerprint`, this computer's, which the signature the phone gives names. The pairing ends by `expires_at`.
2. `wallet_pair_status` follows it. Each answer is one state with its `step`, counted from 1. Without `after` it answers the latest state now. With `after` it answers step `after + 1`, waiting until there is one (the client sets no call timeout on it); if the pairing ends first, it answers the last state. So once a pairing has ended, an `after` at or past its last step answers that last state again, and an earlier `after` still answers the step after it. Pass each answer's `step` as the next `after` until `PairingState::ended()`.
3. `wallet_pair_cancel` ends it, as when the person closes the dialog: a waiting status answers `declined`. Cancelling an ended or unknown pairing is `done` too, and works offline.

The states (`state`, with each one's own fields):

| `state` | Fields | Meaning |
| --- | --- | --- |
| `waiting` | | The QR code is up and nothing has scanned it yet |
| `connected` | `wallet`, `wallet_name` | A wallet connected: its address, and the name it gives for itself (show it as given, never trust it) |
| `signing` | | The engine asked the phone for the signature |
| `done` | `account`, `wallet` | The signature checked out on this computer, and this computer is in. An `account_change` comes with it: `signed_in`, or `method_changed` for `link` |
| `declined` | | The person refused on the phone, or the window cancelled |
| `expired` | | The pairing or its signature request ran out |
| `refused` | `why` | The engine could not take this wallet. `why` is plain words to show as written: a contract wallet, `sign_up` or `link` for a wallet that has an account of its own, `link` for an account that already has a wallet (one for now), `join` for one that has none, a computer with data under its own identity joining another account |

A state from a newer engine decodes as `unrecognized` and is not ended: keep following it.

- **Rules at begin:** `sign_up` or `join` on a computer that is signed in, or `link` on one that is not, is `account_refused`. A `purpose` this engine doesn't know is `bad_request`.
- **The network:** `begin` and `status` need it (`remote_disabled` while "Only this device" is on) and the sign-in service (`service_unreachable`). An empty session in `status` or `cancel` is `bad_request`.
- **A dropped connection** while a status waits does not end the pairing: a window that reconnects follows it again. The engine ends its session with the phone once the pairing has ended.
- **An unknown session** in `status` is `code_expired`.
- **Two addresses**, as on the sign-in page: `done.account.address` is the account's, `wallet` the wallet's. They are the same for `sign_up` and `join` today. Never derive one from the other.

```json
{"type":"request","id":904,"method":"account.wallet_pair_begin","params":{"purpose":"sign_up"}}
{"type":"response","id":904,"result":{"wallet_pairing":{"session":"pair-1","uri":"pair:7f3a9c1e?key=5d2b8e","expires_at":1794850300,"computer_name":"This computer","fingerprint":"7Q4K M2XD 9PLV 3HCA"}}}
{"type":"request","id":906,"method":"account.wallet_pair_status","params":{"session":"pair-1","after":1}}
{"type":"response","id":906,"result":{"pairing_step":{"step":2,"state":"connected","wallet":"0x3b7e9d1c5a2f48e06d9c1b7a4e3f2d8c6a5b0e19","wallet_name":"Phone wallet"}}}
```

## Client

`AccountCalls::wallet_create(WalletCreate)` returns `Account`. `wallet_pair_begin(purpose)` returns `WalletPairing`. `wallet_pair_status(session, after)` returns `PairingStep` and waits with no call timeout (`waits_long`). `wallet_pair_cancel(session)` returns `()`.

## Test engine

`TestEngine::account()` scripts the phone wallet. A pairing runs through as it opens: the wallet `PHONE_WALLET` (`PHONE_WALLET_NAME`, the same address as the sign-in page's `WALLET_ADDRESS`) connects and signs, and the pairing is `done`, or `refused` by the purpose's rules, before the first status. Every pairing's URI is `PAIRING_URI`. `hold_pairings(true)` makes later ones wait at `waiting` for `scan_pairing(session)` (then `connected` and `signing`), and then for `sign_pairing`, `decline_pairing`, `expire_pairing` or `refuse_pairing(session, why)`. `open_pairings()` lists the pairings not yet ended, `waiting_statuses(session)` counts the statuses waiting on one (so a test can end it only once a status waits), `set_phone_wallet(address, name)` sets the wallet that scans later codes, and `existing_wallet(address)` gives the service an account at a wallet's address. The clock (`set_now`) reaching `expires_at` ends a pairing that has not ended as `expired`, waking any status waiting on it, and an ended pairing takes nothing more from the phone. `wallet_create` with the kit needs `identity.kit_saved` first, as on a real engine.
