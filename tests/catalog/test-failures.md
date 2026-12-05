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
