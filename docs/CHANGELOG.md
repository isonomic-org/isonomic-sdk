# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.

## Unreleased: settings pages as plain data

**App crate, and a new page format in `isonomic-proto`; no wire change.** `proto::settings_page`: `PageData` (`format: 1`), `GroupData`, `RowData` (by `kind`; an unknown kind, or a row that does not read, reads as `Unknown`; an unknown field is read past), `SettingData`, `ChoiceData`, `AskData`, `FORMAT`, with `from_json` (refuses format 0 or one above `FORMAT` with `PageError::Format`) and `to_json`; the format is kept still by `tests/data/settings-page-v1.json`. `Page::data()` and `Registration::page_data()` make it from an app's constants. `settings::named(scope, key, cx)` gives a `Named` (`get_json`, `set_json`, `reset`, `failed`, `observe`) over the same slots. `Row` and its kinds are non-exhaustive, with constructors `Row::switch`, `choice`, `time`, `amount`, `text`, `model`, `list`, `with`, `link`, `act`, and `.note(..)`; an act carries its question, `.ask(title, body, button)` (`Ask`). A setting on a page may not use `.check(..)` (`PageProblem::HiddenCheck`; `Setting::checked`, `AnySetting::was` and `checked`). Fix: a reset also removes the setting's old (`was`) keys, so an old value no longer comes back at the next start.

- **Window:** draw pages from `Registration::page_data()` and reach values with `settings::named`; ask an act's question, then call `run_act`; leave out `Unknown` rows. **Apps:** build rows with the constructors; move any `.check` on a page setting to a range, choices or a text limit. **Engine:** nothing.
- **Breaking for Rust:** `Row` and each of its kinds are non-exhaustive, so build rows with the constructors; `Row::Act` gains `ask`; `AnySetting` gains `was` and `checked`; `PageData::from_json` returns `PageError`. New page problems: `HiddenCheck`, `BadRange`, `SharedOldKey`, `BadActId`.

## Unreleased: apps hand over their settings page

**App crate only; no wire change.** New module `isonomic_app::settings` (step S1 of the settings design, with the page): `Setting<T>`, one constant per setting (key, scope, default, title, help, search words, old keys, check, range); `choices!`; the value types (`bool`, `f64`, `String`, `Option<String>`, `Time`); one live slot per setting (`get` while drawing redraws only the views that read it, `set` shows at once, one write per key in flight, a refusal puts the old value back with `failed`); the `Keeper` trait with `LocalKeeper` over `SettingsStore` and `ScriptedKeeper` for tests; `init`, `add`, `changed`, `started`. The page as plain data: `Page`, `Group`, `Row` (switch, choice, time, amount, text, model, list, with, link, act), `Shared`, `ModelKind`, `ChoiceStyle`, `Choice`; `settings::check` and `PageProblem`. `App` gains `settings()`, `all_settings()`, `options`, `run_act` and `row_note(id, cx)`, each with a default, so no app breaks. `Registration::settings`, `all_settings`, `add_settings`; `LoadedApp::options`, `run_act`, `row_note`. `WindowRequest::open_own_settings()` (`OpenSettings { page: "app" }`, `OWN_PAGE`) is the asking app's page; `allowed()` refuses a page key with `/` or `.`. `Setting`, `Page` and `Group` are non-exhaustive: make them with `new` and the builders. Calling `init` again swaps the keeper and keeps the slots. `testing::check_page::<A>()`; `TestHost::open` starts the slots over its store. `docs/guide/app-settings.md`. The engine keeper and the old `SettingsStore`'s removal are later steps.

- **Window:** draw the Apps section and each app's page from `Registration::settings`, start the slots with `LocalKeeper` over its store and `add_settings` per app, route lists, acts and notes to the built app, and open the asking app's page for `OpenSettings { page: "app" }`. **Chat, Agent:** define constants with `.scope(<manifest id>)`, return `settings()` and `all_settings()`, call `check_page` in tests.

## Unreleased: signing out of the only computer needs no recovery kit

**Rule change, no new shape (needs-master).** `account.sign_out` is no longer refused on the only computer of an account whose recovery kit was never saved: the kit is not shown any more, and an email account signs in again with its email (a wallet account with its wallet, as before). The test engine follows; `docs/interfaces/account.md` is corrected, and fixture id 756 stays frozen as a shape only.

- **Engine:** drop the "save your recovery kit first" refusal on `sign_out`. **Window:** no kit step before signing out.
## Unreleased: open links and Settings pages, save and open files through the window

**App crate only; no wire change.** `WindowRequest` gains `OpenLink { url }`, `OpenSettings { page }`, `SaveFile(SaveFile)` and `OpenFiles(OpenFiles)`; `App::files_opened(tag, files, cx)` (default does nothing) takes what the person picked, as `Vec<OpenedFile>`, routed by `LoadedApp::files_opened`; `MAX_OPENED_FILE` (256 MiB). `OpenLink` takes only `isonomic://` links. `docs/guide/window-requests.md`.

- **Window:** route `OpenLink` as a search hit's link; open the Settings page named; show the save and open dialogs and write or read the bytes, then call `LoadedApp::files_opened` (an empty list on cancel). Answer `false` for a kind it does not handle yet. **Design:** Export with `SaveFile`, Import with `OpenFiles`. **Voice:** `OpenSettings { page: "voice" }`.

## Unreleased: apps answer and skip plain questions with the person's token

**App crate only; no wire change.** `AppContext::question_user_action(session, question)` asks the window for the person's token to answer or skip an open question (`ask_user`), for `AnswerQuestion::user_action`; the engine refuses `questions.answer` without one, skips included. `UserActionSource::question_action` has a default that answers `Unavailable`; `ShellUserActions` mints with the shell's `questions.user_action`, and the test host mints under its usual input policy.

- **Window:** nothing to change if it uses `ShellUserActions`; a custom source implements `question_action`. **Chat:** ask from the answer and skip handlers, and send the token on `answer`.

## Unreleased: signing in on the sign-in page, by email or with a wallet; the passkey read (#169, needs-master)

**Wire, additive.** Four shell-only calls (`docs/interfaces/account.md`): `account.sign_in_begin { method }` (`email` or `wallet`) answers `sign_in_page { session, url, code, expires_at }`, the page the window opens in the person's browser and the code it shows beside it; `account.sign_in_finish { session }` waits until the person finishes there and answers `signed_in { account, method, wallet, email? }`; `account.sign_in_cancel { session }` answers `done` and ends a waiting finish; `account.passkey` answers `passkey { set_up, added? }`, read only: a passkey never makes an account. The account's address and the wallet's address are separate fields (the same today). New error code `sign_in_declined`; an older client decodes it as `unrecognized`. `proto::account` gains the `sign_in` module (`SignInMethod`, `SignInBegin`, `SignInPage`, `SignInSession`, `SignedIn`, `GetPasskey`, `Passkey`), `check_session`, and `sign_in_begin` and `sign_in_finish` in `needs_network`. Fixture lines 840 to 849 in `account.jsonl`. Client: `AccountCalls::sign_in_begin`, `sign_in_finish` (no call timeout: `waits_long`), `sign_in_cancel` and `passkey`. Test engine: a scripted sign-in page (`PAGE_EMAIL`, `EMAIL_WALLET`, `WALLET_ADDRESS`, `PAGE_CODE`, `SIGN_IN_PAGE_URL`; `FakeAccount::hold_pages`, `open_pages`, `finish_page`, `decline_page`, `expire_page`, `set_page_email`, `set_page_wallet`, `existing_wallet`, `set_passkey`). Conformance: `account.checked` also refuses an empty session.

- **Engine:** answer the four calls through the sign-in service, `sign_in_finish` once the page ends or by `expires_at`; treat a connection that drops while its finish waits as a cancel (nothing signs in); check the remote switch and the service again when the page ends (`remote_disabled`, `service_unreachable`); answer one finish per page, and `code_expired` after that; apply the join rule to an account that already has computers; send `account_change` (`signed_in`); keep the passkey state from the service for the offline read. Until then, `unknown_method`. **Window:** one sign-in step that opens the page and shows its code, then the optional passkey step and its Settings row, reading `account.passkey`.

## Unreleased: typed confirmation, batch approvals and streamed calls (needs-master)

**Wire, additive.** `sessions.create { batch? }`: `true` says the app draws one approval over several calls (a confirmation card), so the engine may ask for consecutive calls to the same tool once; absent or `false` is not written. The harness types at `beefcda` already carry `approval.request`'s `confirm` (`click`, `typed`) and `calls` (the batch), and `live_delta`'s `call` and `tool` with the `tool_input` and new `tool_output` kinds; this documents them (`docs/interfaces/agents-calls.md`) and freezes them in the new fixture file `agents-3.jsonl` (line 360 and four events). The person's token on ask answers and component actions stays `calls.user_action` (#182). Test engine: `batch` reaches the host's session, so batches and typed confirmation come from the host's own policy.

- **Engine:** pass `batch` into the session's components; emit `ModelEvent::ToolInput` where it streams a model. **Window and Chat:** set `batch` where the app draws the confirmation card, draw `confirm: typed` as the typed confirm dialog, and draw a call's input and output from its deltas.
- **Breaking for Rust:** `CreateSession` has a new field `batch`; a literal built without `..CreateSession::new(..)` needs `batch: false`.

## Unreleased: the person's token on ask answers and component actions (O33), harness at beefcda

**Wire, additive.** New shell-only `calls.user_action { session, call, target: result|action, app? }` answering `user_action { token }`. `tools.result` and `sessions.send` take an optional `user_action`: an answer with values to an open ask call needs a `result` token, and a message holding a component action needs an `action` token; without one the engine answers `missing_user_action` and nothing is taken. Skips, errors and other tools' results need none. Fixture ids 808 to 814 in `agents-2.jsonl`. `docs/interfaces/user-actions.md`.

**Harness pin** moves from `25a19d8` to `beefcda`: the schema now carries typed confirmation and batch approvals, streamed calls, the widget tier (`show_cards`, `show_recommendation`, `ask_review`, found with `find_widget`), and an eighth files kit tool. `components::MAX_ASK_TOOLS` follows the engine's cap, now 5, and `ENTRIES` has the three new components. The engine's host now requires a token on every `questions.answer`; the testkit does too.

**Engine (capsule):** serve `calls.user_action` (shell only, never over the device link) by minting the host's `Target::Result` or `Target::Action` token, and pass `user_action` from `tools.result` and `sessions.send` to the host's `client_tool_result` and `Input`. **Window (desktop):** mint with `calls.user_action` from the person's input on an ask card or a shown component (`ShellUserActions` does it for an app through `AppContext::call_user_action`). **Chat:** send the token on `tools.result` and `send_action`, drop `conversation_sdk::cross`, and say yes to `takes_actions`.

**Breaking for Rust:** `ClientToolResult` and `SendInput` have a new field `user_action`. `UserActionSource` has a new method `call_action` with a default that answers `Unavailable`.

## Unreleased: scripted settings engines in the test kit

**Test engine only; no wire change.** `TestEngine::fail_next(method, error)`: the next call of that method answers the error and does nothing (queued, one per call). `FakeConnections::hold_sign_ins(bool)` (a sign-in that opens its page and never ends) and `insert(request, state, error)` (a connection as if added earlier). `FakeModels::set_free_disk(Option<u64>)` and `DISK_HEADROOM`: a download that does not fit answers `too_large` with the engine's wording. Docs: the Testing sections of `connections.md` and `models.md`. Nothing for the engine or the window to do on moving `SDK_REF`; the window's settings tests may use them.

## Unreleased: the assistant's places, read only (`agent`)

**Wire, additive.** New `agent` interface (`docs/interfaces/agent.md`) for the personal assistant: `agent.channels`, `agent.threads` and `agent.messages`, with the replies `agent_channels`, `agent_threads` and `agent_messages`. The engine makes the person's one main channel on the first `agent.*` call. Messages read a page at a time from the newest, oldest first in each page, with `earlier` to go on; a page stops before it would pass one frame. Each message carries its `trust` (`principal`, `peer`, `relay`), set by the engine. New manifest capability `agent` (`manifest::AgentAccess`, empty for now); `auth::Interface::Agent` refuses an app without it. New fixture file `agent.jsonl` (ids 800 to 806) and one `apps.grant` line (807). Client: `Client::agent()`, `AppClient::agent()` (`Agent`). Test engine: `TestEngine::agent()` (`FakeAgent`, `MAIN_CHANNEL`). Conformance: `agent.main_channel`, `agent.messages`; `tokens.every_interface` covers the new calls.

No `agent.*` call is allowed over the device link.

**Breaking for Rust:** `Capabilities` has a new field `agent`; a `Capabilities { .. }` built without `..Default::default()` needs `agent: None`.

- **Engine:** host the agent service (its store, linked into the engine) and answer `agent.*` from it, making the main channel on first use; until then, `unknown_method` is the answer. **Window:** the Agent app reads its channel rail and main chat through `agent.*`. **Apps:** only the Agent app asks for the `agent` capability.

## Unreleased: the licence check looks only at the platforms Isonomic builds for

**CI only; no wire or Rust change.** The dependency licence check in `rust-ci-shared.yml` now resolves the dependency graph for Linux, macOS and Windows on x86_64 and aarch64. A crate that comes in only for another target, such as the browser WebSocket crates under the device link's QUIC transport, is never compiled into anything Isonomic ships and no longer fails the check. The allow-list itself is unchanged. Callers pick this up when they move their pinned commit; nothing for the engine or the window.

## Unreleased: the device link, first slice: two computers on one network find each other and connect

**Wire, additive (needs-master); new crate.** `docs/interfaces/link.md` has it all. Another of the person's computers on the same local network is found by its transport key and connects to this engine over QUIC, dialled by key, with no server, relay or router port mapping. Role `control` only; approvals stay at the host; no pairing yet (both devices must already share the person's key log).

- **`proto::link`:** the handshake frames `net.hello`, `net.log`, `net.ready`, `net.refuse` and the stream opener `net.open` (services `wire`, `roster`), with `RefuseCode`, `PeerKind`, `LogTip`, `ALPN` (`com.isonomic.link/0`) and `LINK_VERSIONS`. Fixture lines in `link.jsonl`; the fixture test decodes `net.*` lines as `LinkFrame`.
- **`proto::remote` and `proto::auth`:** `Caller::Remote { device, roles }`, `Role` (`control`), the allow-list `remote::rule` (every call placed, no catch-all) and `remote::authorize`; `authorize` sends a remote caller there, and `authorize_model` refuses it a remote model. New error codes `device_not_allowed` and `model_not_local`; `remote::token_refused` for a request on the link that carries an app token.
- **`isonomic-device-link` (new crate):** `Node` (connect, accept, the handshake, `disconnect` for a removed device, limits, `nearby` and `connected` watches), `Link` (`open`, `next`, `wire_connector` for the client), the `Transport`/`Connection` seam, the `Membership` and `Access` traits the engine implements, `quic::QuicTransport` (feature `quic`, on by default) and `fake::{FakeNetwork, FakeRoster}` for tests. Nothing else in this repository depends on it.
- **Test engine:** `TestEngine::serve_remote(stream, RemotePeer)` serves a `wire` stream as a remote caller; `TestEngine::remote_connector(RemotePeer)` reaches it as a device without a link. Each connection acts as the app its own `RemotePeer` names, so two connections from one device may drive different apps. **Conformance:** `run_remote(connector, roles)`, the `remote` group.
- **Engine:** see "What the engine and the identity library owe" in `docs/status.md`: hold the transport key, implement `Membership` on the identity library and `Access` on the registry, own the transport (open only while connections are on), serve each `wire` stream through the broker as `Caller::Remote`, refuse tokens there, close a removed device's connections with `Node::disconnect`, and pass `run_remote`.
- **Window:** nothing yet; the Connections settings are wired with the `devices` interface, which comes with pairing.
- **Breaking for Rust, once:** `auth::Caller` gains `Remote`: an exhaustive match on it needs an arm. Treat it as neither the shell nor an app.

Earlier entries: `docs/CHANGELOG-archive-9.md`.
