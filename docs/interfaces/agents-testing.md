# `agents` interface: the test engine

Part of `docs/interfaces/agents.md`, kept here for size.

The testkit serves every agents call with harness-host's `MemoryHost` (at the commit the workspace pins), behind the same client API, so apps test sessions without the engine. The token check comes first, through `proto::auth`; the host then keeps apps apart exactly as the engine's does. Every granted app is first-party.

`TestEngine::agents()` scripts the engine side:

- `reply(text)` queues the model's next reply. With nothing queued it answers "OK.". `with(|host| ..)` reaches the rest of the host: `host.model.calls(..)` for tool calls, `host.model.push(..)` for any model events.
- Each call runs what it started to completion before it answers, so a scripted turn has ended by the time `sessions.send` replies. The clock moves only with `advance(ms)`, which also runs timers, timeouts and the watchdog.
- `user_action(app, session, approval)` and `answer_action(app, session, question)` mint the token the window would when the person acts; pass it to `decide`, or in `AnswerQuestion::user_action`. The rules are in `docs/interfaces/user-actions.md`.
- `disconnect(app)` and `reconnect(app)` take an app's client tools away and bring them back. A dropped connection does the same: after `TestEngine::go_offline()` every app that had called on it is gone for the host (an open client tool call leaves its session `awaiting_client`) before the client sees the connection end, and it is back with its first call on a new connection.
- `log(session)` reads the events the host stored.
- The host's own rules apply to scripted replies. The files kit replaces only a file the session read in full, so script a `read_file` before a `write_file` over one (`read_first(path)`). A reply that repeats itself is cut: `varied_text(bytes)` gives a long reply that is not. On the built-in `test` preset a session with the files kit compacts from its third turn, and the summary takes the next scripted reply: a test that runs many turns in one session starts it with `many_turns_session(&agents)`, with `many_turns_models()` in its manifest.
- `components(session)` gives the components text the session's model is given: what `sessions.create` passed, kept only where the session's model and profile get display tools, and inherited by a fork. The pinned host takes no components text yet, so the test engine keeps it beside the host.

A purged session's stream ends with `session_ended { reason: purged }` and sends nothing more.

The host keys approvals, questions and client tool calls by (session, id), so equal ids in two sessions never meet; a call naming the wrong session answers `not_found`. `proto::auth` refuses an app's `sessions.purge`, and another app's name on `approvals.list`, before the host sees the call. The shell's purge acts for the app it names: `engine.client().agents().purge(Some(app))`. The shell's purge deletes the sessions and what they own, clears the app's record and restarts its usage meter. `engine.agents().set_app_token_limit(Some(n))` gives each app a token limit to try that with (`crates/testkit/tests/agents_budget.rs`).

The conformance suite's `agents.` group runs against this host and the engine's (`docs/conformance.md`).
