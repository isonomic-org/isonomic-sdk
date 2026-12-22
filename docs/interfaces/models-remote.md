# `models` interface: remote models

Remote providers, the project a reply is counted to, what remote models used, and the person's switch for them. Part of the `models` interface ([`models.md`](models.md)); every example is a frozen fixture in `crates/proto/fixtures/v0/models.jsonl`.

| Method | Params | Reply |
| --- | --- | --- |
| `models.providers` | `{}` | `providers [ModelProvider]` |
| `models.provider_add` | `AddProvider` | `provider ModelProvider` |
| `models.provider_remove` | `{ id }` | `done {}` |
| `models.provider_test` | `{ id }` | `provider ModelProvider` |
| `models.provider_edit` | `{ id, name?, url?, secret? }` | `provider ModelProvider` |
| `models.usage` | `{ app? }` | `usage [ModelUsage]` |
| `models.remote` | `{ on }` | `done {}` |
| `models.remote_state` | `{}` | `remote_state { on }` |

All eight are the shell's alone: `proto::auth` refuses them to every app token with `capability_denied`, whatever its capabilities. An app never reaches them, and never sees a key.

## Remote providers

The person connects a remote model provider in Settings with their own key, and pays the provider themselves.

- **`models.provider_add { name, key?, format, url, secret }`** connects one.
  - `format` is the wire format the provider speaks: `chat` (chat completions: `POST <url>/chat/completions`, `GET <url>/models`, the key as a bearer token) or `messages` (`POST <url>/messages`, `GET <url>/models`, the key in that format's key header).
  - `url` is the provider's base address. `https` only; plain `http` is accepted for this computer's own loopback address, for a model server the person runs themselves.
  - `secret` is the person's key. `AddProvider`'s `Debug` prints `[secret]`; never log the call as JSON.
  - `key` is the window's own catalogue key (it picks the logo); the engine keeps it as given.
  - The engine checks the key by listing the provider's models, then keeps it in the computer's key store: never in a file, a log, a reply or an event. `provider_refused` carries plain words to show as given (a URL it will not call, a provider it could not reach, a key turned down); nothing was kept.
- **`ModelProvider`** is `{ id, name, key?, format, url, state, error?, models }`. The engine mints `id` from the catalogue key, or from the name when the key is missing or empty (lowercase letters, digits and dashes). `state` is `ready`, or `failed` with `error` in plain words when the engine could not list its models when it last tried; its models as last listed stay available. `models` is how many it offers.
- **A provider's models** are in `models.list` with `remote: true`, under the id `<provider id>/<the provider's own model id>`. They are used like any model: `models.stream`, and `sessions.create { model }`. The default model is never a remote one: a caller names it. `models.info` gives one the state `ready`, with no size or license. Embeddings from a remote model answer `unsupported`.
- **Opt-in.** Connecting a provider is the person's opt-in to remote models; with none connected there is no remote model. An app still needs `remote: true` in its `models` capability to see or use one. An app without it never sees a remote model in `models.list`, and the engine answers `capability_denied` when it names one.
- **`models.provider_remove { id }`** forgets the key and takes the provider's models off the list. A reply already streaming from one runs to its end. `provider_not_found` for no such id.

```json
{"type":"request","id":211,"method":"models.provider_add","params":{"name":"Example Models","key":"example","format":"chat","url":"https://models.example.com/v1","secret":"test-key-0001"}}
{"type":"response","id":211,"result":{"provider":{"id":"example","name":"Example Models","key":"example","format":"chat","url":"https://models.example.com/v1","state":"ready","models":1}}}
```

### Testing a provider

**`models.provider_test { id }`** lists the provider's models again with the key the engine keeps for it, and answers the provider as that try left it: `ready` with its model count, or `failed` with `error` in plain words to show as given. A try that fails is an answer, not an error: the provider stays connected, its models as last listed stay available, and `models.providers` says the same until the next try. A try that succeeds brings `models.list` up to date with what the provider offers now. `provider_not_found` for no such id.

```json
{"type":"request","id":220,"method":"models.provider_test","params":{"id":"example"}}
{"type":"response","id":221,"result":{"provider":{"id":"example","name":"Example Models","key":"example","format":"chat","url":"https://models.example.com/v1","state":"failed","error":"The provider did not accept the key.","models":3}}}
```

### Changing a provider

**`models.provider_edit { id, name?, url?, secret? }`** changes a provider in place. A field left out stays as it is; `id`, `key` and `format` never change, so the provider's models keep their ids.

- `name` and `url` keep `provider_add`'s rules. A new `secret` replaces the kept key; the old one is forgotten. `EditProvider`'s `Debug` prints `[secret]`; never log the call as JSON.
- When `url` or `secret` changes, the engine lists the provider's models with the new address and key before it keeps either, as `provider_add` does.
- All or nothing: a refused edit changes nothing, the name included.
- A refusal names the field and the rule only, never the address or the key it was given: `bad_request` for a blank name, `provider_refused` with plain words to show as given for an address the engine will not call, a blank key, a provider it could not reach or a key turned down. `provider_not_found` for no such id.

```json
{"type":"request","id":223,"method":"models.provider_edit","params":{"id":"example","name":"Example Models (work)","url":"https://work.example.com/v1","secret":"test-key-0003"}}
{"type":"response","id":223,"result":{"provider":{"id":"example","name":"Example Models (work)","key":"example","format":"chat","url":"https://work.example.com/v1","state":"ready","models":2}}}
{"type":"request","id":225,"method":"models.provider_edit","params":{"id":"example","url":"http://work.example.com/v1"}}
{"type":"response","id":225,"error":{"code":"provider_refused","message":"A provider's address must be a web address that starts with https://."}}
```

## Projects and usage

**`project`** on a `StreamRequest`, and on `sessions.create`, is the caller's own id for one of its projects: plain text the engine never reads, only counts by. Any caller that may make the call may set it, an app included. It is at most 128 bytes (`usage::MAX_PROJECT_BYTES`), not blank, with no control character; otherwise the call answers `bad_request`, before a model is chosen (`usage::check_project`). A call the token may not make at all (a model named on it that is outside the app's manifest) is refused by `proto::auth` with `capability_denied` first; a model that comes only from a preset the app stored is checked after the project. A session's `project` holds for every reply of the session.

The engine counts a remote model's reply to the app whose token made the call (for a session, the app that owns it), and within the app to the `project` named. The app comes from the token, never from the request, so no app can count its replies to another app, and two apps naming the same `project` have a row each.

**`models.usage { app? }`** answers one `ModelUsage` row per app, project and model: `{ app?, project?, model, replies, input_tokens, output_tokens, reasoning_tokens, cached_input_tokens }`.

- `app` is absent for the window's own replies; `project` is absent for replies that named none.
- The numbers are what the model's provider reported, added up; they only grow. `reasoning_tokens` is part of `output_tokens`, and `cached_input_tokens` part of `input_tokens`. A reply whose provider reported no usage adds nothing, and a number a provider does not report counts as 0.
- Only remote models are counted. A row stays when its provider is removed.
- `app` narrows the list to one app's rows.

```json
{"type":"request","id":226,"token":"tok-hello-1","method":"models.stream","params":{"model":"example/chat-remote","messages":[{"role":"user","content":"Hello"}],"project":"trip-to-lisbon"}}
{"type":"request","id":227,"method":"models.usage","params":{}}
{"type":"response","id":227,"result":{"usage":[{"model":"example/chat-remote","replies":1,"input_tokens":12,"output_tokens":40,"reasoning_tokens":0,"cached_input_tokens":0},{"app":"com.isonomic.hello","model":"example/chat-remote","replies":2,"input_tokens":310,"output_tokens":96,"reasoning_tokens":0,"cached_input_tokens":0},{"app":"com.isonomic.hello","project":"trip-to-lisbon","model":"example/chat-remote","replies":14,"input_tokens":52840,"output_tokens":6120,"reasoning_tokens":1830,"cached_input_tokens":41200}]}}
```

## The switch

**`models.remote { on }`** is the person's switch for every remote model, and **`models.remote_state {}`** reads it. Connecting a provider turns it on while the person has never set it; once they have, connecting a provider leaves it as it is, so it is never turned back on behind their back. Each turn of the switch is also announced to the shell as `remote_state { on }` on its status subscription (`account.md`).

While it is off:

- `models.stream` on a remote model answers `remote_disabled`.
- Each remote reply still streaming when it was turned off ends with its last chunk, `stop: cancelled`, for the window and for every app. The chunk may carry the text that was ready; nothing follows it. A local model's reply goes on.
- Nothing else changes. Remote models stay in `models.list` and `models.info` as they were, so a picker can still show them (the window reads `models.remote_state` to show them as off). Providers stay connected with their keys, and `provider_test`, `provider_edit` and `models.usage` work as before.

Turning it on again makes remote models usable from the next call; a reply that was cut is not resumed.

```json
{"type":"request","id":229,"method":"models.remote","params":{"on":false}}
{"type":"response","id":229,"result":{"done":{}}}
{"type":"event","subscription":34,"event":"model_chunk","data":{"text":"It is","stop":"cancelled"}}
{"type":"request","id":230,"method":"models.remote_state","params":{}}
{"type":"response","id":230,"result":{"remote_state":{"on":false}}}
```

## The client

`client.models()`: `providers()`, `add_provider(AddProvider)`, `remove_provider(id)`, `test_provider(id)`, `edit_provider(EditProvider)`, `usage(app)`, `set_remote(on)` and `remote()`. A `ModelStream` the switch cut ends like any other: `next()` gives the chunk with `stop: cancelled`, then `None`.

## Testing

The test engine calls nothing. A provider added there is `ready` with one remote chat model, `<id>/chat-remote`, which echoes like any fake model.

- **Providers.** `models().fail_provider(id, words)` makes a provider unreachable: `provider_test` answers it `failed` with those words, and a `provider_edit` that changes its address or key is refused with them. `recover_provider(id)` ends that. `provider_key(id)` gives the key the provider was last given, kept for this alone.
- **Usage.** Each chunk with `usage` that a fake remote model sends counts one reply to the caller's app, the request's `project` and the model. The fake reports no cached input; `models().add_usage(row)` adds any numbers to a row. A session's turns run on the agent host's scripted model and count nothing; `agents().project(session)` gives the `project` a session was created with.
- **The switch.** It starts off, as before, so a remote model a test adds with `models().add` is refused until `set_remote_enabled(true)`. Connecting a provider turns it on unless the switch was set before. `set_remote_enabled` does what `models.remote` does, cutting remote streams included; `remote_enabled()` reads it. The test engine does not check the switch on `sessions.create`.

## Open points

- **A subscription the engine ends.** A model stream has an end of its own, so the switch needs no other signal: a remote stream it cuts ends with `stop: cancelled`, like one stopped for a revoked token. A cut model stream gets no `subscription_ended`: that event is for kinds of subscription with no last event of their own, and the switch ends none of those.
- **Sessions.** What a session on a remote model does while the switch is off (a refused `sessions.create`, a failed turn, a running turn cut short) is the agent host's to decide and is not specified here yet.
- **Apps are not told when the switch turns.** The shell's status subscription gets `remote_state`; an app learns it from `remote_disabled` or a `cancelled` chunk.
- **Forks.** Whether a fork keeps its parent's `project` is not decided; the test engine gives a fork none.
- **Nothing clears usage.** No call resets a row, and whether `sessions.purge` clears an app's rows with its sessions is not decided; the test engine keeps them.
- **Per-reply cached input.** A chunk's `usage` has no `cached_input_tokens`; only `models.usage` reports it.
