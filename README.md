# isonomic-sdk

The one contract between the Isonomic window and the Isonomic engine, over a Unix socket (a named pipe on Windows).

| Crate | What it is |
| --- | --- |
| `isonomic-proto` | Versioned wire types. Wire format v0 is length-prefixed JSON, so traffic is readable. Manifests, capability tokens and the shared capability check. Also the rule for where a Capsule and its socket (or pipe) live. |
| `isonomic-client` | Async client: one multiplexed connection, reconnect, a live status view that callers await instead of polling, subscriptions, and the token-scoped `AppClient` an app is given. |
| `isonomic-testkit` | An in-memory engine that speaks the real protocol and enforces tokens, with a scriptable fake per interface, for tests. |
| `isonomic-conformance` | The contract as checks against any engine connection. The testkit passes them here; the engine runs them against its own socket. |
| `isonomic-device-link` | Encrypted connections between one person's engines: QUIC dialled by key, discovery on the local network, the handshake that admits only the person's own devices, and the services on a connection. An in-process network for tests. Nothing else here depends on it. |
| `isonomic-reports` | Problem reports: format 1, the scrubber and the service-log filters the window and the engine share. Builds without Isonomic UI. |
| `isonomic-words` | The recovery kit's standard 2048-word list (pinned by its published SHA-256) and the entry checks: `is_word`, `completions`, `complete` and the 24-word checksum `check`. Shared by the window and the engine. Builds without Isonomic UI. |
| `isonomic-app` | The `App` trait every first-party app implements, the `AppContext` it is given, registration for the window, and a headless test host. The only crate that depends on Isonomic UI. |
| `examples/hello-app` | The smallest app: lists its models and streams one reply, tested in a headless window. |

## Docs

- `docs/guide/build-an-app.md`: the manifest, the trait, the scoped client, testing, registering in the window.
- `docs/interfaces/<name>.md`: every method, event and error, with real JSON. `docs/interfaces/link.md` is the device link and the remote caller.
- `docs/reports.md`: the problem-report format and what never goes in a report.
- `docs/conformance.md`: the checks every engine must pass, and how to run them.
- `docs/versioning.md`: what may change without a version bump, and how fixtures freeze the rest.
- `docs/CHANGELOG.md`: what each change means for the engine and the window.
- `docs/status.md`: what is built and every decision, newest first.

The SDK's original spec is `isonomic-desktop/docs/architecture/sdk/spec.md`.

## Develop

```
cargo fmt --all
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

`isonomic-capsule` and `isonomic-desktop` use this repo as a sibling checkout (`../isonomic-sdk`). Their CI checks it out at the commit in their `SDK_REF` file.

This repo pins Isonomic UI the same way: a sibling checkout (`../isonomic-ui`) at the commit in `UI_REF`, the one UI pin for every app. `isonomic-app` re-exports it as `isonomic_app::ui`, so apps and the window take components from the SDK and never depend on isonomic-ui themselves. Only the app crate and the example need it; the engine builds `proto`, `client` and `testkit` without it. On Linux, GPUI needs the system packages listed in `.github/workflows/ci.yml`.

The proto depends on `harness-core` from the public `isonomic-harness` repo, pinned by commit in the workspace `Cargo.toml`, for the agent session event types it re-exports. Cargo fetches it over HTTPS, so a build needs no key or account. A repository that builds with the proto and also names the harness must use exactly the same URL and `rev`, or cargo builds two copies whose types do not match.
