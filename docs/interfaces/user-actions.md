# The person's user-action tokens

Part of the `agents` interface (`docs/interfaces/agents.md`). A decision on an approval and an answer to a question each carry a token the window minted when the person acted. It proves a person did it, not model output or an app on its own. Only the window mints: `approvals.user_action` and `questions.user_action` are shell only, and `proto::auth` refuses both to every app token with `capability_denied`.

## Minting

| Method | Params | Reply |
| --- | --- | --- |
| `approvals.user_action` | `{ session, approval, app? }` | `user_action { token }` for `approvals.decide` |
| `questions.user_action` | `{ session, question, app? }` | `user_action { token }` for `questions.answer` |

`app` is the app that will make the call; absent, the token is the shell's own. The window hands the token to that app (`AppContext::user_action` for an approval, `docs/guide/build-an-app.md`).

```json
{"type":"request","id":250,"method":"questions.user_action","params":{"session":"s-1","question":"q-2","app":"com.isonomic.chat"}}
{"type":"response","id":250,"result":{"user_action":{"token":"ua-91"}}}
{"type":"request","id":251,"token":"tok-chat-1","method":"questions.answer","params":{"session":"s-1","question":"q-2","selected":["morning"],"user_action":"ua-91"}}
{"type":"response","id":251,"result":{"done":{}}}
```

## Rules

Both kinds follow the same rules.

- **One target, one decider.** A token is for one pending approval, or one open question, of one session, and for one decider: the app named or the shell. It is good for nothing else and carries no other power. A token for an approval never answers a question, nor the other way round.
- **Minted only for something the decider may act on.** For an approval that is not pending, a question that is not open, or one the named decider cannot see or may not answer, nothing is minted and the call answers `not_found` (the id 231 pair of `agents-2.jsonl` for an approval, id 253 for a question).
- **Spent by its first use.** The first decision the token is good for spends it. For an answer, the first answer the engine takes spends it: an answer refused before the token check spends none.
- **Void once its target ends**, however it ended: an approval decided by anyone, cancelled with its turn, timed out or purged; a question answered by anyone, cancelled with its turn or purged. An engine may also expire a token sooner; the testkit never does.
- **Opaque.** A token cannot be worked out from the ids it is for, nor from another token. `Debug` on `DecideApproval`, `AnswerQuestion` and `RequestPermission` never prints it.

## Refusals

- `approvals.decide` without a good token answers `missing_user_action`, and nothing is decided.
- `questions.answer` checks, in order: the question is open in that session (`not_found`), the caller may answer it (`not_allowed_to_decide`: Views and third-party code never do), the answer is within the engine's message limit (`bad_request`), then the token (`missing_user_action`, id 254 in `agents-2.jsonl`). A call refused before the token check spends no token, and nothing is written.

An engine on the harness revision that checks answers refuses an answer with no token at all. Older engines took answers without a token; an app that sends one to such an engine loses nothing, since the field is optional on the wire.

## Testing

`TestEngine::agents()` mints as the window would: `user_action(app, session, approval)` and `answer_action(app, session, question)`. For a target that is not open, or a decider that may not act on it, they return a token that is good for nothing. The testkit follows every rule above for approvals.

For questions it does not yet, because the harness revision the workspace pins takes no token on an answer. Until the pin moves, the testkit checks an answer's token itself: one that is not good is refused with `missing_user_action`, after the open-question check, and a good one is spent only when the host takes the answer; an answer with no `user_action` at all is still taken. The pinned host refuses an answer over its message limit (8 MiB as JSON) with `bad_request` and spends no token then, but such an answer does not fit in one frame (`MAX_FRAME_BYTES`), so no call over the wire reaches that refusal. Moving the pin to the revision whose host checks answers is a change of its own, not automatic: the testkit must then keep the host's own token for each one it mints (`MemoryHost::answer_action`), as it does for approvals, and pass it to the host's `answer_question`; an answer with no token is then refused. `crates/testkit/tests/answer_actions.rs` holds the tests that change with it.
