# Conformance: the `agents` checks

Rows of the checks table in [conformance.md](conformance.md), moved here to keep that file under the size limit. They run with the others in `CHECKS`.

| Check | The engine must |
| --- | --- |
| `agents.presets` | List and read the built-in `chat` preset; refuse invalid preset text with `invalid_preset` |
| `agents.registry` | Show a created session in `sessions.list`, and a rename, an archive and a restore in the next read |
| `agents.rename_archive` | Refuse a rename to a title over 200 bytes or holding a control character with `bad_request` and keep the title; take a 200-byte one; answer another app's rename and archive with `not_found` and change nothing |
| `agents.fork` | Answer a fork of another app's session, or of one that does not exist, with `not_found` at either kind of fork point, and make no session |
| `agents.components` | Refuse `sessions.create` with components text over 4,096 bytes with `invalid_preset`, and make no session; create one with exactly 4,096 bytes; refuse `presets.put` of a preset with a prompt section of the id `components` with `invalid_preset` |
| `agents.presets_put` | Store a preset an app puts (`preset_saved` with its id); give back its text, reference and owner on `presets.get` and list it under the app; answer another app's `presets.get` with `not_found` and leave it out of that app's list |
| `agents.replay` | Start a session's log with `session.start` at seq 1; replay from a seq starting at the next event |
| `agents.isolated` | Answer another app's open, subscribe, rename and send with `not_found`; refuse `sessions.purge` and `approvals.list` naming another app with `capability_denied`; leave its sessions out of the list |
| `agents.purge_shell_only` | Refuse an app's purge of its own sessions with `capability_denied` and keep them; on the shell's purge naming that app, delete its sessions and leave every other app's |
| `agents.model_rules` | Refuse with `capability_denied` a session on a model outside the app's manifest, whether named on `sessions.create` or reached through a preset the app stored (its reply model or its title model); and refuse with `bad_request` a `sessions.create` whose `project` is blank or over 128 bytes, before it looks for the model |
| `agents.session_ended` | End a session's stream with `session_ended` when the shell purges its app |
| `agents.purge_names_app` | Refuse the shell's `sessions.purge {}`, which names no app, with `bad_request`, and delete nothing |
| `agents.unknown_subscription` | Refuse unsubscribing from a stream that is not open with `unknown_subscription` |
