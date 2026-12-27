# `connections.catalogue`: what the engine offers to connect

Shell only, part of the `connections` interface (`docs/interfaces/connections.md`). The engine owns the list of tool servers a person can connect, each with what they read before connecting it: the window draws onboarding and Settings from it and keeps no list of its own. Every example is a frozen fixture in `crates/proto/fixtures/v0/connections-2.jsonl`.

| Method | Params | Reply |
| --- | --- | --- |
| `connections.catalogue` | `{}` | `connectors [CatalogueConnector]`, in the engine's order |

An engine older than the call answers `unknown_method`.

```json
{"type":"request","id":950,"method":"connections.catalogue","params":{}}
```

The answer, `connections-2.jsonl` line 2, has one connector with every fact and one coming soon with none.

## `CatalogueConnector`

- `key`: the stable catalogue key. Pass it as the `key` of `connections.add`; it is also the key of a product's own logo image.
- `name`: the product's name.
- `server`: where it runs, as on `connections.add` (`remote` with `url`, `local`, `builtin`); a newer kind decodes as `Server::Unrecognized`.
- `regions?`: for a server with an address per region, `[{ name, url }]` in order (`US`, `EU` ...); the person picks one, and the window sends that `url` as the `server` of `connections.add`. `server` is the first. Absent otherwise.
- `transport?`: for a remote server, `http` or `sse`, or a word a newer engine adds.
- `availability`, tagged by `state`: `available` (`connections.add` takes it), or `coming_soon` with `reason`, plain words to show as given. An unknown state decodes as `unrecognized`: show it as not available.
- The facts (`ConnectorFacts`, flattened beside the fields above). Every one is optional; the window hides what it would draw for a missing one.
  - `maker`: an id `makers.get` answers (`docs/interfaces/makers.md`).
  - `kind`: `official` (the product's own company), `community`, `reference` (the protocol project's examples).
  - `category`: the window's group, in words (`Developer tools`, `Productivity` ...).
  - `about`: one line, at most 80 characters. `description`: two or three plain sentences, with any catch.
  - `reads`, `changes`: short phrases; `changes` is what will ask for approval.
  - `sign_in`: `browser`, `browser-registered-app`, `token`, `account-address`, `none`. `sign_in_note`: a sentence to show as given.
  - `plan_needed`: `free`, or the plan in words.
  - `links`: `[{ type, url }]` with `website`, `docs`, `source`, `licence`, `privacy`.
  - `licence`: the server code's SPDX id, or words such as `hosted, closed`.
  - `status`: `generally available`, `beta`, `preview`, `archived`; absent when the maker says nothing. Show an archived one with a warning.
  - `product_logo`: `{ permission, terms? }` when the product has its own mark apart from its maker's (Gmail, Jira). The window keeps that image keyed by `key` and shows it only for `granted` or `open_terms`; otherwise it draws the maker's.

Kinds, categories, sign-in words, statuses and link types are strings, so a newer engine's words never fail to decode. In Rust the types are `proto::connections::{CatalogueConnector, ConnectorFacts, Availability, ListCatalogue}`.

## Client and testing

`client.connections().catalogue()`. In the test engine, `connections().set_catalogue(connectors)` sets what the call lists (nothing at first); it does not change what `connections.add` takes, which `set_connectors` does. The conformance check `connections.catalogue` wants each key once with a name, a reason on every connector coming soon, and every maker named answering `makers.get`.
