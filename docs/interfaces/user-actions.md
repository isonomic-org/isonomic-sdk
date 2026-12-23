# The person's user-action tokens

Part of the `agents` interface (`docs/interfaces/agents.md`). A decision on an approval, an answer to a question, an answer with values to an ask card, and an action on a shown component each carry a token the window minted when the person acted. It proves a person did it, not model output or an app on its own. Only the window mints: `approvals.user_action`, `questions.user_action` and `calls.user_action` are shell only, and `proto::auth` refuses them to every app token with `capability_denied`.

## Minting

| Method | Params | Reply |
| --- | --- | --- |
| `approvals.user_action` | `{ session, approval, app? }` | `user_action { token }` for `approvals.decide` |
| `questions.user_action` | `{ session, question, app? }` | `user_action { token }` for `questions.answer` |
| `calls.user_action` | `{ session, call, target, app? }` | `user_action { token }`: `target: result` for the `tools.result` that answers an open ask call, `target: action` for the `sessions.send` that carries an action on a shown component |

`app` is the app that will make the call; absent, the token is the shell's own. The window hands the token to that app (`AppContext::user_action` for an approval, `AppContext::question_user_action` for an answer or a skip, `docs/guide/build-an-app.md`).

```json
{"type":"request","id":250,"method":"questions.user_action","params":{"session":"s-1","question":"q-2","app":"com.isonomic.chat"}}
{"type":"response","id":250,"result":{"user_action":{"token":"ua-91"}}}
{"type":"request","id":251,"token":"tok-chat-1","method":"questions.answer","params":{"session":"s-1","question":"q-2","selected":["morning"],"user_action":"ua-91"}}
{"type":"response","id":251,"result":{"done":{}}}
```

For an ask card and a component action (ids 808 to 814 in `agents-2.jsonl`):

```json
{"type":"request","id":808,"method":"calls.user_action","params":{"session":"s-1","call":"c-11","target":"result","app":"com.isonomic.chat"}}
{"type":"response","id":808,"result":{"user_action":{"token":"ua-95"}}}
{"type":"request","id":809,"token":"tok-chat-1","method":"tools.result","params":{"session":"s-1","call":"c-11","content":[{"type":"text","text":"{\"answered\":true,\"values\":{\"start\":\"2026-12-01\",\"end\":\"2026-12-05\"}}"}],"user_action":"ua-95"}}
{"type":"response","id":809,"result":{"done":{}}}
```

The app asks the window with `AppContext::call_user_action(session, call, target)` (`ShellUserActions` mints it); the client calls are `Agents::call_user_action` and, for an action, `Agents::send_action`.

## Rules

Both kinds follow the same rules.

- **One target, one decider.** A token is for one pending approval, one open question, one open ask call (`result`) or one shown component that takes an action (`action`), of one session, and for one decider: the app named or the shell. It is good for nothing else and carries no other power. A token for one kind of target never acts on another.
- **Minted only for something the decider may act on.** For an approval that is not pending, a question or ask call that is not open, a component that lists no action or already took one, or one the named decider cannot see or may not answer, nothing is minted and the call answers `not_found` (id 231 for an approval, 253 for a question, 814 for a call).
- **Spent by its first use.** The first decision the token is good for spends it. For an answer, the first answer the engine takes spends it: an answer refused before the token check spends none.
- **Void once its target ends**, however it ended: an approval decided by anyone, cancelled with its turn, timed out or purged; a question or ask call answered by anyone, cancelled with its turn or purged; a component that took an action (it is frozen after one). An engine may also expire a token sooner; the testkit never does.
- **Opaque.** A token cannot be worked out from the ids it is for, nor from another token. `Debug` on `DecideApproval`, `AnswerQuestion` and `RequestPermission` never prints it.

## Refusals

- `approvals.decide` without a good token answers `missing_user_action`, and nothing is decided.
- `questions.answer` checks, in order: the question is open in that session (`not_found`), the caller may answer it (`not_allowed_to_decide`: Views and third-party code never do), the answer is within the engine's message limit (`bad_request`), then the token (`missing_user_action`, id 254 in `agents-2.jsonl`). An answer with no token is refused too. A call refused before the token check spends no token, and nothing is written.
- `tools.result` for an open ask call whose answer carries values needs a good `result` token: without one it answers `missing_user_action` (id 812) and the call stays open. A skip or a move-on (`{"answered":false,...}` with no `values`), an error such as `ask.unreadable`, and the result of any other client tool need none. A result for a call that is no longer open is dropped, with no token asked for.
- `sessions.send` whose content holds a component action (a `json` block `{component, call, action, values}`) needs a good `action` token: without one it answers `missing_user_action`, and nothing is sent. The component takes one action; a second answers the same.
- Over the device link none of the three mint calls is allowed, so a device answers neither questions nor ask cards with values.

## Testing

`TestEngine::agents()` mints as the window would: `user_action(app, session, approval)`, `answer_action(app, session, question)` and `call_action(app, session, call, target)`. For a target that is not open, or a decider that may not act on it, they return a token that is good for nothing. The testkit runs the harness revision whose host checks every one of these tokens and follows every rule above; an answer, an ask's answer with values or a component action with no token is refused there as an engine refuses it. The pinned host refuses an answer over its message limit (8 MiB as JSON) with `bad_request` and spends no token then, but such an answer does not fit in one frame (`MAX_FRAME_BYTES`), so no call over the wire reaches that refusal. `crates/testkit/tests/answer_actions.rs` and `call_actions.rs` hold the tests.
