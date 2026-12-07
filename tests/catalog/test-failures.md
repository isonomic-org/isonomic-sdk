# Open test failures

Bugs a campaign test found and this repository has not fixed yet. Each test
is `#[ignore]`d with a reason naming its id, and its catalog entry carries
`known_failure`. Each is to be filed as an issue in this repository, labelled
`test-failure`, titled with the test id; the job that found them could not
file issues. Remove the entry, the `#[ignore]` and `known_failure` in the
change that fixes the bug.

## proto.sql.non_finite_float_refused

- **Test:** `crates/proto/tests/properties.rs::a_non_finite_sql_float_is_refused_not_sent_as_null`
- **Found by:** job 20261205-011128-28691, generation 1.
- **What happens:** `SqlValue::Float(f64::NAN)` (or an infinity) has no JSON
  form, and serde_json writes it as `null`. A query parameter `NaN` reaches
  the engine as SQL `NULL`, a different value, with no error on either side.
- **Why not fixed here:** refusing it changes what the SDK accepts on the
  wire (a call that encoded before would fail), so the owner of the wire
  interface should choose between refusing at encode time and a typed form
  for non-finite floats, which would be a protocol change.

## proto.locate.pipe_non_ascii_case

- **Test:** `crates/proto/tests/locate_edges.rs::pipe_names_ignore_case_beyond_ascii`
- **Found by:** job 20261205-011128-28691, generation 1.
- **What happens:** `locate::engine_pipe` folds ASCII case only. Windows
  treats `C:\Users\Ärzte` and `C:\Users\ärzte` as one directory, but they
  name two pipes, so an engine and a window that spell the root
  differently never meet.
- **Why not fixed here:** Windows compares names with its own upper-case
  table, not Unicode lower-casing. Matching it needs a decision (and a
  Windows run) on which folding to freeze; ASCII roots, the frozen
  case, are unaffected.

## proto.manifest.invisible_name_refused

- **Test:** `crates/proto/tests/auth_invariants.rs::a_manifest_name_nobody_can_read_is_refused`
- **Found by:** job 20261205-060001-2906, generation 2.
- **What happens:** `Manifest::validate` refuses a name only when it is
  empty or whitespace. A name of zero-width characters (`U+200B`), a NUL,
  a name holding a line break, or one that starts with a right-to-left
  override (`U+202E`) passes. The rail and the approval prompt then show
  nothing, or text the app did not appear to send.
- **Why not fixed here:** which characters a name may hold is a rule every
  engine applies at `apps.grant`, so tightening it changes which manifests
  are granted, and it needs a choice: refuse control and format
  characters, or require at least one letter or digit. Apps are first
  party today, so nothing depends on it yet.

## proto.sql.integer_outside_i64

- **Test:** `crates/proto/tests/strict_values.rs::an_integer_outside_i64_is_refused_not_read_as_a_float`
- **Found by:** job 20261205-120001-28355, generation 3.
- **What happens:** `SqlValue` is read untagged, so an integer literal that
  does not fit `i64` falls through to `Float`. `9223372036854775808` as a
  parameter reaches the engine as `9.223372036854776e18`: another number,
  bound as another type, with no error on either side. The same holds
  for a value in a reply.
- **Why not fixed here:** it is the sibling of
  `proto.sql.non_finite_float_refused` and wants the same decision from
  the owner of the wire interface: refuse at decode time, or give large
  integers a typed form. A visitor can refuse only what the parser still
  calls an integer (up to `u64::MAX`); anything larger, or below
  `i64::MIN`, already arrives as a float, so a full fix reads the number's
  text.

## proto.manifest.names_read_differently

- **Test:** `crates/proto/tests/strict_values.rs::a_manifest_name_the_database_or_a_path_reads_differently_is_refused`
- **Found by:** job 20261205-120001-28355, generation 3.
- **What happens:** `Manifest::validate` accepts a schema named
  `pg_catalog`, `information_schema` or `public`, one that starts with a
  digit, one over 63 bytes (the database cuts an identifier there, so two
  apps' schemas can become one), and the same schema twice; an id part
  that starts or ends with a dash and an id of any length (ids key
  settings and data, and become file names); a version number with a
  leading zero or too large for any integer; and two kits that differ
  only by padding or case (`files` and `files `).
- **Why not fixed here:** as for `proto.manifest.invisible_name_refused`,
  these are rules every engine applies at `apps.grant`, so tightening them
  changes which manifests are granted. `proto::auth::authorize_schema`
  gives an app everything in a schema its manifest owns, so the reserved
  and overlong schema names matter most. Apps are first party today.

## reports.scrub.key_with_few_digits

- **Test:** `crates/reports/tests/other_marks.rs::a_random_key_goes_however_few_digits_it_holds`
- **Found by:** job 20261205-120001-28355, generation 3.
- **What happens:** `scrub` takes a run of 24 or more key characters for a
  key only when it holds at least 6 digits. Random bytes in base64 hold
  about one digit in six characters, so a 43-character key has fewer than
  6 about one time in three, and then stays in the report whole
  (`sk-…`, a bearer token). Hexadecimal keys are not affected.
- **Why not fixed here:** the digit rule is what keeps model and file
  names (`chat-large-7b-instruct-v0-3-q4_k_m`) in a report. A rule that
  catches base64 keys (mixed case and length, say) also removes some of
  those names, so where to draw the line is a choice for the owner of
  the report format.

## testkit.streams.outlive_their_grant

- **Test:** `crates/testkit/tests/closing_rules.rs::a_stream_delivers_nothing_once_its_token_or_capability_is_gone`
- **Found by:** job 20261205-180001-20614, generation 4.
- **What happens:** a live query and an event stream opened under an app's
  token go on delivering after every token is revoked, and after the app
  is approved again with a manifest that has no `sql` capability. The
  app's next call is refused (`unknown_token`, `capability_denied`), but
  rows from a schema it may no longer read still reach it.
- **Why not fixed here:** the wire has no event that says a live query or
  an event stream was ended by the engine, so the test engine could only
  go quiet, and what an engine does with open streams when a grant
  changes is not written down. It needs the owner of the wire interface
  to choose: end them silently, or with an ending event, which would be
  a protocol change.

## proto.debug.user_action_token_shown

- **Test:** `crates/proto/tests/debug_redaction.rs::debug_of_a_fixture_message_shows_no_user_action_token`
- **Found by:** job 20261205-180001-20614, generation 4.
- **What happens:** the person's user-action token is a plain `String` in
  `DecideApproval::user_action`, `RequestPermission::user_action` and
  `Reply::UserAction`, so `{:?}` of a call or a reply prints it. A
  capability token, a connection secret and the recovery words are all
  redacted there; this token, which stands for the person's own click,
  is the one credential a log line of a failed call would show.
- **Why not fixed here:** redacting it means a type of its own in place
  of `String` in three public types of `isonomic-proto`. The wire does
  not change, but the engine and the window build against those fields,
  so it is the wire owner's change to schedule.

## client.models.unreadable_last_chunk

- **Test:** `crates/client/tests/nearly_right.rs::a_last_chunk_this_build_cannot_read_ends_the_stream`
- **Found by:** job 20261206-000001-12809, generation 5.
- **What happens:** an event this build cannot read is skipped
  (`lenient::decode_server` answers `Skip`), whatever subscription it
  was for. When it is the last event of a stream (a `model_chunk` with
  `stop` whose `usage` counts more tokens than 32 bits hold, a
  `download_progress` with an outcome and a field of another type), the
  stream never ends: `ModelStream::next` and `DownloadStream::next`
  wait for ever, and nothing tells the caller. A session stream shows
  the same loss as a `Gap`, because its events are numbered; a model
  stream and a download have nothing to notice it by.
- **Why not fixed here:** skipping is right for an event of a kind from
  a newer engine, and for one lost app event (they are at most once).
  Ending the stream is right only for an event of a known kind on a
  stream that has a last event, so the reader has to say which
  subscription an unreadable event was for (a new `FromServer` variant
  in `isonomic-proto`) and the client has to choose per kind. That is
  the wire owner's rule to set.

## testkit.agents.session_outlives_model_grant

- **Test:** `crates/testkit/tests/agent_grants.rs::a_session_on_a_named_model_stops_when_the_app_may_no_longer_use_it`
- **Found by:** job 20261206-060001-32545, generation 6.
- **What happens:** `sessions.create { model }` is checked against the
  app's `models` capability once, when the session is made. When the
  shell approves the app again with a manifest that no longer names the
  model, a new session on it is refused, but `sessions.send` to the old
  one still runs the model, under the new token and the old alike. An
  app keeps a model for as long as it keeps a session made on it.
- **Why not fixed here:** the rule for a narrowed manifest is written for
  kits (`docs/interfaces/permissions.md`: what a dropped kit held ends
  at that moment) and not for a session's model. Refusing the input,
  ending the session, or falling back to the preset's model are each
  defensible, the choice is the real engine's to make too, and it shows
  on the wire as a refusal an app must handle. It is the sibling of
  `testkit.streams.outlive_their_grant` and wants the same owner.

## testkit.presets.refused_put_changes_nothing

- **Test:** `crates/testkit/tests/preset_text.rs::a_refused_put_leaves_the_working_preset_as_it_was`
- **Found by:** job 20261206-120001-22010, generation 7.
- **What happens:** `presets.put` of text that does not validate answers
  `invalid_preset` and stores the text all the same, as the preset's
  newest version. From then on `presets.get` returns the refused text,
  and `sessions.create` on a preset that worked a moment ago answers
  `invalid_preset`. The refusal also takes a version number: after a
  refused edit of version 1, a sound version 2 is refused ("must be
  greater than the stored version 2"), and that refusal takes version 3,
  so an app that counts its own versions never catches up; it has to
  read the stored version first. A refused text under a built-in's id
  (`chat`) makes the built-in unusable for the app that sent it.
- **Why not fixed here:** the store is the pinned harness's
  (`harness-host`, `put_preset`: "an invalid preset is stored (and
  listed) with its diagnostics"), which the test engine and the real
  engine both run, and that repository was read-only for this job. It
  is a choice for its owner: keep invalid text as a draft beside the
  last sound version instead of over it, or store nothing on a
  refusal. Until then `docs/interfaces/agents.md` says what a refusal
  does.

## proto.models.non_finite_temperature

- **Test:** `crates/proto/tests/unwritable.rs::a_non_finite_temperature_is_refused_not_sent_as_the_models_default`
- **Found by:** job 20261206-180001-14816, generation 8.
- **What happens:** `StreamRequest::temperature` of `f32::NAN` or an
  infinity has no JSON form, and serde_json writes it as `null`. The
  engine reads `null` as no temperature and runs the model at its
  default: another setting than the app asked for (a division that went
  wrong in the app looks like a model that ignores the setting), with
  no error on either side. Reading is already guarded: a number past
  the 32-bit range is refused (`proto::finite`).
- **Why not fixed here:** it is the encode-side sibling of
  `proto.sql.non_finite_float_refused` and wants the same decision from
  the owner of the wire interface: refusing at encode time makes a call
  that encoded before fail, and that choice should be made once for
  both fields.

## reports.filter.quote_across_lines

- **Test:** `crates/reports/tests/cuts_and_spellings.rs::a_value_quoted_across_two_log_lines_goes_from_both`
- **Found by:** job 20261206-180001-14816, generation 8.
- **What happens:** quoted text is removed line by line, and one mark
  alone on a line is left as text. A value a service quotes over two
  log lines (a database's `unterminated quoted string at or near "…`
  followed by the rest of the statement, a model server's error about a
  prompt with a line break) has one mark on each line, so both halves
  stay: the first on the kept line, the second too wherever the next
  line is kept (`any_log`, the supervisor's own lines).
- **Why not fixed here:** a mark alone does not say which side of it the
  value is on, so the safe rule removes the whole line around any lone
  mark, and an apostrophe is a lone mark in ordinary prose (`can't`).
  Where to draw that line (every kind of mark, or all but the two
  apostrophe kinds; the whole line, or what follows the mark) changes
  what every report keeps, and `docs/reports.md` says today that one
  mark alone is left as text. It is the report format owner's choice.

## testkit.sql.schema_claimed_twice

- **Test:** `crates/testkit/tests/sql_model.rs::a_schema_another_app_owns_is_not_granted_to_a_second`
- **Found by:** job 20261206-180001-14816, generation 8.
- **What happens:** `apps.grant` accepts a manifest that declares, under
  `schemas`, a schema another granted app already owns. Both apps then
  own it: `proto::auth::authorize_schema` lets the second read and
  write the first app's data as its own, with no `sql.schemas` entry
  asked for and nothing shown to the person. `Manifest::validate`
  looks at one manifest only, and the test engine's grant checks
  nothing across apps.
- **Why not fixed here:** who owns a schema when two manifests claim it
  is a rule for every engine at `apps.grant` (refuse the second as
  `invalid_manifest`, or key schemas by app), and it is not written in
  `docs/interfaces/sql.md` or `apps.md`. Refusing in the test engine
  alone would pass apps that the engine then treats otherwise, and a
  conformance check would be needed with it. It is the sibling of
  `proto.manifest.names_read_differently` (reserved and overlong
  schema names) and wants the same owner.

## testkit.providers.unreadable_name_kept

- **Test:** `crates/testkit/tests/provider_attacks.rs::a_name_nobody_can_read_or_list_again_is_not_kept`
- **Found by:** job 20261207-000001-537, generation 9.
- **What happens:** `models.provider_add` keeps any `name` that is not
  blank, any catalogue `key` and any path in `url`. A name of zero-width
  or direction characters, a NUL or a line break is listed in Settings
  as nothing, or as text the person did not type. Three providers whose
  name, key or address is a third of a frame each are all accepted, and
  from then on `models.providers` answers `too_large`: the list cannot
  be read again, so the window cannot show what to remove.
  `connections.add` keeps names the same way.
- **Why not fixed here:** which characters a name may hold, and how long
  a name, a key and an address may be, are limits every engine applies
  at `models.provider_add`, and none is written in
  `docs/interfaces/models.md`. It is the sibling of
  `proto.manifest.invisible_name_refused` and wants the same owner and
  the same answer for manifests, connections and providers.

## testkit.providers.session_outlives_provider

- **Test:** `crates/testkit/tests/provider_attacks.rs::a_session_on_a_removed_providers_model_takes_no_new_turn`
- **Found by:** job 20261207-000001-537, generation 9.
- **What happens:** a session made with `sessions.create { model }` on a
  provider's model goes on taking turns after `models.provider_remove`:
  `sessions.send` is accepted and the test engine's scripted agent
  answers, though the key is forgotten and the model is off the list. A
  new session or `models.stream` on it is refused (`unknown_model`). An
  app tested against this never meets the refusal the engine must give.
- **Why not fixed here:** it is `testkit.agents.session_outlives_model_grant`
  with another cause: a session's model is checked when the session is
  made and never again. What a session does when its model goes (refuse
  the input, end the session, or fall back to the preset's model) is
  one decision for a narrowed manifest and a removed provider, and it
  shows on the wire as a refusal an app must handle.

## client.streams.unread_flood_held

- **Test:** `crates/client/tests/unread_streams.rs::a_stream_nobody_reads_holds_a_bounded_amount_however_much_is_sent`
- **Found by:** job 20261207-060001-12168, generation 10.
- **What happens:** every stream's events wait in a queue without a
  limit until its holder reads them. The client's task reads the
  connection for all streams, so the engine never sees a slow reader
  and its own limit per subscriber never applies. 40,000 events of
  400 bytes on a stream nobody reads cost the client 49 MB; a tab kept
  in the background with a live query or an event stream grows the
  window for as long as its data changes.
- **Why not fixed here:** a limit needs a rule for what is dropped, and
  it differs by kind: a live query needs only its newest result, a
  session stream can name a `Gap`, a model stream and app events have
  nothing to say a loss with. Which to drop, and whether a stream ends
  instead, is the wire owner's choice, with
  `client.models.unreadable_last_chunk`.

## conformance.defects.sql_data_unchecked

- **Test:** `crates/conformance/tests/carried_data.rs::an_engine_that_damages_the_rows_it_answers_fails_a_sql_check`
- **Found by:** job 20261207-060001-12168, generation 10.
- **What happens:** no conformance check reads what `sql` answers.
  `sql.schemas` checks who may read and write where; an engine that
  answers a query's rows reversed with one more, or reports one more
  row changed than a statement changed, passes every check.
- **Why not fixed here:** a check of the data needs statements both the
  engine's database and the test engine run, and the test engine only
  plays back scripted answers: it has no tables. The check needs either
  a scripting hook conformance may use, or a small fixed vocabulary of
  statements the test engine understands. That is a choice for the
  owner of the conformance suite.

## conformance.defects.hollow_unchecked

- **Test:** `crates/conformance/tests/hollow_answers.rs::an_engine_that_only_says_it_cancelled_unsubscribed_or_removed_fails_a_check`
- **Found by:** job 20261207-060001-12168, generation 10.
- **What happens:** an engine that answers `sessions.unsubscribe`,
  `sql.unsubscribe`, `models.cancel`, `models.remove` or
  `models.provider_remove` as done and does nothing passes every check
  but those of refusals: no check looks again after the call.
- **Why not fixed here:** looking again needs a turn in a session, a
  changing table, a running model stream, an installed model or a
  connected provider, and no check makes one today (the same wait as
  `permissions.revoked`, `kits.remember` and `kits.offered`). It goes
  with `conformance.defects.sql_data_unchecked` to the suite's owner.
