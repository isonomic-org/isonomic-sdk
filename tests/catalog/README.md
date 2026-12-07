# Test catalog

One YAML file per test in this repository, named `<id>.yaml`. The catalog
says what each test checks, so a new test can be checked against the ones
that exist before it is written, and a run can be reported per test.

## Schema

```yaml
id: proto.frame.close_inside_prefix      # <area>.<feature>.<case>, [a-z0-9_], = file name
layer: adversarial                       # see below
platforms: [linux, macos, windows]       # where the test runs; distinct, at least one
test: crates/proto/tests/hostile_frames.rs::a_close_inside_the_length_prefix_is_an_error_not_a_clean_close
given: "the state before"                # given / when / then, plain sentences
when: "what is done"
then: "what must hold"
fingerprint: "read frame | stream ends inside the length prefix | unexpected eof error not clean close"
generation: 1                            # campaign generation; 0 = written before the campaign
job: "20261205-011128-28691"             # the job that wrote the test ("pre-campaign" for generation 0)
catalogued_by: "20261205-011128-28691"   # optional: the job that wrote this entry, when not the test's job
known_failure: "tests/catalog/test-failures.md#..."  # optional: the test is #[ignore]d for this open bug
retired: "why the test no longer runs"   # optional: see Retiring a test
```

- **area** is the crate (`proto`, `client`, `testkit`, `conformance`, `reports`,
  `words`, `app`, `hello_app`, `xtask`); **feature** the part of it under test.
- **layer** is one of `unit`, `integration`, `property`, `fuzz`, `golden`,
  `platform`, `performance`, `adversarial`, `conformance`.
- **test** is the path from the repository root, `::`, and the test function.
  Function names are unique within a file.
- **fingerprint** names the behaviour checked, as `subject | condition |
  expectation` in canonical form: lowercase ASCII letters and digits, words
  one space apart, clauses split by ` | `. Two tests that check the same
  behaviour have the same fingerprint, whatever their names. Generation 0
  entries were catalogued from the test names; their fingerprint is
  `<area> <feature> | <test name>` until a later generation rewrites it.

## The check

`cargo xtask catalog` runs in CI (Linux only) and fails when:

- a file does not parse, has an unknown field, or breaks a rule above;
- two entries share an id, a fingerprint or a test;
- two fingerprints hold the same words in the same order, with the
  clause marks in other places, or the same letters with words joined
  or split (`eof error`, `eoferror`);
- a fingerprint of generation 1 or later does not have exactly three
  clauses, or one of generation 0 has fewer than two;
- an id's area is not the crate its test is in (`crates/<area>/`,
  `examples/hello-app/` for `hello_app`, `xtask/` for `xtask`);
- generation 0 and the job `pre-campaign` do not go together, or an
  entry is both `retired` and a `known_failure`;
- an entry names a test function that does not exist (unless it is `retired`);
- a test is `#[ignore]`d and its entry has neither `known_failure` nor
  `retired`, or an entry has one of them and its test still runs;
- a test function (`#[test]`, `#[tokio::test]`, or `#[test]` in `proptest!`)
  has no entry.
- an entry's `known_failure` is not `tests/catalog/test-failures.md#<id
  without its dots>`, that file has no `## <id>` section for it, or the
  file has a section no entry points at (a bug fixed and still listed)
  or one section twice.

A test inside a comment does not run, so it is not counted as a test,
wherever the comment starts; block comments nest, as the compiler reads
them. What a string, raw string, byte string or character literal holds
is never a test and never opens a comment. A test attribute counts under
any path that is `test` or ends in `::test` (`#[tokio::test]`, a UI test
attribute), also when `cfg_attr` applies it. A comment after a test
attribute and a visibility on the function (`pub(crate)`) do not hide a
test, nor does an attribute or the function sharing a line with the test
attribute (inside a macro, where the formatter does not reach). A test's
name is read whole, whatever letters it holds. A directory named `target` is skipped only when it is a build
directory (it holds `CACHEDIR.TAG`).

A pull request that adds a test adds its entry in the same change. Before
writing the test, search the fingerprints for the behaviour: if one already
covers it, extend that test instead.

## Retiring a test

A test is never deleted from the catalog. One that should no longer run
(what it tested was removed, or a later test checks the same and more) is
retired: its entry gains `retired:` with the reason, and the test function
is `#[ignore]`d or removed. The entry stays, so its id and fingerprint are
never used again.

## Results

`cargo xtask test-results <out.json>` runs every package's tests, ignored
ones included, and writes one result per id: `pass`, `fail`,
`skipped_platform` (not for this platform), `retired` or `not_run`. A `fail` with
`known_failure` set is an open bug, listed in `test-failures.md`. The task
fails on a `fail` that is not a known failure, on a `not_run`, and on a
`pass` whose entry still carries `known_failure`: the bug is fixed, and
the entry, the `#[ignore]` and the section must go.
