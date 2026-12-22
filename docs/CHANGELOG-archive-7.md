# Changelog, earlier entries (7)

Moved from `docs/CHANGELOG.md` to keep it under the size limit. Newest first. Older still: `docs/CHANGELOG-archive-6.md`.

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
