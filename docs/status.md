# SDK: status

Newest first. History before 14 Nov 2026 is in `isonomic-desktop/docs/architecture/sdk/status.md`; this repo's own session owns the SDK from here.









## 2026-12-28 · Apps and workspaces

- Docs only. An app never names a workspace: no SDK type gives it a workspace id, its token carries the scope, and the `workspace.` settings prefix stays reserved (`docs/interfaces/apps.md`). New text calls the computer's program the Host.

## 2026-12-28 · Harness at 73a470b

- The pin moves from `beefcda` to harness main `73a470b` (19 merges), with Harness, Chat, Agent and Desktop, so the fix for replies losing their start when a window joins mid-reply reaches a build. New error code `session_busy` for a 17th waiting message. Additive, needs-master. **Open:** wire events for the host's live context fill, capture progress and command output (the test engine drops them for now).

## 2026-12-27 · Shared state for views (#205)

- `shared.open`, `shared.write` and `shared.close` keep a view's `shared` scope live between every viewer of an artifact, by the Views merge rules; the engine gives each copy a replica number and keeps only the writes that still count. Additive, needs-master. **Open:** the engine's store (capsule), the Views host wiring (`SyncedStore` over `SharedCopy`), saving it with backups.

## 2026-12-27 · The connector catalogue and one maker record (connector plan step 2)

- `connections.catalogue` lists what the engine offers to connect, each with its facts and availability; `makers.get` answers one maker record for models and connectors. Additive, needs-master. **Open:** the engine serving both (capsule, plan step 1); the window drawing from them (step 4).

## 2026-12-25 · The catalogue's facts and makers (model catalogue step 3)

- `CatalogueEntry` carries optional `kind`, `jobs`, `maker`, `links`, `licence_terms`, `languages` and `released`; `models.maker` gives a maker's name, parent, links and logo permission. Additive, needs-master. Fits the inference catalogue's records (be10c0f). **Open:** the engine filling these (step 4); until then the fields are absent and `models.maker` answers `unknown_method`. The window's grouping by kind and logo by maker id is step 5.

## 2026-12-25 · Backups of the whole Capsule, and a restore

- New shell-only `backup` interface for Desktop's Settings › Backups (#171): a folder and a schedule, a save now with its progress, the snapshot list, a restore on another computer that the engine puts in place on its next start. Two computers saving to one folder never write over each other (`backup_conflict`, `backup_went_back`). The key stays in the engine; a restore is opened by an approval from another computer of the account or by the owner phone wallet. The test engine scripts saves, conflicts, unplugged disks and restores. Labelled needs-master: it adds to the wire. **Open:** the engine's side (isonomic-capsule#256 over `crates/archive`), dropping old snapshots, restoring one app or one document, a cloud destination.

## 2026-12-24 · Settings pages as plain data

- An app's page becomes `PageData` (`proto::settings_page`), JSON with a format number, so an app installed later can bring its page as a file and the window draws every page one way. The window reaches values by name (`settings::named`). `Row` is closed with constructors; an act carries its question. A reset now removes old keys too. No wire change.

## 2026-12-24 · Apps hand over their settings page

- `isonomic_app::settings`: one constant per setting, live slots, the keeper trait with the local and scripted keepers, and the page an app hands the window as plain data, with `check_page`. App crate only, no wire change. Guide: `docs/guide/app-settings.md`. Next: the window's Apps section and pages, then Chat's and Agent's pages. **Open:** the engine keeper (S2), the generated checks, the `device.` prefix in the contract text (S3, with `workspace.` reserved beside it).

## 2026-12-23 · Signing in on the sign-in page, by email or with a wallet (#169)

- `account.sign_in_begin`, `sign_in_finish` and `sign_in_cancel`: the window opens the sign-in page, the person signs in there by email or with a wallet, and the engine answers the account. The account's address and the wallet's address are separate fields, the same today. `account.passkey` reads whether a passkey is set up; a passkey never makes an account. The test engine runs a sign-in from begin to finish, and scripts held, declined, cancelled and expired pages. Waiting for sign-off (wire change). **Open:** linking a wallet to an email account and unlinking it; the engine's side.

## 2026-12-23 · Typed confirmation, batch approvals and streamed calls

- `sessions.create { batch }`, and the approval and delta fields the harness pin already carries, documented and frozen in `agents-3.jsonl`. PR 179's own token calls were dropped for `calls.user_action` from #182. Waiting for sign-off (wire change).

## 2026-12-23 · The person's token on ask answers and component actions (O33)

- Chat's request O33: the harness pin moves to `beefcda`, and `calls.user_action` mints the person's token for an ask card's answer (`tools.result`) or a component action (`sessions.send`). The test engine mints and checks them through the host, so Chat's tests run an ask from call to answer. Waiting for sign-off (wire change).
- The pin brings the widget tier, the ask cap of 5 and the host's token check on every answer. The testkit keeps the documented rule that a folder narrowed to reading still takes the person's undo, which the new store refuses to the model's tools.
- **Not in this change:** `batch` in `components` on `sessions.create` (O33's last item, with #162); a conformance check for the new tokens.

## 2026-12-23 · Scripted settings engines in the test kit

- The test engine now covers the window's Connectors and Models settings cases headless: `fail_next(method, error)` for a refusal that a second try gets past, held sign-ins, seeded connections (`insert`), reconnect after expiry, and a free-disk figure that refuses downloads the way the engine does. No wire change.

## 2026-12-22 · The assistant's places, read only

- New `agent` interface, first slice: `agent.channels`, `agent.threads` and `agent.messages` for the Agent app's channel rail and main chat, behind a new `agent` manifest capability. The engine makes the one main channel on the first call. Waiting for sign-off (wire change). **Open:** writing (send, start a thread), a live stream of changes, and tasks come in later slices; the engine's agent service host is still to do.

## 2026-12-14 · Settings, the account and email sign-in, and "Only this device" announced

- New `settings` interface (#122): the window's own scope and each app's, kept by the engine, with a live view (`setting_changed`). An app's own scope needs no capability; only the shell reaches another app's.
- New shell-only `account` interface: the account (local until the person signs in), its computers (list, rename, remove, pairing by code), email sign-in by one-time code (a new account from this identity, or joining an existing one; strict mode), changing and removing the email, signing out, closing and export. Changes arrive as `account_change` on the status subscription. The test engine scripts the sign-in service.
- New `remote_state` event on the status subscription when "Only this device" turns; the account's network calls answer `remote_disabled` while it is on. The switch's own calls (`models.remote`, `models.remote_state`, #160) send it too.
- Memory (#13) is #163.
- **Open:** linking a wallet to an email account (#169); `account.sign`, `account.sponsorship`, self-custody, and joining an account from a computer that holds data under its own identity (#170). Issues for the other Settings pages' calls: backups (#171), storage (#172), models (#173), compute (#174), connectors (#175), keyboard shortcuts (#176), installed apps (#177). The engine (sign-in service client, account module) and the window (Account, Devices, Settings on `settings.*`) are still to do.

## 2026-12-13 · Device link, first slice: two computers on one network find each other and connect

- **Built:** `proto::link` (the handshake and stream frames, fixtures in `link.jsonl`), `proto::remote` (`Caller::Remote`, role `control`, the allow-list, `device_not_allowed`, `model_not_local`), the crate `isonomic-device-link` (QUIC dialled by key, local-network discovery, the handshake, services, limits, removal), the test engine's remote caller and the conformance group `remote`. `docs/interfaces/link.md`.
- **Decided:** the transport is QUIC dialled by key, from nothing of the library's publisher (no relay, no address lookup service, no port mapping); the only lookup is the local network's, under `isonomic-link`, announcing the transport key alone. The handshake and every authority check are ours, above one `Transport` trait, so the tests run the same code over an in-process network. The crate sits apart: `proto`, `client`, `testkit` and `conformance` do not depend on it. The record and the key log stay the identity library's; the link carries them and asks through `Membership`.
- **Tests:** hermetic, over the in-process network: discovery, connect, roles, a session driven from the laptop through the test engine, key-log catch-up, a removed device closed within a second, device and stream limits, and the hostile peer (stranger, copied record, expired, removed, another person, fork, unknown version, a hello that is not a device's, out of turn, garbage, oversize, silence, unknown service), each refusal checked to name nothing of the host, with a canary. The QUIC transport's own test opens real sockets and is ignored in the suite; it passed when run by hand on Linux (`cargo test -p isonomic-device-link -- --ignored`). Not yet run between two computers on macOS.
- **Not in this slice:** pairing by code, the `devices` interface for the window, `Welcome.caller`, the rendezvous server, approvals from another device, roles `approve` and `models`, the `roster` service's own frames.

### What the engine and the identity library owe for this slice

- **The identity library:** the device record under a new signing domain `device` (device key fingerprint, transport key, person, name, kind, log tip, issued and expiry at most 7 days apart), with test vectors; a check that verifies a record against the key log at a time and answers the refusal codes `not_member`, `expired_record`, `removed`; comparing two log tips (same, behind, ahead, fork) and the entries after a tip; appending verified entries a device brings. Until pairing exists, a way to put a second computer's device key into the person's log (an `add` entry signed by the first computer's rotation key, as library steps with no socket).
- **The engine:** a transport key per Capsule (Ed25519, in the key store), and a device record signed by the device key, re-signed while it runs; `Membership` on the identity library and `Access` on the registry (an access list per device fingerprint, empty by default, changed only by a person at that engine, with the apps whose sessions each device drives); a connections switch, off by default, that opens `QuicTransport` only while on (announce off when it only controls other hosts); the broker serving any byte stream, so each `wire` stream is served as `Caller::Remote` with app tokens refused and the session scope applied; `Node::disconnect` on an honoured removal or "revoke access"; `remote/<handle>.sock` for local clients to reach another host; the `remote/` sockets and the UDP socket denied to commands, Views and agent sandboxes; audit records for connect, refuse and every remote call; a test that with connections off no socket opens; the conformance group `run_remote` against its own broker.

## 2026-12-13 · Components on `sessions.create`, the rules for choosing them, a selection set (needs-master)

- **Built:** `sessions.create { components? }` (at most 4,096 bytes, else `invalid_preset`), `isonomic_proto::agents::components` (rules, entries with countable bounds, the catalog builder, the caps of 5 show and 4 ask tools always offered, the reserved section id `components` refused on `presets.put`, the per-turn limits of 3 shows and 2 asks), the selection set with its checks and score, `FakeAgents::components`, the conformance check `agents.components`, fixture lines 232 to 234.
- **Decided:** every app with a token is first-party, so no manifest capability gates the text; refusing a View or third-party caller's text with `capability_denied` is a rule for later, checked when the engine admits such a caller (no such caller kind exists yet). The test engine keeps the text beside the host, offered only where `display_capable` holds, and a fork inherits it. An ask past the per-turn limit ends with `ask.limit`.
- **Open, for the harness:** the pinned host has no `CreateOptions.components`, does not reserve the `components` section id itself (the test engine checks it before the host), and holds no per-turn limits. When it adds them, move the pin, pass the text through, and replace the test engine's own bookkeeping.
- **Next, each needing the harness first:** `confirm` and batch approval on `approval.request` (event schema, needs-master); `call` and `tool` on live deltas and the `tool_output` kind; `tier` and `actions` on the spec tables for the widget tier; the general user-action token on `tools.result` for asks, `questions.answer` and `sessions.send`.
- Labelled needs-master: it adds to the wire.

## 2026-12-13 · Test host tokens follow the window; Cargo.lock committed

- `TestHost` gives a user-action token only to the focused app and only once per `user_input`, as the window's policy says; `host.focus(app_id)` moves the focus, and the app opened last has it.
- `Cargo.lock` is committed again: builds and CI resolve the dependencies it records. It is not size-checked (generated); a change that moves a pin updates it with `cargo update -p <crate>`.
- A kits test checks that a session's remembered answer is gone once its folder is granted again; the pinned harness clears it on revoke.

## 2026-12-13 · The memory interface

- **Built:** the `memory` interface (#13): types, capability checks (`proto::auth::memory_reaches`, `memory_scope`), fixtures, the client's calls, the test engine's store (`FakeMemory`), the conformance group `memory.` and `docs/interfaces/memory.md`. The shell reaches every memory; an app its own scope, and the person's with `capabilities.memory.user`. An app's writes need a user-action token the window mints with `memory.user_action`. A stream checks the app's grant as it is at each change, and ends with `memory_behind` when the engine dropped changes for it.
- **Decided:** a model's save never comes over this wire: the host's memory tools write the store, and their changes reach subscribers like any other. Search is one optional `query` on `memory.list`. Export is paged JSON, not a blob. `agent` scope, import and the sensitive classes wait.
- **Open, for the engine:** the store and every call (changelog entry). **Open, for the harness:** the memory tools, the context block, the never-store detectors and the redaction of forgotten memories, writing through the engine's store; the test engine's never-store stand-in is replaced by the host's detectors once they exist. **Open, here:** `isonomic-app` has no way for an app to ask the window for a memory token yet (`AppContext::user_action` is for approvals).

## 2026-12-09 · Skills on the wire (#60)

- A new `skills` interface: an app reads the skills enabled for it and may propose one; the window lists every kept skill and alone approves, switches, pins and removes. A proposed skill is off until the person approves it. A `skill` event tells the window of each change, a skill an agent saved included. The manifest's `agents.skills` gates it all, sessions too. Contract: `docs/interfaces/skills.md`.
- Decisions: `skills.put` takes `name`, `description` and `text`, the fields and checks of the agent's own save, so both end in the same proposal; removal is the window's alone, since a kept personal skill is the person's; file contents and folder import are not on the wire yet.
- The test engine's store is the harness's in-memory skill store, shared with its agent host, and passes the harness's store contract.
- `skills.user_action` (shell only) mints the person's token for one put or one approval of one skill, only for what the decider can act on; a token is void once its skill is acted on. Saving needs `agents.skills.save`: without it `skill_save` is offered to no session of the app.
- The test engine tells its agent host, at every grant and after a fresh host, whether the app may save (`MemoryScopes::allow_skill_save`), so a session of an app without `save` is not offered `skill_save` at all.
- The token is the shared `agents::UserActionToken` (a string on the wire, never shown in `Debug`): `Skills::user_action` returns one, `Skills::put` and `Skills::approve` take `Option<&UserActionToken>`.

Earlier entries: `docs/status-archive-4.md`.
