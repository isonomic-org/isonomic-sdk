# SDK: status, earlier entries (3)

Moved from `docs/status.md` to keep it under the size limit. Newest first. Older still: `docs/status-archive-2.md`.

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
