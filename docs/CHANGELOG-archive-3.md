# Changelog, earlier entries (3)

Moved from `docs/CHANGELOG.md` to keep it under the size limit. Newest first. Older still: `docs/CHANGELOG-archive-2.md`.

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
