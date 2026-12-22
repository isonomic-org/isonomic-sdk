# `models` interface

Chat completions, model listing and embeddings, through the engine's model gateway. Local models only by default; remote providers are opt-in per app (manifest) and per user (the global switch). Every example is a frozen fixture in `crates/proto/fixtures/v0/models.jsonl`.

Needs the `models` capability. An app sees and uses only the models its manifest names (`ids`), or any (`any: true`); remote models only with `remote: true`.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `models.list` | — | `models [ModelInfo]`, filtered to what the caller may use; `recommended: true` marks the model the engine recommends for this machine's profile |
| `models.info` | `{ model }` | `model ModelDetail` |
| `models.stream` | `StreamRequest` | `stream { subscription, model }`, then `model_chunk` events |
| `models.cancel` | `{ subscription }` | `cancelled {}`; the stream's last chunk then has `stop: cancelled` |
| `models.embed` | `{ model?, input: [text] }` | `embeddings { model, vectors }`, one per input, in order |
| `models.download` | `{ model }` | `downloading { subscription, model, total_bytes? }`, then `download_progress` events. Shell only |
| `models.download_cancel` | `{ model }` | `cancelled {}`; every subscriber's stream ends `cancelled`. Shell only |
| `models.recommended` | `{ profile? }` | `recommended { model, profile, size_bytes? }`: the local model to start with. Shell only |
| `models.catalogue` | `{}` | `catalogue [CatalogueEntry]`: every local model this machine could install or has installed. Shell only |
| `models.remove` | `{ id }` | `done {}`: the model's file is deleted and it is `not_installed`. Shell only |
| `models.providers` | `{}` | `providers [ModelProvider]`: the remote providers the person connected. Shell only |
| `models.provider_add` | `AddProvider` | `provider ModelProvider`: the key is checked and kept, and the provider's models are listed. Shell only |
| `models.provider_remove` | `{ id }` | `done {}`: the key is forgotten and the provider's models leave the list. Shell only |

`model` left out means the user's default chat (or embeddings) model; the reply names the one chosen.

```json
{"type":"request","id":21,"method":"models.info","params":{"model":"chat-small"}}
{"type":"response","id":21,"result":{"model":{"id":"chat-small","name":"Chat Small","context_length":8192,"capabilities":["chat"],"size_bytes":2684354560,"license":"Test License","state":"stopped"}}}
```

## Streaming

`StreamRequest`: `messages` (each `role` of `system`, `user`, `assistant` or `tool`, with `content`; assistant messages may carry `tool_calls`, tool messages a `tool_call_id`), and optionally `model`, `tools`, `temperature`, `max_tokens` and `reasoning`. `reasoning` asks the model to think before answering where it can; left out, the engine decides (off on slow machines). Tool schemas and arguments are JSON text.

```json
{"type":"request","id":22,"token":"tok-hello-1","method":"models.stream","params":{"model":"chat-small","messages":[{"role":"system","content":"Be brief."},{"role":"user","content":"What time is it in Lisbon?"}],"tools":[{"name":"clock","description":"The time in a city","schema":"{\"type\":\"object\",\"properties\":{\"city\":{\"type\":\"string\"}}}"}],"temperature":0.5,"max_tokens":512,"reasoning":true}}
{"type":"response","id":22,"result":{"stream":{"subscription":9,"model":"chat-small"}}}
{"type":"event","subscription":9,"event":"model_chunk","data":{"reasoning":"The user wants the time."}}
{"type":"event","subscription":9,"event":"model_chunk","data":{"tool_calls":[{"index":0,"id":"call-1","name":"clock","arguments":"{\"city\":"}]}}
{"type":"event","subscription":9,"event":"model_chunk","data":{"tool_calls":[{"index":0,"arguments":"\"Lisbon\"}"}]}}
{"type":"event","subscription":9,"event":"model_chunk","data":{"usage":{"input_tokens":31,"output_tokens":12,"reasoning_tokens":6,"cost_micros":0},"stop":"tool_calls"}}
```

A `model_chunk` may carry any of: `text`, `reasoning`, `tool_calls` (deltas: the first for an `index` has `id` and `name`, later ones append to `arguments`), `usage`, and `stop`. The chunk with `stop` is the last.

| `stop` | Meaning |
| --- | --- |
| `end` | The answer is complete |
| `max_tokens` | The `max_tokens` limit was reached |
| `tool_calls` | Run the tools it called, then send their results in a new stream |
| `cancelled` | `models.cancel`, or the user's remote switch cut a remote stream |
| `error` | The model failed mid-stream; the chunk's `error` says why |

```json
{"type":"event","subscription":11,"event":"model_chunk","data":{"stop":"error","error":{"code":"model_unavailable","message":"the model worker crashed"}}}
```

Only the app that opened a stream can cancel it. Dropping a `ModelStream` in the client cancels it. A `ModelStream` ends in one of four ways: its last chunk (`stop` set; when the engine stops a stream for a revoked token or a shutdown, that is `stop: cancelled`, by design), `Err(ClientError::Disconnected)` when the connection drops, `Err(ClientError::Overflowed)` when it was not read in time (below), or `Err(ClientError::Ended(reason))` for a `subscription_ended` (`docs/interfaces/subscriptions.md`). A `ModelStream` holds at most `MAX_QUEUED` (4,096) unread chunks and `MAX_QUEUED_BYTES` (4 MiB) of their frames; when one more does not fit, the client cancels the stream, which ends after the queued chunks with `ClientError::Overflowed`. The bound is per stream. A stream's last chunk (the one with `stop`) is always kept, even over the bound. A download's progress events not read in time are replaced by newer ones, and its last one, with `outcome`, is always kept, so a finished download is never reported as overflowed.

## Installing a model

The window's first run, V1 local models only. All three calls (and the model setup's two, below) are the shell's: `proto::auth` refuses them to every app token, whatever its capabilities.

- **State.** `models.info` says `not_installed` for a local model whose file is not on the machine yet, and `downloading` while it is fetched; `size_bytes` is the size to show before starting. A model that is not installed refuses streams and embeddings with `model_unavailable`.
- **The first model.** `models.recommended {}` names the model for this machine's profile (`system.profile`), or for the `profile` asked about. Below every local model's needs (V1's floor is 16 GiB) it answers `insufficient_memory`, with `required_bytes` (the floor) and `available_bytes`. Here `available_bytes` is the machine's **total physical memory**, not what is free now: the floor is about the machine, not the moment.
- **The download is the engine's.** `models.download` starts it, or attaches to it if it is already running. The first event says where it stands, so a window that closed and came back calls `models.download` again and carries on. Dropping a `DownloadStream` only stops following it. The engine may end the stream with `subscription_ended` (a revoked token, a shutdown); `DownloadStream::next` then returns `Err(ClientError::Ended(reason))` and the download itself goes on (`docs/interfaces/subscriptions.md`). An installed model answers with one final `installed` event; its `received_bytes` is the file size, or 0 when the size is unknown.
- **Sizes may be unknown.** `total_bytes` and `size_bytes` are absent, never 0, when the engine does not know the size yet; show bytes received instead of a percentage.
- **Progress.** `download_progress { model, received_bytes, total_bytes? }`. The last event has `outcome`: `installed` (the model is then `stopped`, ready to load), `failed` (with `error`), or `cancelled`.
- **A model that always reasons** cannot be downloaded on a machine where reasoning is off: `models.download` answers `unsupported` (see the section below).
- **Cancel** names the model, since several windows may follow one download. `not_downloading` when none is running. A remote model answers `unsupported`; there is nothing to download.

```json
{"type":"request","id":123,"method":"models.download","params":{"model":"chat-medium"}}
{"type":"response","id":123,"result":{"downloading":{"subscription":30,"model":"chat-medium","total_bytes":5368709120}}}
{"type":"event","subscription":30,"event":"download_progress","data":{"model":"chat-medium","received_bytes":1342177280,"total_bytes":5368709120}}
{"type":"event","subscription":30,"event":"download_progress","data":{"model":"chat-medium","received_bytes":5368709120,"total_bytes":5368709120,"outcome":"installed"}}
```

## The model setup

Settings lists models and uninstalls them, and the first run lists what to install. Both calls are the shell's, like the install calls above.

- **`models.catalogue {}`** lists every local chat and embeddings model the engine knows for this machine, installed or not, never a remote one; the window groups them by kind from `capabilities`. It is also the first run's list to install from. A model that cannot answer on this machine (one that always reasons, where reasoning is off) is left out unless it is installed; an installed one stays, so it can be removed. Each `CatalogueEntry` is the model's `ModelDetail` (the fields of `models.info`, flattened, `state` included: `not_installed`, `downloading`, `stopped`, `ready` ...) plus:
  - `about`: one line for a list row;
  - `publisher`: who publishes it;
  - `fits`: whether this machine admits it (its memory, and whether a model that always reasons can run here, below); the window labels it Recommended, or Not recommended when false;
  - `fit_reason`: why, in a sentence or two about this machine, shown as given beside the label;
  - `required_bytes`: with `fits: false` because of memory, the bytes loading it needs, to show beside the memory `fit_reason` names. When the memory gate refused the model it is the gate's number (as `insufficient_memory`'s `memory.required_bytes`), and `fit_reason` names the memory the gate found free; otherwise it is weighed against this machine's total memory, and `fit_reason` names that. Absent when it fits, when unknown, or when memory is not the reason.
  - `about`, `publisher`, `fit_reason` and `required_bytes` are absent when unknown.
- **The first run's list.** The catalogue is also the list the window's first run offers to install from: until one is chosen every entry is `not_installed`, `recommended` marks the one to start with (as `models.recommended` names), and `models.download` fetches the one chosen. `models.list` is no substitute: it answers installed models only. The capabilities sort the list by kind; only `chat` and `embeddings` are defined today. The entries come in no set order: the window sorts them (for example, `recommended` first). Models that always reason and cannot run here are not offered (below).
- **`models.remove { id }`** deletes an installed local model's file, so the person can uninstall it. The model is then `not_installed`, and `models.download` fetches it again. It is refused with:
  - `unknown_model` for no such model;
  - `unsupported` for a remote model;
  - `not_installed` when its file is not on the machine;
  - `download_running` while its download runs: call `models.download_cancel` first.

```json
{"type":"request","id":161,"method":"models.remove","params":{"id":"chat-small"}}
{"type":"response","id":161,"result":{"done":{}}}
{"type":"request","id":162,"method":"models.remove","params":{"id":"chat-medium"}}
{"type":"response","id":162,"error":{"code":"download_running","message":"chat-medium is downloading; cancel the download first"}}
```

The client: `client.models().catalogue()` and `client.models().remove(id)`.

## Models that always reason

Some models always produce reasoning and cannot answer without it. On a machine where the engine never runs reasoning (its reasoning policy for this machine is off, as on slow machines where `reasoning` left out means off), such a model can never answer, and the engine treats it so everywhere. Nothing on the wire marks a model as always reasoning; the window learns it only from these answers.

- **Never picked:** the engine's own choices pass over it: the default and smallest-model choices, `models.recommended`, and the default chosen on a slow machine.
- **Not offered:** `models.list` leaves it out. `models.catalogue` leaves it out when it is not installed; an installed one stays listed with `fits: false` and a `fit_reason` saying it always reasons and reasoning is off on this machine, so Settings can still remove it.
- **Refused with `unsupported`:** `models.download`, `models.stream`, `models.embed` and `sessions.create` naming it, the message giving that reason as plain words to show. An explicit `reasoning` in the request, or in a preset, does not change this. The check comes before `model_unavailable`: a model that always reasons and is not installed answers `unsupported`.

## Remote providers

The person connects a remote model provider in Settings with their own key, and pays the provider themselves. The three calls are the shell's alone; an app never reaches them, and never sees a key.

- **`models.provider_add { name, key?, format, url, secret }`** connects one.
  - `format` is the wire format the provider speaks: `chat` (chat completions: `POST <url>/chat/completions`, `GET <url>/models`, the key as a bearer token) or `messages` (`POST <url>/messages`, `GET <url>/models`, the key in that format's key header).
  - `url` is the provider's base address. `https` only; plain `http` is accepted for this computer's own loopback address, for a model server the person runs themselves.
  - `secret` is the person's key. `AddProvider`'s `Debug` prints `[secret]`; never log the call as JSON.
  - `key` is the window's own catalogue key (it picks the logo); the engine keeps it as given.
  - The engine checks the key by listing the provider's models, then keeps it in the computer's key store: never in a file, a log, a reply or an event. `provider_refused` carries plain words to show as given (a URL it will not call, a provider it could not reach, a key turned down); nothing was kept.
- **`ModelProvider`** is `{ id, name, key?, format, url, state, error?, models }`. The engine mints `id` from the catalogue key, or from the name when the key is missing or empty (lowercase letters, digits and dashes). `state` is `ready`, or `failed` with `error` in plain words when the engine could not list its models when it last tried; its models as last listed stay available.
- **A provider's models** are in `models.list` with `remote: true`, under the id `<provider id>/<the provider's own model id>`. They are used like any model: `models.stream`, and `sessions.create { model }`. The default model is never a remote one: a caller names it. `models.info` gives one the state `ready`, with no size or license. Embeddings from a remote model answer `unsupported`.
- **Opt-in.** Connecting a provider is the person's opt-in to remote models; with none connected there is no remote model. An app still needs `remote: true` in its `models` capability to see or use one. An app without it never sees a remote model in `models.list`, and the engine answers `capability_denied` when it names one. `remote_disabled` stays reserved for an engine with a separate switch.
- **`models.provider_remove { id }`** forgets the key and takes the provider's models off the list. A reply already streaming from one runs to its end. `provider_not_found` for no such id.

```json
{"type":"request","id":211,"method":"models.provider_add","params":{"name":"Example Models","key":"example","format":"chat","url":"https://models.example.com/v1","secret":"test-key-0001"}}
{"type":"response","id":211,"result":{"provider":{"id":"example","name":"Example Models","key":"example","format":"chat","url":"https://models.example.com/v1","state":"ready","models":1}}}
```

The client: `client.models().providers()`, `add_provider(AddProvider)` and `remove_provider(id)`. The test engine calls nothing and drops the key: a provider added there is `ready` with one remote chat model, `<id>/chat-remote`, and adding one turns remote models on.

## Errors

| Code | When |
| --- | --- |
| `capability_denied` | No `models` capability, a model the manifest does not name, or a remote model without `remote` |
| `unknown_model` | No such model, or no default of the kind asked for |
| `unsupported` | The model cannot do this (embeddings from a chat model), or it always reasons on a machine where reasoning is off (below) |
| `insufficient_memory` | The memory gate refused; `memory` carries `required_bytes`, `available_bytes` and `reason` |
| `model_unavailable` | The worker is degraded or crashed, or the model is not installed (download it first) |
| `context_exceeded` | The input is over the model's context or input limit: a `models.stream` whose messages are over its context, a `models.embed` input over its limit, or, as a stream's last chunk (`stop: error`), a reply that ran past the context. Not retryable as is: the window shortens the input (drops old turns, splits the text) or offers a model with a larger context |
| `too_large` | A reply, or a model chunk as a stream's last chunk, that does not fit one frame (`docs/versioning.md`); the model was fine. The window asks for less at once (a smaller `max_tokens`, fewer inputs per `models.embed`) |
| `remote_disabled` | The model is remote and the user's switch is off |
| `unknown_subscription` | `models.cancel` for a stream that ended or is not the caller's |
| `not_downloading` | `models.download_cancel` for a model with no download running |
| `not_installed` | `models.remove` for a model whose file is not on the machine |
| `download_running` | `models.remove` while the model downloads; cancel first |
| `provider_not_found` | `models.provider_remove` for a provider that is not connected |
| `provider_refused` | `models.provider_add` the engine refused; the message is plain words to show |

```json
{"type":"response","id":240,"error":{"code":"context_exceeded","message":"the messages are over the context of 8192 for model chat-small"}}
{"type":"event","subscription":40,"event":"model_chunk","data":{"stop":"error","error":{"code":"context_exceeded","message":"the reply is over the context of 8192 for model chat-small"}}}
{"type":"response","id":27,"error":{"code":"insufficient_memory","message":"not enough free memory to load the model without thrashing; try a smaller model or a remote one","memory":{"required_bytes":21474836480,"available_bytes":6442450944,"reason":"not enough free memory to load the model without thrashing; try a smaller model or a remote one"}}}
```

## Testing

`TestEngine::models()` scripts the fake: `add`, `script` (steps of chunks, `Hold(gate)` and `Fail`), `refuse` and `admit`, `fail` and `recover`, `limit_input(model, Some(max_chars))` (a stream whose messages, system ones included, hold more characters, or an embedding input longer than that, answers `context_exceeded` with the message shape of the fixtures; the fake counts characters where the engine counts tokens, and ignores the reply's `max_tokens`; it never ends a reply with `context_exceeded` part way, so script that with `Step::Fail`; `None` lifts it), `set_remote_enabled`, and `requests` / `cancels` for assertions. Without a script, `chat-small` echoes the last user message word by word.

Installing: `uninstall(model)` makes a model `not_installed`, and `installed(model)` reads it back. `script_download(model, steps)` plays `DownloadStep::Progress(bytes)`, `Hold(gate)` and `Fail(error)`; without a script a download arrives in four quarters. `recommend(profile, model)` sets the first model per profile (`chat-small` for `standard` and `high`, none for `low`). `TestEngine::set_profile(HardwareProfile)` sets what `system.profile` says and what `models.recommended` chooses for, so a test can run a machine below `MEMORY_FLOOR`.

Model setup: the catalogue is every local fake model, with the state `models.info` gives it. `describe(model, about, publisher)` sets its line and publisher. A model fits unless the memory gate refuses it (`refuse`) or its size is over the profile's total memory (the test engine does not model models that always reason); `fit_reason` says which, with the memory in GB, and `required_bytes` is what the gate asked for or the file size. `models.remove` makes a model `not_installed`.
