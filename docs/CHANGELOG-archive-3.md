# Changelog, earlier entries (3)

Moved from `docs/CHANGELOG.md` to keep it under the size limit. Newest first. Older still: `docs/CHANGELOG-archive-2.md`.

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
