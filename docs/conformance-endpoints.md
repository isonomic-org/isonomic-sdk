# Conformance: the engine endpoint

Moved from `docs/conformance.md` to keep it under the size limit.

`run` takes the window's connector alone. An engine that serves both endpoints (`docs/interfaces/apps.md`, "Who is the shell") runs `run_endpoints(window, engine)` instead: every check of `docs/conformance.md` on the window endpoint, then `ENDPOINT_CHECKS` on a connection opened as an app opens one, to `locate::engine_socket` (`engine_pipe` on Windows):

- `endpoints.tokenless_refused`: `system.status`, `apps.grant` and `models.list` without a token are each refused with `capability_denied`.
- `endpoints.token_carried`: an app's token, granted on the window endpoint, works there for what its manifest allows and is refused `system.status`.

`crates/conformance/tests/testkit.rs` runs them against the testkit, and against an engine whose two endpoints both speak for the shell, which must fail `endpoints.tokenless_refused`.
