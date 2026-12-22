# Changelog, earlier entries (7)

Moved from `docs/CHANGELOG.md` to keep it under the size limit. Newest first. Older still: `docs/CHANGELOG-archive-6.md`.

## Unreleased: only the window's connection speaks for the shell

**Contract change, no shape change.** The engine listens in two places: the engine endpoint, for apps, and a new window endpoint, for the window alone (`locate::window_socket` and `WINDOW_SOCKET`, `run/window.sock` beside the engine socket; `locate::window_pipe` and `WINDOW_PIPE_PREFIX` on Windows). A call without a token is the shell's only on the window endpoint; on the engine endpoint it is refused with `capability_denied` (`docs/interfaces/apps.md`, "Who is the shell"; new fixture pair id 230 in `apps.jsonl`). In the testkit, `TestEngine::app_connector()` connects as to the engine endpoint, and `app_client(manifest)` now runs on it, so an app's code under test can no longer reach `apps.grant`, `system.*`, `sessions.purge`, `permissions.grant` or `approvals.user_action` by leaving its token off. On it, `live().system` stays `None` and `connections().changes()` stays empty, since that status is the shell's; an app linked into the window (`client().scoped(token)`) still sees the window's. `app_client_on(runtime, manifest)` is the same from a UI test (`app_client`, like `client`, needs a Tokio runtime). The client gains `Options::for_app(name)` and `with_shell_status(false)`: a client on the engine endpoint sends no `system.subscribe` without a token on connecting, so the engine refuses nothing it sends there. Conformance gains `run_endpoints(window, engine)` and `ENDPOINT_CHECKS`, which check the engine endpoint too (`docs/conformance.md`).

- **Engine:** listen on the window endpoint too, the user's only and made as the engine socket is (on Windows, first instance only, local clients only); take a call without a token as the shell's only there, and answer one on the engine endpoint with `capability_denied`. **Window:** connect with `unix_connector(locate::window_socket(root, uid))`, or `pipe_connector(locate::window_pipe(root))` on Windows, in the same release as the engine starts refusing tokenless calls on the engine endpoint, or before. **Engine tests:** run `isonomic_conformance::run_endpoints(window, engine)` in place of `run`. **Apps:** an app that opens its own connection starts its client with `Options::for_app`; a test that waited on `live().system` from `app_client` uses `engine.client().scoped(engine.grant(&manifest))`.

## Unreleased: components on `sessions.create`, the rules for choosing them, and a selection set

**Wire, additive (needs-master).** `sessions.create` gains the optional `components`: the app's catalog text for the model, at most 4,096 bytes; longer is `invalid_preset` with `components: too long`. The engine adds it to the session's system text as the section `components`, only where display tools are offered. `presets.put` refuses a preset with a `[[prompt]]` section of the id `components` with `invalid_preset` (`prompt[i].id: components is reserved`, `components::check_sections`). New fixture lines 232 to 234 in `agents-2.jsonl`. New module `isonomic_proto::agents::components`: the seven rules (`RULES`, by `Place`), when each show and ask component fits (`ENTRIES`, with countable bounds), `catalog(names)` to build the text, `check`, `offered`, the caps on what is always offered (5 show tools, 4 ask widgets, the engine's own ask cap: `within_caps`), and the per-turn limits (3 shows, 2 asks: `TurnLimits`, with `display.limit` and `ask.limit`). `components::selection` holds the selection set (`crates/proto/selection/cases.jsonl`, 34 cases, 14 words only) and its `Score`. The test engine checks and keeps the text (`FakeAgents::components`); the test engine refuses the reserved section id on `presets.put`; the conformance check `agents.components` refuses text over the limit and the reserved section id. `selection::Case::check` refuses a `count` with no bound to hold it to. `docs/interfaces/agents-components.md` has the whole contract.

- **Engine:** take `components` on `sessions.create`, refuse it over 4,096 bytes with `invalid_preset` before making a session, and pass it to the host's session creation once the harness takes it; until then, keep it and add it to the system text as the section `components` where `display_capable` holds. Refuse a preset with a `components` prompt section on `presets.put` (`components::check_sections`) before storing it. Hold every turn to `TurnLimits` once the harness loop has them. Run `agents.components`.
- **Window, Chat:** build the text with `components::catalog` for the show and ask components the session is offered (or write it within the limit), and pass it on `sessions.create`. Put `components::tools_rules()` in the tools section of the presets the app stores. Run the selection set against each supported model when the catalog or a spec changes.
- **Breaking for Rust:** `CreateSession` has the new field `components`. Code that builds one by hand adds `components: None`, or starts from `CreateSession::new(preset)`.

## Unreleased: settings kept by the engine (#122)

**Wire, additive.** New `settings` interface (`docs/interfaces/settings.md`): `settings.get`, `list`, `set`, `remove`, `subscribe` and `unsubscribe`, with the `setting_changed` event. Each scope holds keys with JSON values: the window's own (the shell naming no app) and each app's own, which needs no capability. Only the shell names another app's scope; `proto::auth` refuses the rest with `capability_denied`. Keys and values are checked by `proto::settings` (`check_key`, `check_value`). New fixture file `settings.jsonl` (ids 700 to 716). Client: `Client::settings()`, `Settings::of(app)`, `AppClient::settings()`, `SettingsStream`. Test engine: `TestEngine::settings()`. Conformance: `settings.round_trip` (including `too_large` for a value over `MAX_VALUE_BYTES`), `settings.scoped`, `settings.subscribe`.

- **Engine:** serve the interface, keeping every scope with the person's other data, and tell subscribers once a change is stored. **Window:** keep Settings, each app's settings, the window's size and the setup marker through `settings.*` instead of files in the Capsule directory, and draw from `settings.subscribe`. **Apps:** keep preferences through `AppClient::settings()`.

## Unreleased: the account, its computers and email sign-in

**Wire, additive.** New shell-only `account` interface (`docs/interfaces/account.md`): `account.get`, `devices`, `rename_device`, `remove_device`, `add_device_begin`, `add_device_finish`, `methods`, `email_begin`, `email_verify`, `email_create`, `email_join`, `email_change_begin`, `email_change_finish`, `email_remove`, `email_strict`, `sign_out`, `close_begin`, `close_finish` and `export`. Changes arrive as `account_change` events on the shell's status subscription. New error codes `code_wrong`, `code_expired`, `rate_limited`, `service_unreachable` and `account_refused`; an older client decodes them as `unrecognized`. `proto::account` gains `check` (run first on every call), `needs_network`, `check_email`, `check_code` and `check_device_name`; a typed code is a `OneTimeCode`, whose `Debug` is redacted. New fixture file `account.jsonl` (ids 730 to 759). Client: `Client::account()` (`AccountCalls`, with `changes()`); the identity calls moved to `crates/client/src/identity.rs`, unchanged. Test engine: `TestEngine::account()` (`FakeAccount`) with a scripted sign-in service. Conformance: `account.local`, `account.checked`; `tokens.shell_only` and `tokens.every_interface` cover the new calls from their fixtures.

- **Engine:** answer `account.get` from the local identity until the person signs in; serve the email calls through the sign-in service's client, only while "Only this device" is off; keep device names in the account's records; send `account_change`. **Window:** build Account and Devices on these calls; an engine without them answers `unknown_method`, so show sign-in as not available yet there.

## Unreleased: "Only this device" is announced

**Wire, additive.** New event `remote_state { on }` on the shell's status subscription each time the person turns the remote switch ("Only this device" on is `on: false`). The client keeps the latest in `Client::remote_state()`. The test engine sends it from `FakeModels::set_remote_enabled` and when `models.add_provider` turns the switch on, and its account follows the same switch. One fixture line in `account.jsonl`.

- **Engine:** send `remote_state` each time the switch turns, including when connecting a provider turns it on. **Window:** draw "Only this device" from `Client::remote_state()` once announced; pause the account's checks while only this device is used.

## Unreleased: `context_exceeded` for input over a model's context

**Additive.** Input over what a model takes had no code of its own and came back as `model_unavailable`, which reads as transient. New error code `context_exceeded`: the input (or the reply so far) is over the model's context or input limit; not retryable as is. A `models.stream` whose messages are over the context and a `models.embed` input over its limit answer it; a reply that runs past the context ends with a last chunk `stop: error` whose `error` has it. `too_large` keeps its meaning for a reply or chunk that does not fit one frame. A client from before this decodes the code as `unrecognized`. Three new fixture lines in `models.jsonl` (ids 240 and 241, and the chunk on subscription 40). The test engine gains `FakeModels::limit_input(model, Some(max_chars))`. In the client, the refusal is `ClientError::Engine` with code `ContextExceeded`; mid-stream, `ModelStream::next` returns `Ok(chunk)` with `chunk.error` set, and `ModelStream::text` turns that into `ClientError::Engine`.

- **Engine:** answer input over a model's context with `context_exceeded`, not `model_unavailable`: before the stream when it can tell, as the error chunk otherwise. **Window, apps:** treat `context_exceeded` as final for that input: shorten it (drop old turns, split the text) or offer a model with a larger context; do not retry as for `model_unavailable`.

## Unreleased: user-action tokens no longer appear in `Debug` output

**No wire change**: a user-action token is still a plain string, and every fixture line reads and writes as before. In Rust every user-action token is now one type, `agents::UserActionToken`, whose `Debug` prints `UserActionToken(..)`, so a logged reply, request or frame never shows one. Its `==` compares two tokens of one length without stopping at the first differing byte.

**Breaking for Rust:** build a token with `UserActionToken::new`, read it with `.as_str()` (or `.into_string()`).

- `Reply::UserAction { token }` holds a `UserActionToken`.
- `DecideApproval.user_action` and `RequestPermission.user_action` are `Option<UserActionToken>`.
- Client: `Agents::user_action` returns a `UserActionToken`; `Agents::decide` and `Permissions::request` take `Option<&UserActionToken>`.
- App crate: `AppContext::user_action` (`UserActionFuture`) yields a `UserActionToken`.
- Testkit: `FakeAgents::user_action` and `FakePermissions::user_action` return a `UserActionToken`.

What to do:

- **Engine (isonomic-capsule):** build `Reply::UserAction` with `UserActionToken::new(..)`; read incoming tokens with `.as_str()`.
- **Window (isonomic-desktop) and apps:** pass the token from `user_action` straight to `decide` / `request` as `Some(&token)`; drop any `.as_str()` or `String` conversion in between.
