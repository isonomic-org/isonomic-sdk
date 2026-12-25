# Conformance: the `remote` group

Moved from `docs/conformance.md` to keep it under the size limit.

`run_remote(connector, roles)` runs apart from `run`, against the engine reached as another of the person's devices: `connector` opens a `wire` stream that the engine serves as `Caller::Remote` for a device it gives `roles` (`docs/interfaces/link.md`). The engine runs it twice, with no roles and with `control`.

| Check | What it proves |
| --- | --- |
| `remote.status` | `system.status` answers any connected device |
| `remote.allow_list` | Every fixture call the allow-list (`proto::remote`) refuses for these roles answers `device_not_allowed`: shell-only and window-only calls, app calls, and the calls of a role the device lacks |
| `remote.no_token` | A request that carries an app token answers `device_not_allowed`, whatever the token |
| `remote.no_shutdown` | `system.shutdown` from a device is refused; last, so an engine that obeys it fails nothing else |

The test engine passes it through `TestEngine::remote_connector`; served as the shell instead, it fails `remote.allow_list`.

