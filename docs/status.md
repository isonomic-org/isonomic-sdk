# SDK: status

Newest first. History before 14 Nov 2026 is in `isonomic-desktop/docs/architecture/sdk/status.md`; this repo's own session owns the SDK from here.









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
## 2026-12-09 · Provider test and edit, projects, remote usage and the remote switch (#159)

- Five shell-only `models` calls (`provider_test`, `provider_edit`, `usage`, `remote`, `remote_state`) and an optional `project` on `models.stream` and `sessions.create`, with types, client methods, the test engine, fixtures, two conformance checks and `docs/interfaces/models-remote.md` (the remote providers section moved there from `models.md`).
- Decisions: a failed provider test is an answer (`state: failed`), not an error. A provider edit is all or nothing and keeps `id`, `key` and `format`. A usage row's `app` is absent for the window's own replies. `project` is at most 128 bytes of plain text, checked before a model is chosen. The switch changes only whether remote models can be used: they stay in `models.list`, providers stay connected, and a remote stream it cuts ends with `stop: cancelled`, so the switch needs no other end-of-subscription signal.
- Open: what a session on a remote model does while the switch is off, and whether anything clears usage (`models-remote.md`, Open points).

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
