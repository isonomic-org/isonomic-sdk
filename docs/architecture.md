# SDK architecture and review

A map of isonomic-sdk as of 5 Dec 2026 (main at ff492ce), with findings ranked by impact and the changes they call for. Fixed means fixed in the change that added this file; everything else is a proposal with a rough effort (S under a day, M a few days, L a week or more). The wire format is unchanged.

## Overview

The SDK is the contract between the window (isonomic-desktop) and the engine (isonomic-capsule), and the platform apps are built on. It holds no engine or window code.

| Crate | What it is | Depends on |
| --- | --- | --- |
| `proto` | Every wire type, framing, lenient decoding, `auth` (the one capability check), `locate` (socket and pipe names), harness re-exports | harness-core |
| `client` | One multiplexed connection with reconnect, a live status watch, typed interface handles, `AppClient` (token on every call), Unix and named-pipe connectors | proto |
| `testkit` | The in-process test engine: every interface over an in-memory stream, a real agent host, faults, offline/online | proto, client, harness-host, harness-toolkit, words |
| `conformance` | The contract as checks any engine connection must pass | proto, client |
| `app` | The app platform: `AppContext`, settings, user actions, UI re-exports | client, proto, Isonomic UI |
| `reports` | Scrubbed crash and problem reports | none |
| `words` | The pinned recovery word list and checksum | none |
| `xtask` | `frozen-fixtures`: CI refuses a changed fixture line | none |

```
  app (Isonomic UI) ──► AppClient(token) ─┐
                                          │  Request{id,token?,call}
  window shell ───────► Client ───────────┤  4-byte length + JSON
                         │ watch<Live>    │◄─ Response{id} / Event{subscription}
                         │                ▼
                    actor task ── reader task ── stream (Unix socket | named pipe | duplex)
                                                         │
                     ┌───────────────────────────────────┴──────────────┐
                     ▼                                                  ▼
          engine (isonomic-capsule)                          testkit (in memory)
          proto::auth::authorize ◄──── same check ────►     proto::auth::authorize
                     ▲                                                  ▲
                     └──── conformance checks run against either ───────┘
                        fixtures/v0/*.jsonl freeze every shape both speak
```

**Wire.** A connection opens with `hello{versions}` and `welcome{version, engine, schema}`. Then requests (client-chosen `id`, optional `token`, `method` and `params`), responses (`result` or `error`, same `id`) and events (on an engine-chosen subscription id; the reply that opens a subscription names it). A request without a token is the shell's. Frames are at most 1 MiB. Unknown fields are ignored. An unknown method fails only its own call with `unknown_method`. An unknown reply fails only the pending call, and an unknown event is skipped (`proto::lenient`).

**Versioning.** `PROTOCOL_VERSION` is 0. Each shape is a fixture line in `crates/proto/fixtures/v0/`, which must round-trip byte for byte. Lines may be added, never changed. A changed shape means v1 and a new fixture directory (`docs/versioning.md`). The agent session event schema has its own revision from harness-core, announced in `welcome`.

**Client.** One actor task owns the connection: it connects, greets, subscribes to status, routes responses by id and events by subscription, and reconnects with doubling backoff. A separate reader task hands it whole frames, because reading a frame is not cancel-safe. While the engine is away, calls fail at once with `Disconnected`. Views await `watch` changes and never poll. Streams unsubscribe or cancel when dropped.

**Transports.** On Unix, `unix_connector(locate::engine_socket(root, uid))`. The socket is under `<root>/run`, or under `/tmp/isonomic-<uid>-<hash>` when the root is too deep for `sun_path`. On Windows, `pipe_connector(locate::engine_pipe(root))` uses a name hashed from the case-folded root. Both connectors now refuse a server run by another user before sending a byte.

**Authorisation.** `proto::auth::authorize` is the single rule set: shell-only interfaces, window-only methods, and per-capability checks on the manifest (models named, blob sizes, schemas, kits). The engine and the testkit call the same function, and conformance's token-stripping proxy shows that every check depends on it.

**UI packaging.** `crates/app` and `examples/` depend on `../isonomic-ui`, a sibling checkout pinned by commit in `UI_REF`, and patch its macros crate. The other crates must build without it (rule 2).

## Findings, by impact

### High

1. **Any same-user process is the shell.** A tokenless call is the window's, so any program running as the person can connect and call `identity.kit_export{person_asked: true}` (the recovery words), `apps.grant` (mint itself a token), `connections.add`, or `permissions.grant`. `person_asked` is a flag, not proof. The same-user transport check stops other users, not other programs. *Proposal (L, v1, needs-master):* shell authentication. The engine writes a per-launch shell secret to a 0600 file in the run directory, the window presents it in `hello`, and tokenless calls are refused on a connection that did not. This was already planned (`status-archive.md`) and is a wire change.
2. **The Agent roadmap has no principal below the app.** Tokens, grants, sessions, approvals and permissions are all keyed by app id. Identity is one per install and shell only. Nothing can act with no window open: only the window mints user-action tokens, and client tools wait in `awaiting_client`. A contract trap compounds this. Unknown fields are ignored, so an `agent` scoping field added to `permissions.grant` or `sessions.create` would be dropped by an older engine, which would then act app-wide. *Proposal (L, design first):* see "Gaps against the V1 roadmap" below. Gate every narrowing field behind a capability the engine announces in `welcome`, never behind an optional field alone.
3. **The status light cannot survive a new service state.** `ServiceState` is neither `#[non_exhaustive]` nor given a fallback. A newer engine's state makes `system.status` and the `subscribed` reply unreadable, so `Live::system` stays `None` and the window shows starting forever. *Proposal (S, needs-master):* add `#[serde(other)] Unrecognized` and `#[non_exhaustive]`, aggregate an unrecognized state as degraded, add a fixture line and a changelog entry. Existing bytes are unchanged. Do the same review for `ModelState` and `EndReason`.
4. **Fixed: the Unix socket was not checked for its owner.** When the root is deep, the socket lives under a predictable name in `/tmp`, where another user can create the directory first and collect every app token sent to a fake engine. The Windows connector already refused this. `unix_connector` now compares the peer's uid (`SO_PEERCRED`/`getpeereid`) with this process's and fails with `PermissionDenied`. *Still for the engine:* create the run directory 0700, and refuse one owned by someone else.
5. **Fixed: a silent engine hung every call.** `open()` had no timeout. An engine that accepted but never sent `welcome` (a hung start, or a stale listener) kept the actor in the handshake. Calls then filled the 64-slot queue and waited forever instead of failing with `Disconnected`. `Options::handshake_timeout` (5 s) now bounds connect plus greeting. Test: `client/tests/handshake.rs`.
6. **Fixed: a renamed fixture file passed the freeze.** `frozen-fixtures` diffed with rename detection, so `git mv fixtures/v0/x.jsonl …` showed no removed lines. It now passes `--no-renames`. *Proposals (S):* decode every `fixtures/v*/` directory, not only the current one, since an older version must stay readable after a bump. Diff against the merge base, not the base branch's tip, so lines added on main after the branch point don't show as removed.
7. **Subscriptions buffer without bound in the client.** Each subscription is an unbounded channel, so a view that stops reading a model stream, a live query or a session stream grows memory for as long as the engine sends. The reader-to-actor channel is bounded, but nothing pushes back past the actor. *Proposal (M):* bounded per-subscription queues. `live_delta` and `rows_changed` are lossy by contract, so keep only the newest. Durable streams (`session_event`, `model_chunk`) get a bounded queue that closes the subscription, with a distinct error, when it overflows.

### Medium

8. **Fixed: status events were routed by fallback.** The actor folded every event on a subscription it did not know into the live view, including events still arriving for one just dropped. It now records the status subscription's id from the `subscribed` reply and drops events on any id it has not opened.
9. **Fixed: `welcome` was accepted in any version.** The client offers only `PROTOCOL_VERSION` but accepted whatever version came back. It now treats any other version as no engine.
10. **Fixed: `tokens.shell_only` could pass by accident.** Its "every capability" app held no agents capability, so `approvals.user_action` could be refused for a missing capability rather than for being window only. The app now holds agents too. *Proposals (S):* `tokens.unknown_token` should try agents, permissions and identity, as its doc says. `agents.session_ended` should require `purged`, not any reason.
11. **Fixed: the test engine let anyone end a status subscription.** `system.unsubscribe` closed any id. It now closes only the caller's own, like every other unsubscribe.
12. **Rule 2 is not enforced.** `crates/app` is a workspace member, so no crate resolves without `../isonomic-ui`. CI always fetches it, so nothing proves proto, client, testkit and conformance stay free of the UI. Nothing checks that the sibling's HEAD matches `UI_REF` either. *Proposal (S):* a CI step that fails if `cargo tree -e normal -p isonomic-proto -p isonomic-client -p isonomic-testkit -p isonomic-conformance` lists `isonomic-ui`, and one that compares `git -C ../isonomic-ui rev-parse HEAD` with `UI_REF`. Longer term (M), move `app` and `examples` into a second workspace.
13. **The user-action token prints.** `Reply::UserAction{token: String}` and the app crate's user-action future carry the token as a plain string, so any `{:?}` of a reply logs it, unlike `Token`. *Proposal (S, API only):* a redacting newtype with the same transparent serialisation.
14. **Unsubscribe on drop can be lost.** `send_now` uses `try_send` on the shared 64-slot queue. Under load, a dropped stream's unsubscribe or cancel is discarded, and the engine keeps running it for the rest of the connection. A raw `Subscription` from `Client::subscribe` never unsubscribes. *Proposal (S):* a separate unbounded control queue for unsubscribe and cancel, drained first, and a `Drop` on `Subscription` that sends the method's matching unsubscribe.
15. **Test-engine fidelity.** A `slow` fault blocks the whole connection's read loop, other apps included. `go_offline(); go_online()` back to back can leave a connection up. Every ended session stream reports `purged`, even after `set_profile` swaps the host. Linking refuses every Windows path, because `Component::Prefix` is not allowed. *Proposals:* run slowed calls on their own task (M). Use an offline epoch watch instead of a bool (S). Send `purged` only on a purge (S). Allow `Prefix` in `linkable` (S, with a test).
16. **Reports can carry what scrubbing removed.** `extra` is written after the scrubbed fields and can overwrite `message` or `log_tail`. `log_tail` and `backtrace` are not capped where they are written. Curly quotes and Windows `\src\` paths are not scrubbed. *Proposal (S):* insert `extra` only where no key exists, cap and cut on write, and add the two scrub cases with tests.
17. **Conformance covers the gates, not the behaviour.** Many methods are reached only by the capability sweeps: `models.stream`, `embed`, `download*`, `sql.subscribe`, `sessions.send`/`fork`/`cancel`, `approvals.decide`, `tools.*` and `artifacts.*`. Reply shapes are never compared with the fixtures. Three permission checks wait on a decision about sending input. *Proposal (M):* one scripted session check per interface, behind an engine "test mode" capability, and a fixture-shape check of each reply a check receives.

### Low

18. **Fixed: one copy less per frame.** `frame::encode` serialised the body, then copied it after the prefix. It now writes JSON in place after a reserved prefix: one buffer per frame, byte-identical output (test `a_frame_is_its_length_then_exactly_its_json`).
19. **Fixed: an end inside the length prefix read as a clean close.** It is now an error, so a truncated frame is not mistaken for a normal disconnect.
20. **Decoding buffers every frame twice.** The internally tagged, flattened enums go through an intermediate value before the typed one. For a model stream that is one extra tree per token. *Proposal (M, measure first):* decode the envelope (`type`, `id`, `subscription`, `event`) as borrowed raw JSON, then the payload directly. Same bytes, same types.
21. **Docs drift.** `agents.md` says a purged session's stream has no end event, but `session_ended` exists (fixed here). `conformance.md` leaves `permissions` out of `tokens.every_interface` (fixed here). The crate doc said "one Unix socket" (fixed here). `apps.md` points to `status.md` for token persistence, which is now in the archive.
22. **Enums that break Rust consumers when they grow:** `Caller`, `EndReason`, `ModelState` and `ManifestError` lack `#[non_exhaustive]` (S, API only).
23. **`locate::default_root` has no Windows branch**, so the window and the engine must both pass the root (S once a path is agreed).
24. **The test engine's logs grow without limit** (`calls`, sql log, requests), and the full manifest is copied on every request. Fine for unit tests, but not for soak tests (S: `Arc<Manifest>`, `clear_logs`).
25. **Recovery entropy is not wiped** after `words::check` (S: zeroise).

## Gaps against the V1 roadmap

| Item | Today | Missing |
| --- | --- | --- |
| Chat | Sessions, approvals, questions, client tools, presets, artifacts, display and ask widgets, kits and permissions, models, blobs, sql | How the window learns of `permissions.request` and how the app hears the answer (no event; polling is not allowed). A scoped grant's listing |
| Per-agent IDs | One `Identity` per install, shell only. `Caller` is shell or app | An `AgentId` principal, tokens minted per agent (app plus agent), and grants, approvals and sessions keyed by it. The harness already has `MemoryScope::Agent` |
| Channels | `connections` is tool servers only, shell only. The manifest's `connections` and `egress` are not checked by `auth` | Inbound and outbound message methods, a channel capability checked in `auth`, and the harness's `WakeSource::Channel` on the wire |
| Scheduled runs | `SessionClass::Autonomous` exists but is refused (`class_not_supported`) | A schedule interface, a policy for approvals with no window (deny, queue, or pre-approved scopes), and client tools that do not stall a headless run |
| Knowledge base | `models.embed`, blobs, sql | A knowledge interface (add, search, forget) with a capability, or an explicit decision that apps build it on sql plus embed |

**Order recommended:** shell authentication (finding 1) and the agent principal (finding 2) together, as protocol v1, since both change who a call is from. Define the principal before channels or schedules, because both need a caller that is not the window. Add `welcome.features` in the same bump, so later additions are announced rather than inferred from ignored fields.

## Recommended changes, with effort

| # | Change | Effort | Needs |
| --- | --- | --- | --- |
| 1 | Shell authentication in `hello` | L | v1, needs-master, engine and window |
| 2 | Agent principal and per-agent tokens | L | v1, design review |
| 3 | `welcome.features`: capabilities announced, not inferred | S | v1 (with 1 and 2) |
| 4 | `ServiceState::Unrecognized` and `#[non_exhaustive]` | S | needs-master |
| 5 | Bounded subscription queues, newest-only for lossy events | M | client only |
| 6 | Control queue for unsubscribe and cancel; `Subscription` drop | S | client only |
| 7 | CI: rule 2 tree check and `UI_REF` match | S | CI |
| 8 | Fixtures: decode every version, merge-base diff | S | xtask |
| 9 | Redacting user-action token type | S | API change |
| 10 | Reports: `extra` cannot overwrite, caps, scrub cases | S | reports |
| 11 | Test engine: concurrent slow calls, offline epoch, Windows links | S to M | testkit |
| 12 | Conformance: behaviour checks and fixture-shape checks | M | conformance, engine test mode |
| 13 | Envelope-first decoding | M | measure on the reference machine first |
