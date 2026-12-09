# Problem reports

`isonomic-reports` holds the problem-report format and the scrubbing rules that the window and the engine share. It builds without Isonomic UI. Each side keeps what differs: where reports are stored, the setting that allows them, the panic hook, and which of its services follows which log filter.

## Format 1

One JSON document per report, written by `Report::to_json(&build, &system, home, unix_secs)`:

| Field | What |
| --- | --- |
| `format` | `1` |
| `id` | The report's own id, 32 lowercase hex characters, made when the report is created (`Report::new`). Optional: files written before ids have none and stay valid. Never scrubbed |
| `kind` | `panic`, `hang`, `app_failed`, `app_error` (the window); `panic`, `service_failed`, `model_server_failed` (the engine) |
| `component` | `{ id, version? }`: `window`, an app's id, `engine`, `engine/<service>` or `engine/<runtime>` |
| `product` | `{ version, build, arch, pins: { sdk, chat, engine } }` |
| `system` | `{ macos, profile, memory_gb, capsule_format }` (`macos` is format 1's key for the OS version; `System::os_version` in Rust) |
| `when` | `{ unix_secs, uptime_secs }` |
| `message` | Scrubbed, cut at 300 characters |
| `backtrace` | Function names and crate-relative places (`backtrace::frames`), scrubbed |
| `log_tail` | Up to `LOG_LINES` (50) lines, filtered for their source, scrubbed |
| `tab` | The tab on screen (the window), else `null` |
| `service` | The engine's `service_failed`: `{ name, version, restarts, last_exit }` |
| `model` | The engine's `model_server_failed`: `{ id, runtime, restarts, last_exit }` |
| Anything else | `Report::extra`'s fields, scrubbed like the rest |

## Ids (`id`)

A receiver drops duplicates by id.

- `id::new_id()` makes a fresh one: 128 bits from the standard library's per-process random hasher keys, mixed with the time and a counter. Unique enough to tell reports apart; not a secret.
- `id::report_id(doc, file_name, capsule_id)` returns the document's `id` when it has a valid one. Otherwise it returns `id::derived_id(file_name, capsule_id)`.
- `id::derived_id` hashes the Capsule's id and the file name the stores already use (`<millis>-<kind>[-n]`, with or without `.json`) with a fixed hash. The result is the same on every machine and build, so sending an older file twice gives the same id.
- `id` is a top-level field, outside every scrubbed field. The scrubber never sees it.

## Scrubbing (`scrub`)

`Report::to_json` passes the whole document through `scrub::value`: every string, in every field and at any depth (`component`, `product`, `system`, `message`, `backtrace`, `log_tail`, `tab`, `service`, `model` and every `extra` field, arrays and nested objects included), object names too. Only `format`, `id`, numbers and the build pins (kept when they are 7 to 40 hex digits, a commit) are left as they are. An `extra` field named `id` or `format` cannot replace the report's own.

Whatever an object holds under a secret's name becomes `[key removed]`, however nested. A name is a secret's (`secrets::secret_key`) when, in any case, split into words at `_`, `-`, other punctuation and camel-case humps, it holds one of: `auth`, `authorization`, `bearer`, `cookie(s)`, `credential(s)`, `creds`, `csrf`, `xsrf`, `email`, `mail`, `phone`, `mobile`, `jwt`, `key(s)`, `mnemonic`, `nonce`, `otp`, `totp`, `passphrase`, `password`, `passwd`, `pwd`, `recovery`, `salt`, `secret(s)`, `seed`, `session`, `sid`, `sig`, `signature`, `token(s)`; or when its letters and digits run together hold `apikey`, `accesskey`, `privatekey`, `accesstoken`, `refreshtoken`, `idtoken`, `authtoken`, `sessiontoken`, `sessionid`, `clientsecret`, `password`, `passwd`, `passphrase`, `secret`, `credential`, `cookie`, `bearer`, `signature`, `mnemonic`, `email`, `phonenumber` or `authoriz`/`authoris`. So `api_key`, `apiKey`, `X-Api-Key`, `Set-Cookie`, `access_token`, `ISONOMIC_TOKEN` all match; `tokenizer`, `keyboard` and `name` don't.

Every string goes through `scrub::line` (the message through `scrub::message`), in this order:

- A URL's user name and password (`https://user:pass@host`) become `[key removed]`. Every value in a query or fragment glued to a word (`?code=…&state=…`, `#access_token=…`) becomes `[text removed]`; names stay.
- Paths under the home folder become `~/…`, and so does any other home folder: `/Users/<name>`, `/home/<name>`, `C:\Users\<name>`. The person's user name, the home folder's last part, becomes `[name removed]` wherever it stands as a word, in any case. A report carries no other name of the person.
- Quoted text (`"…"` or `'…'`) of any length becomes `[text removed]`, so a short typed value goes too. An apostrophe in prose pairs with the next one, so prose can lose a little more than it must.
- The value after a secret's name and `=` or `:` (`password=…`, `api_key: …`, `sid = …`) becomes `[key removed]`, past a `Bearer`, `Basic`, `Digest` or `Token` word. After `Authorization`, `Proxy-Authorization`, `Cookie` and `Set-Cookie` the rest of the line goes. A name stops at a dot, so `session.rs:42` keeps its line number.
- The key after `Bearer` (8 characters or more) and a JWT (`eyJ…`) become `[key removed]`.
- Email addresses become `[email removed]`.
- The person's ID becomes `[id removed]` whatever its length: `did:iso:` or the readable `isonomic:` form, with the characters that follow. The window adds the ID back only when the person asks, outside the scrubbed fields.
- A run of 24 or more key characters (letters, digits, `_ - + / =`) holding at least 6 digits becomes `[key removed]`. So does any part of a run, between `/`, shaped like a token (`secrets::token_shaped`): an app token (`tok-…`, `…_tok_…`), a user action (`ua-…`), 16 or more hex digits holding 4 digits, or 20 or more characters mixing capitals, small letters and digits. Model and file names match neither.
- A message is cut at 300 characters.

Scrubbing twice gives what scrubbing once gave: every rule leaves the markers alone.

Service logs are filtered further, as below.

## Service logs (`filter`)

- `database_log(lines)` keeps only `LOG`, `WARNING`, `ERROR`, `FATAL` and `PANIC` lines, as their severity and first sentence. Statement, detail, context, hint and query lines, and the lines that continue them, are dropped.
- `allow_listed(lines, prefixes)` keeps only lines that start with one of `prefixes`. A model server's prefixes are the engine's to give.
- `any_log(lines)` keeps every line.
- All three remove quoted text of any length and cut each line at 200 characters. The supervisor's own lines, which carry no `[stdout] ` or `[stderr] ` tag, are kept.
- `last_exit(lines)` reads the supervisor's exit line as `exit code N` or `signal N`.

## From an app

`AppContext::report(Problem { summary, detail })` hands a handled problem to the window as `WindowRequest::Report`, at most one per app per `REPORT_INTERVAL` (a minute). It returns `true` when the window took it; a refusal doesn't use up the minute. The window adds the app's id and version, writes an `app_error` report with this crate, and shows the person the notice. In tests, `TestHost::reports()` lists what apps reported.

## Tests

`crates/reports/tests/planted.rs` plants a prompt, a statement's value, a home path, a token and a person's ID (both forms) in a message, in a database log, in a model server's log and in another service's log. None comes out, short ones included. `tests/every_field.rs` fills every field of a report of each component, `extra` with nested objects and arrays included, with passwords, keys, cookies, bearer keys, JWTs, app tokens, URL credentials and queries, emails, home folders, the user name and IDs, checks none comes out and that scrubbing the result again changes nothing. `tests/shapes.rs` checks each name and shape, and that model names, backtrace places, versions and prose stay.
