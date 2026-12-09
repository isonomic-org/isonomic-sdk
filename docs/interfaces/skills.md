# `skills` interface

The skills the engine keeps and offers to agent sessions. A skill is a folder that teaches an agent one kind of task: a `SKILL.md` with a short header (`name`, `description`) and instructions, and optional files beside it. **A skill is data, never authority**: nothing a skill says changes what a session may do.

An app whose manifest asks for skills reads the skills enabled for it and may propose one when the person acts. The window reads every kept skill, and is the only one that approves, switches, pins or removes one. A proposed skill is off, for every app, until the person reads and approves it in the window. Every example is a frozen fixture in `crates/proto/fixtures/v0/skills.jsonl`.

## Methods

| Method | Who | Params | Reply |
| --- | --- | --- | --- |
| `skills.list` | An app for itself; the shell for all | `{ app? }` | `skills [Skill]`. An app's `{}`: the skills enabled for it, by root and name. The shell's `{}`: every kept skill in any state; with `app`, what is enabled for that app |
| `skills.get` | An app for what is enabled for it; the shell for any | `{ name, root? }` | `skill SkillDetail`. Without `root`: for an app, the enabled skill of that name that wins; for the shell, the kept skill of that name in the highest root, whatever its state |
| `skills.put` | The shell; an app whose manifest has `save`, with a user-action token | `{ name, description, text, user_action? }` | `skill SkillDetail`: a new personal skill, `proposed` |
| `skills.approve` | Shell only, with a user-action token | `{ name, user_action? }` | `skill SkillDetail`: the personal skill, now `on` |
| `skills.enable` | Shell only | `{ name, root?, on }` | `skill SkillDetail` |
| `skills.pin` | Shell only | `{ name, root?, pinned }` | `skill SkillDetail` |
| `skills.remove` | Shell only | `{ name }` | `done {}`. Personal skills only, in any state |
| `skills.user_action` | Shell only | `{ skill, action: put\|approve, app? }` | `user_action { token }`: the person's token for that one call. For `put`, `app` is the app that will propose; for `approve` the token is the shell's own |

```json
{"type":"request","id":300,"token":"tok-chat-1","method":"skills.list","params":{}}
{"type":"response","id":300,"result":{"skills":[{"name":"plan-a-trip","root":"bundled","state":"on","description":"Plan a trip day by day. Use when the person asks for an itinerary.","hash":"9ae1c05d7714f2b3"},{"name":"cite-sources","root":"app","state":"on","description":"Cite every source a reply rests on.","hash":"41d0b7e2c6a98f15","owner":"com.isonomic.chat"},{"name":"tidy-notes","root":"personal","state":"on","description":"Tidy meeting notes into decisions and actions.","hash":"5f1d7a3c9be20446","pinned":true,"last_used":1700000300000}]}}
{"type":"request","id":329,"method":"skills.user_action","params":{"skill":"weekly-summary","action":"put","app":"com.isonomic.chat"}}
{"type":"response","id":329,"result":{"user_action":{"token":"ua-101"}}}
{"type":"request","id":309,"token":"tok-chat-1","method":"skills.put","params":{"name":"weekly-summary","description":"Write the weekly summary from the week's notes.","text":"Start with what changed, then what is next.","user_action":"ua-101"}}
{"type":"response","id":309,"result":{"skill":{"skill":{"name":"weekly-summary","root":"personal","state":"proposed","description":"Write the weekly summary from the week's notes.","hash":"c27e4b90a1d35f68"},"document":"---\nname: weekly-summary\ndescription: 'Write the weekly summary from the week''s notes.'\n---\nStart with what changed, then what is next.\n"}}}
{"type":"request","id":330,"method":"skills.user_action","params":{"skill":"tidy-notes","action":"approve"}}
{"type":"response","id":330,"result":{"user_action":{"token":"ua-103"}}}
{"type":"request","id":314,"method":"skills.approve","params":{"name":"tidy-notes","user_action":"ua-103"}}
{"type":"request","id":319,"method":"skills.enable","params":{"name":"plan-a-trip","root":"bundled","on":false}}
{"type":"request","id":324,"method":"skills.remove","params":{"name":"weekly-summary"}}
```

## Shapes

- **`Skill`**: `name`, `root`, `state`, `description`, `hash`, and when set `pinned`, `last_used`, `owner` and `proposed_by`.
- **`name`**: the skill's folder: 1 to 64 characters of `a` to `z`, digits and single hyphens, no hyphen first or last, and not `bundled`, `app` or `personal`.
- **`root`**: `bundled` (shipped with the release, read only), `app` (a first-party app's own, enabled for that app alone; `owner` names it) or `personal` (the person's). Two skills may share a name in different roots; personal wins over app, and app over bundled. So when a proposal and a bundled skill share a name, the shell's call without `root` reaches the proposal: name `root` to reach the other. The same holds for `skills.enable` and `skills.pin`. A newer value decodes as `unrecognized`.
- **`state`**: `on`, `off` (the person switched it off) or `proposed` (a personal skill the person has not approved; it is off). `removed` appears only in a `skill` event. A newer value decodes as `unrecognized`: treat it as not enabled.
- **`description`**: from the header; empty when the header does not read. **`hash`**: the engine's hash of the skill's content; it changes when the content does, and is the `hash` a session's skill results record in `meta`.
- **`pinned`**: the person pinned it; pinned skills are offered first. **`last_used`**: when a session last loaded its instructions, in milliseconds since the Unix epoch.
- **`proposed_by`**: the app that proposed a personal skill, by `skills.put` or from one of its sessions. Absent for a skill the window put. Only the shell is told.
- **`SkillDetail`**: `skill`, `document` (the whole `SKILL.md`) and `files`: the paths beside it that a session may be shown, under `references/` and `assets/`, sorted. Scripts are never listed. File contents are not on the wire.

```json
{"type":"request","id":305,"token":"tok-chat-1","method":"skills.get","params":{"name":"plan-a-trip"}}
{"type":"response","id":305,"result":{"skill":{"skill":{"name":"plan-a-trip","root":"bundled","state":"on","description":"Plan a trip day by day. Use when the person asks for an itinerary.","hash":"9ae1c05d7714f2b3"},"document":"---\nname: plan-a-trip\ndescription: Plan a trip day by day. Use when the person asks for an itinerary.\nmetadata:\n  version: \"2\"\n---\nAsk for the dates first.\n","files":["assets/template.md","references/cities.md"]}}}
```

## Events

`skill`: a kept skill changed, as it now stands: installed, proposed (by `skills.put`, or by a session whose agent saved one), approved, switched, pinned or removed (`state: removed`, the skill's last word). Sent to the shell on its status subscription (`system.subscribe`), like `connection`. A load (`last_used`) sends none. Only the shell is sent it: an app lists again when it needs the skills enabled for it.

```json
{"type":"event","subscription":7,"event":"skill","data":{"name":"weekly-summary","root":"personal","state":"proposed","description":"Write the weekly summary from the week's notes.","hash":"c27e4b90a1d35f68","proposed_by":"com.isonomic.chat"}}
{"type":"event","subscription":7,"event":"skill","data":{"name":"weekly-summary","root":"personal","state":"removed","description":"Write the weekly summary from the week's notes.","hash":"c27e4b90a1d35f68","proposed_by":"com.isonomic.chat"}}
```

## Rules

- **The manifest asks.** `agents: { skills: {} }` in an app's approved manifest lets its sessions be offered skills and lets it call `skills.list` and `skills.get`. Without it every call is `capability_denied`, and the engine's store answers nothing for the app: no skill is enabled for it, whatever a preset says (`auth::authorize_skills`). Which enabled skills a session is then offered is the preset's `[skills]` table.
- **Saving is asked for by name.** `skills: { save: true }` lets the app call `skills.put` and lets its sessions be offered the `skill_save` tool. Without `save` the engine offers `skill_save` to no session of the app, whatever its preset says (`auth::authorize_skill_save`), and keeps nothing such a session proposes.
- **An app sees what is enabled for it**: bundled skills that are on, its own app skills, and personal skills the person approved and left on. A skill that is off, a proposal, and another app's own skill answer `not_found`, as if they did not exist. An app naming another app in `skills.list` is `capability_denied`.
- **Only the window changes a kept skill.** `proto::auth` refuses `skills.approve`, `enable`, `pin`, `remove` and `user_action` to every app token with `capability_denied`, whatever its manifest says.
- **A put only proposes.** `skills.put` keeps a new personal skill that is off and not approved. It never replaces, edits, enables or removes a skill. A name any kept skill has is `skill_exists`: any root, any state, and any app's own skills, since an approved personal skill would win over them in every app. The answer says only that the name is taken.
- **A put is held to what a person can read.** The engine writes the `SKILL.md` itself: a header of `name` and `description`, then `text`. So what is kept reads back as what was sent, and names no tools. `description` is 1 to 1,024 characters, put on one line; `text` is not empty and at most 16 KiB (`skills::MAX_TEXT_BYTES`); neither may hold a character that does not show (a control character other than a line break or a tab, a zero-width character, a direction mark and the like). Spaces at the ends are dropped. Anything else is `invalid_skill`, and the message says which.
- **An app's put needs the person.** Under an app's token `skills.put` without a verified user-action token is `missing_user_action` and nothing is kept, so nothing a model writes proposes a skill this way. The shell's own put needs none.
- **The window mints the tokens.** `skills.user_action` is the shell's alone. It mints only for something the decider can act on: for `put`, an app whose manifest has `save` (else `not_found`) and a name that passes the format (`invalid_skill`) and that no kept skill has (`skill_exists`); for `approve`, a personal skill that is proposed (else `not_found`). `put` without `app`, and `approve` with one, are `bad_request`. A token is random, and good for one decider, one action and one skill: it puts or approves nothing else. It is not spent by a call the engine refuses, and it is void once its skill is acted on by anyone: put under that name, approved or removed.
- **Approving needs the person.** `skills.approve` without a verified user-action token is `missing_user_action`. It is a separate act from whatever let the skill be proposed. A proposal whose name a bundled or app skill has taken since is `skill_exists`. No token is minted for a skill that is approved already, so it is not approved twice. `skills.enable` never approves: on a proposed skill it is `bad_request`.
- **Removing is for personal skills**, in any state; any other name is `not_found`. A person's no to a proposal is `skills.remove`.
- **An agent's save is the same proposal.** A session whose preset has `[skills] save = true`, of an app whose manifest has `save`, is offered the `skill_save` tool. Each call asks the person, showing the name, the description and the whole text; allowed, the skill is kept exactly as by `skills.put`: `proposed`, with `proposed_by` the session's app, and a `skill` event for the window. No session event kind is added: the save is the session's tool call, its approval and its result, whose `meta` records `skill`, `state: proposed` and `hash`.

```json
{"type":"request","id":310,"token":"tok-chat-1","method":"skills.put","params":{"name":"weekly-summary","description":"Write the weekly summary from the week's notes.","text":"Start with what changed, then what is next."}}
{"type":"response","id":310,"error":{"code":"missing_user_action","message":"Proposing a skill needs a user action."}}
{"type":"request","id":312,"method":"skills.put","params":{"name":"plan-a-trip","description":"Plan a trip.","text":"Ask for the dates first."}}
{"type":"response","id":312,"error":{"code":"skill_exists","message":"A skill named plan-a-trip already exists."}}
{"type":"request","id":315,"method":"skills.approve","params":{"name":"tidy-notes"}}
{"type":"response","id":315,"error":{"code":"missing_user_action","message":"Approving a skill needs a user action."}}
{"type":"request","id":316,"token":"tok-chat-1","method":"skills.approve","params":{"name":"weekly-summary","user_action":"ua-104"}}
{"type":"response","id":316,"error":{"code":"capability_denied","message":"app com.isonomic.chat may not call skills.approve"}}
```

## Errors

| Code | When |
| --- | --- |
| `capability_denied` | An app without `agents.skills`; an app token on `approve`, `enable`, `pin`, `remove` or `user_action`; an app naming another app; `skills.put` from an app without `save` |
| `missing_user_action` | An app's `skills.put`, or `skills.approve`, without the person's verified token |
| `skill_exists` | `skills.put`, or a token for one, of a name a kept skill has; `skills.approve` of a proposal whose name was taken since |
| `invalid_skill` | `skills.put` of a name, description or text the format refuses; a token for a put of such a name |
| `not_found` | No such skill for this caller; no personal skill of that name for `approve` and `remove`; `skills.user_action` for an app that may not propose, or for no proposed skill |
| `bad_request` | `skills.enable` of a proposed skill; `skills.user_action` for a `put` without `app`, an `approve` with one, or an action it does not know |

An engine from before this interface answers every method with `unknown_method`, and an older client skips the `skill` event.

## What the engine does

- Answer from its skill store, the one its agent host is given, so the window's list and what sessions are offered never differ. `skills.list` under an app's token is the store's enabled skills for that app; `skills.put` and `skill_save` both end in the store's proposal, with the same checks; the name rule is the store's (`taken`).
- Ask `auth::authorize_skills` for every app the store answers for, and answer nothing for an app without `agents.skills`.
- Send a `skill` event to every shell status subscription for each change, a session's save included.
- **Never offer `skill_save` to a session of an app whose manifest lacks `agents.skills.save`**, whatever the session's preset says: answer the agent host's `ScopeResolver::may_save_skills(app)` from `auth::authorize_skill_save` on the app's newest manifest. The host then leaves the tool out of what the session is offered, and refuses a call to it from a session opened while the app could still save. Refuse such an app's proposal in the store as well.
- Mint user-action tokens in `skills.user_action` as the rules above set out, and verify them for an app's `skills.put` and for `skills.approve`.

## Open points

- **The token's type.** `skills.user_action` answers `user_action { token }` like `approvals.user_action`, with the token as a string; it moves to the shared user-action token type together with the other mint calls. `permissions.request` still has no mint call of its own.
- **Importing a folder.** A skill with files, or with header fields beyond `name` and `description`, is not put over the wire yet; an import by path would be a new method.
- **Reading a file's text**, and paging a very long list, are not on the wire; `skills.list` answers `too_large` past one frame.

## Test engine

`TestEngine::skills()`:

- The store is the harness's own in-memory skill store, shared with the test engine's agent host, and passes the harness's store contract. So a session with `[skills]` in its preset is offered what the window's list shows as enabled, and a scripted `skill_save` lands in the list as `proposed`.
- `add(root, owner, name, document)` keeps a skill as an install would: bundled and app skills on, a personal one proposed. `add_file` puts a file beside it. Nothing is checked on the way in; `add` sends the `skill` event.
- `user_action(Some(app), skill)` mints the person's token for that app's put of that name, and `user_action(None, skill)` for the shell's approval of it, by the rules of `skills.user_action`; where the engine would mint none, the token it returns is good for nothing. `kept()` is every kept skill.
- `engine.grant(manifest)` decides what the store answers for the app: without `agents.skills` its sessions are offered no skill.
- **`skill_save` follows the manifest.** Each grant tells the test engine's agent host whether the app may save (`agents.skills.save`), and a fresh host (`agents().set_profile`, `set_app_token_limit`) is told again. A session of an app without `save` is not offered `skill_save`; a call to it anyway is refused, the person is not asked and nothing is kept. A re-grant that adds or drops `save` holds for the next session, and a session opened before a re-grant that dropped it is refused at the call.
- `hash` is not cryptographic, and `skills.put` records no time.
