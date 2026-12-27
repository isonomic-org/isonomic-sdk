# `makers` interface

Shell only: who makes a model or a connector. One maker record serves both catalogues, so a company's name, links and logo permission are kept once: the `maker` of a model's facts (`docs/interfaces/models-catalogue.md`) and of a connector's (`docs/interfaces/connections-catalogue.md`) are ids in the same list. `proto::auth` refuses the call to every app token. Every example is a frozen fixture in `crates/proto/fixtures/v0/makers.jsonl`.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `makers.get` | `{ id }` | `maker Maker`, or `not_found` for an id the engine does not know |

`models.maker` answers the same record for a model's maker and stays for windows older than `makers.get`. An engine older than `makers.get` answers `unknown_method`: the window then asks `models.maker` for a model's maker, and shows a connector's maker id as given.

```json
{"type":"request","id":952,"method":"makers.get","params":{"id":"test-lab"}}
{"type":"response","id":952,"result":{"maker":{"id":"test-lab","name":"Test Lab","parent":"test-group","links":[{"type":"website","url":"https://lab.example"},{"type":"code","url":"https://code.example/test-lab"},{"type":"hub","url":"https://models.example/test-lab"}],"logo":{"permission":"open_terms","terms":"https://lab.example/brand"}}}}
{"type":"request","id":953,"method":"makers.get","params":{"id":"no-such-lab"}}
{"type":"response","id":953,"error":{"code":"not_found","message":"no maker no-such-lab"}}
```

## Shapes

- **`Maker`**: `id` (stable; the key of the window's logo image), `name`, `parent?` (the id of the maker it belongs to, which `makers.get` answers too), `links?` and `logo?`.
- **`links`**: `[{ type, url }]`: `website`, `code` (its repositories), `hub` (its page on the model hub), or a word a newer engine adds; the window draws a button for the types it knows.
- **`logo`**: `{ permission, terms? }`. `permission` is `granted` (the maker said yes), `open_terms` (its published terms allow it), `not_asked` or `refused`; an unknown word decodes as `unrecognized`. `terms` is the maker's page for its marks. The window keeps the images, keyed by maker id, and shows one only for `granted` or `open_terms` (`Maker::shows_logo`); otherwise, or with no `logo`, it draws the maker's monogram.

In Rust the types live in `proto::makers` (`Maker`, `MakerLogo`, `LogoPermission`, `Link`, `GetMaker`); `proto::models` re-exports them, so code that names them there still builds.

## Client and testing

`client.makers().get(id)`. Apps' clients have no such method. In the test engine `models().add_maker(Maker)` sets what both `makers.get` and `models.maker` answer for its id; any other id is `not_found`. The conformance check `connections.catalogue` asks `makers.get` for every maker a connector names.
