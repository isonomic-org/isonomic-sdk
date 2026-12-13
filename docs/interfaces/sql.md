# `sql` interface

An app's own data in the Capsule's database: query and change it with typed rows, run several statements as one transaction, and keep live queries whose result the engine pushes whenever it changes. Chat's thread list, projects and settings live here. Every example is a frozen fixture in `crates/proto/fixtures/v0/sql.jsonl`.

Needs the `sql` capability. An app owns the schemas its manifest declares (`schemas`) and may read and write them; it may only read the other apps' schemas listed under `capabilities.sql.schemas`. A call runs in `schema`, or in the app's first own schema when `schema` is absent. The shell must name a well-formed schema and may use any. `proto::auth::authorize_schema` makes this decision for the engine and the testkit alike.

**Listed schemas are read-only, whatever the method.** `sql.execute` and `sql.batch` on a schema the app lists but does not own are refused. `proto::auth::schema_access` gives the schema and its `SchemaAccess`: `ReadWrite` for the app's own schemas and for the shell, `ReadOnly` for a listed schema. The engine runs every app call under that app's own database role (its own schemas read and write, its listed schemas read only), sends it as one prepared statement (never several statements in one string), and resets the session's state between calls. It opens every `ReadOnly` call's transaction read-only from the start (`BEGIN READ ONLY`, not a setting changed later), so a statement that would change data fails there even if it reaches the database. A live query on a `ReadOnly` schema is the same on every re-run: each runs in its own `BEGIN READ ONLY` transaction, under the app's role, as one prepared statement. The engine targets PostgreSQL 15 or later and refuses SQL that holds a NUL byte. `sql.query` and `sql.subscribe` go through `proto::auth::authorize_read`, which also requires a `ReadOnly` call to be one plain read (`proto::sql::is_plain_read`) and answers `capability_denied` otherwise: one statement (semicolons only at the end, any number of them), starting with `select`, `with`, `values`, `table`, `show` or `explain`, and outside quotes and comments naming no `insert`, `update`, `delete`, `merge`, `into` or `analyze` and taking no row lock (`for update`, `for no key update`, `for share` or `for key share`). An `explain` takes only plain option words, none of them quoted, and explains a statement starting with `select`, `with`, `values` or `table`. It reads literals and comments as the database does and refuses what it cannot read for sure: an unterminated literal, a backslash in a standard string (so it gives the same answer whichever way `standard_conforming_strings` is set), one string straight after another, a letter straight after a number (`1into` is `1 into` to older versions), and a NUL byte. A `--` comment ends at `\n` or `\r`. That check is conservative and approximate, and it can refuse a read that would be harmless; the role, the read-only transaction and the single prepared statement are what hold when a statement it lets through would still write, such as a call to a function that changes data. A query in the app's own schema may be any single statement.

## Methods

| Method | Params | Reply |
| --- | --- | --- |
| `sql.query` | `{ sql, params?, schema? }` | `rows Rows` |
| `sql.execute` | `{ sql, params?, schema? }` | `executed { rows_affected }` |
| `sql.batch` | `{ statements: [{ sql, params? }], schema? }` | `executed_batch { rows_affected: [n] }`, all or nothing |
| `sql.subscribe` | `{ sql, params?, schema? }` | `live_query { subscription, rows }`, then `rows_changed` events |
| `sql.unsubscribe` | `{ subscription }` | `unsubscribed {}` |

Parameters are positional (`$1`, `$2`, …). A value is `null`, `true`/`false`, an integer, a float (written with a decimal point or an exponent, so it reads back as a float), text, or `{"bytes":"<base64>"}`. Integers are signed 64-bit: a whole number from 2^63 up fails to decode, and a number beyond what JSON keeps exactly arrives as a float, so an engine sends a value outside that range (a large `numeric` or an unsigned value) as text. NaN and infinity cannot be sent: the client refuses such a call with `ClientError::Unencodable` and keeps the connection. A live-query update that fails to decode is skipped, so the subscriber keeps the rows it had. `Rows` is `{ columns: [{ name, type }], rows: [[value]] }`; `type` is the database's own type name, as a string. A live query sends the whole new result on every change; only the token that opened it can end it. The engine ends it with `subscription_ended` when the token is revoked (`revoked`) or an approved manifest no longer lets the app read the schema (`access_lost`, for a listed schema dropped, say); `LiveQuery::changed` then returns `None` and `LiveQuery::ended` says why (`docs/interfaces/subscriptions.md`). In the client, a `LiveQuery` not read in time keeps only the newest result: a new `rows_changed` that does not fit the stream's bound replaces the unread ones, so `changed` returns the latest and the query never overflows.

```json
{"type":"request","id":70,"token":"tok-hello-1","method":"sql.query","params":{"sql":"select id, title, pinned from threads where archived = $1 order by updated desc","params":[false]}}
{"type":"response","id":70,"result":{"rows":{"columns":[{"name":"id","type":"integer"},{"name":"title","type":"text"},{"name":"pinned","type":"boolean"}],"rows":[[42,"Trip to Lisbon",true],[41,null,false]]}}}
{"type":"request","id":73,"token":"tok-hello-1","method":"sql.subscribe","params":{"sql":"select count(*) as n from messages"}}
{"type":"response","id":73,"result":{"live_query":{"subscription":14,"rows":{"columns":[{"name":"n","type":"integer"}],"rows":[[7]]}}}}
{"type":"event","subscription":14,"event":"rows_changed","data":{"columns":[{"name":"n","type":"integer"}],"rows":[[8]]}}
{"type":"event","subscription":41,"event":"subscription_ended","data":{"reason":"access_lost"}}
```

## Errors

| Code | When |
| --- | --- |
| `capability_denied` | No `sql` capability; no schema of its own; a schema it may not use; a write to a read-only schema, including a query or live query there that is not one plain read |
| `sql_error` | The database refused the statement; the message says why |
| `bad_request` | The shell did not name a schema, or named a malformed one |
| `unknown_subscription` | Unsubscribing from a live query that ended or is not the caller's |

## Testing

The testkit's database is scripted; it runs no SQL. `TestEngine::sql()` gives `respond(schema, sql, rows)` (also pushed to every live query on that statement), `affect(schema, sql, n)`, `fail(sql, message)` and `statements()`, the log of everything apps ran. Statements match whatever their spacing. Unscripted queries return no rows and unscripted writes change none. A query or live query on a listed schema that is not one plain read is refused before it is logged, as the engine refuses it. Live queries end `revoked` on `TestEngine::revoke_all()`, and `access_lost` when the app is granted again with a manifest that no longer lets it read their schema.
