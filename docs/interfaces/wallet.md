# `wallet` interface

The account's wallet: its address on the chain, its balance, the requests waiting for the person, and the operations sent. Nothing is signed without the person. An app with the `wallet` capability asks; the window shows the request on its sheet, and only the window approves or declines it. The engine asks for the person's touch itself before it signs. Apps never see the balance, a key, or anything another app asked. Never over the device link.

Types are in `isonomic_proto::wallet`. Changes arrive as `wallet_change` events on the shell's status subscription (`system.subscribe`).

## Calls

| Call | Who | Params | Answer |
|---|---|---|---|
| `wallet.get` | window | `{}` | `wallet { address, on_chain, balance?, key_store? }` |
| `wallet.request` | app with `wallet`, or the window (Send) | `{ calls: [{ to, value, data? }], reason }` | `wallet_request { id }`, at once. Nothing is signed yet |
| `wallet.result` | the app that asked, or the window | `{ id }` | Waits for the person: `wallet_sent { operation }`, or `wallet_declined` |
| `wallet.pending` | window | `{}` | `wallet_pending { requests: [{ id, app?, reason, summary, calls, fee? }] }`, oldest first |
| `wallet.approve` | window | `{ id }` | The touch, then sign and send: `wallet_sent { operation }` |
| `wallet.decline` | window | `{ id }` | `done`; the asker's `result` answers `wallet_declined` |
| `wallet.activity` | window | `{}` | `wallet_activity { operations: [{ operation, state, app?, summary, at }] }`, newest first |

- An amount (`balance`, `fee`) is `{ value, decimals, symbol }`: `value` in the smallest unit as a decimal string. `balance` is absent while it is not known, offline included. `key_store` is where this computer keeps the key that signs (`secure_chip` for the built-in wallet); absent for any other account.
- `on_chain` is the account's `deployed`. The first approved request puts the account on the chain, and an `account_change` (`anchor_changed`) tells the window.
- A call's `to` is `0x` and 40 hex digits, `value` a whole number with no leading zeros, no larger than 2^256 - 1 (`MAX_VALUE`), and `data` `0x` and at least one whole hex byte, left out for a plain send. A request carries 1 to 16 calls, made together, in order, as one operation, and a reason of at most 280 bytes, shown as written. Anything else is `bad_request`, before the wallet's state is read.
- `summary` is the engine's plain words for what the calls do, and the window shows it beside the asker's `reason`. `fee` is absent when it can't be known before signing.
- Operation states: `waiting` (signed, not on the chain yet), `sent`, `confirmed`, `failed` (nothing it held was spent).
- `wallet_change { what, request?, operation? }`, where `what` is `balance`, `request_waiting` (show the sheet), `request_ended` or `operation_changed`. Read the wallet, the pending requests or the activity again for what changed.

## Rules

- Nobody signed in: `account_refused` for `get`, `request` and `approve`.
- An app reaches only the requests it asked; another asker's id is `not_found`, as is an unknown one. Without the capability, every wallet call is `capability_denied`; with it, everything but `request` and `result` is (`Call::window_only`).
- A request is decided once: `approve` or `decline` of a decided one is `account_refused` (the window's request was already answered). Its answer stays, so `result` answers again.
- `approve` while "Only this device" is on: `remote_disabled`; while the chain can't be reached: `wallet_unavailable`; the person cancels the touch: `wallet_declined`. Each way nothing was signed and the request still waits.
- Signing out or closing the account answers every waiting request `wallet_declined`, and the requests, the activity and the balance go with the account: the next account starts with none.
- Only the built-in wallet (kind `isonomic_wallet`) signs on this computer for now: for any other account, `approve` is `account_refused`.
- `result` and `approve` wait with no call timeout (`waits_long`).

## Client

`Client::wallet()` is the window's `WalletCalls`: `get`, `pending`, `approve`, `decline`, `activity`, `changes()` (the latest `wallet_change`), and `asks()` for its own Send. `AppClient::wallet()` is an app's `WalletAsks`: `request`, `result`, and `ask` (both in turn).

## Test engine

`TestEngine::wallet()` is a `FakeWallet` over a stand-in chain that is reachable, gives every touch, and leaves every operation `sent`: `set_balance`, `set_fee` (every request shows `FEE` until set), `set_reachable`, `set_touch`, `requests`, `waiting_results(id)`, and `move_operation(operation, state)`. `native(value)` is an amount of the chain's token (`NATIVE`, `NATIVE_DECIMALS`).
