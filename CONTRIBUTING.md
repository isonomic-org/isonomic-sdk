# Contributing to isonomic-sdk

## Design rules

1. **The wire format is frozen by fixtures.** Every message shape is a line in `crates/proto/fixtures/v<version>/`. Add lines freely; never edit one (CI refuses). A file nearing the size limit goes on as `<interface>-2.jsonl`; a line may move there unchanged. Changing a shape means a protocol version bump and a maintainer's approval. See `docs/versioning.md`.
2. **No engine or window code here.** Types, the client, the test engine, and the app crate. Only `crates/app` and `examples/` may depend on Isonomic UI; `proto`, `client`, `testkit` and `conformance` must build without it.
3. **No polling.** The client publishes changes on a watch; callers await them.
4. **Hermetic tests only.** No socket, no engine binary, no network: use the test engine.
5. **Small files.** Every source and doc file stays under 20 KB.
6. **Names.** `ISONOMIC_` for environment variables, `com.isonomic.` for identifiers.
7. **Tokens everywhere.** Every app call carries its token; the testkit refuses what the manifest does not allow, through the same `proto::auth` check the engine uses.
8. **Every interface change** gets fixtures, a `docs/interfaces/<name>.md` update and a `docs/CHANGELOG.md` entry.

## Pull requests

- Branch from main and open a pull request with one topic. Required checks: "rust / fmt, clippy, test (ubuntu-latest)" and "rust / file sizes and names".
- Before pushing: `cargo fmt --all`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-features`. `rust-toolchain.toml` pins the toolchain CI runs; keep it in step with `ci.yml`.
- Never commit secrets, keys or tokens. Report a security problem as `SECURITY.md` describes.

## Licence

- This repository is licensed GPL-3.0-or-later. Keep `LICENSE` unmodified, keep `license = "GPL-3.0-or-later"` in every `Cargo.toml`, and start every new source file with `Copyright 2026 Anud Inc.` and `SPDX-License-Identifier: GPL-3.0-or-later`. Keep existing copyright and licence notices.
