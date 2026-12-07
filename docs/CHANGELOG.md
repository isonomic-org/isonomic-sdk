# Changelog

Newest first. Each entry names what the engine (isonomic-capsule) and the window (isonomic-desktop) must do when they move `SDK_REF` to it.










## Unreleased: test campaign generation 10, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture line edited or added. One conformance check is stricter (`events.round_trip`).

- **Conformance, `events.round_trip`:** an engine that delivered every app event twice passed every check, though app events are delivered at most once. The check now reads its subscriber to every topic on: after the first event comes the second, each once, in the order published.
- **Test engine, a folder on Windows:** a path was linkable only when it held a root and plain names, and every absolute path on Windows starts with a drive or share prefix, so `permissions.grant` of any folder answered `not_linkable` there. The prefix is taken and compared with the scratch root's. Found by reading: the tests that link folders cover it and have not been run on Windows.
- **`cargo xtask catalog`, the scan:** it reads line by line, and inside a macro (`proptest!`), where the formatter does not reach, `#[test] fn f()` on one line was missed and the next function taken for the test, `#[ignore] #[test]` hid the test, `#[test] #[ignore]` lost the ignore, and a name with a letter beyond ASCII was cut at it. Each attribute is now read on a line of its own and a name whole.
- **`cargo xtask catalog`, fingerprints:** the same fingerprint with two words joined or one split (`eof error`, `eoferror`) passed as a new one. Fingerprints are compared by their letters. The catalog held no such pair.
- **`cargo xtask test-results`:** a known failure whose test passes left the run clean, so a bug fixed elsewhere (a harness move) kept its `#[ignore]`, its entry and its section for ever. The task now fails and names the entry.
- **Tests:** 19 new catalog entries as generation 10: the test engine's permissions against a reference model; an ID asked for and a kit restored by many windows at once, and a kit document edited anywhere; connectors that panic or fail in every other way; engines that damage what they carry, answer done and do nothing, or stop answering, against the conformance checks; the catalog scan where the formatter does not reach; the licence notices and the file size limit as tests. Three more bugs are not fixed here: their tests are `#[ignore]`d and listed in `tests/catalog/test-failures.md`.
- **Engine:** move `SDK_REF`. Deliver each app event once: the stricter `events.round_trip` runs against you on the next ref. Decide with the owner what the conformance suite may use to check what `sql` answers and what an unsubscribe, a cancel and a remove leave behind.
- **Window:** move `SDK_REF`. Nothing to change. Read or drop the streams of views that are not shown: what a stream's holder has not read is held in the window without a limit (`client.streams.unread_flood_held`).

## Unreleased: test campaign generation 9, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture line edited or added. One conformance check is new (`models.provider_address`), and `docs/interfaces/models.md` states two rules for providers that were not written down.

- **Test engine, a provider's id:** a provider connected after another of the same name was removed was given the removed one's id, so a manifest or a session that named `<id>/<model>` reached the new provider: another address, another account. An id is minted once. Minting also searched every provider for every number tried, so the thousandth provider of one name cost a million comparisons; it is one lookup.
- **Test engine, a provider's address:** an address holding a line break, a space, a NUL or a character that is not seen (zero width, a direction mark) was kept, and so was the padding around one. Such an address reads as one place to the person and as another, or as a second header line, to whatever sends the request. It is `provider_refused`, and an address is kept without its padding.
- **Test engine, refusals and states:** `provider_not_found` quoted the id as sent, which is the person's key when it was pasted into the wrong field; it quotes nothing. `models.info` gave a remote model the state `stopped`; it is `ready`, as the interface says.
- **App:** `AppContext::set_attention` woke the window on every call, also for the value it already had, so an app that sets its attention as it draws made the window draw the rail each time. The window is woken once per change, as for the sidebar.
- **Conformance:** `models.provider_address` sends `models.provider_add` for plain `http` on another machine, another scheme, no scheme and no address, and wants `provider_refused` and nothing kept. The host is under `.invalid` and the key is no key, so an engine that fails it reaches nobody.
- **`cargo xtask catalog`:** four rules the README stated and the check did not hold: the same fingerprint with its clause marks moved passed as a new one; a fingerprint could have any number of clauses; an id could be filed under another crate than its test's; generation 0 could carry a campaign job, and an entry could be retired and a known failure at once. The catalog broke none of them (`tests/catalog/README.md`).
- **Tests:** 17 new catalog entries as generation 9, most on remote providers (a reference model, addresses built from their wrong parts, the key in no frame, racing windows, a reply that outlives its provider), and the eleven tests that came with the provider calls are catalogued as generation 0. `client/tests/reply_kinds.rs` now answers the three provider calls too (64 typed calls). Two more bugs are open and their tests ignored (`tests/catalog/test-failures.md`): a provider's name is kept whatever it holds, and a session goes on taking turns on a removed provider's model.
- **Engine:** move `SDK_REF`. Never give a provider's id twice. Refuse an address with white space, a control character or one that is not seen, and keep it without padding. Quote no id in `provider_not_found`. Run `models.provider_address`. Decide the limits of a provider's name, key and address, and what a session does when its model's provider goes.
- **Window:** move `SDK_REF`. Nothing to change. A window that redraws on every attention signal now redraws only on a change.

## Unreleased: test campaign generation 8, and the bugs it found

- **Proto, a `null` token:** a request with `"token":null` was read as a request with no token, the shell's. An app whose token was lost and whose JSON library writes `null` made every call as the shell. It is `bad_request` under the request's id, in `frame::decode` and `lenient::decode_client`; this crate never wrote one.
- **Proto, a `null` outcome:** a response naming both `result` and `error`, one of them `null`, was an answer when the real one came first and failed its call when the `null` did. It fails its call in any order (`lenient::decode_server`). An unreadable response that named `method` twice was skipped, leaving its call waiting; it fails its call.
- **Client, the Unix socket's server:** `unix_connector` checks, before a byte is sent, that the socket is served by this user, and fails with `PermissionDenied` otherwise, as `pipe_connector` does. A deep capsule root puts the socket under `/tmp`, in a directory anyone can make first.
- **Client, streams:** a stream closed by dropping it kept its route and queue until the connection ended (about 6.5 KB each). A last event of another kind (`model_chunk` with `stop` on a live query, say) ended a stream silently and left its subscription open at the engine; only a stream's own kind of last event ends it. A subscription opened in answer to a call that asked for none (and to a raw `Client::call` or `AppClient::call`, which has no stream to read it) is closed at once by its own kind's method.
- **Client, connecting:** `reconnect_min` above `reconnect_max` waited `reconnect_min`; the wait is held to the maximum. Dropping the last handle during a connection attempt ends the attempt at once, not at `connect_timeout`.
- **Reports:** a log filter cut a line before keys were removed, so up to 23 characters of a key stayed at the cut, and a home path cut inside the folder's name kept its start; a home folder percent-encoded in a link stayed when it held more than spaces; an extra field named like a field of the document replaced the scrubbed one. All three are closed (`docs/reports.md`).
- **App:** `AppContext::report` held its lock while asking the window, so a window that reported again from inside its answer hung. A report made while another is being asked about answers `false` without reaching the window.
- **`cargo xtask catalog` and `test-results`:** the scan missed every test under a UI test attribute (seven tests ran with no entry; they have one now), read a string holding `/*` or test source as code, and skipped a module named `target`. `test-results` gave two tests of one name in one package to the first entry, gave none to tests in a folder under `tests/`, and read nothing from coloured output (`tests/catalog/README.md`).
- **Test engine:** `TestEngine::slow` held every call on the connection, not only the slow interface's, and `go_offline` did not end a call held by a delay. An app without the default model was told its name in the refusal; it is told "the default chat model".
- **Conformance:** `wire.token_type` also sends `"token":null`.
- **Tests:** 39 new catalog entries as generation 8, among them reference models of the lenient decoders, the client's routes and the test engine's SQL, engines with one defect each against the conformance checks, and the cost of a frame in time and memory. Three more bugs are open and their tests ignored (`tests/catalog/test-failures.md`): a schema two apps declare, a temperature that is not a number, a value quoted across two log lines.
- **Engine:** move `SDK_REF`. Refuse a `null` token (reading frames with `lenient::decode_client` does), and name no model in a refusal for the default one. Make the socket's directory under `/tmp` owned by the user and closed to others; the client now refuses a socket another user serves. Decide who owns a schema two manifests declare.
- **Window:** move `SDK_REF`. A raw `call` that opens a subscription has it closed at once: use the typed subscribe calls. Nothing else to change.

## Unreleased: remote model providers with the person's own key (needs-master)

**Wire:** additive; the protocol stays at version 0. Three `models` methods, shell only: `models.providers {}` answers `providers [ModelProvider]`; `models.provider_add { name, key?, format, url, secret }` answers `provider ModelProvider`; `models.provider_remove { id }` answers `done {}`. `format` is `chat` or `messages`. New error codes `provider_not_found` and `provider_refused`. New fixture lines in `models.jsonl` (ids 210 to 217). See `docs/interfaces/models.md`, Remote providers.

- **Proto:** `isonomic_proto::providers` (`ModelProvider`, `AddProvider`, `RemoveProvider`, `ProviderFormat`, `ProviderState`). The key travels as a `ConnectionSecret`: redacted `Debug`, fixed-text decode errors. `Call::installs_models` covers the three calls, so `proto::auth` refuses them to every app token.
- **Client:** `client.models().providers()`, `add_provider(..)`, `remove_provider(id)`.
- **Test engine:** keeps providers in memory and calls nothing; one added is `ready` with the remote model `<id>/chat-remote`, and remote models are on from then.
- **Conformance:** `models.provider_unknown`.
- **Engine:** answer the three methods. Check the key by listing the provider's models, keep it in the key store only, list the models as `remote` under `<provider id>/<model id>`, and serve `models.stream` and sessions on them for callers whose manifest has `remote: true`.
- **The window:** Settings lists providers, adds one (a name, a format, a base URL and the pasted key) and removes one. Show `provider_refused` messages as given. Never keep or log the key.
- **Chat and other apps:** nothing to call. With `remote: true` in the `models` capability, `models.list` carries the remote models; name one in `sessions.create { model }` or `models.stream`.

## Unreleased: test campaign generation 7, and the bugs it found

**Wire:** no new method, reply, event or field, and no fixture line edited. Four lines were added to `fixtures/v0/system.jsonl`: the codes `unknown_subscription`, `hello_required`, `unsupported_version` and `internal` had no fixture line, so nothing froze their spelling. The client refuses three more answers, and one conformance check changed what it stores.

- **`cargo xtask frozen-fixtures`, the gate of rule 1:** it read git's default comparison, which prints no removed line for a file that was moved or renamed (also with a line edited on the way), for a file git takes for binary (a NUL byte, or a `.gitattributes` the change itself brings with `binary` or `-diff`), or under a colour or diff driver set in the configuration; and it took a removed line that starts with `--` for a file header. Each let a change take a fixture line away with the check green. The comparison is now asked for as text, line by line, with renames, colours, drivers and conversions off (`xtask/src/fixtures.rs`), and a line that was only added to never shows as removed.
- **Client, an answer about something else:** `logs` answered with another service's lines, `agents().preset` with another preset, and the shell's `agents().approvals(Some(app))` with an approval waiting in another app are `ClientError::UnexpectedReply`. Generation 6 left these three out. `crates/client/tests/reply_kinds.rs` also answers each of the client's 61 typed calls with every result in the fixtures: each takes exactly one kind of reply.
- **Conformance, a second run:** `agents.model_rules` stored its two presets as version 1 every time, so every run after the first on one engine failed (`must be greater than the stored version`). It now stores one version above what the engine holds. `docs/conformance.md` lists the checks in the order they run.
- **`Manifest::validate`, a manifest as large as a frame:** the check for a kit named twice searched the kits before it for each kit: 1.5 s for 19,200 kits, and most of a minute for what one `apps.grant` frame can carry. It is a set now, and takes time in proportion.
- **Line ends:** `.gitattributes` pins every text file to line feeds. A checkout that converted them changed the bytes of the word list, which is held to a digest.
- **Documents:** `docs/interfaces/system.md` names `hello_required`, `unsupported_version` and `internal` (`internal` was in no document). `docs/interfaces/agents.md` says what a refused `presets.put` does today.
- **Tests:** 22 new catalog entries as generation 7: the gate, any key order, escapes and white space in every fixture, the documents against the fixtures, events and tokens against reference models, preset text of any kind, one client on many runtimes, conformance over a connection that keeps dropping. One more bug is open and its test ignored: a refused `presets.put` is stored over the working preset and takes a version (`testkit.presets.refused_put_changes_nothing`).
- **Engine:** move `SDK_REF`. Answer `system.logs` with the service name asked for, `presets.get` with the preset asked for, and the shell's `approvals.list { app }` with that app's approvals only; an engine that echoes what it was asked passes unchanged. The conformance checks can now be run again on an engine that already ran them. Decide, with the harness, what a refused `presets.put` leaves behind (`tests/catalog/test-failures.md`).
- **Window:** `Client::logs`, `agents().preset` and `agents().approvals(Some(app))` can now answer `UnexpectedReply`. Until the open bug is settled, read the stored version with `presets.get` before storing a preset again after a refusal.
