# `settings` interface

Values the window and each app keep through the engine, by key: the Settings pages' switches and choices, an app's own preferences, the window's size, whether setup is finished. The engine keeps them with the person's other data, so a backup or a restore carries them, and nothing outside the engine writes inside the Capsule directory. Every example is a frozen fixture in `crates/proto/fixtures/v0/settings.jsonl`.

## Scopes

A scope is a set of keys, each holding one JSON value.

- **The window's own:** the shell's scope when it names no app.
- **Each app's own:** what an app reaches when it names none. An app needs **no capability** for its own scope, as for `events`.
- **Another app's:** the shell's alone, by naming the app (`app`), so Settings can show and reset what an app keeps. An app naming any app but itself is refused with `capability_denied` by `proto::auth`.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `settings.get` | `{ app?, key }` | `setting { key, value? }`: `value` absent when the key holds none |
| `settings.list` | `{ app? }` | `settings [ { key, value } ]`, in key order |
| `settings.set` | `{ app?, key, value }` | `done {}` |
| `settings.remove` | `{ app?, key }` | `done {}`, also when the key held nothing |
| `settings.subscribe` | `{ app? }` | `settings_stream { subscription, items }`: the scope now; `setting_changed` events follow |
| `settings.unsubscribe` | `{ subscription }` | `unsubscribed {}` |

```json
{"type":"request","id":700,"method":"settings.set","params":{"key":"general.confirm_quit","value":true}}
{"type":"response","id":700,"result":{"done":{}}}
{"type":"request","id":701,"method":"settings.get","params":{"key":"general.confirm_quit"}}
{"type":"response","id":701,"result":{"setting":{"key":"general.confirm_quit","value":true}}}
{"type":"request","id":707,"token":"tok-chat-1","method":"settings.get","params":{"app":"com.isonomic.notes","key":"editor.font"}}
{"type":"response","id":707,"error":{"code":"capability_denied","message":"app com.isonomic.chat may not reach the settings of com.isonomic.notes"}}
```

## Rules

- **Keys** are 1 to 128 bytes of lower-case ASCII letters, digits, `.`, `_` and `-`, starting with a letter (`proto::settings::check_key`). Use a dotted prefix per page or feature: `general.confirm_quit`, `appearance.theme`. Anything else is `bad_request`.
- **Two prefixes are reserved**, in every scope. `workspace.` keys will be kept in a workspace and follow it; until workspaces are on the wire, a `workspace.` key is `bad_request` on every call, so none is ever stored. `device.` keys are this computer's own: an engine keeps them as any other key today, and never syncs them or moves them into a workspace. Name nothing else with either prefix (`proto::settings::WORKSPACE_PREFIX`, `DEVICE_PREFIX`).
- **Values** are any JSON but `null`, at most 64 KiB as compact JSON (`check_value`); `null` is `bad_request` (remove the key instead), a larger value `too_large`. A scope holds at most 512 keys; a new key past that is `too_large`.
- **A value is replaced whole.** There is no merge: a page that keeps one object reads it, changes it and sets it back. Keep fields an older or newer build does not know when writing back.
- **Setting the same value again** changes nothing and tells no subscriber. So does removing a key that holds nothing.
- **The order of checks:** the scope (`proto::auth`), then the key, then the value.

## Live scopes

`settings.subscribe` answers the scope as it is, then one `setting_changed` event for each later change to it, whoever made it: the window changing an app's key reaches the app's stream, and the other way round. A removal arrives with no `value`. `app` on the event names the scope as the subscriber named it: absent for a subscriber that named none. The engine may end the stream with `subscription_ended` (`docs/interfaces/subscriptions.md`); subscribe again then.

```json
{"type":"request","id":708,"method":"settings.subscribe","params":{}}
{"type":"response","id":708,"result":{"settings_stream":{"subscription":9,"items":[{"key":"general.confirm_quit","value":true}]}}}
{"type":"event","subscription":9,"event":"setting_changed","data":{"key":"general.confirm_quit","value":false}}
{"type":"event","subscription":9,"event":"setting_changed","data":{"key":"general.confirm_quit"}}
```

A stream opened under an app's token ends when the token is revoked. One that falls behind may miss changes, as an `events` stream does; after a reconnect, subscribe again and draw from the new snapshot.

## In the client

`Client::settings()` is the window's own scope and `Settings::of(app)` an app's; `AppClient::settings()` is the app's own. `get` gives `Option<Json>`; `subscribe` gives a `SettingsStream` with `snapshot()` and `next()`, which unsubscribes when dropped. The test engine keeps every scope in memory; `TestEngine::settings()` reads a key back or sets one as if the window or an app had, telling subscribers.

## What the engine must do

Keep each scope with the person's other data (backed up, restored and, later, synced with it), serve every call through `proto::auth`, check keys and values with `proto::settings`, and tell each subscriber of its scope once a change is stored. It must pass the `settings.` conformance checks.

## Errors

| Code | When |
| --- | --- |
| `bad_request` | A malformed key, or a `null` value |
| `too_large` | A value over 64 KiB, or a new key in a full scope |
| `capability_denied` | An app naming another app's scope |
| `unknown_subscription` | `settings.unsubscribe` of a stream that is not open, or another caller's |

## Open

- What happens to an app's scope when the app is removed: kept until the person clears the app's data, for now.
- A way to read many keys of several scopes at once, if Settings needs one.
