// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A query on a schema an app may only read must be one plain read, and
//! the access level tells the engine to run it read-only.

use isonomic_proto::auth::{authorize_read, authorize_schema, schema_access, SchemaAccess};
use isonomic_proto::manifest::{Schema, SqlAccess};
use isonomic_proto::sql::is_plain_read;
use isonomic_proto::{Capabilities, ErrorCode, Manifest};

#[test]
fn plain_reads_pass() {
    for sql in [
        "select * from people",
        "SELECT id FROM people WHERE name = $1;",
        "  with p as (select 1) select * from p",
        "values (1), (2)",
        "table people",
        "show search_path",
        "explain select 1",
        "explain verbose select 1",
        "explain (format json, costs off) with a as (select 1) select * from a",
        "explain (verbose) table t",
        "explain values (1)",
        "select \"col\", \"t\".\"x\" from \"t\"",
        "select 'delete; drop table x' as s",
        "select \"update\" from t",
        "select 1 -- ; delete from t",
        "select /* /* ; */ insert */ 1",
        "select $$; delete from t$$, $q$ update $q$",
        "select e'it\\'s'",
        "select a$b from t where x = $1",
        "select substring(name for 2) from people",
        "select 'Привет' as hi; ",
        "(select 1) union (select 2)",
        r"select 'it''s', E'a''b\'c', e'\\', E'x\\'",
        "select date'2026-01-01', b'101', x'ff', n'x'",
        "select a$$b, \"x$$y\" from t",
        "select 'a' || 'b', 'c'\n|| 'd'",
        "select $tag_1$ ; delete $tag_1$ from t",
        "select 1, 1.5, .5, 1e5, 1.5e-3, 0x1F, 0o17, 0b101, 1_000 from t",
        "select 1+2, 1::text, (1)from t",
    ] {
        assert!(is_plain_read(sql), "{sql}");
    }
}

#[test]
fn anything_else_is_refused() {
    for sql in [
        "",
        ";",
        "delete from people",
        "insert into people values (1)",
        "update people set name = 'x'",
        "drop table people",
        "create table x (a int)",
        "truncate people",
        "set role other",
        "begin",
        "with gone as (delete from people returning *) select * from gone",
        "with x as (update people set a = 1 returning a) select a from x",
        "select * from people for update",
        "select * from people for share",
        "select * from people for no key update",
        "select * from people for key share",
        "select * into copy from people",
        "explain analyze delete from people",
        "explain (analyze) select 1",
        // An option name may be quoted, and EXPLAIN runs what it explains
        // with `analyze`; it may only explain a read.
        r#"explain ("analyze") select 1"#,
        r#"explain (U&"\0061nalyze") select 1"#,
        r#"explain ("analyze", format json) create table t2 as select * from t"#,
        r#"explain ("analyze") create materialized view m as select 1"#,
        r#"explain ("analyze") execute p"#,
        r#"explain ("analyze") declare c cursor for select 1"#,
        r#"explain (format json, "analyze" true) select 1"#,
        "explain (format json) create table t2 as select 1",
        "explain execute p",
        "explain verbose declare c cursor for select 1",
        "explain (costs off select 1",
        "explain",
        "select 1; delete from people",
        "select 1;; select 2",
        "select 'unterminated",
        "select \"unterminated",
        "select 1 /* unterminated",
        "select $$unterminated",
        "select e'\\''; delete from people; --'",
    ] {
        assert!(!is_plain_read(sql), "{sql}");
    }
}

/// Each of these holds a second statement, a write or a lock after a
/// literal or comment, so each must be refused.
#[test]
fn a_literal_ends_where_the_database_ends_it() {
    for sql in [
        // In an E string both `''` and `\'` are a quote.
        r"select E'a''\''; delete from t; --'",
        r"select e'\\'''; delete from t; --'",
        r"select E'a\\\''; delete from t; --'",
        // A string goes on in the next one across a line break, keeping
        // the first one's escapes; any string after a string is refused.
        "select E'x'\n'\\''; delete from t; --'",
        "select e'x' \r\n\t'\\''; delete from t; --'",
        "select E'x' -- note\n'\\''; delete from t; --'",
        "select 'x'\n'y'",
        "select 'x' 'y'",
        // A number does not take a `$`, so `$$` after it opens a literal.
        "select 1$$ $$; delete from t; --$$",
        "select 1.5e3$$ $$; delete from t; --$$",
        "select 0x1F$q$ $q$; delete from t; --$q$",
        "select 1_000$$ $$; delete from t; --$$",
        "select $1$$ $$; delete from t; --$$",
        "select ($$ $$); delete from t; --$$",
        // A tag is a name that does not start with a digit, a parameter is
        // digits only, and a lone `$` is not a literal.
        "select $1a$ x $1a$",
        "select $a-b$ x $a-b$",
        "select $ 1",
        // A backslash in a standard string, or a string right after a
        // number, reads differently under different settings.
        r"select 'a\'; delete from t; --'",
        r"select 'a\''; delete from t; --'",
        r"select 1e'\''; delete from t; --'",
        "select 1'x'",
        // A letter right after a number: `1into` is `1 into` to some
        // versions.
        "select 1into t",
        "select 1.5into t",
        "select 0x1Finto t",
        "select 1e5into t",
        "select 1e",
        // A NUL byte.
        "select 1\0; delete from t",
        // A `--` comment ends at `\r` as well as `\n`.
        "with a as (select 1) --\r, d as (delete from t returning 1) select 1",
        "select * from t --\rfor update",
        "select * --\rinto newt from t",
        "select 1 --\r; delete from t",
        "select E'a'\n--x\r'\\'; delete from t; --'",
    ] {
        assert!(!is_plain_read(sql), "{sql}");
    }
}

/// A `--` comment ends at the first line break, whichever of `\r\n`, `\n\r`
/// or a lone `\r` or `\n` it is, and what follows is read.
#[test]
fn a_comment_ends_at_any_line_break() {
    for end in ["\n", "\r", "\r\n", "\n\r"] {
        for after in [
            "into newt from t",
            "from t for update",
            "from t for share",
            "; delete from t",
            ", (delete from t returning 1)",
        ] {
            let sql = format!("select * --c{end}{after}");
            assert!(!is_plain_read(&sql), "{sql:?}");
        }
        let sql =
            format!("with a as (select 1) --c{end}, d as (delete from t returning 1) select 1");
        assert!(!is_plain_read(&sql), "{sql:?}");
        let sql = format!("select E'a' --c{end}'\\'; delete from t; --'");
        assert!(!is_plain_read(&sql), "{sql:?}");
        for sql in [
            format!("select a --c{end}from t"),
            format!("select a --c; delete{end}from t --c{end}where b = 1"),
            format!("select 'x' --c{end}|| 'y' from t"),
        ] {
            assert!(is_plain_read(&sql), "{sql:?}");
        }
    }
}

fn chat() -> Manifest {
    Manifest {
        id: "com.isonomic.chat".into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            sql: Some(SqlAccess {
                schemas: vec!["contacts".into()],
            }),
            ..Default::default()
        },
        schemas: vec![Schema {
            name: "chat".into(),
        }],
    }
}

#[test]
fn a_listed_schema_is_read_only() {
    let m = chat();
    let access = |named, write| schema_access(Some(&m), named, write).map(|(_, a)| a);
    assert_eq!(access(None, true), Ok(SchemaAccess::ReadWrite));
    assert_eq!(access(Some("chat"), false), Ok(SchemaAccess::ReadWrite));
    assert_eq!(access(Some("contacts"), false), Ok(SchemaAccess::ReadOnly));
    assert_eq!(
        authorize_schema(Some(&m), Some("contacts"), false),
        Ok("contacts".to_string())
    );
    assert_eq!(
        schema_access(None, Some("contacts"), true).map(|(_, a)| a),
        Ok(SchemaAccess::ReadWrite)
    );
}

#[test]
fn a_query_that_writes_a_listed_schema_is_denied() {
    let m = chat();
    let read = |named, sql| authorize_read(Some(&m), named, sql);
    let denied = read(Some("contacts"), "delete from people").unwrap_err();
    assert_eq!(denied.code, ErrorCode::CapabilityDenied);
    assert_eq!(
        denied.message,
        "app com.isonomic.chat may not write to contacts"
    );
    assert_eq!(
        read(Some("contacts"), "select * from people").map(|(_, a)| a),
        Ok(SchemaAccess::ReadOnly)
    );
    // Its own schema and the shell are not limited to plain reads.
    assert!(read(None, "delete from t returning id").is_ok());
    assert!(authorize_read(None, Some("contacts"), "delete from people").is_ok());
    // A schema it may not use is denied whatever the statement.
    let other = read(Some("notes"), "select 1").unwrap_err();
    assert_eq!(
        other.message,
        "app com.isonomic.chat may not use schema notes"
    );
}
