// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The selection set agrees with the rules, and its score counts the four
//! ways an answer can come out.

use std::collections::HashSet;

use isonomic_proto::agents::components::selection::{cases, Case, Outcome, Score};
use isonomic_proto::agents::components::{entry, ENTRIES};

fn all() -> Vec<Case> {
    cases().unwrap()
}

#[test]
fn every_case_agrees_with_the_rules() {
    let found: Vec<String> = all().iter().filter_map(|c| c.check().err()).collect();
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn ids_and_prompts_are_unique_and_plain() {
    let cases = all();
    let ids: HashSet<&str> = cases.iter().map(|c| c.id.as_str()).collect();
    let prompts: HashSet<&str> = cases.iter().map(|c| c.prompt.as_str()).collect();
    assert_eq!(ids.len(), cases.len());
    assert_eq!(prompts.len(), cases.len());
    for case in &cases {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        assert!(case.id.chars().all(plain), "{}", case.id);
        assert!(!case.prompt.trim().is_empty() && case.prompt.len() <= 300);
    }
}

#[test]
fn at_least_a_third_are_words_only() {
    let cases = all();
    let words = cases
        .iter()
        .filter(|c| c.expected() == Outcome::Words)
        .count();
    assert!(words * 3 >= cases.len(), "{words} of {}", cases.len());
}

#[test]
fn every_component_is_expected_somewhere() {
    let cases = all();
    for e in ENTRIES {
        let named = Outcome::Component(e.name.to_string());
        assert!(
            cases.iter().any(|c| c.expected() == named),
            "no case expects {}",
            e.name
        );
    }
}

#[test]
fn every_counted_bound_is_tried_inside_and_outside() {
    let cases = all();
    for e in ENTRIES.iter().filter(|e| e.count.is_some()) {
        let inside = cases
            .iter()
            .any(|c| c.expect == e.name && c.count.is_some());
        assert!(inside, "no counted case for {}", e.name);
    }
    // Words-only cases just outside a bound: the table, and the numbers
    // on both sides.
    let near = |name: &str| -> Vec<u32> {
        cases
            .iter()
            .filter(|c| c.near.as_deref() == Some(name))
            .filter_map(|c| c.count)
            .collect()
    };
    assert!(near("show_table").contains(&2));
    let metrics = entry("show_metrics").unwrap().count.unwrap();
    let outside = near("show_metrics");
    assert!(outside.iter().any(|n| *n < metrics.min));
    assert!(outside
        .iter()
        .any(|n| metrics.max.is_some_and(|max| *n > max)));
}

#[test]
fn a_case_that_breaks_a_rule_is_found() {
    let case = |line: &str| serde_json::from_str::<Case>(line).unwrap().check();
    let inside_near = r#"{"id":"a","prompt":"p","expect":"words","near":"show_table","count":3}"#;
    assert!(case(inside_near).unwrap_err().contains("inside show_table"));
    let outside = r#"{"id":"a","prompt":"p","expect":"show_metrics","count":7}"#;
    assert!(case(outside).unwrap_err().contains("outside show_metrics"));
    let bare = r#"{"id":"a","prompt":"p","expect":"words"}"#;
    assert!(case(bare).is_err());
    let unknown = r#"{"id":"a","prompt":"p","expect":"show_map"}"#;
    assert!(case(unknown).unwrap_err().contains("no component show_map"));
    let no_rule = r#"{"id":"a","prompt":"p","expect":"words","rule":8}"#;
    assert!(case(no_rule).is_err());
    let uncounted = r#"{"id":"a","prompt":"p","expect":"words","near":"show_table"}"#;
    assert!(case(uncounted).unwrap_err().contains("needs a count"));
    // A count with nothing to hold it to is an error, not ignored.
    let unbounded_near =
        r#"{"id":"a","prompt":"p","expect":"words","near":"show_chart","count":1}"#;
    assert!(case(unbounded_near).unwrap_err().contains("no bound"));
    let unbounded = r#"{"id":"a","prompt":"p","expect":"show_steps","count":4}"#;
    assert!(case(unbounded)
        .unwrap_err()
        .contains("show_steps has no bound"));
    let rule_count = r#"{"id":"a","prompt":"p","expect":"words","rule":1,"count":2}"#;
    assert!(case(rule_count).unwrap_err().contains("needs a near"));
}

#[test]
fn a_reply_is_its_first_show_or_ask_call() {
    assert_eq!(Outcome::of_calls([]), Outcome::Words);
    assert_eq!(
        Outcome::of_calls(["read_file", "web_search"]),
        Outcome::Words
    );
    assert_eq!(
        Outcome::of_calls(["read_file", "show_table", "ask_user"]),
        Outcome::Component("show_table".into())
    );
    assert_eq!(
        Outcome::of_calls(["ask_user"]),
        Outcome::Component("ask_user".into())
    );
}

#[test]
fn the_score_counts_the_four_outcomes() {
    let words = Outcome::Words;
    let table = Outcome::Component("show_table".into());
    let chart = Outcome::Component("show_chart".into());
    let mut score = Score::default();
    score.add(&words, &words);
    score.add(&table, &table);
    score.add(&table, &chart);
    score.add(&words, &chart);
    score.add(&table, &words);
    score.add(&table, &words);
    let expected = Score {
        right: 2,
        wrong_component: 1,
        component_for_words: 1,
        words_for_component: 2,
    };
    assert_eq!(score, expected);
    assert_eq!(score.total(), 6);
}

/// A model that always answers in words scores at least a third: the
/// floor the set's words-only share sets.
#[test]
fn words_always_scores_the_words_share() {
    let cases = all();
    let mut score = Score::default();
    for case in &cases {
        score.add(&case.expected(), &Outcome::Words);
    }
    assert_eq!(score.total() as usize, cases.len());
    assert_eq!(score.wrong_component + score.component_for_words, 0);
    assert!(score.right * 3 >= score.total());
}
