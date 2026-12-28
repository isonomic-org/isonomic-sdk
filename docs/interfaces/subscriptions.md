# How a subscription ends

Every subscription (a live query, an `events` subscription, a `settings` subscription, a model download, the shell's status subscription, a session stream, a model stream) ends in one of these ways. Every example is a frozen fixture in `crates/proto/fixtures/v0/`.

- **Its own last event.** A model stream's chunk with `stop`, a download's event with `outcome`, a session stream's `session_ended`.
- **The caller unsubscribes** (or cancels a model stream). The answer is `unsubscribed {}` (or `cancelled {}`); no other end is sent.
- **The engine ends it:** `subscription_ended { reason }`, the subscription's last event. Nothing follows on it.
- **The connection drops.** No event; the client ends every stream it had on the connection.

```json
{"type":"event","subscription":41,"event":"subscription_ended","data":{"reason":"access_lost"}}
{"type":"event","subscription":42,"event":"subscription_ended","data":{"reason":"revoked"}}
{"type":"event","subscription":43,"event":"subscription_ended","data":{"reason":"engine_shutdown"}}
{"type":"event","subscription":44,"event":"subscription_ended","data":{"reason":"other"}}
{"type":"event","subscription":62,"event":"subscription_ended","data":{"reason":"behind"}}
```

| `reason` | When |
| --- | --- |
| `revoked` | The token it was opened under was revoked. Open it again only under a new token |
| `access_lost` | The caller may no longer read what it follows: an approved manifest no longer lists the schema a live query reads, say. Open it again only if the manifest allows it again |
| `engine_shutdown` | The engine is shutting down; the connection drops next. Open it again after reconnecting |
| `behind` | The engine dropped events the subscriber had not taken yet (a `shared` copy or a shared document's replica, say). Read or open it again for the current state |
| `other` | Any other reason. A reason a client does not know decodes as `other` |

An engine sends `subscription_ended` for any kind of subscription, with two exceptions that have an end of their own. A model stream it stops ends with its last chunk, `stop: cancelled`, whatever the reason (a revoke, a shutdown). A session stream ends with `session_ended`, whose `reason` says what to do next:

| `session_ended` `reason` | Then |
| --- | --- |
| `purged` | The session is gone; do not subscribe again |
| `revoked` | The session is still there; subscribe again only under a new token |
| `access_lost` | The session is still there; subscribe again once the manifest allows it |
| any other (`unrecognized` in the client) | Treat it as a dropped connection: subscribe again from `last_seq()` after reconnecting |

```json
{"type":"event","subscription":45,"event":"session_ended","data":{"session":"s-1","reason":"revoked"}}
```

On shutdown an engine ends a session stream with `subscription_ended` (`engine_shutdown`), not `session_ended`, before connections drop. A client from before these reasons skips it, sees the connection drop and resumes from `last_seq()`, as it should; this client gives `SessionUpdate::Ended(EndReason::EngineShutdown)`: subscribe again from `last_seq()` after reconnecting. An older window reads `session_ended` with `revoked` or `access_lost` as `unrecognized` and, as its docs said for any `Ended`, does not subscribe again; that is the right outcome for a revoke, and for lost access until the manifest allows it again.

A client still reads `subscription_ended` on either kind as the end.

`subscription_ended` is additive: a client from before it skips it as an event kind it does not know, and its stream then ends when the connection does or when it unsubscribes, as before. An older client reads a `session_ended` reason it does not know as `unrecognized`.

## The client

`Subscription::ended()` gives the reason once the event has been read. `LiveQuery::changed()`, `EventStream::next()` and `SettingsStream::next()` return `None`, and their `ended()` gives the reason (`None` there after a dropped connection). `ModelStream::next()` and `DownloadStream::next()` return `Err(ClientError::Ended(reason))` and then `None`. `SessionStream::next()` returns `SessionUpdate::Ended(reason)` and then `None`; a `subscription_ended` on it with `revoked`, `access_lost` or `engine_shutdown` gives the same `Ended`, and with `other` a `None` with no `Ended`, read as a dropped connection (subscribe again from `last_seq()`). Dropping a `LiveQuery`, `EventStream` or `SettingsStream` the engine ended sends no unsubscribe. When the shell's status subscription ends, `Live::system` becomes `None` and what it told is forgotten (connection, skill and file states, `account_changes()`, `remote_state()`), as after a dropped connection, until the next connection subscribes again.

## Testing

The test engine sends these ends:

- Purging a session (`sessions.purge`) ends its streams with `session_ended` (`purged`); nothing more is sent.
- `TestEngine::revoke_all()`: every stream its tokens opened ends `revoked`; a model stream with `stop: cancelled`, a session stream with `session_ended` (`revoked`). Every end is sent, even into a full outbox.
- Granting an app again with a manifest that no longer lets it read a schema (a listed schema dropped, or the `sql` capability gone): its live queries on that schema end `access_lost`; the others go on. The test engine sends `access_lost` only for live queries.
- `TestEngine::end_subscriptions(reason)`: every open subscription ends with `reason`, the shell's too; a model stream with `stop: cancelled`, a session stream with `session_ended` for `revoked` and `access_lost`, and with `subscription_ended` otherwise (`engine_shutdown` included). Use `EngineShutdown` and then `go_offline()` to play an engine shutting down. `system.shutdown` alone ends nothing in the test engine, and `go_offline()` drops connections with no end event, like a crash.
- None of these ends is missed by a subscription answered just before it: the test engine checks again once it holds the subscription. An engine must do the same, or hold its subscriptions before it answers.
