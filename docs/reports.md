# Problem reports

`isonomic-reports` holds the problem-report format and the scrubbing rules that the window and the engine share. It builds without Isonomic UI. Each side keeps what differs: where reports are stored, the setting that allows them, the panic hook, and which of its services follows which log filter.

## Format 1

One JSON document per report, written by `Report::to_json(&build, &system, home, unix_secs)`:

| Field | What |
| --- | --- |
| `format` | `1` |
| `id` | The report's own id, 32 lowercase hex characters, made when the report is created (`Report::new`). Optional: files written before ids have none and stay valid. Never scrubbed |
| `kind` | `panic`, `hang`, `app_failed`, `app_error` (the window); `panic`, `service_failed`, `model_server_failed` (the engine) |
| `component` | `{ id, version? }`: `window`, an app's id, `engine`, `engine/<service>` or `engine/<runtime>`. Scrubbed, each cut at `filter::LINE_LIMIT` |
| `product` | `{ version, build, arch, pins: { sdk, chat, engine } }` |
| `system` | `{ macos, profile, memory_gb, capsule_format }` (`macos` is format 1's key for the OS version; `System::os_version` in Rust) |
| `when` | `{ unix_secs, uptime_secs }` |
| `message` | Scrubbed, cut at 300 characters |
| `backtrace` | Function names and crate-relative places (`backtrace::frames`), scrubbed. The first `FRAMES` (40) are written, each cut at `backtrace::FRAME_LIMIT` (500 characters) |
| `log_tail` | Up to `LOG_LINES` (50) lines, filtered for their source, scrubbed. Of more, the newest 50 are written, each cut at `filter::LINE_LIMIT` |
| `tab` | The tab on screen (the window), else `null`. Scrubbed, cut at `filter::LINE_LIMIT` |
| `service` | The engine's `service_failed`: `{ name, version, restarts, last_exit }`. Its texts are scrubbed, each cut at `filter::LINE_LIMIT` |
| `model` | The engine's `model_server_failed`: `{ id, runtime, restarts, last_exit }`. Its texts are scrubbed, each cut at `filter::LINE_LIMIT` |

## Ids (`id`)

A receiver drops duplicates by id.

- `id::new_id()` makes a fresh one: 128 bits from the standard library's per-process random hasher keys, mixed with the time and a counter. Unique enough to tell reports apart; not a secret.
- `id::report_id(doc, file_name, capsule_id)` returns the document's `id` when it has a valid one. Otherwise it returns `id::derived_id(file_name, capsule_id)`.
- `id::derived_id` hashes the Capsule's id and the file name the stores already use (`<millis>-<kind>[-n]`, with or without `.json`) with a fixed hash. The result is the same on every machine and build, so sending an older file twice gives the same id.
- `id` is a top-level field, outside every scrubbed field. The scrubber never sees it.

## Scrubbing (`scrub`)

Every text field goes through `scrub::line` (the message through `scrub::message`), the tab and the component's, service's and model's names included. `product`, `system` and any extra top-level field are the writer's own and are written as given; an extra field named like a field the document already has (`message`, `id`, `log_tail` and the rest) is left out, so it never replaces a scrubbed one:

- Paths under the home folder become `~/…`, however the folder is spelled: with a separator at its end, with the other separator, with its drive letter in the other case, or percent-encoded inside a link (`%20` for a space, any other script or reserved character, in either case of the hex digits). A home folder cut inside its name by a length limit becomes `~…`.
- Quoted text of any length becomes `[text removed]`, so a short typed value goes too. The kinds of mark are in `scrub::MARKS`: `"`, `'`, the backtick, and the typographic marks other languages quote with (`“ ”`, `„ “`, `‘ ’`, `« »`, `‹ ›`, `「 」`). For each kind of mark, everything from the first on the line to the last goes (as one stretch where stretches overlap). Marks are not paired up: an apostrophe before a quoted value, or an escaped mark inside one, would shift every pair after it and leave the value outside. Prose loses more than it must; one mark alone is left as text, so a value quoted across two log lines stays: open, `tests/catalog/test-failures.md`.
- The person's ID becomes `[id removed]` whatever its length: `did:iso:` or the readable `isonomic:` form, in any case, with the characters that follow (dots, colons and percent escapes included; a dot or colon that ends the ID is the sentence's and stays). The window adds the ID back only when the person asks, outside the scrubbed fields.
- A run of 24 or more key characters (letters, digits, `_ - + / =`) holding at least 6 digits becomes `[key removed]`. That covers tokens, keys and digests. Model and file names have too few digits to match. So does a random key written in base64, about one time in three: open, `tests/catalog/test-failures.md`.
- A message is cut at 300 characters.

Service logs are filtered further, as below. A filter removes keys and IDs from a line before it cuts the line to its limit, so no part of one is left at the cut.

## Service logs (`filter`)

- `database_log(lines)` keeps only `LOG`, `WARNING`, `ERROR`, `FATAL` and `PANIC` lines, as their severity and first sentence. Statement, detail, context, hint and query lines, and the lines that continue them, are dropped: a line that starts with a space or a tab continues the one before, even where it reads like a severity. A kept severity is dropped too when its message says what ran or who connected: `statement:`, `execute …`, `parse …`, `bind …`, `duration:`, `fastpath function call:`, `connection received:`, `connection authorized:`, `connection authenticated:`, `replication connection authorized:` and `disconnection:`, which a database set to log statements or connections writes as `LOG`.
- `allow_listed(lines, prefixes)` keeps only lines that start with one of `prefixes`. A model server's prefixes are the engine's to give.
- `any_log(lines)` keeps every line.
- All three remove quoted text of any length and cut each line at 200 characters. The supervisor's own lines, which carry no `[stdout] ` or `[stderr] ` tag, are kept.
- `last_exit(lines)` reads the supervisor's exit line as `exit code N` or `signal N`.

## From an app

`AppContext::report(Problem { summary, detail })` hands a handled problem to the window as `WindowRequest::Report`, at most one per app per `REPORT_INTERVAL` (a minute). It returns `true` when the window took it; a refusal doesn't use up the minute. The window adds the app's id and version, writes an `app_error` report with this crate, and shows the person the notice. In tests, `TestHost::reports()` lists what apps reported.

## Tests

`crates/reports/tests/planted.rs` plants a prompt, a statement's value, a home path, a token and a person's ID (both forms) in a message, in a database log, in a model server's log and in another service's log. None comes out, short ones included.
