# `agents` interface

Agent sessions the engine's host runs for the app: Chat's conversations first, then every assistant panel. Each method maps one to one onto a harness-host call (isonomic-harness `docs/host-api.md`). Every example is a frozen fixture in `crates/proto/fixtures/v0/agents.jsonl`, `agents-2.jsonl` and `agents-3.jsonl`.

Needs the `agents` capability. The host decides what an app reaches: its own sessions, presets and artifacts only. Another app's ids answer `not_found`, exactly as if they did not exist. The shell reaches every app's.

## Types

The session event schema is harness-core's, re-exported as `isonomic_proto::agents::schema` at the commit the SDK pins (`harness-core` in the workspace `Cargo.toml`). Apps import only the SDK. `welcome` carries the schema the engine writes, `{ version, revision }`; it shows up in `Client::live().schema`. A newer revision of the same version still reads: an unknown event or block type decodes as `Unknown` and should be rendered generically.

Arguments and results (`CreateSession`, `SessionSummary`, `PendingApproval`, …) are the SDK's own, in `isonomic_proto::agents`.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `sessions.create` | `{ preset, title?, location_opt_in?, model?, project?, components?, batch? }` | `session_created { session }`; `model` runs the session on that model in place of the preset's; `project` is the app's own project id its remote usage is counted to (`models-remote.md`; `bad_request` when blank or over 128 bytes); `components` is the app's catalog text for the model (`agents-components.md`); `batch: true` asks for one approval over several calls (`agents-calls.md`) |
| `sessions.list` | `{ archived?, preset?, text?, cursor?, limit? }` | `sessions { items: [SessionSummary], next? }`. `limit` is the most a page holds (0 means 50); a page also stops before it would pass one frame, and `next` goes on from its last item, so a large `limit` is never `too_large` |
| `sessions.open` | `{ session }` | `session_snapshot { summary, turn_open?, approvals, questions, awaiting_client }` |
| `sessions.fork` | `{ session, at: {before_turn\|after_turn: turn}, reason? }` | `session_created { session }` |
| `sessions.archive` | `{ session, archived }` | `done {}` |
| `sessions.rename` | `{ session, title }` | `done {}` |
| `sessions.send` | `{ session, content: [Block], client_ref?, user_action? }` | `accepted { queued }`. A component action needs `user_action` (`user-actions.md`) |
| `sessions.continue` | `{ session }` | `done {}`; extends the last sealed partial reply |
| `sessions.cancel` | `{ session }` | `done {}`; safe to repeat |
| `sessions.purge` | `{ app? }` | `purged { sessions, events, blobs }`: every session of the app the shell names. Shell only: an app token gets `capability_denied`, whichever app it names; the shell must name one |
| `sessions.subscribe` | `{ session, from_seq? }` | `session_stream { subscription }`, then `session_event` and `live_delta` events |
| `sessions.unsubscribe` | `{ subscription }` | `unsubscribed {}` |
| `approvals.list` | `{ app? }` | `approvals [{ session, app, request }]`; the shell may narrow to one `app` |
| `approvals.decide` | `{ session, approval, decision: allow\|deny\|{text}, user_action?, remember? }` | `done {}`. `remember` (`session` or `always`) keeps an allow, within what the request's `remember` offers and only with a verified token (Tool kits, below) |
| `approvals.user_action` | `{ session, approval, app? }` | `user_action { token }`. Shell only: the window mints the token when the person acts and hands it to `app` (the shell's own when absent). An app asks for it with `AppContext::user_action` (`docs/guide/build-an-app.md`) |
| `questions.answer` | `{ session, question, selected?, text?, skipped?, user_action? }` | `done {}`. `user_action` is the token from `questions.user_action` (`user-actions.md`) |
| `questions.user_action` | `{ session, question, app? }` | `user_action { token }`, for an open question. Shell only, as `approvals.user_action` |
| `tools.register_client` | `{ session, specs: [ToolSpec] }` | `done {}`; replaces the app's client tools for that session |
| `tools.result` | `{ session, call, content?, error?, user_action? }` | `done {}`. An ask's answer with values needs `user_action` |
| `calls.user_action` | `{ session, call, target: result\|action, app? }` | `user_action { token }`. Shell only, as `approvals.user_action` |
| `presets.list` | `{}` | `presets [{ reference, owner?, name, diagnostics }]` |
| `presets.get` | `{ preset }` | `preset { reference, owner?, text, diagnostics }` |
| `presets.put` | `{ text }` (TOML) | `preset_saved { reference }` |
| `artifacts.get` | `{ artifact, version?, offset?, length? }` | `artifact { meta, bytes, offset? }`: at most `CHUNK_BYTES` (512 KiB) of the body from `offset`, base64; `meta.bytes` is the whole size. Reading at or past the end of a non-empty body is `bad_request`. `Agents::artifact` reads every chunk and refuses (`UnexpectedReply`) a reply whose `offset` or version does not match what it asked for, one that runs past `meta.bytes`, and a body that ends short of it |
| `artifacts.list` | `{ session }` | `artifacts [ArtifactEvent]` |

```json
{"type":"request","id":86,"token":"tok-chat-1","method":"sessions.send","params":{"session":"s-1","content":[{"type":"text","text":"Plan three days in Lisbon"}]}}
{"type":"response","id":86,"result":{"accepted":{"queued":false}}}
{"type":"event","subscription":21,"event":"live_delta","data":{"session":"s-1","turn":"t-3","step":"p-1","after_seq":12,"block":0,"kind":"text","text":"Sintra is "}}
```

Approval, question and call ids are minted per session, so two sessions can each hold an `a-1`. The calls that answer one name the session as well: the target is (session, id). Calls without parameters still take `params: {}`, so a filter can be added later without a new method.

## Events

A stream's last event is `session_ended { session, reason }`: `SessionStream::next` returns `SessionUpdate::Ended(reason)`, then `None`. The reasons, and when to subscribe again (never after `purged`), are in `docs/interfaces/subscriptions.md`. A `None` with no `Ended` before it means the connection dropped, so subscribe again from `last_seq()`. If a sequence number is ever skipped (a malformed event the client could not read, or one too large for a frame), `next` returns `SessionUpdate::Gap { after, next }`, then the event at `next`, and goes on; `last_seq()` moves past the gap. A gap may be permanent. To try the missing events again, open a second stream from `after`: it re-reads what is still there and meets the same gap for the rest.


A subscription first replays the durable events after `from_seq`, then sends new ones as they are written, with no gap or duplicate at the seam. Each `session_event` is one `SessionEvent` (`session`, `seq`, `at`, `turn?`, `step?`, then `type` and its fields). To resume after a reconnect, subscribe from the last `seq` seen (`SessionStream::last_seq`).

`live_delta` events carry reply text as it streams. They are lossy and may be dropped under load; the durable `assistant` event that follows is the truth, so drop a step's deltas when it arrives.

Each stream holds at most `MAX_QUEUED` (4,096) unread updates and `MAX_QUEUED_BYTES` (4 MiB) in the client. When one does not fit, deltas go first; `session_ended` is always kept. If a durable event still does not fit, the client closes the stream on the engine: `next` returns what it held, then `SessionUpdate::Behind { after }` (`after` is `last_seq()`), then `None`. Subscribe again from `after` to read on; nothing durable is lost. `queued()` and `queued_bytes()` say what is waiting.

A client tool call arrives as a `tool.call` event with `kind: client`; answer it with `tools.result`. A call other than an ask must be answered within the preset's `client_timeout_ms` (60000 by default) of being sent, even while the app is connected; past that it ends as `timeout` (`client.timeout`) and a later `tools.result` is dropped. While the app is gone, the session's status is `awaiting_client` (a `session.status` event, and `awaiting_client` in `sessions.open`).

### Display tools

A `tool.call` with `kind: display` is a display widget (`show_table`, `show_steps`, `show_metrics`, `show_chart`): the model shows a component inline. The host validates it against its spec, records its `tool.result` itself with `display` set to `shown`, `retry` or `fallback`, and the model goes on. An app renders it and never answers it: `tools.result` for a display call is `not_found`. The specs are harness-core's, re-exported as `isonomic_proto::agents::display` (`DISPLAY_SPECS`, `display_spec`, `display_tool_spec`, `validate`); presets offer them under `[display]`, and only on `high`, `standard` and `intel` profiles and not with `local:smallest` (`display_capable`). Render `shown` with the widget, `fallback` with the input's `fallback_text`, and a widget this build does not know (or a `kind` it does not know) as a generic block: such events always decode. Display tools arrived in schema revision 1.

### Ask widgets

An ask widget is a tool the model calls to ask the person something through a component: `ask_form`, `ask_decisions`, `ask_time_slot`, `ask_period`, `ask_amount`. It is a client tool, with no call or event of its own. The specs are harness-core's, re-exported as `isonomic_proto::agents::ask` (`ASK_SPECS`, `AskSpec`, `ask_spec`, `ask_tool_spec`, `validate`, `validate_answer`, `AskError`).

- **Register** the asks the app can show with `tools.register_client`, each from `ask_tool_spec`. A session is offered the ones its preset lists under `[ask]` (the `chat` preset: all but `ask_amount`), on the profiles and models that get display tools, and always with the spec's own description and schema.
- **A call** arrives as a `tool.call` with `kind: client`, already validated: a malformed one is refused by the host with `ask.invalid` and never reaches the app. `ask_time_slot` carries `booked_minutes`, the starts already taken, in minutes after midnight.
- **Answer** with `tools.result`, one JSON text block: `{"answered":true,"values":{...}}`, or `{"answered":false,"reason":"skipped"}` (the person chose Skip) or `"moved_on"` (the person sent a new message instead). `validate_answer` checks it. `ask_time_slot`, `ask_period` and `ask_amount` take either the typed answer (`start_minutes`; `start` and `end`; `value`) or, from a plain card, `text`: never neither and never both. An answer the app cannot read is an `error` with code `ask.unreadable`.
- An ask never decides an approval, and nothing answers for the person. `ask_user` is not an ask widget: it stays an engine tool answered with `questions.answer`. A reader that does not know an ask tool shows a generic block.

```json
{"type":"request","id":204,"token":"tok-chat-1","method":"tools.result","params":{"session":"s-1","call":"c-11","content":[{"type":"text","text":"{\"answered\":true,\"values\":{\"start\":\"2026-12-01\",\"end\":\"2026-12-05\"}}"}]}}
{"type":"request","id":207,"token":"tok-chat-1","method":"tools.result","params":{"session":"s-1","call":"c-14","content":[{"type":"text","text":"The answer could not be read; ask in words."}],"error":{"code":"ask.unreadable","message":"The answer could not be read; ask in words."}}}
```

What the model is told about the show and ask components, the rules for choosing them, the caps and per-turn limits, and the selection set: `docs/interfaces/agents-components.md`. Typed confirmation, batch approvals and streamed calls: `agents-calls.md`.

### Tool kits

Kit tools (files, commands, the web, the browser) run in the engine like any engine tool, and a session is offered one only while its app holds a grant the tool could use (`docs/interfaces/permissions.md`). The types and the tool specs are harness-core's, re-exported as `isonomic_proto::agents::kits`: `FILES_SPECS` and `kit_spec` for the files kit's eight tools (`list_dir`, `read_file`, `search_files`, `write_file`, `edit_file`, `move_path`, `trash_path`, `undo_change`), and `files_errors` for the codes a files call fails with (`files.not_linked`, `files.read_only` and the rest). Skills and the `skill_save` tool are in `docs/interfaces/skills.md`.

An approval for a kit call carries more than a summary: `scope` (what it touches: a kind, an id and a label), `preview` (labelled values the engine worked out, never cut short), `reversible`, and `remember`, the longest the person may be offered: `once`, `session` or `always`. Absent means once. Show the preview whole, and offer no longer choice than `remember`.

```json
{"type":"response","id":199,"result":{"approvals":[{"session":"s-1","app":"com.isonomic.chat","request":{"approval":"a-5","call":"c-9","summary":"write_file Design/tokens.css","rule":"grant","effects":["modifies_data"],"scope":{"kind":"folder","id":"folder-1","label":"Design"},"preview":[{"label":"Path","value":"/Users/ana/Design/tokens.css"},{"label":"Change","value":"replaces 2.1 KB with 2.4 KB"}],"reversible":true,"remember":"always"}}]}}
{"type":"request","id":200,"token":"tok-chat-1","method":"approvals.decide","params":{"session":"s-1","approval":"a-5","decision":"allow","user_action":"ua-83","remember":"session"}}
```

`approvals.decide { remember }` carries the person's choice. The engine never keeps more than the request offered, and keeps nothing without a verified user-action token. `session` covers the same act on the same scope for the rest of that session, and a fork asks again; `always` becomes a standing permission the person can see and revoke. A value from a newer engine (`remember`, a scope `kind`, an effect, a rule) decodes as the schema's `Other`: treat an unknown `remember` as once.

## Rules

- **Approvals need a person.** `approvals.decide` takes the user-action token the window minted when the person acted. The shell and the session's first-party app may decide; Views and third-party code only request (`not_allowed_to_decide`). Words that are not a clear yes are a denial.
- **Client tools are the app's own.** `tools.register_client` applies to the calling app's token and that session only; `tools.result` is accepted only from the app that registered the tool.
- **The person's token.** `approvals.user_action` and `questions.user_action` mint a token for one approval or one question in one session, for one decider (the app named, or the shell). It is good only for that decision, and void once its approval or question is no longer pending, whatever ended it (an approval decided by anyone, cancelled, timed out or purged; a question answered by anyone, cancelled with its turn or purged); it carries no other power, and cannot be worked out from the ids. Rust `Debug` never prints it (`agents::UserActionToken`), and its `==` does not stop at the first differing byte; an engine checking a token should still use its own constant-time check. For an approval that is not pending, or one the named decider cannot see, nothing is minted (`not_found`), as in the id 231 pair of `agents-2.jsonl`. An engine may also expire it sooner; the testkit never does.
- **A session's model is the app's to pick, within its manifest.** `sessions.create { model }` follows the rule of `models.stream`: an app names only a model its `models` capability allows (`capability_denied` otherwise, from `proto::auth`; a remote one also needs `remote`). An unknown model answers `unknown_model`, one that cannot chat, or always reasons where reasoning is off (`models.md`), `unsupported`, one that is not installed, or a name over 200 bytes or holding a control character, `model_unavailable`. Absent, the preset's model runs, as before. The same rule holds for a preset the app stored itself: every model a session from it runs on must be one the manifest allows, remote ones only with `remote`, or `sessions.create` answers `capability_denied`. Without `model` that is its `[model] id` and its `title_model`. With `model`, the named model replaces `[model] id`, which then never runs and is not checked, but the title step still runs on the preset's `title_model`, so that is checked as well as the model named (`proto::auth::session_models` lists them; the id 218 pair in `agents-2.jsonl` shows a preset whose `title_model` is `chat-large` refused although the call names `chat-small`). A `title_model` is checked, against the manifest and for whether it runs, even on a hardware profile where the title step would not use it, since the profile can change. Built-in presets are the engine's choice and are not checked.
- **Only the shell names another app.** `app` on `approvals.list` works as on `events`: an app may name only itself (`capability_denied` otherwise, from `proto::auth`), and the shell may name any. An app that misspells `app` sends a key the engine ignores, so the call reads as `{}` and lists the app's own approvals: tolerant decoding working as designed, not a way past the rule.
- **Purge is the shell's alone.** `sessions.purge` stops the named app's running turns, then deletes its sessions' logs, attachments and artifacts, and with them the record of what the app did and its usage meter, so the app's budget starts again. That is why no app may call it: an app that could purge its own sessions could reset its own budget and erase its own record. `proto::auth` refuses `sessions.purge` to every app token with `capability_denied`, whether the call names no app, the app itself or another one. The window purges for an app when the person asks it to (removing the app, or clearing its history). The shell's purge with no `app` is `bad_request`, never "purge everything" and never a purge of the caller's own sessions. Nothing of any other app's is touched. **Superseded fixture:** the id 89 pair in `agents.jsonl` (an app token's `sessions.purge` answered with `purged`) is frozen and stays byte for byte, but it is superseded by the id 208 and 209 lines in `agents-2.jsonl`, which show the same request refused with `capability_denied`. Read the id 89 pair only as the shapes of the request and of the `purged` reply, which the shell still gets; it no longer shows what an app token is answered.

## Errors

| Code | When |
| --- | --- |
| `capability_denied` | No `agents` capability; an app token called `sessions.purge`, `approvals.user_action` or `questions.user_action`; an app named another app on `approvals.list`; or `sessions.create` named a model outside the manifest (see Rules) |
| `not_found` | No such session, approval, question, preset or artifact for this caller (another app's ids too) |
| `invalid_preset` | `presets.put` text did not validate, or it (or the prompt it composes) is over 8 MiB; the message lists why. Also `sessions.create` with `components` over 4,096 bytes (`components: too long`), and a preset with a prompt section of the reserved id `components` (`prompt[i].id: components is reserved`) |
| `class_not_supported` | The preset's class is not run yet (autonomous and delegated, for now) |
| `not_at_turn_boundary` | A fork point inside a turn |
| `continue_refused` | Nothing to continue, or the model cannot continue it |
| `not_allowed_to_decide` / `missing_user_action` / `already_decided` | `approvals.decide` refused; for `questions.answer`, `not_allowed_to_decide` from a caller that may not decide (a View or third-party code) and `missing_user_action` without a good token, and nothing is written |
| `session_failed` | The session failed and takes no more input |
| `session_busy` | `sessions.send` while 16 messages already wait for the session's turn; nothing was queued |
| `invalid_tools` | Specs that are not client tools, names already taken, names kept for computer control, a name not `[a-z][a-z0-9_]*` of at most 64 bytes without `__`, one spec over 800 bytes (an ask widget's excepted), or a tool list over 8 MiB as JSON |
| `bad_request` | `sessions.send` with nothing in it (blank text, no attachment or mention); a title on `sessions.create` or `sessions.rename` over 200 bytes or holding a control character; a message, an answer, a worded decision or a client tool's error over 8 MiB as JSON |
| `unknown_subscription` | Unsubscribing from a stream that ended or is not the caller's |

## Testing

How the test engine serves this interface, and what it scripts: `docs/interfaces/agents-testing.md`.
