# The device link and the remote caller

Two of one person's computers, on one local network, find each other and connect, engine to engine. A connection carries Isonomic's own protocols only: it is not a private network, has no address range and reaches no port but its own. This first version is computers on one local network: role `control` only, approvals made at the host, no pairing (devices must already share the person's key log), no server of any kind.

The frames are in `proto::link`, the allow-list in `proto::remote`, the transport and the handshake in the `isonomic-device-link` crate. Every frame below is a frozen fixture in `crates/proto/fixtures/v0/link.jsonl`.

## Keys and discovery

- **Transport key.** An Ed25519 key in software, used only to open and accept connections. It has no authority of its own: a device record signed by the device key vouches for it.
- **Device record.** The identity library's signed statement: this transport key, for this device key, of this person, until this time (at most 7 days). The link carries it as it is (`record`, any JSON) and asks the engine, through `Membership::check`, whether it is valid: the signature verifies, the device key is current in the person's key log, the record names the transport key that dialled, and it has not expired.
- **Discovery.** On the local network only, under the service name `isonomic-link`. A device announces its transport key and addresses, nothing else: no name, no person. It announces only while its transport is open, and with `announce: false` (it only controls other hosts) it finds and dials without announcing. A key seen is not trusted until its handshake passes. `Node::nearby` publishes the keys seen on a watch.
- **No server, no port mapping.** The transport is QUIC dialled by key, built with no relay, no address lookup service and no router port mapping: it contacts no host but the devices it dials and the local network's lookup. One UDP socket per address family, no TCP listener. The socket is open only while the engine holds the transport; dropping it closes the socket.

## Handshake

The connection's application protocol is `com.isonomic.link/0`. Framing is the wire's: a 4-byte big-endian length, then JSON, at most 1 MiB. The first stream carries:

```text
caller    net.hello  { versions, kind, person, record, tip }
acceptor  net.hello  { versions, record, tip }     only once the caller's record verifies
either    net.log    { entries }                   only if the other side's tip is behind
acceptor  net.ready  { roles }   or   net.refuse { code }
```

```json
{"type":"net.hello","versions":[0],"kind":"device","person":"id-7k3m9q","record":{"envelope":"device","payload":"cmVjb3Jk","signature":"c2ln"},"tip":{"position":3,"digest":"9c1d2e"}}
{"type":"net.hello","versions":[0],"record":{"envelope":"device","payload":"aG9zdA","signature":"c2lnMg"},"tip":{"position":4,"digest":"a07b33"}}
{"type":"net.log","entries":[{"envelope":"log","payload":"ZW50cnk","signature":"c2lnMw"}]}
{"type":"net.ready","roles":["control"]}
```

- The caller speaks first. The acceptor reads one `net.hello` and says nothing about itself until the caller's record verifies. To anything else (a stranger, a frame out of turn, a frame that is not one, a hello of any `kind` but `device`) it answers one `net.refuse` and closes: no name, no person, no record. One exception: a caller that names this host's person and holds a newer key log, whose record does not verify against the host's log yet, gets the host's `net.hello`, sends its entries, and is checked against the levelled log; it is refused there if it is still not a member. The caller does the same for a host its own log does not know yet.
- Each side checks the other's record against the key the transport authenticated, so a record copied from another device is refused.
- `tip` is the newest key-log entry the sender holds (`position` from 0, `digest`). The side that is behind gets the missing entries in `net.log`; two branches of one log are a fork, refused and shown to the person, and nothing switches by itself.
- `versions` negotiates as the wire's does: the highest version both list. Only 0 exists.
- `roles` in `net.ready` is what this host lets the caller do; an empty list is a valid answer. Access is one way: pairing two computers lets neither control the other until each host says so.
- A side that refuses waits up to a second for the other to read the refusal, then closes. Each handshake frame must arrive within `Limits::handshake` (10 s).

### Refusal codes

| `code` | Meaning |
| --- | --- |
| `not_member` | The record does not verify: a bad signature, a key not in the person's log, another transport key, another person; or a hello that is not from a device |
| `expired_record` | The record has expired |
| `fork` | The two key logs are branches of one log |
| `removed` | The device key was removed from the log |
| `not_allowed` | A member this host does not take connections from now, or the host is at its limit of devices |
| `version` | No version in common, or a frame out of turn |

A code from a newer build decodes as `unrecognized`.

## Services

Every stream after the handshake starts with one `net.open` naming its service:

```json
{"type":"net.open","service":"wire"}
{"type":"net.open","service":"roster"}
```

| Service | What runs on the stream | Who may open it |
| --- | --- | --- |
| `wire` | The engine wire, its frames and fixtures unchanged, with the caller set by the link | The caller, toward the host, when the host gave it any role |
| `roster` | Device records and key-log entries | Either side, any member |

Any other stream, including an unknown service name, is closed without a word, and the connection stays up. Limits (`Limits`, targets): 8 devices connected, 16 streams open per connection, the wire's own limits on each `wire` stream. A handshake holds a place under the device limit while it runs, so handshakes at once never pass it. Each stream's `net.open` is read on its own, within the handshake wait: a stream that stays silent holds up no other.

## The remote caller

A call on a `wire` stream comes from `Caller::Remote { device, roles }`: the link sets it from the device key fingerprint the handshake proved and the roles this host's access list gives that device. A client cannot claim it or avoid it, and it is never the shell. `proto::auth::authorize` sends it to `proto::remote::authorize`, an allow-list: every call is placed in one match with no catch-all, so a new call does not build until it is placed.

| Calls | A remote caller may, with role |
| --- | --- |
| `system.status` | any |
| `sessions.create/list/open/fork/archive/rename/send/continue/cancel/subscribe/unsubscribe`, `questions.answer`, `approvals.list`, `presets.list/get`, `artifacts.get/list` | `control` |
| `blobs.put/create/write/get/info`: attachments to its own messages, and blobs that events of its sessions refer to | `control` |
| `models.list/info` (this host's own models) | `control` |
| Everything else, including `approvals.decide`, `approvals.user_action`, `sessions.purge`, `tools.*`, `presets.put`, `apps.*`, `identity.*`, `connections.*`, `permissions.*`, `files.*`, `memory.*`, `skills.*`, `settings.*`, `account.*`, `questions.user_action`, `sql.*`, `events.*`, `blobs.delete`, the model install, provider, usage and remote-switch calls and the other `system.*` calls | never |

```json
{"type":"response","id":301,"error":{"code":"device_not_allowed","message":"device 4f2a91c7e0b3d5a8 may not call identity.get"}}
{"type":"response","id":302,"error":{"code":"device_not_allowed","message":"device 4f2a91c7e0b3d5a8 may not send an app token"}}
{"type":"response","id":303,"error":{"code":"model_not_local","message":"model hosted-large is not on this computer"}}
```

- **`device_not_allowed`**: a call the allow-list refuses for the device's roles, and every request on a `wire` stream that carries an app token, answered before the token is looked up (`remote::token_refused`): a device cannot borrow an app's capabilities, nor learn whether a token is live.
- **`model_not_local`**: a session a remote caller drives would run on a model that is not on this computer (`authorize_model` refuses remote models for a remote caller). Nothing was changed.
- **Session scope**, the engine's: each access-list entry names the apps whose sessions that device sees and drives. For a session of such an app the remote caller is its owner for the calls above and nothing else; it never holds the app's other capabilities. A session it creates belongs to that app, so it shows in the window like any other. Sessions of other apps do not exist for it. The test engine gives a `RemotePeer` one app (`app`); with none, its session calls are refused.
- **Status**, the engine's: to a remote caller `system.status` answers the engine's state, nothing of its services' logs.
- Approvals stay at the host: `approvals.decide` from another device needs a signed device approval, which this version does not carry.

## In tests

- `isonomic_device_link::fake::FakeNetwork` joins transports in one process; `FakeRoster` stands in for the identity library with a key log of plain entries and unsigned records. Two nodes find each other, connect, and carry a `wire` stream into a `TestEngine` with `TestEngine::serve_remote`, with no socket.
- `TestEngine::remote_connector(RemotePeer)` reaches the test engine as a device, with no link.
- The conformance group `remote` (`isonomic_conformance::run_remote`) checks an engine reached as a device: every fixture call the allow-list refuses for the device's roles answers `device_not_allowed`, and so does a request with an app token.
- The QUIC transport's own test opens real sockets, so it is outside the hermetic suite: `cargo test -p isonomic-device-link -- --ignored`.
