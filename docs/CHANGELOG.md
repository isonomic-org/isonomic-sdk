# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.










## Unreleased: a stream from before a reconnect no longer ends a newer one (client fix)

**Client only, no wire change.** Subscription ids are numbered per connection, so after a reconnect a new stream can get the id an old one had. Dropping the old `EventStream`, `LiveQuery`, `SessionStream` or `ModelStream`, or calling `ModelStream::cancel` on it, sent its unsubscribe or cancel on the new connection and ended the new stream, which on the window's shared connection could be another app's. Each subscription now remembers the connection it was opened on, and its unsubscribe or cancel is sent only there; once that connection is gone the call is dropped (`cancel` answers `Disconnected`). This also covers an unsubscribe queued while the client was reconnecting.

- **Engine, window, apps:** nothing to do beyond moving `SDK_REF`.

## Unreleased: session purge is the shell's alone (behaviour change for apps)

**Behaviour change, version 0:** an app can no longer purge its own sessions, and so can no longer reset its own budget.

**Wire (no shape changed):** `sessions.purge` is now refused to every app token with `capability_denied`, whether it names no app, the app itself or another one. Before, an app could purge its own sessions. A purge also clears the app's usage meter and the record of what it did, so an app that could purge itself could reset its own budget; only the window purges now, naming the app. There is no separate budget-reset call: the purge is the reset. Four new fixture lines in `agents.jsonl` (lines 123-126, ids 208 and 209) show the refusal. **Superseded:** the id 89 pair (lines 19-20, an app-token purge answered with `purged`) stays byte for byte, since fixture lines are frozen, but lines 123-126 supersede it: an engine now refuses that request.

- **Proto:** `Call::window_only()` includes `sessions.purge`, so `proto::auth::authorize` refuses it for `Caller::App`. The shell must still name the app (`bad_request` otherwise).
- **Client:** `Agents::purge(app)` is for the shell: `client.agents().purge(Some(app))`. On an app's client it now answers `capability_denied`.
- **Test engine:** refuses it through the same check. Its pinned host does not yet restart the usage meter on a purge; the reset is the engine's to do. Tests purge with `engine.client().agents().purge(Some(app))`.
- **Conformance:** `tokens.shell_only` now holds the `agents` capability too and sends `sessions.purge` with no app, its own name and another app's; `agents.purge_own` is renamed `agents.purge_shell_only` and expects the app's own purge refused and the shell's to work; every `agents.` check cleans up through the shell. New: `agents.purge_names_app` sends the shell's `sessions.purge {}` and expects `bad_request`.
- **Engine:** refuse `sessions.purge` to app tokens (`proto::auth` does it) and purge only for the shell, with the harness host that makes purge shell only (harness #72). Run `tokens.shell_only`, `agents.purge_shell_only` and `agents.purge_names_app`.
- **Window:** call `sessions.purge { app }` yourself when the person removes an app or clears its history. **Chat and other apps:** drop any call to `agents().purge`; ask the window instead.

## Unreleased: the harness is fetched over HTTPS

- **Build:** `harness-core`, `harness-host` and `harness-toolkit` now come from `https://github.com/isonomic-org/isonomic-harness.git`, at the same commit as before (d9511fb). No key is needed to build. No type or wire change.
- **Engine, window and apps:** when moving `SDK_REF` to this commit, spell the harness URL the same way in your own `Cargo.toml`. A different spelling makes cargo build two copies of `harness-core`, whose types do not match.
- **CI:** the shared workflow has no `harness` input any more, and its `sdk` input needs no secret.

## Unreleased: remote model providers with the person's own key (needs-master)

**Wire:** additive; the protocol stays at version 0. Three `models` methods, shell only: `models.providers {}` answers `providers [ModelProvider]`; `models.provider_add { name, key?, format, url, secret }` answers `provider ModelProvider`; `models.provider_remove { id }` answers `done {}`. `format` is `chat` or `messages`. New error codes `provider_not_found` and `provider_refused`. New fixture lines in `models.jsonl` (ids 210 to 217). See `docs/interfaces/models.md`, Remote providers.

- **Proto:** `isonomic_proto::providers` (`ModelProvider`, `AddProvider`, `RemoveProvider`, `ProviderFormat`, `ProviderState`). The key travels as a `ConnectionSecret`: redacted `Debug`, fixed-text decode errors. `Call::installs_models` covers the three calls, so `proto::auth` refuses them to every app token.
- **Client:** `client.models().providers()`, `add_provider(..)`, `remove_provider(id)`.
- **Test engine:** keeps providers in memory and calls nothing; one added is `ready` with the remote model `<id>/chat-remote`, and remote models are on from then.
- **Conformance:** `models.provider_unknown`.
- **Engine:** answer the three methods. Check the key by listing the provider's models, keep it in the key store only, list the models as `remote` under `<provider id>/<model id>`, and serve `models.stream` and sessions on them for callers whose manifest has `remote: true`.
- **The window:** Settings lists providers, adds one (a name, a format, a base URL and the pasted key) and removes one. Show `provider_refused` messages as given. Never keep or log the key.
- **Chat and other apps:** nothing to call. With `remote: true` in the `models` capability, `models.list` carries the remote models; name one in `sessions.create { model }` or `models.stream`.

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

## Unreleased: harness at d7d8ab6

- **Harness:** `harness-core` and `harness-host` move to d7d8ab6, harness main after its #56: the host leaves a tool out of a new session when `Tool::offered(app)` is false, and the connected-app tools forward to `Connections::offered(owner)`. No wire change. Engines and windows must pin this same rev.

## Unreleased: connections follow-ups, harness at ef14f17

- **Client:** `connections().remove(id)` drops the id from `changes()` once the engine answers `done`; before, a removed connection stayed there until the next reconnect.
- **Test engine:** a lagged status subscriber skips what it missed instead of ending the stream.
- **Docs:** credentials go only in a connection's `secret`, never in its `url`.
- **Harness:** `harness-core` and `harness-host` move to ef14f17, harness main after its #55: the connected-app tools (`connections`, `connection_read`, `connection_act`) are in harness-toolkit over `services::Connections`, and the chat preset (version 5) allows them in place of `app_read` and `app_act`. No harness-core or host API change. Engines and windows must pin this same rev.

## Unreleased: tool server connections, the model setup, harness at 077909e (needs-master)

**Wire (additive, still version 0):**
- New interface `connections`, shell only (`auth::Interface::Connections`):
  - `connections.list {}` answers `connections [Connection]`;
  - `connections.add { name, key?, server, secret? }` answers `connection Connection`;
  - `connections.sign_in { id }` answers `sign_in { url }`;
  - `connections.remove { id }` answers `done {}`;
  - `connections.tools { id }` answers `connection_tools [{ name, description }]`.
- `server` is `{ kind: remote, url }` or `{ kind: local, command, args }`. `state` is `needs_sign_in`, `connecting`, `ready` or `failed`.
- New event `connection` (the whole `Connection`), sent to the shell on its `system.subscribe` subscription whenever one changes state.
- New `models` methods, shell only: `models.catalogue {}` answers `catalogue [CatalogueEntry]` (a `ModelDetail` flattened, with `about?`, `publisher?`, `fits` and `fit_reason?`, a sentence on why it is or isn't recommended for this machine); `models.remove { id }` answers `done {}`.
- New error codes: `connection_not_found`, `sign_in_failed`, `not_installed`, `download_running`.
- Fixtures: `connections.jsonl` lines 1–24, `models.jsonl` lines 59–70. Specs: `docs/interfaces/connections.md`, `docs/interfaces/models.md`.

**Harness:** `harness-core` and `harness-host` move to 077909e (the chat preset allows the engine tools `app_read` and `app_act`; no API change). **Engines and windows must pin this same harness rev** as the SDK, or the preset the testkit checks differs from the one the engine runs.

**For the engine:** move `SDK_REF` and the harness rev here. Answer the seven methods; `proto::auth` already refuses them to app tokens. Mint stable connection ids. Keep secrets out of logs: `ConnectionSecret`'s `Debug` prints `[secret]`; log calls only through `Debug`, never as JSON, and never log `reveal()`. Publish `connection` on every shell status subscription when a state changes. Refuse `models.remove` while a download runs. Run the conformance suite; `connections.round_trip`, `connections.unknown_id`, `models.catalogue_local` and `models.remove_unknown` are new.

**For the window:**
- Settings, connections: `client.connections()` with `list`, `add`, `sign_in` (open the `url` it answers), `remove`, `tools`, and `changes()`, a watch of the newest state per id. Pick the logo by `key`. Show `error` and every `sign_in_failed` message as written.
- Settings, models: `client.models().catalogue()` lists the rows; `remove(id)` uninstalls (cancel a running download first).
- Treat `unknown_method` as an engine that needs updating.

**Breaking for Rust:** none. `Call`, `Reply`, `Event`, `ErrorCode` and `Interface` are `#[non_exhaustive]`; so are the new `Server` and `ConnectionState`.

**Testing:** `TestEngine::connections()` (`list`, `secret`, `set_state`, `set_tools`, `fail_sign_ins`), `SIGN_IN_PAGE`, and `TestEngine::models().describe(model, about, publisher)`.

Earlier entries: from the recovery kit back to the model picker in `docs/CHANGELOG-archive-2.md`; from the agents interface back to S0 (`system.retry`, conformance, sql, events, blobs, the app crate, models, tokens) in `docs/CHANGELOG-archive.md`.
