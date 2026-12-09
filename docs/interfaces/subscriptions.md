# How a subscription ends

Every subscription (a live query, an `events` subscription, a model download, the shell's status subscription, a session stream, a model stream) ends in one of these ways. Every example is a frozen fixture in `crates/proto/fixtures/v0/`.

- **Its own last event.** A model stream's chunk with `stop`, a download's event with `outcome`, a session stream's `session_ended`.
- **The caller unsubscribes** (or cancels a model stream). The answer is `unsubscribed {}` (or `cancelled {}`); no other end is sent.
- **The engine ends it:** `subscription_ended { reason }`, the subscription's last event. Nothing follows on it.
- **The connection drops.** No event; the client ends every stream it had on the connection.

```json
{"type":"event","subscription":41,"event":"subscription_ended","data":{"reason":"access_lost"}}
{"type":"event","subscription":42,"event":"subscription_ended","data":{"reason":"revoked"}}
{"type":"event","subscription":43,"event":"subscription_ended","data":{"reason":"engine_shutdown"}}
{"type":"event","subscription":44,"event":"subscription_ended","data":{"reason":"other"}}
```

| `reason` | When |
| --- | --- |
| `revoked` | The token it was opened under was revoked. Open it again only under a new token |
| `access_lost` | The caller may no longer read what it follows: an approved manifest no longer lists the schema a live query reads, say. Open it again only if the manifest allows it again |
| `engine_shutdown` | The engine is shutting down; the connection drops next. Open it again after reconnecting |
| `other` | Any other reason. A reason a client does not know decodes as `other` |

An engine sends `subscription_ended` for any kind of subscription, with two exceptions that have an end of their own. A model stream it stops ends with its last chunk (`stop: cancelled` for a revoked token). A session stream ends with `session_ended`: `reason: revoked` for a revoked token, `purged` for a purged session (`docs/interfaces/agents.md`). A client should still read `subscription_ended` on either as the end.

`subscription_ended` is additive: a client from before it skips it as an event kind it does not know, and its stream then ends when the connection does or when it unsubscribes, as before. An older client reads a `session_ended` reason it does not know as `unrecognized`.

## The client

`Subscription::ended()` gives the reason once the event has been read. `LiveQuery::changed()` and `EventStream::next()` return `None`, and their `ended()` gives the reason (`None` there after a dropped connection). `ModelStream::next()` and `DownloadStream::next()` return `Err(ClientError::Ended(reason))` and then `None`. `SessionStream::next()` returns `SessionUpdate::Ended` (`revoked`, or `unrecognized` for another reason) and then `None`. The shell's status view stops changing until the next connection subscribes again.

## Testing

The test engine sends these ends:

- `TestEngine::revoke_all()`: every stream its tokens opened ends `revoked`; a model stream with `stop: cancelled`, a session stream with `session_ended` (`revoked`).
- Granting an app again with a manifest that no longer lets it read a schema (a listed schema dropped, or the `sql` capability gone): its live queries on that schema end `access_lost`; the others go on.
- `TestEngine::end_subscriptions(reason)`: every open subscription ends with `reason`, the shell's too; a model stream with `stop: cancelled`. Use `EngineShutdown` and then `go_offline()` to play an engine shutting down. `system.shutdown` alone ends nothing in the test engine, and `go_offline()` drops connections with no end event, like a crash.
