// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's `sql` interface against a model of itself: any
//! sequence of queries, writes, batches and live queries by the shell
//! and three apps, in schemas they own, may only read, or may not use,
//! must be answered, logged and pushed exactly as a small reference
//! model says. And two apps must not both own one schema.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use isonomic_client::{AppClient, Client, ClientError, LiveQuery, Sql};
use isonomic_proto::manifest::{Schema, SqlAccess};
use isonomic_proto::sql::{normalize, Column, Statement};
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest, Rows, SqlValue};
use isonomic_testkit::{SqlCall, TestEngine};
use proptest::prelude::*;

/// Who calls: the shell, an app with two schemas that may read `two`, an
/// app with one schema, an app with the capability and no schema of its
/// own that may read `one`, and an app without the capability.
const APPS: [(&str, &[&str], &[&str], bool); 4] = [
    ("com.isonomic.first", &["one", "one_b"], &["two"], true),
    ("com.isonomic.second", &["two"], &[], true),
    ("com.isonomic.reader", &[], &["one"], true),
    ("com.isonomic.none", &["bare"], &[], false),
];
const SCHEMAS: [&str; 5] = ["one", "one_b", "two", "bare", "nowhere"];
/// Three statements, the first two also spelled with other spacing.
const SQL: [&str; 5] = [
    "select a from t",
    " select  a\n\tfrom t ",
    "update t set a = 1",
    "update  t set\na = 1",
    "delete from t",
];

#[derive(Debug, Clone)]
enum Step {
    Query(usize, Option<usize>, usize),
    Execute(usize, Option<usize>, usize),
    Batch(usize, Option<usize>, Vec<usize>),
    Live(usize, Option<usize>, usize),
    Respond(usize, usize, i64),
    Affect(usize, usize, u64),
    Fail(usize),
    Drop(usize),
}

fn step() -> impl Strategy<Value = Step> {
    let who = || 0usize..5;
    let schema = || prop::option::weighted(0.7, 0usize..5);
    let sql = || 0usize..5;
    prop_oneof![
        4 => (who(), schema(), sql()).prop_map(|(w, s, q)| Step::Query(w, s, q)),
        4 => (who(), schema(), sql()).prop_map(|(w, s, q)| Step::Execute(w, s, q)),
        3 => (who(), schema(), prop::collection::vec(sql(), 0..4))
            .prop_map(|(w, s, q)| Step::Batch(w, s, q)),
        4 => (who(), schema(), sql()).prop_map(|(w, s, q)| Step::Live(w, s, q)),
        6 => (0usize..5, sql(), any::<i64>()).prop_map(|(s, q, v)| Step::Respond(s, q, v)),
        2 => (0usize..5, sql(), 0u64..9).prop_map(|(s, q, n)| Step::Affect(s, q, n)),
        1 => (2usize..5).prop_map(Step::Fail),
        2 => (0usize..16).prop_map(Step::Drop),
    ]
}

fn manifest(at: usize) -> Manifest {
    let (id, own, listed, sql) = APPS[at];
    let access = SqlAccess {
        schemas: listed.iter().map(|s| s.to_string()).collect(),
    };
    Manifest {
        id: id.into(),
        name: "Sql".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            sql: sql.then_some(access),
            ..Capabilities::default()
        },
        schemas: own
            .iter()
            .map(|s| Schema {
                name: s.to_string(),
            })
            .collect(),
    }
}

/// The rule: the schema a call runs in, or its refusal.
fn schema_for(who: usize, named: Option<usize>, write: bool) -> Result<&'static str, ErrorCode> {
    let named = named.map(|s| SCHEMAS[s]);
    let Some(app) = who.checked_sub(1) else {
        return named.ok_or(ErrorCode::BadRequest);
    };
    let (_, own, listed, sql) = APPS[app];
    if !sql {
        return Err(ErrorCode::CapabilityDenied);
    }
    let schema = named
        .or(own.first().copied())
        .ok_or(ErrorCode::CapabilityDenied)?;
    match (own.contains(&schema), listed.contains(&schema), write) {
        (true, _, _) | (false, true, false) => Ok(schema),
        _ => Err(ErrorCode::CapabilityDenied),
    }
}

fn rows(value: i64) -> Rows {
    Rows {
        columns: vec![Column {
            name: "a".into(),
            kind: "integer".into(),
        }],
        rows: vec![vec![SqlValue::Int(value)]],
    }
}

fn code<T>(result: &Result<T, ClientError>) -> Option<ErrorCode> {
    match result {
        Ok(_) => None,
        Err(ClientError::Engine(error)) => Some(error.code),
        Err(other) => panic!("not an engine error: {other:?}"),
    }
}

type Key = (&'static str, String);

#[derive(Default)]
struct Model {
    results: HashMap<Key, Rows>,
    affected: HashMap<Key, u64>,
    failing: HashSet<String>,
    log: Vec<SqlCall>,
}

impl Model {
    /// The schema and the statements' keys, logged, or the refusal.
    fn run(
        &mut self,
        who: usize,
        named: Option<usize>,
        write: bool,
        sql: &[usize],
    ) -> Result<Vec<Key>, ErrorCode> {
        let schema = schema_for(who, named, write)?;
        if sql
            .iter()
            .any(|q| self.failing.contains(&normalize(SQL[*q])))
        {
            return Err(ErrorCode::SqlError);
        }
        let keys = sql.iter().map(|q| (schema, normalize(SQL[*q])));
        let keys: Vec<Key> = keys.collect();
        for (n, key) in keys.iter().enumerate() {
            self.log.push(SqlCall {
                app: who.checked_sub(1).map(|app| APPS[app].0.to_string()),
                schema: schema.to_string(),
                sql: key.1.clone(),
                params: vec![SqlValue::Int(n as i64)],
            });
        }
        Ok(keys)
    }
}

struct Held {
    live: LiveQuery,
    key: Key,
    expected: Vec<Rows>,
}

async fn run(steps: Vec<Step>) -> Result<(), TestCaseError> {
    let engine = TestEngine::new();
    let shell: Client = engine.client();
    let apps: Vec<AppClient> = (0..4)
        .map(|at| shell.scoped(engine.grant(&manifest(at))))
        .collect();
    let sql = |who: usize, named: Option<usize>| -> Sql {
        let sql = match who.checked_sub(1) {
            None => shell.sql(),
            Some(app) => apps[app].sql(),
        };
        named.map_or(sql.clone(), |s| sql.in_schema(SCHEMAS[s]))
    };
    let mut model = Model::default();
    let mut held: Vec<Option<Held>> = Vec::new();
    for (n, step) in steps.into_iter().enumerate() {
        match step {
            Step::Query(who, named, q) => {
                let got = sql(who, named).query(SQL[q], vec![0i64.into()]).await;
                let expected = model.run(who, named, false, &[q]);
                prop_assert_eq!(code(&got), expected.clone().err(), "step {}", n);
                if let (Ok(got), Ok(keys)) = (got, expected) {
                    let rows = model.results.get(&keys[0]).cloned().unwrap_or_default();
                    prop_assert_eq!(got, rows, "step {}", n);
                }
            }
            Step::Execute(who, named, q) => {
                let got = sql(who, named).execute(SQL[q], vec![0i64.into()]).await;
                let expected = model.run(who, named, true, &[q]);
                prop_assert_eq!(code(&got), expected.clone().err(), "step {}", n);
                if let (Ok(got), Ok(keys)) = (got, expected) {
                    let rows = model.affected.get(&keys[0]).copied().unwrap_or(0);
                    prop_assert_eq!(got, rows, "step {}", n);
                }
            }
            Step::Batch(who, named, qs) => {
                let statements = qs.iter().enumerate().map(|(at, q)| Statement {
                    sql: SQL[*q].into(),
                    params: vec![SqlValue::Int(at as i64)],
                });
                let got = sql(who, named).batch(statements.collect()).await;
                let expected = model.run(who, named, true, &qs);
                prop_assert_eq!(code(&got), expected.clone().err(), "step {}", n);
                if let (Ok(got), Ok(keys)) = (got, expected) {
                    let rows = keys
                        .iter()
                        .map(|k| model.affected.get(k).copied().unwrap_or(0));
                    prop_assert_eq!(got, rows.collect::<Vec<u64>>(), "step {}", n);
                }
            }
            Step::Live(who, named, q) => {
                let got = sql(who, named).live(SQL[q], vec![0i64.into()]).await;
                let expected = model.run(who, named, false, &[q]);
                prop_assert_eq!(code(&got), expected.clone().err(), "step {}", n);
                if let (Ok(live), Ok(mut keys)) = (got, expected) {
                    let key = keys.remove(0);
                    let rows = model.results.get(&key).cloned().unwrap_or_default();
                    prop_assert_eq!(live.rows(), &rows, "step {}", n);
                    held.push(Some(Held {
                        live,
                        key,
                        expected: Vec::new(),
                    }));
                }
            }
            Step::Respond(s, q, value) => {
                engine.sql().respond(SCHEMAS[s], SQL[q], rows(value));
                let key = (SCHEMAS[s], normalize(SQL[q]));
                for query in held.iter_mut().flatten().filter(|h| h.key == key) {
                    query.expected.push(rows(value));
                }
                model.results.insert(key, rows(value));
            }
            Step::Affect(s, q, count) => {
                engine.sql().affect(SCHEMAS[s], SQL[q], count);
                model
                    .affected
                    .insert((SCHEMAS[s], normalize(SQL[q])), count);
            }
            Step::Fail(q) => {
                engine.sql().fail(SQL[q], "refused");
                model.failing.insert(normalize(SQL[q]));
            }
            Step::Drop(nth) => {
                if let Some(slot) = held.get_mut(nth) {
                    *slot = None;
                }
            }
        }
    }
    // One last result for every query still held marks the end of what
    // it should have seen: the model's results, in order, and no other.
    let keys: HashSet<Key> = held.iter().flatten().map(|h| h.key.clone()).collect();
    for key in keys {
        engine.sql().respond(key.0, &key.1, rows(i64::MIN));
    }
    for (nth, query) in held.iter_mut().enumerate() {
        let Some(query) = query else { continue };
        query.expected.push(rows(i64::MIN));
        for expected in &query.expected {
            let wait = tokio::time::timeout(Duration::from_secs(10), query.live.changed());
            let got = wait.await.expect("a result or the end mark").cloned();
            prop_assert_eq!(
                got.as_ref(),
                Some(expected),
                "live query {} on {:?}",
                nth,
                &query.key
            );
        }
    }
    prop_assert_eq!(engine.sql().statements(), model.log);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// The shell and four apps query, write, batch and open live queries
    /// in schemas they own, may read, or may not use, with and without
    /// naming one, while results, row counts and failing statements are
    /// scripted under them. Every answer is the model's (the result
    /// scripted for that schema and statement whatever its spacing, the
    /// refusal the schema rule gives before a statement's own failure, a
    /// failing batch whole), the log holds exactly the statements that
    /// ran, in order with their parameters, and each live query hears
    /// exactly the results scripted for its schema and statement after
    /// it opened: none of another schema's, none twice, none missing.
    #[test]
    fn any_run_of_sql_calls_is_answered_logged_and_pushed_as_the_schema_rule_says(
        steps in prop::collection::vec(step(), 1..48)
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(run(steps))?;
    }
}

/// A schema belongs to one app. A second app whose manifest declares a
/// schema the first already owns must not be granted it: otherwise it
/// reads and writes the first app's data as its own, and no capability
/// was asked for.
#[tokio::test]
#[ignore = "testkit.sql.schema_claimed_twice: a second app is granted a schema another app owns"]
async fn a_schema_another_app_owns_is_not_granted_to_a_second() {
    let engine = TestEngine::new();
    let shell = engine.client();
    let owner = shell.scoped(engine.grant(&manifest(1)));
    engine
        .sql()
        .respond("two", "select secret from notes", rows(41));
    let mut thief = manifest(2);
    thief.schemas = vec![Schema { name: "two".into() }];
    let granted = shell
        .call(Call::AppsGrant {
            manifest: Box::new(thief.clone()),
        })
        .await;
    assert_eq!(
        code(&granted),
        Some(ErrorCode::InvalidManifest),
        "{granted:?}"
    );
    // And however it was answered, the first app's rows stay its own.
    let thief = shell.scoped(engine.grant(&thief));
    let read = thief
        .sql()
        .in_schema("two")
        .query("select secret from notes", vec![])
        .await;
    assert_eq!(code(&read), Some(ErrorCode::CapabilityDenied), "{read:?}");
    let write = thief
        .sql()
        .in_schema("two")
        .execute("delete from notes", vec![])
        .await;
    assert_eq!(code(&write), Some(ErrorCode::CapabilityDenied), "{write:?}");
    let own = owner.sql().query("select secret from notes", vec![]).await;
    assert_eq!(own.unwrap(), rows(41));
}
