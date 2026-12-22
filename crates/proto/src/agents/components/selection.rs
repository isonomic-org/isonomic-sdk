// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The selection set: prompts, each with the outcome the rules call for (a
//! component, or words only), and a score for a model's answers to them.
//!
//! At least a third of the cases are words only. Run the set against every
//! supported model whenever the rules, the entries or a spec change; a case
//! is one first turn in a fresh session offered every component.

use serde::{Deserialize, Serialize};

use super::{entry, lane, RULES};

/// The cases, one JSON object per line.
pub const CASES: &str = include_str!("../../../selection/cases.jsonl");

/// What a reply should be, or was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Words only, no show or ask call.
    Words,
    /// A call to this show or ask component.
    Component(String),
}

impl Outcome {
    /// Read from the case file: `"words"` or a component name.
    pub fn parse(text: &str) -> Outcome {
        match text {
            "words" => Outcome::Words,
            name => Outcome::Component(name.to_string()),
        }
    }

    /// The outcome of a reply that called these tools, in order: its first
    /// show or ask call, or words when it made none.
    pub fn of_calls<'a>(tools: impl IntoIterator<Item = &'a str>) -> Outcome {
        tools
            .into_iter()
            .find(|t| lane(t).is_some())
            .map_or(Outcome::Words, |t| Outcome::Component(t.to_string()))
    }
}

/// One prompt and what the rules call for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    /// Unique, lower-case words joined by dashes.
    pub id: String,
    /// The person's first message.
    pub prompt: String,
    /// `"words"` or the component the reply should call.
    pub expect: String,
    /// The rule that decides a words-only case, by number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<u8>,
    /// For a words-only case just outside a component's bound: that
    /// component.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<String>,
    /// How many of the counted things the prompt holds, where the expected
    /// (or `near`) component has a [`Count`](super::Count).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

impl Case {
    pub fn expected(&self) -> Outcome {
        Outcome::parse(&self.expect)
    }

    /// Whether the case agrees with the rules: its component is known, a
    /// words-only case names its rule or the component it is near, and a
    /// count sits inside the expected component's bound or outside the
    /// near one's. A count is an error where there is no bound to hold it
    /// to: on a component without one, or on a words case with no `near`.
    pub fn check(&self) -> Result<(), String> {
        let id = &self.id;
        let counted = |name: &str| {
            let entry = entry(name).ok_or(format!("{id}: no component {name}"))?;
            if entry.count.is_none() && self.count.is_some() {
                return Err(format!("{id}: {name} has no bound to count against"));
            }
            Ok(entry.count.zip(self.count))
        };
        if let Some(rule) = self.rule {
            if !RULES.iter().any(|r| r.number == rule) {
                return Err(format!("{id}: no rule {rule}"));
            }
        }
        match self.expected() {
            Outcome::Component(name) => {
                if self.near.is_some() || self.rule.is_some() {
                    return Err(format!("{id}: a component case names no rule or near"));
                }
                if let Some((bound, n)) = counted(&name)? {
                    if !bound.holds(n) {
                        return Err(format!("{id}: {n} {} is outside {name}", bound.of));
                    }
                }
            }
            Outcome::Words => match (&self.near, self.rule) {
                (None, None) => return Err(format!("{id}: words, but no rule or near")),
                (Some(near), _) => match counted(near)? {
                    Some((bound, n)) if bound.holds(n) => {
                        return Err(format!("{id}: {n} {} is inside {near}", bound.of));
                    }
                    Some(_) => {}
                    None => return Err(format!("{id}: near {near} needs a count")),
                },
                (None, Some(_)) if self.count.is_some() => {
                    return Err(format!("{id}: a count needs a near component"));
                }
                (None, Some(_)) => {}
            },
        }
        Ok(())
    }
}

/// Every case in [`CASES`].
pub fn cases() -> Result<Vec<Case>, String> {
    CASES
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(i, line)| serde_json::from_str(line).map_err(|e| format!("line {}: {e}", i + 1)))
        .collect()
}

/// How a model did on the set: the four counts reported for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Score {
    /// The outcome the case expects.
    pub right: u32,
    /// A component, but not the expected one.
    pub wrong_component: u32,
    /// A component where words were right.
    pub component_for_words: u32,
    /// Words where a component was right.
    pub words_for_component: u32,
}

impl Score {
    /// Count one answer.
    pub fn add(&mut self, expected: &Outcome, actual: &Outcome) {
        let slot = match (expected, actual) {
            _ if expected == actual => &mut self.right,
            (Outcome::Words, _) => &mut self.component_for_words,
            (_, Outcome::Words) => &mut self.words_for_component,
            _ => &mut self.wrong_component,
        };
        *slot += 1;
    }

    /// Every answer counted.
    pub fn total(&self) -> u32 {
        self.right + self.wrong_component + self.component_for_words + self.words_for_component
    }
}
