# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.










## Unreleased: test campaign generation 2, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture changes.

- **Client, writing and reading at once:** the client kept its reader waiting while it wrote a call. An engine that answers what it has read before it reads on (the test engine does, once its queue is full) then waited on the client, and the client on it, for ever: a backlog of answers larger than the transport holds, and one call larger than its buffer, were enough. The client now routes answers while it writes.
- **Client, `Options::connect_timeout`** (new field, 10 s by default): how long one attempt may take to connect and be welcomed. An engine that accepted the connection and never answered `hello` held every call for ever; now calls fail with `Disconnected` when the limit runs out, and the client tries again. Code that builds `Options` with `Options::new` needs no change.
- **Client, abandoned subscriptions:** when a caller stops waiting for a call that opens a subscription (its future is dropped), the client now closes what the reply opened, with `events.unsubscribe`, `sql.unsubscribe`, `models.cancel`, `sessions.unsubscribe` or `system.unsubscribe`. Before, the subscription ran on at the engine with nobody listening: a model stream to its end. A download is left running, as before.
- **Client, the live view:** when the connection drops, the view says disconnected before the pending calls fail. Before, a caller could hear `Disconnected`, read a view that still said connected, try again at once and fail again.
- **Client, `blobs().get`:** a chunk that is not at the offset asked for, or that runs past the blob's size, is `ClientError::UnexpectedReply`. Before, the client joined whatever came and returned the wrong bytes. Artifacts already had this check.
- **Reports, `scrub::quoted`:** for each kind of quote mark, everything from the first on the line to the last is removed; marks are no longer paired up. Pairing left quoted text in a report when an apostrophe came before it (`can't read 'Lisbon'` kept `Lisbon`) or an escaped mark was inside it (a string printed with `{:?}`). Lines with one quoted value read as before; lines with several lose the text between them (`docs/reports.md`).
- **Reports, `filter::database_log`:** an indented line continues a statement and is dropped even where it reads like a severity (`\tdear diary ERROR:  …`).
- **Reports, `backtrace::short_path`:** a path with `\` separators is cut to its crate like any other; before, a Windows path came through whole, user folder included. Code kept in the home folder's own `src` (`/home/ana/src/x/build.rs`) no longer names the home folder.
- **Conformance:** three new checks, `wire.empty_frame`, `wire.escaped_id` and `wire.token_type` (`docs/conformance.md`).
- **Tests:** 57 new catalog entries as generation 2 (`tests/catalog/`). `cargo xtask catalog` now finds a test whose attribute has a comment after it. One more bug is open and its test ignored: a manifest name nobody can read is accepted (`tests/catalog/test-failures.md`).
- **Engine:** move `SDK_REF` and run the conformance checks; an engine that reads frames with `isonomic_proto::lenient` passes the new ones with no change. One that treats a `token` that is not text as no token fails `wire.token_type`. Scrubbed messages and backtraces change as above.
- **Window:** nothing to do. A view that drops a pending `subscribe`, `live` or `stream` call no longer leaves it running. Scrubbed messages change as above.

## Unreleased: test campaign generation 1, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture changes. What changes is how the shared reading code treats broken frames, and how the client treats a broken engine.

- **Proto, `io::read_frame`:** a stream that ends inside a frame's length prefix is now an `UnexpectedEof` error, as inside the body; only a close before the first byte is a clean `Ok(None)`.
- **Proto, `lenient::decode_client`:** when a request does not decode, its `type`, `id` and `method` are read alone and the rest is skipped unparsed. A request whose params nest past the parser's depth limit, or hold a number out of range or a lone surrogate, is now `Rejected` under its own id (`bad_request`) instead of `Garbage` under id 0, which left the caller waiting. A frame naming `id` or `method` twice is now `Garbage`, never answered under either id. `decode_server` does the same, so an unreadable response still fails its call.
- **Proto, floats:** serde_json's `float_roundtrip` is on, so an `f64` (a SQL value, a JSON payload number) reads back bit for bit; before, some read back one unit in the last place off.
- **Proto, `locate`:** the `/tmp` run directory of a deep root is the same for `/a/b`, `/a/b/` and `/a//b` (roots in normal form keep their directory). `engine_pipe` reads a verbatim `\\?\C:\…` or `\\?\UNC\…` root, as `std::fs::canonicalize` gives on Windows, as the plain root. Frozen names are unchanged.
- **Client:** a `welcome` for a version the client did not offer is refused, and the client tries again. A call too large to frame fails alone with `ClientError::Engine` code `too_large`; it used to drop the connection for every app. Dropping the last `Client` handle now closes the connection; the reader task used to keep it open.
- **Conformance:** five new checks, `wire.large_id`, `wire.pipelined`, `wire.split_frame`, `wire.deep_params` and `wire.ambiguous_id` (`docs/conformance.md`).
- **Tests:** the test catalog (`tests/catalog/`, one YAML per test) and `cargo xtask catalog`, run by CI. Two bugs are open and their tests ignored: `tests/catalog/test-failures.md`.
- **Engine:** move `SDK_REF` and run the conformance checks; an engine that reads frames with `isonomic_proto::io` and `lenient` passes the new ones with no change. One that answers a deeply nested request with id 0 fails `wire.deep_params`.
- **Window:** nothing to do. A call over the frame limit now fails with `too_large` instead of `Disconnected`.

## Unreleased: a Windows transport for the client

**Wire:** unchanged. Only how the bytes travel changes, and only on Windows.

- **Client:** `pipe_connector(name)`, behind `cfg(windows)`, connects over a named pipe and waits briefly while every pipe instance is busy. Before sending anything it checks that the pipe's server runs as the same user, and fails with `PermissionDenied` otherwise, since anyone on the machine can create a pipe name first. `unix_connector` is unchanged on macOS and Linux, and now exists only on Unix.
- **Proto:** `locate::engine_pipe(root)` names the pipe, `\\.\pipe\com.isonomic.engine-<hash>`, from the Capsule root (ASCII case ignored, `/` read as `\`, trailing separators dropped). Pure, so it builds and is tested on every platform; the name is frozen by a test.
- **Engine:** on Windows, listen on `engine_pipe(root)` with `tokio::net::windows::named_pipe::ServerOptions`: `first_pipe_instance(true)`, `reject_remote_clients(true)`, access limited to the user, and a new instance opened before each accepted one is served. No listener lives in this repo.
- **Window:** on Windows, connect with `pipe_connector(engine_pipe(root))`.

## Unreleased: ask widgets re-exported; harness at d9511fb (needs-master)

**Wire:** no new method, reply, event or field, and the protocol stays at version 0. An ask is a client tool: its call is a `tool.call` of kind `client`, and its answer is the `content` of `tools.result`. New fixture lines in `agents.jsonl` (ids 203 to 207) show an ask registered, called, answered, skipped, answered in text, unreadable (`ask.unreadable`) and refused (`ask.invalid`).

- **Harness:** `harness-core`, `harness-host` and `harness-toolkit` move to d9511fb (harness #67, ask widgets, and #68, the skills loader, which adds nothing to the SDK yet). The session event schema stays at revision 1; the `chat` preset is version 8 and lists four ask tools.
- **Proto:** `isonomic_proto::agents::ask` re-exports harness-core's `ASK_SPECS`, `AskSpec`, `ask_spec`, `ask_tool_spec`, `validate`, `validate_answer` and `AskError` (`docs/interfaces/agents.md`, Ask widgets). The answer has no Rust type in the harness: it is JSON, checked by `validate_answer`.
- **Chat and the window:** register the asks you can show from `ask_tool_spec` with `tools.register_client`; return the person's answer as one JSON text block. `ask_time_slot` takes `booked_minutes`; the three typed asks are answered typed or with `text`, never both.
- **Engine:** pin harness d9511fb with this SDK_REF. Nothing new to serve.

## Unreleased: Isonomic UI at cf92803 (the permission prompt's choices; #70)

**Wire:** no change.

**For Chat and the window:** move `../isonomic-ui` to `cf928039a3d50bc71a632a706765a7f13a4107b0`, the commit in `UI_REF`. All in `isonomic_app::extra`:
- `PermissionPrompt`: a this-chat choice (`PermissionScope::Chat`), `preview(PermissionPreview)` for long text shown whole with a `diff` slot, and `deliberate_allow`.
- `ApprovalCard` reads its shortcut hints for the running platform.
- New components `FormCard` and `RadialDotCycle`.

**Not purely additive**, all on the permission prompt:
- `PermissionScope` gains `Chat`, so a match that names every choice needs it.
- The default choices are once, this chat, timed and always. A prompt that never calls `.scopes(..)` now offers this chat and can answer with it.
- A risky or destructive prompt (risky is the default) is allowed only by the modified Enter, Command on a Mac and Control elsewhere. A plain Enter does nothing, also on a focused Allow button. `deliberate_allow(false)` brings the plain Enter back.
- The modified Enter allows from anywhere inside the prompt. Before, it was ignored.

No SDK code, test or example builds a permission prompt, so nothing here changed. hello-app and every test pass on it.

## Unreleased: the permissions interface, remembered approvals and kits; harness at 67c2c14 (#59, needs-master)

- **Harness:** `harness-core` and `harness-host` move to 67c2c14 (harness #61, the tool-kit frame, and #62, the files kit), and the testkit also takes `harness-toolkit` at that commit for its in-memory grants and file store. The session event schema stays at revision 1: the kit fields are additive in it (effect `modifies_data`, rule `grant`, `scope`, `preview`, `reversible` and `remember` on `approval.request`, `remember` on `approval.decision`, `meta` on `tool.result`, `folders` on the context record).
- **New interface `permissions`** (`docs/interfaces/permissions.md`): `permissions.grant` and `permissions.revoke`, the window's alone; `permissions.list`, an app's own or any app's for the shell; `permissions.request`, an app's, refused with `missing_user_action` without a user-action token. One new reply, `permissions`. One new error code, `not_linkable`.
- **`approvals.decide`** takes an optional `remember` (`session` or `always`). The engine holds it to what the request offers and keeps it only for an allow with a verified token.
- **Manifest:** `agents: { kits: [...] }` names the kits an app may ever be offered. `proto::auth` refuses an app a request for a kit it does not name, and `auth::authorize_kit` is the check an engine makes before it records any permission for an app.
- **Proto:** `isonomic_proto::agents::kits` re-exports harness-core's kit types (`Scope`, `PreviewItem`, `Access`, `GrantAnswer`, `HeldGrant`, `grant_effect`, `Remember`, `ScopeKind`, `Effect`, `ApprovalRule`, `offer`, `Offer`, `admit`, `KITS`) and its kit tool specs (`FILES_SPECS`, `kit_spec`, `KitSpec`, `KitField`, and the `files.*` error codes as `files_errors`).
- **Narrowed manifest:** approving an app again with fewer kits ends what it held for the dropped ones (folders, switches, grants, remembered approvals); naming a kit again asks anew. A manifest naming a kit twice, or an empty kit, is invalid (`ManifestError::BadKit`). A grant's end time is `expires_at`; a remembered approval's `effect` and `scope` are optional to a client.
- **Client:** `Client::permissions()` and `AppClient::permissions()`; `Agents::decide_with(DecideApproval)`.
- **Test engine:** `TestEngine::permissions()`. Grants live in the agent host's own in-memory grants; a folder is linkable only from strictly inside the scratch root (the temporary directory; nothing is opened), anything else is `not_linkable`. Its host carries the files kit over an in-memory store, so a session of an app with a linked folder is offered the files tools, and an app whose manifest does not name the kit never is. It does not model a grant for one session or until a time (`unsupported`) and lists no remembered approvals.
- **Conformance:** `permissions.shell_only`, `permissions.scoped`, `permissions.request_needs_person`, each failing against the token-stripping proxy. `permissions.revoked`, `kits.remember` and `kits.offered` wait: each needs a turn, and no check sends input (`docs/conformance.md`).
- **Breaking for Rust:** `AgentsAccess` gains `kits` (write `AgentsAccess::default()`), `DecideApproval` gains `remember`, harness-core's `ToolSpec` gains `scope`, and the host's `decide_approval` takes `remember` before the token.
- **Engine:** pin harness 67c2c14 with this SDK_REF; serve the four calls, answer `not_linkable` for a place that can never be linked, check `authorize_kit` before recording a permission, and pass `remember` to the host. **Window:** call `permissions.grant` and `permissions.revoke` after the person acts; apps that name kits must list them in their manifest. Two things are not settled by this change: how the window learns of a `permissions.request`, and how it mints the token for one (`docs/interfaces/permissions.md`, Open points).

## Unreleased: display widgets, harness at 982d9fa (#55, needs-master)

- **Harness:** `harness-core` and `harness-host` move to 982d9fa (harness #58, merge of 928f2e6): display widgets and session event schema revision 1, additive (tool kind `display`, `tool.result.display`). `SchemaVersion::CURRENT.revision` is now 1. `ToolResult` gains `display`, so a struct literal of it needs `display: None`.
- **Proto:** `isonomic_proto::agents::display` re-exports the specs (`DisplaySpec`, `DISPLAY_SPECS`, `display_spec`, `display_tool_spec`, `validate`, `display_capable`), and `agents` re-exports `ToolKind`. No new wire types or methods; fixture lines added for a display call, its `shown` and `fallback` results, and `tools.result` on it answering `not_found`.
- **Test engine:** `tools.result` for a display call answers `not_found`; `FakeAgents::set_profile` runs the host under another hardware profile (`standard` by default).
- **Engine:** pin harness 982d9fa with this SDK_REF; answer `tools.result` for a display call `not_found`. **Window:** nothing to do. Apps render display calls (`docs/interfaces/agents.md`, Display tools).

## Unreleased: an app asks the window for the person's token (#64)

- **App crate:** `AppContext::user_action(session, approval)` asks the window for the user-action token `approvals.decide` needs, for an approval the person answered in the app's own view. The window supplies a `UserActionSource` (`AppContext::with_user_actions`) and owns the policy: it decides when the call is made, not when the future is polled. `ShellUserActions::new(shell_agents, acting)` is a ready-made source: `acting(app)` says whether the person is acting in that app's focused tab right now, and it mints with `approvals.user_action { app }`. Refusals are `UserActionError` with a stable `code()`: `no_user_input`, `unavailable`, `engine` (with the engine's `ErrorCode`), `disconnected`.
- **Test host:** `TestHost` answers `user_action` through the testkit only inside `host.user_input(|| ..)`, the stand-in for the app's input handler, and refuses with `no_user_input` elsewhere (so a token asked for in a later future fails in tests as in the window). `set_user_input(true)` holds it on; `user_actions_asked()` lists who asked.
- **No wire change:** `approvals.user_action` already exists and stays shell only.
- **Window:** install a source on each app's context, `cx.with_user_actions(Arc::new(ShellUserActions::new(client.agents(), acting)))`, where `acting(app)` is true only while that app's tab is on screen and focused and a click or key press is being handled, and at most once per input event. Without one, apps get `unavailable` and approvals answered in an app stay pending.
- **Engine:** nothing to do.

Earlier entries: from harness at d7d8ab6 back to tool server connections in `docs/CHANGELOG-archive-3.md`; from the recovery kit (`identity.kit_*`) back to the model picker in `docs/CHANGELOG-archive-2.md`; from the agents interface back to S0 (`system.retry`, conformance, sql, events, blobs, the app crate, models, tokens) in `docs/CHANGELOG-archive.md`.
