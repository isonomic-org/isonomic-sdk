# Problem reports

`isonomic-reports` holds the problem-report format and the scrubbing rules that the window and the engine share. It builds without Isonomic UI. Each side keeps what differs: where reports are stored, the setting that allows them, the panic hook, and which of its services follows which log filter.

## Format 1

One JSON document per report, written by `Report::document(&build, &system, home, unix_secs)`, in the order below in every build (the report's own `id` comes after `tab`; an `id` that only `extra` gives is written with `extra`; see Field order):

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

## Field order

A `Document` writes its top-level fields in this order whatever map type `serde_json` was built with: `format`, `kind`, `component`, `product`, `system`, `when`, `message`, `backtrace`, `log_tail`, `tab`, `id`, then `service` or `model`, then `Report::extra`'s fields in the map's order (sorted unless `preserve_order` is on). A field `extra` sets again (`kind`, say) keeps the report's place for it. The objects the report builds keep the order in the table: `component` (`id`, `version`), `product` (`version`, `build`, `arch`, `pins`: `sdk`, `chat`, `engine`), `system`, `when`, `service` and `model`. Any other nested object, as in `extra`, follows `serde_json`'s map type. Serialize the `Document` with any `serde_json` writer, or use `to_string()` (compact) or `to_pretty()`; `to_value()` gives a `Value` to read, whose order follows the map type. `Report::to_json` (deprecated) returns that `Value`.

## Ids (`id`)

A receiver drops duplicates by id.

- `id::new_id()` makes a fresh one: 128 bits from the standard library's per-process random hasher keys, mixed with the time and a counter. Unique enough to tell reports apart; not a secret.
- `id::report_id(doc, file_name, capsule_id)` returns the document's `id` when it has a valid one. Otherwise it returns `id::derived_id(file_name, capsule_id)`.
- `id::derived_id` hashes the Capsule's id and the file name the stores already use (`<millis>-<kind>[-n]`, with or without `.json`) with a fixed hash. The result is the same on every machine and build, so sending an older file twice gives the same id.
- `id` is a top-level field, outside every scrubbed field. The scrubber never sees it.

## Scrubbing (`scrub`)

`Report::document` passes the whole document through `scrub::value`: every string, in every field and at any depth (`component`, `product`, `system`, `message`, `backtrace`, `log_tail`, `tab`, `service`, `model` and every `extra` field, arrays and nested objects included), object names too. Only `format`, `id`, numbers and the build pins (kept when they are 7 to 40 hex digits, a commit) are left as they are. An `extra` field named `format` is ignored; one named `id` is written only when the report has no id of its own. Fields keep their order (see Field order). Two names that scrub to the same one are both kept, the later numbered (`[key removed] 2`).

Whatever an object holds under a secret's name becomes `[key removed]`, however nested; a number or a list becomes that string too. A name counts as a secret's when it does as written or once scrubbed; the markers themselves never do, so a name such as `a@b.co` (written `[email removed]`) keeps its value, on every pass. A count under a name that is secret only by `token` or `tokens` (`max_tokens`, `prompt_tokens`, `n_tokens`: `secrets::token_count`) stays when it is a number or all digits. A name and its value given apart count too: a two-string list `["Cookie", "…"]` and an object whose `name`, `key`, `header` or `field` is a secret's name lose the second string and `value` (or `values`). A name is a secret's (`secrets::secret_key`) when, in any case, split into words at punctuation and camel-case humps, it holds one of `secrets::SECRET_WORDS` (`password`, `passwd`, `pwd`, `passphrase`, `secret`, `token`, `auth`, `authorization`, `bearer`, `cookie`, `credential`, `signature`, `mnemonic`, `jwt`, `otp`, `csrf`, `email`, `phone`, `privkey`, `ssn`, `iban`, `cvv`, `cvc`, `dsn`, …); when its letters and digits run together hold one of `secrets::SECRET_PARTS` (`apikey`, `accesskey`, `privatekey`, `accesstoken`, `refreshtoken`, `idtoken`, `sessionid`, `sessiontoken`, `clientsecret`, `cardnumber`, `creditcard`, `databaseurl`, `recoverykey`, `recoveryphrase`, `seedphrase`, `signingkey`, `sshkey`, `pincode`, …); or when the whole name is one of `secrets::WHOLE_NAMES` (`key`, `pin`, `session`, `sid`, `seed`, `salt`, `recovery`, `nonce`, `mail`, `mobile`, `sig`). So `api_key`, `apiKey`, `X-Api-Key`, `Set-Cookie`, `access_token`, `ISONOMIC_TOKEN`, `PIN` and `card_number` all match; `sort_key`, `session_count`, `tokenizer` and `name` don't. Full-width letters and Cyrillic or Greek look-alikes count as the Latin letter; one other non-Latin letter inside a name of four or more letters stands for any letter.

Every string goes through `scrub::line` (the message through `scrub::message`), in this order:

- A PEM block, `-----BEGIN …` to `-----END …-----`, becomes `[key removed]`; with no end, the rest of the text goes. In a list of lines (`log_tail`, `backtrace`, any array) the lines between an opening and a closing one go too.
- A URL's user name and password (`https://user:pass@host`) become `[key removed]`. Every value in a query or fragment glued to a word (`?code=…&state=…`, `#access_token=…`) becomes `[text removed]`; names stay.
- Paths under the home folder become `~/…`, and so does any other home folder: `/Users/<name>`, `/home/<name>`, `/var/home/<name>`, `/root`, `C:\Users\<name>` (also written `C:\\Users\\<name>`, as in JSON). Under a longer path (`/mnt/c/Users/<name>`, `/System/Volumes/Data/Users/<name>`, `\\?\C:\Users\<name>`, `\\server\Users\<name>`) the folders stay and the user name becomes `[name removed]`. The person's user name, the home folder's last part, becomes `[name removed]` wherever it stands as a word, in any case. A report carries no other name of the person.
- Quoted text (`"…"` or `'…'`) of any length becomes `[text removed]`, so a short typed value goes too. An apostrophe in prose pairs with the next one, so prose can lose a little more than it must.
- The value after a secret's name and `=` or `:`, across any spaces, tabs or line breaks (`password=…`, `api_key: …`, `token\n= …`), becomes `[key removed]`, past a `Bearer`, `Basic`, `Digest` or `Token` word. After `Authorization`, `Proxy-Authorization`, `Cookie` and `Set-Cookie` the rest of the line goes. A secret's name followed only by spaces loses a following run of 16 or more key characters (`secret wJalr…`). In text the whole-name words count only with `=` right after them (`pin=…`, `sid=…`, `key=…`), so `key: Enter pressed` and `recovery: retrying` stay. A flag `--<secret's name>` loses the value after it (`--password …`, `--token …`); on a line that runs `mysql`, `-p<password>` loses the password. A count under a token's name (`max_tokens=8192`) stays. A value runs to a space or closing mark, a marker inside it counting as one piece (`dsn=db://…` goes whole); a name stops at a dot, so `session.rs:42` keeps its line number.
- The key after `Bearer` and spaces or tabs (8 characters or more) and a JWT (`eyJ…`, 16 or more) become `[key removed]`.
- Email addresses become `[email removed]`.
- The person's ID becomes `[id removed]` whatever its length: `did:iso:` or the readable `isonomic:` form, with the characters that follow. The window adds the ID back only when the person asks, outside the scrubbed fields.
- A run of 24 or more key characters (letters, digits, `_ - + / =`) holding at least 6 digits becomes `[key removed]`. So does any part of a run, between `/`, shaped like a token (`secrets::token_shaped`): an app token (`tok-…`, `…_tok_…`), a user action (`ua-…`), an access key id (`AKIA` or `ASIA` and 16 capitals or digits), 16 or more hex digits holding 4 digits, a piece between `-`, `_`, `+` or `=` of 20 or more characters mixing capitals, small letters and digits, or 24 or more such characters with such a piece of 10. Model and file names (`Model2.5-7B-Instruct-Q4_K_M.gguf`) match none of these.
- A message is cut at 300 characters.

The rules run again, up to `scrub::PASSES` (8) times, until they change nothing, so scrubbing twice gives what scrubbing once gave. Every scan moves forward once over the text and cuts it only between characters: any script is safe, and time grows in step with length.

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

`crates/reports/tests/planted.rs` plants a prompt, a statement's value, a home path, a token and a person's ID (both forms) in a message, in a database log, in a model server's log and in another service's log. None comes out, short ones included. `tests/every_field.rs` fills every field of a report of each component, `extra` with nested objects and arrays included, with passwords, keys, cookies, bearer keys, JWTs, app tokens, URL credentials and queries, emails, home folders, the user name and IDs, checks none comes out and that scrubbing the result again changes nothing. `tests/shapes.rs` checks each name and shape, and that model names, backtrace places, versions, non-Latin text and prose stay. `tests/order.rs` checks field order, counts, header lists, name-value pairs and names that scrub alike. `tests/robust.rs` scrubs thousands of mixed texts, checking that none fails and each scrubs the same again, and that four times the text takes well under sixteen times as long.
