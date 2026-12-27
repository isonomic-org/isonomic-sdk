# `models` interface: the model setup

The window's list of local models to install and uninstall, what the catalogue says of each model, and who made it. Part of the `models` interface ([`models.md`](models.md)); every example is a frozen fixture in `crates/proto/fixtures/v0/models.jsonl` or `models-2.jsonl`.

| Method | Params | Reply |
| --- | --- | --- |
| `models.catalogue` | `{}` | `catalogue [CatalogueEntry]` |
| `models.remove` | `{ id }` | `done {}` |
| `models.maker` | `{ id }` | `maker Maker` |

## The list

Settings lists models and uninstalls them, and the first run lists what to install. These calls are the shell's, like the install calls of [`models.md`](models.md): `proto::auth` refuses them to every app token with `capability_denied`.

- **`models.catalogue {}`** lists every local model the engine knows for this machine, installed or not, never a remote one; the window groups them by `kind` (below), or by `capabilities` from an engine that sends no kind. It is also the first run's list to install from. A model that cannot answer on this machine (one that always reasons, where reasoning is off) is left out unless it is installed; an installed one stays, so it can be removed. Each `CatalogueEntry` is the model's `ModelDetail` (the fields of `models.info`, flattened, `state` included: `not_installed`, `downloading`, `stopped`, `ready` ...) plus:
  - `about`: one line for a list row;
  - `publisher`: who publishes it;
  - `fits`: whether this machine admits it (its memory, and whether a model that always reasons can run here, [`models.md`](models.md#models-that-always-reason)); the window labels it Recommended, or Not recommended when false;
  - `fit_reason`: why, in a sentence or two about this machine, shown as given beside the label;
  - `required_bytes`: with `fits: false` because of memory, the bytes loading it needs, to show beside the memory `fit_reason` names. When the memory gate refused the model it is the gate's number (as `insufficient_memory`'s `memory.required_bytes`), and `fit_reason` names the memory the gate found free; otherwise it is weighed against this machine's total memory, and `fit_reason` names that. Absent when it fits, when unknown, or when memory is not the reason.
  - `about`, `publisher`, `fit_reason` and `required_bytes` are absent when unknown;
  - the catalogue facts below.
- **The first run's list.** The catalogue is also the list the window's first run offers to install from: until one is chosen every entry is `not_installed`, `recommended` marks the one to start with (as `models.recommended` names), and `models.download` fetches the one chosen. `models.list` is no substitute: it answers installed models only. `kind` sorts the list (`capabilities` from an older engine). The entries come in no set order: the window sorts them (for example, `recommended` first). Models that always reason and cannot run here are not offered ([`models.md`](models.md#models-that-always-reason)).
- **`models.remove { id }`** deletes an installed local model's file, so the person can uninstall it. The model is then `not_installed`, and `models.download` fetches it again. It is refused with:
  - `unknown_model` for no such model;
  - `unsupported` for a remote model;
  - `not_installed` when its file is not on the machine;
  - `download_running` while its download runs: call `models.download_cancel` first.

```json
{"type":"request","id":161,"method":"models.remove","params":{"id":"chat-small"}}
{"type":"response","id":161,"result":{"done":{}}}
{"type":"request","id":162,"method":"models.remove","params":{"id":"chat-medium"}}
{"type":"response","id":162,"error":{"code":"download_running","message":"chat-medium is downloading; cancel the download first"}}
```

The client: `client.models().catalogue()` and `client.models().remove(id)`.

## Catalogue facts

What the engine's catalogue records of a model, beyond `models.info`: `CatalogueEntry::facts` (`ModelFacts`), flattened, so these fields sit beside the others on the wire. Every one is optional: an engine that does not know a fact leaves it out, and the window hides what it would have drawn from it (a button, a group, a line), never guessing. An engine older than these fields sends none of them, and its entries decode as before.

- `kind`: what a person looks for, and the window's group. Today `text` (chat), `search` (embeddings and rerank) and `speech` (transcription and speech detection); later `voice` (talks), `music`, `image`, `video`, `vision`, `3d`, `biology`. A string: a newer engine's kind decodes, and the window leaves out a group it has no place for. The engine lists only kinds something on this machine can run.
- `jobs`: what an app can ask of the model, the same words as `capabilities`: `chat`, `embeddings`, `rerank`, `transcription`, `speech_detection` today, and later others. Strings, like `capabilities`. An app asks for a job, never a file, so it uses whatever model the person installed.
- `maker`: the id of who trained it; `models.maker` gives the rest. A copy that someone else tuned or compressed keeps the original maker (`publisher` says who published the copy).
- `links`: the model's own addresses, `{ type, url }` each. Types: `model_card`, `website`, `code` (the source repository), `paper`, `announcement`; the window draws a button for each type it knows and leaves out the rest. A model card is the one link most models have.
- `licence_terms`: what the licence lets a person do, beside the `license` name: `{ name, url?, commercial, conditions?, excluded_regions? }`. `commercial` is `yes`, `limits` (allowed within the limits `conditions` names, in a sentence or two) or `no`; a newer word decodes as `unrecognized`. `excluded_regions` are the regions the licence grants no rights in, as it names them. The engine copies these from the licence text and never fills one in for a licence it has not read.
- `languages`: ISO 639-1 codes (`en`, `zh`) of what it reads or speaks, as its model card names them.
- `released`: the day its maker published the weights, `YYYY-MM-DD`.

```json
{"type":"request","id":850,"method":"models.catalogue","params":{}}
```

The answer, `models-2.jsonl` line 2, has one entry with every fact and one transcription model with a few.

## Makers

The maker record is shared with the connector catalogue: `makers.get` (`docs/interfaces/makers.md`) answers the same `Maker` for any id, and `models.maker` stays for windows older than it.

- **`models.maker { id }`** answers `maker { id, name, parent?, links?, logo? }` for a `maker` id from the catalogue; `not_found` for an id the engine does not know. An engine older than the call answers `unknown_method`: the window then shows the maker's id as given and no links.
  - `parent`: the id of the maker it belongs to (a lab's company), which `models.maker` answers too.
  - `links`: `{ type, url }` as on an entry: `website`, `code` (its organisation's repositories), `hub` (its page on the model hub).
  - `logo`: `{ permission, terms? }`. A maker's logo is its own even when its models are open. `permission` is `granted` (the maker said yes), `open_terms` (its published terms allow it), `not_asked` or `refused`; an unknown word decodes as `unrecognized`. `terms` is the maker's page for its marks. The window keeps the images, keyed by maker id, and shows one only for `granted` or `open_terms` (`Maker::shows_logo`); otherwise, or with no `logo`, it draws the maker's first letter on a chip.

```json
{"type":"request","id":851,"method":"models.maker","params":{"id":"test-lab"}}
{"type":"response","id":851,"result":{"maker":{"id":"test-lab","name":"Test Lab","parent":"test-group","links":[{"type":"website","url":"https://lab.example"},{"type":"code","url":"https://code.example/test-lab"},{"type":"hub","url":"https://models.example/test-lab"}],"logo":{"permission":"open_terms","terms":"https://lab.example/brand"}}}}
{"type":"request","id":853,"method":"models.maker","params":{"id":"no-such-lab"}}
{"type":"response","id":853,"error":{"code":"not_found","message":"no maker no-such-lab"}}
```

The client: `client.models().maker(id)`.

## Testing

Model setup: the catalogue is every local fake model, with the state `models.info` gives it. `describe(model, about, publisher)` sets its line and publisher. A model fits unless the memory gate refuses it (`refuse`) or its size is over the profile's total memory (the test engine does not model models that always reason); `fit_reason` says which, with the memory in GB, and `required_bytes` is what the gate asked for or the file size. `models.remove` makes a model `not_installed`. `catalogue_facts(model, ModelFacts)` sets the entry's facts; a model without them has none. `add_maker(Maker)` sets what `models.maker` answers for its id (replacing one with the same id); any other id is `not_found`. The conformance check `models.catalogue_local` asks `models.maker` for every maker the catalogue names.
