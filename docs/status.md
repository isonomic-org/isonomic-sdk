# SDK: status

Newest first. History before 14 Nov 2026 is in `isonomic-desktop/docs/architecture/sdk/status.md`; this repo's own session owns the SDK from here.









## 2026-12-14 · Settings, the account and email sign-in, and "Only this device" announced

- New `settings` interface (#122): the window's own scope and each app's, kept by the engine, with a live view (`setting_changed`). An app's own scope needs no capability; only the shell reaches another app's.
- New shell-only `account` interface: the account (local until the person signs in), its computers (list, rename, remove, pairing by code), email sign-in by one-time code (a new account from this identity, or joining an existing one; strict mode), changing and removing the email, signing out, closing and export. Changes arrive as `account_change` on the status subscription. The test engine scripts the sign-in service.
- New `remote_state` event on the status subscription when "Only this device" turns; the account's network calls answer `remote_disabled` while it is on. The switch's own calls (`models.remote`, `models.remote_state`) are in #160; once both are in, the switch's setter also sends this event.
- Memory (#13) is #163.
- **Open:** connecting and linking a wallet (#169); `account.sign`, `account.sponsorship`, self-custody, and joining an account from a computer that holds data under its own identity (#170). Issues for the other Settings pages' calls: backups (#171), storage (#172), models (#173), compute (#174), connectors (#175), keyboard shortcuts (#176), installed apps (#177). The engine (sign-in service client, account module) and the window (Account, Devices, Settings on `settings.*`) are still to do.

## 2026-12-13 · Components on `sessions.create`, the rules for choosing them, a selection set (needs-master)

- **Built:** `sessions.create { components? }` (at most 4,096 bytes, else `invalid_preset`), `isonomic_proto::agents::components` (rules, entries with countable bounds, the catalog builder, the caps of 5 show and 4 ask tools always offered, the reserved section id `components` refused on `presets.put`, the per-turn limits of 3 shows and 2 asks), the selection set with its checks and score, `FakeAgents::components`, the conformance check `agents.components`, fixture lines 232 to 234.
- **Decided:** every app with a token is first-party, so no manifest capability gates the text; refusing a View or third-party caller's text with `capability_denied` is a rule for later, checked when the engine admits such a caller (no such caller kind exists yet). The test engine keeps the text beside the host, offered only where `display_capable` holds, and a fork inherits it. An ask past the per-turn limit ends with `ask.limit`.
- **Open, for the harness:** the pinned host has no `CreateOptions.components`, does not reserve the `components` section id itself (the test engine checks it before the host), and holds no per-turn limits. When it adds them, move the pin, pass the text through, and replace the test engine's own bookkeeping.
- **Next, each needing the harness first:** `confirm` and batch approval on `approval.request` (event schema, needs-master); `call` and `tool` on live deltas and the `tool_output` kind; `tier` and `actions` on the spec tables for the widget tier; the general user-action token on `tools.result` for asks, `questions.answer` and `sessions.send`.
- Labelled needs-master: it adds to the wire.

## 2026-12-09 · Skills on the wire (#60)

- A new `skills` interface: an app reads the skills enabled for it and may propose one; the window lists every kept skill and alone approves, switches, pins and removes. A proposed skill is off until the person approves it. A `skill` event tells the window of each change, a skill an agent saved included. The manifest's `agents.skills` gates it all, sessions too. Contract: `docs/interfaces/skills.md`.
- Decisions: `skills.put` takes `name`, `description` and `text`, the fields and checks of the agent's own save, so both end in the same proposal; removal is the window's alone, since a kept personal skill is the person's; file contents and folder import are not on the wire yet.
- The test engine's store is the harness's in-memory skill store, shared with its agent host, and passes the harness's store contract.
- `skills.user_action` (shell only) mints the person's token for one put or one approval of one skill, only for what the decider can act on; a token is void once its skill is acted on. Saving needs `agents.skills.save`: without it `skill_save` is offered to no session of the app.
- The test engine tells its agent host, at every grant and after a fresh host, whether the app may save (`MemoryScopes::allow_skill_save`), so a session of an app without `save` is not offered `skill_save` at all.
- The token is the shared `agents::UserActionToken` (a string on the wire, never shown in `Debug`): `Skills::user_action` returns one, `Skills::put` and `Skills::approve` take `Option<&UserActionToken>`.
## 2026-12-09 · Changes in linked folders, and their undo

- New `files` interface: `files.changes` lists what sessions changed in linked folders, `files.undo` (the window's alone) takes one change back, and a `file_change` event keeps the window's list live. The test engine reads the list from the session logs and undoes through the files kit's in-memory store, so an undo out of order behaves as the kit's does; it also refuses an undo over a place changed since (`undo_conflict`) unless the window overwrites, which the store serves too, moving what is there to the Trash. Open: a field naming the change an undo waits for, and an undo started by an app (`docs/interfaces/files.md`).

## 2026-12-09 · A query on a listed schema runs read-only

- `proto::auth` gains `SchemaAccess`, `schema_access` and `authorize_read`: a `sql.query` or `sql.subscribe` on a schema the app lists but does not own must be one plain read (`proto::sql::is_plain_read`), else `capability_denied`. The test engine and the `sql.schemas` conformance check refuse such a query; two fixture lines (id 78).
- The contract states the engine's side: every app call under the app's own role as one prepared statement, session state reset between calls, and every read-only call (each live-query re-run too) in its own `BEGIN READ ONLY` transaction.

## 2026-12-09 · Harness at 25a19d8

- The harness pin moves from ffbc903 to 25a19d8: `FileSystem::undo_with(.., overwrite)` lets an undo the person confirmed put its places back over an outside change, moving what is there now to the Trash, all or nothing. No SDK code changed.

## 2026-12-09 · Harness at ffbc903

- The harness pin moves from 2a3109c to ffbc903: each file change is told its own call's answer on whether it can be undone, and an undo whose places were changed another way since is refused with `files.undo_conflict`. No SDK code changed; the test engine will map that code when the files interface is on the wire.

## 2026-12-09 · Harness at 2a3109c

- The harness pin moves from 9de6d7e to 2a3109c: file changes that cannot be undone at a place ask instead of being refused, and the in-memory host can withhold `skill_save` per app. No SDK code changed; the test engine sets that per-app switch with skills on the wire.

## 2026-12-09 · Harness at 9de6d7e

- The harness pin moves from 78b8f36 to 9de6d7e. No SDK code changed. The test engine does not answer `ScopeResolver::may_save_skills` yet: the harness's in-memory host builds its own scope resolver (always true). It could build its own host with a wrapping resolver; the simpler way, a setter on the in-memory scopes, is expected from the harness, and per-app skill saving is wired then, with skills on the wire.

## 2026-12-09 · A message over the frame limit no longer stops the connection

- The test engine's writer no longer ends on one message over `MAX_FRAME_BYTES`: a reply is answered `too_large`, a model stream ends with an error chunk, a session event is left out (for now) so the reader sees a gap and the client's stream goes on past it, and `sessions.list` pages by bytes as well as by count (#78, in part). `docs/versioning.md` states what every engine must do. Open: reading a durable event larger than one frame needs a wire addition. Two ways to add it are compared in `docs/large-events.md` (recommended: an `omitted` marker block and a chunked `sessions.read_block`); it waits for a wire decision.

## 2026-12-09 · Harness at 78b8f36

- The harness pin moves from 5418771 to 78b8f36: only a caller that may decide answers a question, a session answer covers the same tool only, and a cancelled model stream always ends. No SDK code changed; docs follow.

## 2026-12-09 · Harness at 5418771

- The harness pin moves from 91b1c17 to 5418771: a session's row is written before its events reach a subscriber, and title replies are cleaned before they become titles. No SDK code changed; the test engine follows.

## 2026-12-09 · Harness at 91b1c17; the shell's purge restarts an app's meter

- The harness pin moves from d9511fb to 91b1c17. Its host refuses an app's own purge, and the shell's purge clears the app's usage meter and record with its sessions. Revoking a grant clears the session approvals that rested on it; a saved skill's name is unique across apps; a command holding hidden or display-changing characters is refused. The host's new `InvalidInput` error (an empty message, a bad title) is `bad_request` on the wire.
- `FakeAgents::set_app_token_limit` sets a per-app token limit in the test engine; `agents_budget.rs` shows the meter stopping an app's turns, the app's own purge giving nothing back and the shell's purge restarting it. This closes the open item of 2026-12-06.

## 2026-12-09 · Isonomic UI at 07898bc

`UI_REF` moves to 07898bc: press states for every pressable (`PressableExt`, `PressTintExt`), underlines and strikes over text ranges, an invalid state on number input, select and date picker, and new `extra` components (`docs/CHANGELOG.md`). No SDK code changed; clippy and every test pass on it.

## 2026-12-07 · Public repository: what an outside reader can build

- This repository and `isonomic-harness` are both public. `harness-core`, `harness-host` and `harness-toolkit` are fetched from `https://github.com/isonomic-org/isonomic-harness.git` at the pinned commit, so anyone can build and test `proto`, `client`, `testkit` and `conformance` with no key. `crates/app` and `examples/` also need the `isonomic-ui` sibling checkout (`../isonomic-ui` at the commit in `UI_REF`), which CI still fetches with a key. The harness commit is unchanged (d9511fb).
- CI no longer sets up a key for the harness, and the shared workflow's `harness` input is gone. Its `sdk` input checks this repository out without a key.
- **Open, for every repository that builds with the SDK:** use the same HTTPS URL for the harness when moving `SDK_REF` past this change, and take the same edit to its copy of `rust-ci.yml` (drop `harness: true` from its `ci.yml`).

## 2026-12-06 · Session purge is the shell's alone

- `sessions.purge` joins the shell-only call set (`Call::window_only`), so `proto::auth` refuses it to every app token, whichever app it names. A purge clears the app's usage meter and its record with the sessions, so this is also what stops an app resetting its own budget; the wire has no separate reset call.
- No wire shape changed and the protocol stays at version 0: four fixture lines were added, none edited. The test engine, the client's docs, `tokens.shell_only` and `agents.purge_shell_only` follow, and the conformance checks clean up through the shell.
- `agents.purge_names_app` checks that the shell's `sessions.purge {}` is `bad_request`.
- The pinned harness stays at d9511fb, whose host still lets an app purge itself; the refusal here comes from `proto::auth`, before the host. **Open:** move the pin once the harness change that makes its host's purge shell only (harness #72) is merged. The pinned host's purge also keeps the app's usage meter and record, so the test engine does not show the reset yet; add a testkit test that the meter restarts after the shell's purge when the pin moves.
- **Open, for the window and Chat:** the window purges for an app; an app that offered "clear history" through its own purge needs the window to do it.

## 2026-12-04 · The client builds on Windows

- `isonomic-client` used a Unix socket only, so it did not build for Windows. It now has `pipe_connector` (named pipe) behind `cfg(windows)`; `unix_connector` stays as it was on macOS and Linux. `locate::engine_pipe(root)` gives the engine and the window the same pipe name.
- Review fixes: the connector refuses a pipe served by another user (pipe names are machine-wide, so one could be squatted to collect tokens), and the pipe name no longer depends on `/` versus `\` or a trailing separator. The connector has two Windows-only tests (a same-user pipe carries bytes; a missing pipe fails), not yet run on Windows.
- `cargo check --target x86_64-pc-windows-gnu` passes for proto, client, testkit and conformance, and their test binaries link. They were not run on Windows: this session had no Windows runner. The app crate and examples do not build for Windows yet, because Isonomic UI's GPUI build script fails there.
- **Open, for the engine:** a named-pipe listener on Windows (the changelog entry says how). None exists in this repo, which holds no engine code.
- **Open:** `locate::default_root` has no Windows branch yet (it gives the Linux path), so on Windows the engine and the window should pass the root explicitly or set `ISONOMIC_CAPSULE_DIR` until one is agreed.

## 2026-11-29 · Remote model providers with the person's own key (needs-master)

- **Built:** `models.providers`, `models.provider_add` and `models.provider_remove`, shell only, with the codes `provider_not_found` and `provider_refused`; the client's three calls; the test engine's in-memory providers; the conformance check `models.provider_unknown`.
- **Decided:** the calls sit in the `models` interface beside the model setup, so the engine's models seam serves them and no new interface is needed. Connecting a provider is the person's opt-in to remote models; no separate switch is added, and `remote_disabled` stays reserved. The window supplies each provider's base URL and format, so no provider is named here.
- **Not built:** a `provider` event (the window reads `models.providers` again after a change), a call to list a provider's models again on demand, embeddings from remote models, and per-request reasoning settings for them.
- Labelled needs-master: it adds to the wire.

## 2026-11-29 · Ask widgets re-exported; harness at d9511fb (needs-master)

- Harness moves to d9511fb (harness #67, ask widgets, and #68, the skills loader; schema revision 1). The skills loader needed no SDK change and no skills surface is added here: the test engine's host has no skill store, so it offers none. `isonomic_proto::agents::ask` is the one place apps read the ask specs, register them from and check answers with. No wire shape was added: an ask is a client tool, and its answer rides on `tools.result`. Five fixture exchanges and tests in proto and the test engine cover it.
- The harness has no Rust types for answers (they are JSON under each spec's answer schema), so none is re-exported and none was made here.
- Labelled needs-master: it moves the pinned harness.

## 2026-11-29 · Isonomic UI at cf92803 (#70)

`UI_REF` moves to cf92803, asked for by Chat for its scoped approvals: the permission prompt gains a this-chat choice, a full preview with a diff slot and a deliberate allow key, the approval card reads its shortcut hints for the running platform, and `FormCard` and `RadialDotCycle` are new. Not purely additive on the permission prompt: `PermissionScope::Chat` is a new variant and one of the default choices, and a risky or destructive prompt is allowed only by the modified Enter (`docs/CHANGELOG.md`). Nothing in the SDK builds a permission prompt, so no SDK code changed, and every test passes on it. It rides on #59.

## 2026-11-28 · Permissions, remembered approvals and kits on the wire; harness at 67c2c14 (#59, needs-master)

Issue 2 of the tool kits build ("Tool kits: architecture v0.3"). Differences from the design are in `docs/kits-deviations.md`.

- **Built:** the `permissions` interface (grant, list, revoke, request), `remember` on `approvals.decide`, `kits` in the manifest's agents capability checked by `proto::auth`, the code `not_linkable`, `isonomic_proto::agents::kits` with the files kit specs, the client's `permissions()`, the test engine's in-memory grants with a scratch root, and three conformance checks with the token-stripping canary.
- **After review:** a manifest approved again with fewer kits drops what the app held for them (test engine, and the rule in the interface doc for the engine); `remember: session` is shown reaching the host, covering the next call in that session only; the grant's end time is `expires_at`; `agents.kits` is validated; a remembered approval without `effect` or `scope` still decodes.
- **Harness** moves to 67c2c14 (harness #61 and #62, the files kit). Schema revision stays 1. The test engine's host carries the files kit over an in-memory store: its tests show an app is offered the files tools only when its manifest names the kit and a folder is linked.
- **Waiting on a decision:** the conformance checks `permissions.revoked`, `kits.remember` and `kits.offered`. Each needs a turn in a session, and no conformance check sends input today.
- **Open, for the owner:** the design does not say how the window learns that an app called `permissions.request`, nor how the window mints the user-action token for it (`approvals.user_action` is bound to a session and an approval). Neither was invented here. The test engine records requests for tests to read and mints the token from its scripting handle.
- Labelled needs-master: it adds to the wire and moves the pinned harness.

## 2026-11-28 · Display widgets re-exported; harness at 982d9fa (#55)

- Harness moves to 982d9fa (harness #58, display widgets, schema revision 1). `isonomic_proto::agents::display` is the one place apps read the specs. The test engine answers `tools.result` on a display call `not_found`, and `FakeAgents::set_profile` tests the profile gate.
- Labelled needs-master: it moves the pinned session event schema.

## 2026-11-28 · An app asks the window for the person's token (#64)

- `AppContext::user_action(session, approval)` over a window-supplied `UserActionSource`; `ShellUserActions` for the window; the test host answers it and can refuse. Stable refusal codes `no_user_input`, `unavailable`, `engine` (with the engine's `ErrorCode`), `disconnected`. No wire change.
- The window decides at the moment of the call, so an app must call it inside the input handler and await afterwards. A kit that calls it inside a future started later will be refused in the window.
- Labelled needs-master: it is the approvals policy surface between app and window, though the wire is unchanged.

## 2026-11-27 · Harness at d7d8ab6

- Harness moves to d7d8ab6 (harness #56): a tool can decline a new session (`Tool::offered`), and the connected-app tools decline an app with nothing connected (`Connections::offered`, true by default). No harness-core change, no SDK type or wire change. Engines and windows must pin this same rev.

## 2026-11-27 · Connections follow-ups from the independent review; harness at ef14f17

- `connections().remove(id)` takes the id out of `changes()` on `done`.
- The test engine's status stream survives a lagged receiver.
- `docs/interfaces/connections.md`: credentials go only in `secret`.
- Harness moves to ef14f17 (harness #55): the connected-app tools live in harness-toolkit, and the chat preset allows them instead of `app_read` and `app_act`, which the engine was to build itself against the plan. No SDK type changes.
