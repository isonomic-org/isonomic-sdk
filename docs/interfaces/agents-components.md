# `agents` interface: components

Part of `docs/interfaces/agents.md`, kept here for size. What the model is told about the show and ask components an app draws, the rules for choosing them, the limits the engine holds every turn to, and the selection set that checks a model follows the rules. The types are `isonomic_proto::agents::components`.

## On `sessions.create`

`components` is the app's catalog text: what each show and ask component is for, and the rules below that concern them.

```json
{"type":"request","id":232,"token":"tok-chat-1","method":"sessions.create","params":{"preset":"chat","components":"Components\n- Answer in words unless a component makes the answer easier to use.\n- show_table: use for comparing 3 or more items on shared columns; not for fewer than 3 items, or the details of one item.\n"}}
{"type":"response","id":232,"result":{"session_created":{"session":"s-4"}}}
```

The answer to a `sessions.create` whose text is over the limit (line 233, a response line alone; its request would be 4,097 bytes of text):

```json
{"type":"response","id":233,"error":{"code":"invalid_preset","message":"components: too long"}}
```

- **At most 4,096 bytes** (`MAX_COMPONENTS_BYTES`). Longer is `invalid_preset` with the message `components: too long` (`components::check`), and no session is made. Absent, the session runs as before.
- **The engine adds it to the session's system text** as the section `components` (`SECTION_ID`), after the preset's own sections and before the skills section. It is part of the recorded system text, so a replay needs nothing else, and a fork inherits it through the parent's log.
- **The id `components` is the engine's.** `presets.put` refuses a preset with a `[[prompt]]` section of that id: `invalid_preset`, `prompt[i].id: components is reserved`, with `i` the index of the first such section (`components::check_sections`), and nothing is stored. The test engine checks it; so does the conformance check `agents.components`.

```json
{"type":"request","id":234,"token":"tok-chat-1","method":"presets.put","params":{"text":"id = \"own\"\nversion = 1\nname = \"Own\"\n\n[[prompt]]\nid = \"components\"\ntext = \"Use tables.\"\n\n[limits]\ntokens = 20000\nsteps = 8\nwall_ms = 60000\n"}}
{"type":"response","id":234,"error":{"code":"invalid_preset","message":"prompt[0].id: components is reserved"}}
```

- **Only where display tools are offered.** On a profile and model where `display_capable` is false the section is left out, since the components it describes are not offered (`components::offered`).
- **First-party apps only.** Text in the system position has the system's authority. Every caller that can send `sessions.create` today is the shell or a first-party app with a token (`auth::Caller`), so nothing is refused for this yet. A rule for later, not checked now: when the engine admits a View or third-party caller, its `components` is refused with `capability_denied`, and that check, a fixture and a conformance case come with the new caller kind.

`components::catalog(names)` builds the text for the components a session is offered: the line `Components`, rules 1, 2, 3 and 7, then one line per component in the order given (`show_table: use for ...; not for ....`). Every show and ask component this build knows fits, with room to spare. An unknown name is an error, not a skipped line. An app may write its own text instead, within the limit.

## The rules

`RULES`, numbered as the selection set cites them. Rules 1 to 3 and 7 go in the components text (`Place::Catalog`). Rules 4 to 6 also hold for `ask_user`, which is offered on every model, and the components text is left out where display tools are not, so they go in the preset's tools section (`Place::Tools`, `components::tools_rules()`).

1. Answer in words unless a component makes the answer easier to use.
2. At most one show component per reply, unless the person asked for more.
3. Do not repeat in words what a component shows. Say what it means.
4. Ask only when you cannot continue well without the answer. Put related questions in one ask. Never ask alongside another tool call.
5. Offer two to four options. Do not add an "other" option. The card has one.
6. Never ask for permission or confirmation. If an action needs consent, the app asks.
7. Something to keep or to work on over several turns is a view, not a show.

**When each component fits** is `ENTRIES`: one per show tool, ask widget and `ask_user`, each with `use_when`, `avoid_when` and, where it has one, a countable bound (`Count`):

| Component | Use for | Bound |
| --- | --- | --- |
| `show_table` | comparing items on shared columns | 3 or more items |
| `show_steps` | a procedure the person will follow | |
| `show_metrics` | headline numbers | 2 to 6 numbers |
| `show_chart` | a trend or a share that needs a picture | |
| `show_cards` | similar options the person picks one of (widget tier) | 3 to 8 options |
| `show_recommendation` | one suggested option the person may accept (widget tier) | |
| `ask_user` | one blocking choice | 2 to 4 options |
| `ask_decisions` | several yes or no questions at once | 2 to 5 questions |
| `ask_form` | typed fields needed to continue | 2 to 6 fields |
| `ask_time_slot` | a start time on one day | |
| `ask_period` | a date or a range of dates | |
| `ask_amount` | one number within a range | |
| `ask_review` | a draft the person approves, edits or rejects | |

## The limits

Held by the engine whatever the model does. `TurnLimits` counts one turn's calls; every call counts, a refused one too.

| Limit | Value | Past it |
| --- | --- | --- |
| Show tools always offered | 5 (`MAX_SHOW_TOOLS`) | the preset does not validate |
| Ask widgets always offered | 5 (`MAX_ASK_TOOLS`, the harness's `MAX_ASKS`), the engine's cap on an interactive preset; `ask_user` is not counted | the preset does not validate |
| Show calls per turn | 3 (`MAX_SHOWS_PER_TURN`) | the call ends with `display.limit` and shows its fallback text |
| Asks per turn, `ask_user` included | 2 (`MAX_ASKS_PER_TURN`) | the call ends with `ask.limit`, and the model reads "Ask in words instead." |

`components::within_caps(shows, asks)` checks an always-offered set: known tools, none twice, within both caps. Of the six ask widgets, at most five are offered to one session, and of the six show widgets at most five. `show_cards` and `show_recommendation` are the widget tier: a preset lists them under `[display] found`, and the model is offered one only after it asks for it with `find_widget`. Both list actions the person may take on them, which go back as a component action with the person's token (`user-actions.md`). Every built-in preset keeps within both caps; the tests check it. The pinned harness holds no per-turn limits yet; its loop takes these values when it adds them, and the engine follows.

## The selection set

`crates/proto/selection/cases.jsonl` (`components::selection::cases()`): one person's first message per line, with the outcome the rules call for.

```json
{"id":"compare-two-options","prompt":"Which is better for a small flat, a heat pump or an electric radiator?","expect":"words","near":"show_table","count":2}
```

- `expect` is a component name or `words` (no show or ask call). At least a third of the cases are words only, and every component is expected somewhere.
- A words-only case names the rule that decides it (`rule`) or the component it sits just outside (`near`, with `count`). A component case with a `count` sits inside that component's bound. A `count` needs a bound: on a component without one, or on a words case with no `near`, it is an error. `Case::check` holds every case to this, and the tests run it on every case, so a change to a bound that breaks a case fails the build.
- **To run it** against a model: one fresh session offered every component, the case's prompt as the first message; the outcome is the first show or ask call of the reply, or words (`Outcome::of_calls`). `Score` counts the four results reported for each model: right, wrong component, component when words were right, words when a component was right. Run it on every supported model whenever the rules, the entries or a spec change.

Add cases freely; keep the words-only share at a third or more.
