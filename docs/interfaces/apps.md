# `apps` interface

Shell only. Records a first-party app's approved manifest and issues the capability token the app's calls carry. An app token calling `apps.*` is refused with `capability_denied`.

## `apps.grant`

Params: `{ manifest }`. Reply: `granted { app, token }`.

```json
{"type":"request","id":10,"method":"apps.grant","params":{"manifest":{"id":"com.isonomic.hello","name":"Hello","version":"0.1.0","icon":"sparkle","capabilities":{"models":{"any":true}}}}}
{"type":"response","id":10,"result":{"granted":{"app":"com.isonomic.hello","token":"tok-hello-1"}}}
```

Granting the same app again replaces its manifest and keeps its earlier tokens valid. Tokens are meant to survive an engine restart (requested of the engine; see `docs/status.md`).

A revoked token's calls answer `unknown_token`, and an engine stops the streams it opened. Each ends with its last event: a model stream with its last chunk (`stop: cancelled`), a session stream with `session_ended` (`reason: revoked`), any other stream (events, live queries, downloads) with `subscription_ended` (`reason: revoked`); see `docs/interfaces/subscriptions.md`. In the test engine, `TestEngine::revoke_all()` revokes every token and ends their streams so. Granting an app again with a manifest that no longer lets it read a schema ends its live queries there with `access_lost`.

## The manifest

| Field | Meaning |
| --- | --- |
| `id` | Reverse-DNS, at least three parts: `com.isonomic.chat` |
| `name`, `version`, `icon` | Display name, `major.minor.patch`, an icon name from the Isonomic UI set |
| `capabilities` | What the app may reach; absent means denied (below) |
| `schemas` | SQL schemas the app creates and owns: `[{"name":"chat"}]` |

A schema name starts with a lowercase letter, has only lowercase letters, digits and underscores, and is at most 63 bytes. `public`, `information_schema`, `isonomic` and names starting `pg_` or `isonomic_` are the engine's and may not be declared or listed. An app names each schema once. A schema belongs to the first app granted with it: `apps.grant` refuses another app's manifest that declares it (`Manifest::check_owners`), while the owner may be granted again. Ownership lasts as long as the schema exists, also after the owner's grant is revoked.

| Capability | Shape | Grants |
| --- | --- | --- |
| `sql` | `{"schemas":["other_app"]}` | Read access to other apps' schemas (its own are implied) |
| `models` | `{"any":true}` or `{"ids":["chat-small"],"remote":true}` | The named models, or any; remote providers only with `remote` |
| `connections` | `[{"provider":"calendar"}]` | Linked accounts of those providers |
| `egress` | `["example.com"]` | Outbound HTTP to those hosts, once the user approves |
| `blobs` | `{"max_bytes":10485760}` | The blob store, up to that size per blob |
| `agents` | `{}` or `{"kits":["files","web"]}` | Its own agent sessions, presets and artifacts (`docs/interfaces/agents.md`). `kits` names the tool kits the app may ever be offered; one it does not name is never granted, and what it held for a kit a later manifest drops is ended. Each kit is named once, and never empty (`docs/interfaces/permissions.md`) |

## Errors

| Code | When |
| --- | --- |
| `invalid_manifest` | The manifest breaks a rule in `Manifest::validate`, or declares a schema another app owns |
| `capability_denied` | An app token called a shell-only method, or a method its manifest does not allow |
| `unknown_token` | The token was never issued or was revoked |

```json
{"type":"response","id":11,"error":{"code":"invalid_manifest","message":"version \"1.2\" is not major.minor.patch"}}
{"type":"response","id":12,"error":{"code":"capability_denied","message":"app com.isonomic.hello may not call system.shutdown"}}
```
