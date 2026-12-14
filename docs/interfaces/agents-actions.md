# `agents` interface: confirmations, batches, streamed calls and the person's acts

How an app confirms a call with the person, asks for several calls at once, shows a call while the model writes it and while it runs, and proves that an answer or an action is the person's. The rest of the interface is `agents.md`. Every example is a frozen fixture in `crates/proto/fixtures/v0/agents-3.jsonl`.

## Approvals: typed confirmation and batches

`approval.request` (a session event, and `request` in `approvals.list`) has two optional fields. Both come from harness-core (`ApprovalRequest`, re-exported), and both are left out when unused, so older readers see the request as before.

- **`confirm`**: how the person confirms. `click` is one click on allow. `typed` means the person types the confirmation the app shows. The engine asks for `typed` when the call cannot be undone and no grant allows it without asking. Absent means `click`. A value from a newer engine decodes as `Other`: confirm it the strictest way the app knows.
- **`calls`**: a batch, every call this one decision covers, in the step's order, with `call` first. It has 2 to 16 calls. Only a session whose app set `batch` on `sessions.create` gets one. A batch covers calls that come right after a call that asks, go to the same tool, have no scope, and that policy asks about under the same rule. One `approvals.decide` with one token decides them all. The calls then run one by one, and each is judged again before it runs. A denial ends every call of the batch with the same reason. Kit calls and memory changes are never batched.

`sessions.create { batch: true }` says the app draws one approval over several calls (a confirmation card). Absent or `false` is not written, and every call is asked on its own, as before.

```json
{"type":"request","id":360,"token":"tok-chat-1","method":"sessions.create","params":{"preset":"chat","batch":true}}
{"type":"event","subscription":24,"event":"session_event","data":{"session":"s-6","seq":9,"at":1700000000009,"turn":"t-1","step":"p-1","type":"approval.request","approval":"a-10","call":"c-20","summary":"post_message #team, 3 calls","rule":"acts_outward","effects":["acts_outward"],"reversible":false,"confirm":"typed","calls":["c-20","c-21","c-22"]}}
```

## Streamed calls

A `live_delta` may now carry a call. Like every delta, it is lossy: the durable `tool.call` and `tool.result` events are the truth.

- **`kind: tool_input`**: a fragment of a call's input, raw JSON text, while the model writes it. Show and ask calls stream this way, so an app can draw the component as it fills.
- **`kind: tool_output`**: a fragment of a running call's output, before its result.
- **`call`**: the id the call is recorded with. It is minted at the first fragment, so it matches the `tool.call` that follows.
- **`tool`**: the call's tool, so the app picks the component before the call is recorded.
- **`block`**: for these kinds, the call's place in its step.

`call` and `tool` are absent on text and reasoning deltas. A `kind` from a newer engine decodes as `Other`.

```json
{"type":"event","subscription":24,"event":"live_delta","data":{"session":"s-6","turn":"t-2","step":"p-1","after_seq":20,"block":1,"kind":"tool_input","text":"{\"cards\":[{\"title\":\"Sin","call":"c-24","tool":"show_cards"}}
{"type":"event","subscription":24,"event":"live_delta","data":{"session":"s-6","turn":"t-2","step":"p-2","after_seq":23,"block":0,"kind":"tool_output","text":"Compiling 2 of 5\n","call":"c-25","tool":"run_command"}}
```

## The person's token on answers and actions

An answer with values to an ask call, and an action on a shown component, speak for the person. Each carries a user-action token, as `approvals.decide` does. Only the window mints one (`proto::auth` refuses an app token with `capability_denied`), when the person acts, and hands it to the app that will send it:

| Mint | For | Carried by |
| --- | --- | --- |
| `tools.user_action { session, call, app? }` | the person's answer to an open ask call (`kind: client`, an ask widget) | `tools.result { user_action }` |
| `sessions.user_action { session, call, app? }` | the person's action on the component a display call showed | `sessions.send { user_action }` |

The reply is `user_action { token }`, for `app`, or for the shell when `app` is absent. A token is good for one use, by that decider, on that call of that session, for that kind of act. A token for an approval, a question or the other kind of act is not. For a call that is not an open ask call, or not a shown component, of a session the decider sees, nothing is minted (`not_found`). In Rust the client calls are `Agents::result_action` and `Agents::component_action`. As with every token, `Debug` never prints it.

- **Ask answers.** A `tools.result` whose content answers with values needs the token. Without a good one it is `missing_user_action`, and the call stays open, so the app can mint a token and send the answer again. `{"answered":false,...}` with no values, an `error` such as `ask.unreadable`, and any other client tool's result need none. A result for a call that has closed, or is not recorded yet, is late: the engine drops it without asking for a token.
- **Component actions.** A component action is a new user turn. Its content holds the sentence the person would have typed, then one `json` block, `{"action", "call", "component", "values"}`, for a display call of this session that was shown. The action is one its spec lists (`display::DisplaySpec::actions`), and the values are ones its schema accepts (`display::validate_action`). Without a good token the turn is `missing_user_action`. An action that is malformed, or names an action the spec does not list, is `bad_request`. A component takes one action: after the engine takes one, no token is good for it, and of two sent at once, one is taken. An action the session refuses (it failed) does not use up the component. A component that was drawn as its text, or not drawn, takes none.

```json
{"type":"request","id":361,"method":"tools.user_action","params":{"session":"s-6","call":"c-26","app":"com.isonomic.chat"}}
{"type":"response","id":361,"result":{"user_action":{"token":"ua-90"}}}
{"type":"request","id":362,"token":"tok-chat-1","method":"tools.result","params":{"session":"s-6","call":"c-26","content":[{"type":"text","text":"{\"answered\":true,\"values\":{\"start\":\"2026-12-08\",\"end\":\"2026-12-09\"}}"}],"user_action":"ua-90"}}
{"type":"request","id":365,"token":"tok-chat-1","method":"sessions.send","params":{"session":"s-6","content":[{"type":"text","text":"The Sintra day trip"},{"type":"json","value":{"action":"pick","call":"c-24","component":"show_cards","values":{"index":1}}}],"user_action":"ua-91"}}
```

## The widget tier

The pinned harness-core also has widgets of a found tier (`display::Tier::Found`): `show_cards`, `show_recommendation` and `ask_review`. They are in `DISPLAY_SPECS` and `ASK_SPECS`. A preset lists them under `[display] found` and `[ask] found`, and they are offered only once the model finds one with `find_widget`, one at a time. They are never always offered: `components::within_caps` refuses one, and the components catalog has no entry for them.

## The test engine

The test engine mints these tokens as the window does and checks them through the host. It takes `batch` into the session it creates, so batch approvals and typed confirmation come from the host's own policy. `questions.answer` carries no token on the wire yet, so for now the test engine supplies the person's token for an answer itself.
