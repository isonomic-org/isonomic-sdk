# Conformance

`isonomic-conformance` is the SDK's contract as checks that run against any engine connection. The testkit passes them in this repo's CI; the engine runs the same checks against its own window endpoint (`run`), and both endpoints with `run_endpoints`. When both pass, an app tested against the testkit behaves the same against the real engine.

## Running it

From a test in the engine, against a test engine (never a user's):

```rust
#[tokio::test(flavor = "multi_thread")]
async fn the_engine_conforms() {
    let engine = start_test_engine().await; // the engine's own helper
    let report = isonomic_conformance::run(isonomic_client::unix_connector(engine.socket())).await;
    println!("{report}");
    report.assert_passed();
}
```

On Windows the engine listens on a named pipe instead: pass `isonomic_client::pipe_connector(isonomic_proto::locate::window_pipe(root))`. The checks make shell calls, so they connect where the window does: the window endpoint (`locate::window_socket` on Unix).

`run_only(connector, |name| name.starts_with("blobs."))` runs a subset while an interface is being built. Each check has 10 s (`CHECK_LIMIT`); the report names every failure and why.

The checks speak the wire alone. They grant their own apps through `apps.grant` (ids under `com.isonomic.conformance`), store and delete small blobs, publish events, store presets, add and remove one tool server connection, link and unlink one empty folder, propose and remove personal skills (names starting `conformance-`; one is approved and removed at once), and finish by asking the engine to shut down with an app's token, which it must refuse. They need no engine-side setup. Whatever needs scripted engine state, such as a model's output or a query's rows, is tested in the testkit's own tests instead.

## The checks

| Check | The engine must |
| --- | --- |
| `wire.welcome` | Answer `hello` with `welcome`, the highest version both speak, and the agent session schema it writes |
| `wire.unsupported_version` | Answer `unsupported_version` when there is none |
| `wire.hello_required` | Answer a request sent before `hello` with `hello_required` and its id |
| `wire.unknown_method` | Fail an unknown method alone with `unknown_method`; the connection goes on |
| `wire.unknown_fields` | Ignore fields it does not know, at the top and in `params` |
| `wire.bad_frame` | Answer a frame that is not a message with `bad_request`, id 0; the connection goes on |
| `wire.oversize_reply` | Answer a reply too large for one frame (`models.embed` of enough short inputs, sized from one vector) with `too_large` and the request's id, and go on answering on that connection |
| `wire.in_flight` | Answer every one of 24 requests sent before any reply is read (statuses, embeddings of different sizes, unknown blobs) once, each under its own id with the answer to what it asked |
| `system.subscribe` | Answer `system.subscribe` with `subscribed` and a snapshot, end it on `system.unsubscribe`, and refuse a second unsubscribe with `unknown_subscription` |
| `identity.stable` | Answer `identity.get` with the same non-blank ID every time, on a second connection too, and `created: false` after the first |
| `identity.kit_apps_refused` | Refuse `identity.kit_export`, `kit_restore`, `kit_saved` and `kit_status` to an app holding every capability, with `capability_denied` |
| `identity.kit_export_needs_person` | Refuse the shell's `identity.kit_export` without `person_asked` with `recovery_refused`. No check ever exports a kit |
| `connections.round_trip` | List a connection the shell adds (a remote server at an unused local port) with its name and key, drop it on `connections.remove`, and refuse a second remove with `connection_not_found`. No check signs in |
| `connections.unknown_id` | Refuse `connections.sign_in`, `remove` and `tools` of an id it never minted with `connection_not_found` |
| `connections.builtin_unknown` | Refuse `connections.add` of a built-in server whose `connector` its catalogue does not hold (`conformance-no-such-connector`), or that is no catalogue key (`Conformance Connector`), with `bad_request`, adding nothing |
| `connections.catalogue` | Each connector `connections.catalogue` lists has its key once and a name, and one `coming_soon` has a reason; each `maker` answers `makers.get`, an unknown id `not_found` |
| `models.catalogue_local` | Local models only, each once; `required_bytes` only if one does not fit, never 0; each `maker` answers `models.maker`, an unknown id `not_found` |
| `models.remove_unknown` | Refuse `models.remove` of a model it does not know with `unknown_model` |
| `models.provider_unknown` | Answer `models.providers`, and refuse `models.provider_remove` of an id it never minted with `provider_not_found`. No check adds a provider |
| `models.remote_calls` | Refuse `models.provider_test` and `models.provider_edit` of an id it never minted with `provider_not_found`; answer `models.usage` with at most one row per app, project and model, and only the named app's rows when one is named; answer `models.remote_state`, take `models.remote` set to what the switch already is, and read the same state back. No check turns the switch or reaches a provider |
| `models.project_checked` | Refuse a `models.stream` whose `project` is blank or over 128 bytes with `bad_request`, before it chooses a model |
| `models.embed` | Answer `models.embed` of three inputs with three vectors of one non-zero length, naming the model it chose; serve an app the model its manifest names, and refuse one outside it with `capability_denied` |
| `tokens.grant` | Grant a valid manifest, including one with the `agents` capability; refuse a bad version or a bad id with `invalid_manifest` |
| `tokens.unknown_token` | Refuse a token it never issued with `unknown_token`, on any interface |
| `tokens.shell_only` | Refuse every `system`, `apps`, `identity`, `connections`, `account` and `backup` method, and `models.download`, `download_cancel`, `recommended`, `catalogue`, `remove`, `providers`, `provider_add`, `provider_remove`, `provider_test`, `provider_edit`, `usage`, `remote` and `remote_state`, `approvals.user_action`, `questions.user_action`, `permissions.grant` and `revoke`, `files.undo`, `skills.approve`, `enable`, `pin`, `remove` and `user_action`, `wallet.get`, `pending`, `approve`, `decline` and `activity`, and `sessions.purge` (naming no app, itself or another app), to an app holding every capability, `agents` included |
| `tokens.every_interface` | Refuse every method of `system`, `apps`, `identity`, `connections`, `models`, `blobs`, `sql`, `agents`, `permissions`, `files`, `skills`, `account`, `agent`, `backup` and `wallet` to an app with no capabilities. The calls come from the frozen fixtures, and the check fails if a method has none |
| `tokens.named_model` | Refuse a model outside the manifest's list with `capability_denied` |
| `tokens.other_scope` | Refuse an app publishing to, or listening on, another app's events |
| `blobs.round_trip` | Store, read back, describe and delete a blob; then `unknown_blob` |
| `blobs.chunked` | Take a blob larger than one chunk in pieces and return it whole |
| `blobs.private` | Answer another app's reads and deletes of a handle with `unknown_blob` |
| `blobs.max_bytes` | Refuse a blob over the manifest's `max_bytes` with `too_large`, in one call or announced up front |
| `blobs.wrong_offset` | Refuse a `blobs.write` whose offset is not the bytes written so far (before or past them) with `bad_request`, and one past the declared size with `too_large`, leaving the blob as it was |
| `blobs.resume` | Report how far a blob got (`written`) after the connection that wrote it is gone, and take the rest at that offset from another connection |
| `blobs.incomplete` | Refuse `blobs.get` of a blob not yet complete with `incomplete`, from any offset and for any length, so the client never returns part of it as whole |
| `events.round_trip` | Deliver an app's events to its own subscribers with the sender; keep topic filters |
| `events.scoped` | Never deliver another app's events, even on the same topic |
| `events.ordered` | Deliver 20 events an app publishes one after another to its subscriber in that order, none twice |
| `events.shell_reaches_app` | Deliver the shell's event to the app whose scope it names |
| `subscriptions.owner_only` | Let only the token that opened a subscription end it, even on the same connection |
| `sql.schemas` | Run reads in the app's own schema; refuse writes to listed schemas, anything in other schemas, and an app with no schema; make the shell name a schema |
| `agents.presets` | List and read the built-in `chat` preset; refuse invalid preset text with `invalid_preset` |
| `agents.registry` | Show a created session in `sessions.list`, and a rename, an archive and a restore in the next read |
| `agents.rename_archive` | Refuse a rename to a title over 200 bytes or holding a control character with `bad_request` and keep the title; take a 200-byte one; answer another app's rename and archive with `not_found` and change nothing |
| `agents.fork` | Answer a fork of another app's session, or of one that does not exist, with `not_found` at either kind of fork point, and make no session |
| `agents.components` | Refuse `sessions.create` with components text over 4,096 bytes with `invalid_preset`, and make no session; create one with exactly 4,096 bytes; refuse `presets.put` of a preset with a prompt section of the id `components` with `invalid_preset` |
| `agents.presets_put` | Store a preset an app puts (`preset_saved` with its id); give back its text, reference and owner on `presets.get` and list it under the app; answer another app's `presets.get` with `not_found` and leave it out of that app's list |
| `agents.replay` | Start a session's log with `session.start` at seq 1; replay from a seq starting at the next event |
| `agents.isolated` | Answer another app's open, subscribe, rename and send with `not_found`; refuse `sessions.purge` and `approvals.list` naming another app with `capability_denied`; leave its sessions out of the list |
| `agents.purge_shell_only` | Refuse an app's purge of its own sessions with `capability_denied` and keep them; on the shell's purge naming that app, delete its sessions and leave every other app's |
| `agents.model_rules` | Refuse with `capability_denied` a session on a model outside the app's manifest, whether named on `sessions.create` or reached through a preset the app stored (its reply model or its title model); and refuse with `bad_request` a `sessions.create` whose `project` is blank or over 128 bytes, before it looks for the model |
| `agents.session_ended` | End a session's stream with `session_ended` when the shell purges its app |
| `agents.purge_names_app` | Refuse the shell's `sessions.purge {}`, which names no app, with `bad_request`, and delete nothing |
| `agents.unknown_subscription` | Refuse unsubscribing from a stream that is not open with `unknown_subscription` |
| `permissions.shell_only` | Refuse `permissions.grant` and `permissions.revoke` to an app whose manifest names the kit, with `capability_denied`, and record nothing |
| `permissions.scoped` | List a folder and a kit the shell granted one app in that app's list only; refuse an app naming another with `capability_denied`; answer a folder id under another app's name with `not_found` |
| `permissions.request_needs_person` | Refuse `permissions.request` without a user-action token, or with one never minted, with `missing_user_action`, and leave the kit `not_asked` |
| `memory.round_trip` | As the shell, in a test app's scope: add a memory (origin `person`, revision 1), answer the same text with the same memory, edit it to revision 2 with a new hash, find it by a query, resolve revision 1 as not current, forget it, then answer `get` and `resolve` with `not_found` |
| `memory.scoped` | Show a memory in one test app's scope to that app only: another app does not list it, its `get` and `resolve` are `not_found`, and naming that scope, or the person's without `user`, is `capability_denied` |
| `memory.needs_person` | Refuse an app's `memory.add` without a user-action token with `missing_user_action`; take it with one from `memory.user_action`; refuse the spent token; leave nothing behind |
| `memory.subscribe` | Stream `created` for an add and `deleted` (with no memory) for a forget in the scope subscribed to |
| `memory.never_store` | Refuse a card number with `memory_refused`, in a message that does not repeat it |
| `memory.narrowed` | Grant a test app again without `memory` while its stream is open: a change in its scope does not reach the stream; granted `memory` back, the next change does |
| `skills.shell_only` | Refuse `skills.approve`, `enable`, `pin` and `remove` to an app whose manifest has `agents.skills` with `save`, with `capability_denied`, and leave the skill as it was |
| `skills.approve_needs_person` | Keep a skill the shell puts as `proposed`; refuse `skills.approve` without a user-action token, or with one never minted, with `missing_user_action`, and `skills.enable` of it with `bad_request`; list it for no app and answer an app's `skills.get` of it with `not_found`; refuse a second `skills.remove` with `not_found` |
| `skills.scoped` | Refuse `skills.list` and `skills.get` to an app without `agents.skills`, an app naming another app, and `skills.put` from an app without `save`, with `capability_denied`; refuse an app's `skills.put` without a user-action token, or with one never minted, with `missing_user_action`; keep nothing |
| `skills.put_rules` | Refuse `skills.put` of a name already kept with `skill_exists`, and of a name, description or text the format refuses with `invalid_skill` |
| `skills.round_trip` | Refuse `skills.user_action` to an app with `capability_denied`; mint no token for an app without `save` or for no proposal (`not_found`), nor for a put of a kept name (`skill_exists`); keep an app's put made with its token as `proposed`; refuse a put or an approval carrying another skill's or another act's token, and a token used twice, with `missing_user_action`; switch the skill `on` at `skills.approve` with the shell's token, and list it for an app from then |
| `files.scoped` | List an app's own changes in linked folders (none for a new app) to it and to the shell naming it; refuse an app naming another app, an app whose manifest does not name the `files` kit, and any app's `files.undo`, with `capability_denied`; refuse the shell's `files.changes {}` with `bad_request`; answer the shell's undo of an id that is no change of the app's with `not_found` |
| `settings.round_trip` | Keep, read, list and remove a key of the window's own; take a second remove; refuse a `null` value, a key with a capital and a `workspace.` key with `bad_request` |
| `settings.scoped` | Keep an app's key in its own scope, with no capability; never show it to another app; refuse an app naming another app's scope with `capability_denied`; let the shell read it by naming the app, and keep it out of the window's own |
| `settings.subscribe` | Answer `settings.subscribe` with the scope as it is, then deliver the shell's change and removal of the app's key to the app's stream, in order, the removal with no value |
| `account.local` | Answer `account.get` with a non-blank address and kind `local` on a test engine nobody signed in to, and list exactly one computer as this one |
| `account.checked` | Refuse a malformed email (to sign in or to add), a code that is not six digits, a blank computer name, an empty sign-in or pairing session and a built-in wallet with neither an email nor the recovery kit with `bad_request`, whatever "Only this device" is set to and whether the sign-in service is reachable |
| `agent.main_channel` | List exactly one `main` channel, first and not archived; list the same on a second call and to an app with the `agent` capability; refuse an app without it (`capability_denied`) |
| `agent.messages` | Page the main channel: at most `limit` messages, oldest first, all of that place; an `earlier` page repeats none; an unknown thread is `not_found` |
| `backup.state` | Answer `backup.get` and a `backup.configure {}` that changes nothing with the same backup |
| `backup.checked` | Refuse a relative folder on `backup.configure`, one with `..` or with Vault too on `backup.snapshots`, and a relative one on `backup.restore` with `bad_request`, and keep the destination as it was |
| `backup.saved` | Save to a scratch folder: `backup.now` answers the snapshot, `backup.get` keeps it as `last`, the folder lists it first. Its restore is fetched then cancelled, or `backup_not_fresh`. Compared by name and number. The folder is deleted and stays the destination, with automatic backups off |
| `wallet.checked` | Refuse a wallet request with no calls, a short address, a value that is not whole, data that is not whole bytes or a blank reason, and an empty request id, with `bad_request` |
| `tokens.shutdown_refused` | Refuse `system.shutdown` to an app, and keep answering |

`wire.oversize_reply`, `wire.in_flight` and `models.embed` call `models.embed` without naming a model, so the engine under test needs a default embeddings model it can run.

`agents.presets_put` leaves its preset (`conformance-put`) behind: no call deletes a preset. It stores one version above the one listed, so it passes again on the same engine.

Three parts of the interface have no check of their own yet. A fork that succeeds needs a finished turn, which needs input, so `agents.fork` covers the refusals only. The order of `system.subscribe` events needs the engine to publish status or connection changes, which no wire call makes happen in a known order; `events.ordered` checks the same rule for app events. Resuming a blob is checked across connections, not across an engine restart.

The `memory.` checks save only in the scopes of their own test apps, never in the person's, and forget what they saved. The host's memory tools need a turn in a session, so a model's save is covered by the test engine's own tests (`FakeMemory::save`), not here.

`permissions.scoped` links one empty folder that it makes under the system's temporary directory and removes again; the engine under test must be able to link a folder there.

An engine stops the streams a token opened when it revokes the token (`docs/interfaces/apps.md`); no check covers it yet, since the checks cannot revoke a token over the wire. The test engine's own tests do.

That a session of an app without `agents.skills.save` is not offered `skill_save` is not checked either, for the same reason as the three below.
Three checks the tool kits design names are not here yet: `permissions.revoked` (after a revoke, the next read is refused), `kits.remember` and `kits.offered`. Each needs a turn in a session: a kit tool called, or the tool list a step was offered. No check sends input today, so they wait for a decision on that rule. The test engine's own tests cover them with its scripted model. The same holds for the files interface: a change listed, its undo, and an undo that waits for a later change on the same places each need a files tool called, so only `files.scoped` is here.

## The engine endpoint

`run_endpoints(window, engine)` adds `ENDPOINT_CHECKS` on the engine endpoint, where apps connect: [conformance-endpoints.md](conformance-endpoints.md).

## The `remote` group

`run_remote(connector, roles)` runs apart from `run`, against the engine reached as another of the person's devices. Its checks are in [conformance-remote.md](conformance-remote.md).

## The `sign_in` group

`run_sign_in(connector, service)` runs apart from `run`, against an engine whose sign-in service is a test one the caller reads codes from: [conformance-sign-in.md](conformance-sign-in.md).

## How we know the checks bite

`crates/conformance/tests/testkit.rs` also runs every check through a proxy that strips the token from each request, an engine that ignores tokens. The token, privacy, scope, permissions, app-side memory and skills checks (all but `skills.put_rules`) must fail there, and the wire checks must still pass.

## Adding a check

A new interface brings its checks with it: add a function returning `Outcome` to the module for its group, list it in `CHECKS`, and add its row here. A new method needs no new token check: `tokens.every_interface` reads it from its fixture.
