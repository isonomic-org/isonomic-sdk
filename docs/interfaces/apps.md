# `apps` interface

Shell only. Records a first-party app's approved manifest and issues the capability token the app's calls carry. An app token calling `apps.*` is refused with `capability_denied`.

## Who is the shell

The shell is the window, and the engine knows it by where it connected, not by a missing token. The engine listens in two places (`proto::locate`):

| Endpoint | Unix | Windows | Who connects | A call without a token |
| --- | --- | --- | --- | --- |
| Window | `window_socket(root, uid)` (`run/window.sock`) | `window_pipe(root)` | The window alone | The shell's |
| Engine | `engine_socket(root, uid)` (`run/engine.sock`) | `engine_pipe(root)` | Apps that open a connection of their own | Refused with `capability_denied`, whatever it calls |

On either one, a call with an app token is that app's. The apps linked into the window share the window's connection, each call under its own token.

The window endpoint, like the engine socket, is reachable only by processes of the same user. It keeps apps that connect through the engine endpoint from acting as the window.

- **Engine:** listen on both, each the user's only, made as the engine socket is (on Windows, first instance only and local clients only). Take a call without a token as the shell's only on the window endpoint, and answer one on the engine endpoint with `capability_denied`.
- **Window:** connect to the window endpoint: `unix_connector(locate::window_socket(root, uid))`, or `pipe_connector(locate::window_pipe(root))` on Windows. The connector checks that the process serving it runs as this user before it sends a byte. There is no fallback to the engine endpoint: when the window endpoint is missing, the engine is away, and the client keeps retrying as it does for any engine that is away.

```json
{"type":"request","id":230,"method":"apps.grant","params":{"manifest":{"id":"com.isonomic.hello","name":"Hello","version":"0.1.0","icon":"sparkle"}}}
{"type":"response","id":230,"error":{"code":"capability_denied","message":"a call on an app's connection must carry the app's token"}}
```

A client subscribes to the shell's status on every connection (`system.subscribe`, without a token), which fills `live().system` and `connections().changes()`. On the engine endpoint that call would be refused, so a client there starts with `Options::for_app(name)` (`shell_status: false`): it sends nothing on connecting but `hello`, and every call after carries its token. On it `live().system` stays `None` and `connections().changes()` stays empty; an app linked into the window (`client().scoped(token)`) sees the window's.

In the testkit, `TestEngine::connector()` and `client()` connect as to the window endpoint; `app_connector()` connects as to the engine endpoint, and `app_client(manifest)` (`app_client_on(runtime, manifest)` from a UI test, whose executor is not Tokio) is a client scoped to a fresh token on one of those, started with `Options::for_app`.

## An app never names a workspace

No SDK type gives an app a workspace id, and no app call takes one. The app's token carries the scope: the Host, the program on one computer that serves this contract (the engine, elsewhere in these docs; not the agent host of `docs/interfaces/agents.md`), works out from the token what a call reaches. A new type or method keeps it that way.

Workspaces are not on the wire yet. Until they are, settings keys under `workspace.` stay reserved (`docs/interfaces/settings.md`).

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
| `wallet` | `{}` | Asking the person to approve calls on the chain, and waiting for the answer to its own asks (`docs/interfaces/wallet.md`). Never the balance, a key or another app's asks |
| `documents` | `{}` | Its own shared documents, opened as replicas and kept in step (`docs/interfaces/documents.md`). Needs `blobs` too, which carry the snapshots |
| `memory` | `{}` or `{"user":true}` | Its own memory scope; with `user`, also the person's memories, which every app granted them shares (`docs/interfaces/memory.md`) |

## Errors

| Code | When |
| --- | --- |
| `invalid_manifest` | The manifest breaks a rule in `Manifest::validate`, or declares a schema another app owns |
| `capability_denied` | An app token called a shell-only method, or a method its manifest does not allow; or a call without a token on a connection that is not the window's |
| `unknown_token` | The token was never issued or was revoked |

```json
{"type":"response","id":11,"error":{"code":"invalid_manifest","message":"version \"1.2\" is not major.minor.patch"}}
{"type":"response","id":12,"error":{"code":"capability_denied","message":"app com.isonomic.hello may not call system.shutdown"}}
```
