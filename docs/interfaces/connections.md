# `connections` interface

Shell only: the tool servers the person connects in Settings. A connection is a remote server the engine reaches at a URL, a local one it starts as a command, or a built-in one the engine runs itself over a service's own API. The engine owns them: it mints their ids, keeps their sign-ins and secrets, and offers their tools to agent sessions. `proto::auth` refuses every method here to every app token, whatever its capabilities. Every example is a frozen fixture in `crates/proto/fixtures/v0/connections.jsonl`.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `connections.list` | `{}` | `connections [Connection]` |
| `connections.add` | `{ name, key?, server, secret? }` | `connection Connection` |
| `connections.sign_in` | `{ id }` | `sign_in { url }`: the page to open in the person's browser. The outcome arrives as a `connection` event |
| `connections.remove` | `{ id }` | `done {}`. The engine stops the server and forgets its sign-in and secret |
| `connections.tools` | `{ id }` | `connection_tools [{ name, description }]` |
| `connections.catalogue` | `{}` | `connectors [CatalogueConnector]`: what the engine offers to connect, `docs/interfaces/connections-catalogue.md` |

```json
{"type":"request","id":171,"method":"connections.add","params":{"name":"Design files","key":"design","server":{"kind":"remote","url":"https://tools.example.com/api"}}}
{"type":"response","id":171,"result":{"connection":{"id":"conn-1","name":"Design files","key":"design","server":{"kind":"remote","url":"https://tools.example.com/api"},"state":"needs_sign_in","tools":0}}}
```

## Shapes

- **`Connection`**: `id` (the engine's, stable), `name` (shown to the person), `key` (the window's own catalogue key, which picks the logo; the engine keeps it as given), `server`, `state`, `error` (with `failed`: plain words to show as given) and `tools` (how many it offers once ready).
- **`server`**, tagged by `kind`:
  - `{ "kind": "remote", "url" }`;
  - `{ "kind": "local", "command", "args": [] }`;
  - `{ "kind": "builtin", "connector" }`: see below.
  - A kind from a newer engine decodes as `Server::Unrecognized`, so a list never fails over one.
- **Built-in servers.** Some services offer no tool server of their own, only an API; the engine serves their tools in process, behind the same sessions, approvals, caps and events as any other connection.
  - `connector` is the catalogue key of the connector to run: words of lowercase letters and digits joined by single dashes, `[a-z0-9]+(-[a-z0-9]+)*` (`proto::connections::is_connector_key` checks the shape). It is not free text and holds no address, command or credential.
  - **Engine:** refuse a `connector` that is no catalogue key, or one its catalogue does not hold, with `bad_request`, and add nothing. Otherwise treat it like any connection: the same `name`, `key` and optional `secret` on `connections.add`; `needs_sign_in` when the service wants a browser sign-in (then `connections.sign_in` works as for a remote server), `ready` once its tools are available; the same `connection` events and `connections.tools`.
  - **Window:** offer built-in connectors from its own catalogue, sending the connector's key as `connector` (and usually as `key` too, which picks the logo). It shows such a connection by `name` and logo like any other, with no address or command to show; where a remote one shows its URL, a built-in one shows that it is built in.
  - An older client decodes the kind as `Server::Unrecognized`, so its lists and events keep working; it shows such a connection by `name` and `state` only.
```json
{"type":"request","id":218,"method":"connections.add","params":{"name":"Calendar","key":"calendar","server":{"kind":"builtin","connector":"calendar"}}}
{"type":"response","id":218,"result":{"connection":{"id":"conn-4","name":"Calendar","key":"calendar","server":{"kind":"builtin","connector":"calendar"},"state":"needs_sign_in","tools":0}}}
{"type":"request","id":221,"method":"connections.add","params":{"name":"Mail","server":{"kind":"builtin","connector":"no-such-service"}}}
{"type":"response","id":221,"error":{"code":"bad_request","message":"no built-in connector no-such-service"}}
```
- **`state`**:
  - `needs_sign_in`: call `connections.sign_in`.
  - `connecting`.
  - `ready`: its tools are available.
  - `failed`: see `error`.
  - A newer state decodes as `unrecognized`.
- **Credentials go only in `secret`.** A server's `url` is shown in replies, events and logs, so it must never hold a user name, password or key (no userinfo, no key in the query).
- **`secret`**: a bearer token or API key the person pasted, for a server that takes one instead of a browser sign-in. `ConnectionSecret`'s `Debug` prints `[secret]`, and its `Deserialize` refuses a malformed value in fixed text, never quoting it. Its `Serialize` is transparent, as the wire needs: never log a call as JSON. No reply ever carries a secret back.

## Changes

The engine sends a `connection` event, carrying the whole `Connection`, whenever one changes state: a sign-in that ends, a server that drops or recovers. It goes to the shell on its status subscription (`system.subscribe`), beside `service_status`, so the window needs no other subscription. An older client skips the event kind.

```json
{"type":"request","id":174,"method":"connections.sign_in","params":{"id":"conn-1"}}
{"type":"response","id":174,"result":{"sign_in":{"url":"https://tools.example.com/authorize?client_id=isonomic&state=4f2c"}}}
{"type":"event","subscription":7,"event":"connection","data":{"id":"conn-1","name":"Design files","key":"design","server":{"kind":"remote","url":"https://tools.example.com/api"},"state":"ready","tools":12}}
```

The client folds these events into `client.connections().changes()`, a watch of the newest state per id. `remove(id)` takes the id out of it once the engine answers, since no event says a connection is gone. It is emptied when the connection to the engine drops; call `list()` again after a reconnect.

## Errors

| Code | When |
| --- | --- |
| `capability_denied` | Any app token |
| `connection_not_found` | `sign_in`, `remove` or `tools` with an id the engine does not hold |
| `sign_in_failed` | The engine could not start a sign-in: a server with no browser sign-in, or one that did not answer. Plain words to show as given |
| `bad_request` | A blank name, a server kind the engine does not know, or a built-in `connector` its catalogue does not hold or that is no catalogue key |

## Client

`client.connections()` gives `list()`, `catalogue()`, `add(AddConnection)`, `sign_in(id) -> SignInStarted`, `remove(id)`, `tools(id)` and `changes()`. Apps' clients have no such method.

## Testing

The test engine keeps connections in memory and touches no network. `add` answers `needs_sign_in` for a remote or built-in server without a secret and `ready`, with no tools, otherwise. A built-in server must name a connector the test declared with `set_connectors`; none is known at first, and any other answers `bad_request`. `sign_in` of a remote or built-in one answers `SIGN_IN_PAGE` followed by the id (`http://127.0.0.1/sign-in/<id>`), then publishes the connection `ready`. A local one answers `sign_in_failed`. `remove` and `tools` refuse unknown ids.

`TestEngine::connections()` gives `list()`, `secret(id)` (what the shell sent), `set_state(id, state, error)` (published as an event), `set_tools(id, tools)`, `set_connectors(keys)` (the catalogue keys a built-in server may name) and `fail_sign_ins(Some(message))` (later sign-ins end `failed` with it). `hold_sign_ins(true)` makes later sign-ins answer their page and publish nothing, as when the person closes it; `false` ends that. `insert(request, state, error)` seeds a connection as if added earlier, with no call, and gives its id: fifty of them for a long list, or one `ready` that `set_state(id, needs_sign_in, None)` then expires, to reconnect with `sign_in` under the same id.

`TestEngine::fail_next(method, error)` makes the next call of any method (`connections.add`, `connections.sign_in`, `connections.remove`, `models.remove`, `models.download_cancel`, ...) answer `error` and do nothing; the call after it is answered as usual. Errors queue, one per call. It panics on a method the wire does not have. Wait for `client.live()` to hold a system snapshot before expecting events: that is when the status subscription is open.
