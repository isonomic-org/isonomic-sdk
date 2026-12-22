# `agent` interface

The personal assistant's places, as the engine's agent service keeps them: the person's channels, the threads under them, and the messages in each. This first slice is read only. Writing (sending a message, starting a thread), live updates and tasks come in later slices. Every example is a frozen fixture in `crates/proto/fixtures/v0/agent.jsonl`.

Needs the `agent` capability (`"capabilities": {"agent": {}}` in the manifest). The shell needs none. An app without it is refused every method with `capability_denied`. Not to be confused with `agents`, which runs agent sessions for an app.

## The main channel

Every person has exactly one channel of kind `main`, never archived. The engine makes it the first time any `agent.*` method is called, and keeps it across restarts, so a fresh engine answers `agent.channels` with that channel alone and a second call answers the same.

## Types

All in `isonomic_proto::agent`. Ids (`ChannelId`, `ThreadId`, `MessageId`, `PersonId`, `AgentSessionId`, `TaskId`) are opaque text with a type prefix; a client never makes one. Times are milliseconds since the Unix epoch, UTC; the window shows them in the person's zone.

| Type | Fields |
| --- | --- |
| `Channel` | `id`, `name`, `topic?`, `instructions?` (the person's standing instructions, in their words), `kind` (`main`, `subject`), `created_at`, `archived` (absent when false) |
| `Thread` | `id`, `channel`, `root` (the channel message it hangs under), `title`, `task?`, `kind` (`work`, `code`, `browser`), `state` (`working`, `waiting`, `stopped`, `finished`), `resolved` (absent when false) |
| `Message` | `id`, `place` (`{channel: id}` or `{thread: id}`), `author`, `trust`, `body`, `at`, `edited?` (`{at, previous}`), `reply_to?`, `chips` (`[{label}]`), `outputs` (handles); empty lists are left out |
| `Author` | `{person: id}`, `{assistant: session}`, `"system"` (the app itself), `{relay: {session: id}}` or `{relay: {outside: {name}}}` |
| `Body` | `{text: markdown}`, `{card: {kind, title, data}}`, `{status: {items: [{text, done}]}}` (a thread's checklist) or `{reaction: emoji}` |

`trust` is set by the engine for each message: `principal` for the person's own words, `peer` for an assistant's or the app's, `relay` for words relayed in from outside. A window must never present a `peer` or `relay` message as the person's request. A `kind`, `state` or `trust` from a newer engine decodes as `unknown`; treat an unknown trust as `relay`, and show a card of an unknown kind by its title.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `agent.channels` | `{ archived? }` | `agent_channels [Channel]`: main first, then the others in the order they were made; archived ones only with `archived: true` |
| `agent.threads` | `{ channel }` | `agent_threads [Thread]`: the channel's threads, oldest first. An unknown channel is `not_found` |
| `agent.messages` | `{ place, before?, limit? }` | `agent_messages { items: [Message], earlier? }` |

`agent.messages` reads a place a page at a time from the newest. `items` are in the order they were written, oldest first. `earlier` is set when older messages remain: pass it as `before` for the page written just before. `limit` is the most a page holds, at most `MAX_PAGE` (200); 0 or absent means `DEFAULT_PAGE` (50). A page also stops before it would pass one frame, leaving out its oldest messages (they come with `earlier`), so a large `limit` is never `too_large`; one message always comes. An unknown place, or a `before` that is not a message of that place, is `not_found`.

```json
{"type":"request","id":803,"token":"tok-agent-1","method":"agent.messages","params":{"place":{"channel":"ch_01JFZ8Q3V7K2M9N4P6R8S0T2W4"},"limit":2}}
```

## Client

`Client::agent()` (the shell) and `AppClient::agent()` return an `Agent`: `channels(archived)`, `main()`, `threads(&channel)` and `messages(place, before, limit)`.

## Test engine

`TestEngine::agent()` returns a `FakeAgent`: `main()` (made on first use, id `MAIN_CHANNEL`), `add_channel`, `add_thread`, `add_message` and `channels()`. Places must exist before what goes in them.

## Other devices

No `agent.*` call is allowed over the device link (`proto::remote::rule` answers `Never`): the assistant's places are read on this computer only, for now.

## Conformance

`agent.main_channel` and `agent.messages` (`docs/conformance.md`). `tokens.every_interface` refuses every `agent.*` fixture call to an app with no capabilities.
