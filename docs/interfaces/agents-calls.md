# `agents` interface: confirmations, batches and streamed calls

How an app confirms a call with the person, asks for several calls at once, and shows a call while the model writes it and while it runs. The person's token on ask answers and component actions is `user-actions.md`. The rest of the interface is `agents.md`. Every example is a frozen fixture in `crates/proto/fixtures/v0/agents-3.jsonl`.

## Approvals: typed confirmation and batches

`approval.request` (a session event, and `request` in `approvals.list`) has two optional fields. Both come from harness-core (`ApprovalRequest`, re-exported), and both are left out when unused, so older readers see the request as before.

- **`confirm`**: how the person confirms. `click` is one click on allow. `typed` means the person types the confirmation the app shows. The engine asks for `typed` when the call cannot be undone and no grant allows it without asking. Absent means `click`; the engine writes only `typed`, and `click` may come from other writers. A value from a newer engine decodes as `Other`: confirm it the strictest way the app knows.
- **`calls`**: a batch, every call this one decision covers, in the step's order, with `call` first. It has 2 to 16 calls. Only a session whose app set `batch` on `sessions.create` gets one. A batch covers calls that come right after a call that asks, go to the same tool, have no scope, and that policy asks about under the same rule. One `approvals.decide` with one token decides them all. The calls then run one by one, and each is judged again before it runs. A denial ends every call of the batch with the same reason. Kit calls and memory changes are never batched.

`sessions.create { batch: true }` says the app draws one approval over several calls (a confirmation card). Absent or `false` is not written, and every call is asked on its own, as before.

```json
{"type":"request","id":360,"token":"tok-chat-1","method":"sessions.create","params":{"preset":"chat","batch":true}}
{"type":"event","subscription":24,"event":"session_event","data":{"session":"s-6","seq":9,"at":1700000000009,"turn":"t-1","step":"p-1","type":"approval.request","approval":"a-10","call":"c-20","summary":"post_message #team, 3 calls","rule":"acts_outward","effects":["acts_outward"],"reversible":false,"confirm":"typed","calls":["c-20","c-21","c-22"]}}
```

## Streamed calls

A `live_delta` may now carry a call. Like every delta, it is lossy: the durable `tool.call` and `tool.result` events are the truth.

- **`kind: tool_input`**: a fragment of a call's input, raw JSON text, while the model writes it. Show and ask calls stream this way, so an app can draw the component as it fills.
- **`kind: tool_output`**: a fragment of a running call's output, before its result. Today these come from calls the engine runs; the SDK has no call yet for an app to stream a client tool's output.
- **`call`**: the id the call is recorded with. It is minted at the first fragment, so it matches the `tool.call` that follows.
- **`tool`**: the call's tool, so the app picks the component before the call is recorded.
- **`block`**: for these kinds, the call's place in its step.

`call` and `tool` are absent on text and reasoning deltas. A `kind` from a newer engine decodes as `Other`.

```json
{"type":"event","subscription":24,"event":"live_delta","data":{"session":"s-6","turn":"t-2","step":"p-1","after_seq":20,"block":1,"kind":"tool_input","text":"{\"cards\":[{\"title\":\"Sin","call":"c-24","tool":"show_cards"}}
{"type":"event","subscription":24,"event":"live_delta","data":{"session":"s-6","turn":"t-2","step":"p-2","after_seq":23,"block":0,"kind":"tool_output","text":"Compiling 2 of 5\n","call":"c-25","tool":"run_command"}}
```

## The test engine

The test engine takes `batch` into the session it creates, so batch approvals and typed confirmation come from the host's own policy, and the host's deltas reach the app as `live_delta` with `call` and `tool`.
