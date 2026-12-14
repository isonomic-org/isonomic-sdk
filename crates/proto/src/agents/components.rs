// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Components: what the model is told about the show and ask components an
//! app draws, the rules for choosing them, and the limits the engine holds
//! every turn to, whatever the model does.
//!
//! An app passes its catalog text on `sessions.create { components }`; the
//! engine adds it to the session's system text as the section
//! [`SECTION_ID`], only where display tools are offered ([`offered`]).
//! [`catalog`] builds that text from [`RULES`] and [`ENTRIES`]; an app may
//! write its own, within [`MAX_COMPONENTS_BYTES`].
//!
//! The [`selection`] set holds prompts with the outcome the rules call for,
//! to run against every supported model whenever these rules or a spec
//! change.

use crate::{ErrorCode, WireError};

use super::schema::Profile;
use super::{ask, display};

pub mod selection;

/// The most bytes of components text a session takes.
pub const MAX_COMPONENTS_BYTES: usize = 4096;

/// The id of the system text section the components text becomes. A preset
/// may not use it: `presets.put` refuses one that does ([`check_sections`]).
pub const SECTION_ID: &str = "components";

/// The most show (display) tools a session is always offered.
pub const MAX_SHOW_TOOLS: usize = super::kits::MAX_DISPLAY_TOOLS;

/// The most ask widgets a session is always offered: the engine's own cap
/// on an interactive preset. `ask_user`, an engine tool offered on every
/// model, is not counted.
pub const MAX_ASK_TOOLS: usize = 4;

/// The most show calls one turn may make; the next shows its fallback text.
pub const MAX_SHOWS_PER_TURN: u32 = 3;

/// The most asks one turn may make, `ask_user` included.
pub const MAX_ASKS_PER_TURN: u32 = 2;

/// The error code of a show call past [`MAX_SHOWS_PER_TURN`].
pub const SHOW_LIMIT: &str = "display.limit";

/// The error code of an ask past [`MAX_ASKS_PER_TURN`].
pub const ASK_LIMIT: &str = "ask.limit";

/// What the model reads for an ask past [`MAX_ASKS_PER_TURN`].
pub const ASK_IN_WORDS: &str = "Ask in words instead.";

/// Whether a component shows something or asks the person something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// A display tool: shown under the reply, never blocks.
    Show,
    /// An ask widget or `ask_user`: the answer is the call's result.
    Ask,
}

/// The lane of a tool, by name; `None` for a tool that is neither.
pub fn lane(tool: &str) -> Option<Lane> {
    if display::display_spec(tool).is_some() {
        Some(Lane::Show)
    } else if tool == "ask_user" || ask::ask_spec(tool).is_some() {
        Some(Lane::Ask)
    } else {
        None
    }
}

/// Where a rule is told to the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// In the components text, which is left out where display tools are
    /// not offered.
    Catalog,
    /// In the preset's tools section, so it holds for `ask_user` on every
    /// model.
    Tools,
}

/// One rule for choosing a component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    /// Its number, 1 to 7, as the selection set cites it.
    pub number: u8,
    pub text: &'static str,
    pub place: Place,
}

/// The rules, in order.
pub const RULES: [Rule; 7] = [
    Rule {
        number: 1,
        text: "Answer in words unless a component makes the answer easier to use.",
        place: Place::Catalog,
    },
    Rule {
        number: 2,
        text: "At most one show component per reply, unless the person asked for more.",
        place: Place::Catalog,
    },
    Rule {
        number: 3,
        text: "Do not repeat in words what a component shows. Say what it means.",
        place: Place::Catalog,
    },
    Rule {
        number: 4,
        text: "Ask only when you cannot continue well without the answer. Put related questions in one ask. Never ask alongside another tool call.",
        place: Place::Tools,
    },
    Rule {
        number: 5,
        text: "Offer two to four options. Do not add an \"other\" option. The card has one.",
        place: Place::Tools,
    },
    Rule {
        number: 6,
        text: "Never ask for permission or confirmation. If an action needs consent, the app asks.",
        place: Place::Tools,
    },
    Rule {
        number: 7,
        text: "Something to keep or to work on over several turns is a view, not a show.",
        place: Place::Catalog,
    },
];

/// The rules told in one place, in order.
pub fn rules(place: Place) -> impl Iterator<Item = &'static Rule> {
    RULES.iter().filter(move |r| r.place == place)
}

/// A countable bound on when a component fits: from `min` to `max` (no
/// upper bound when `None`) of `of`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub min: u32,
    pub max: Option<u32>,
    /// What is counted, plural: "items", "numbers", "options".
    pub of: &'static str,
}

impl Count {
    /// Whether `n` is within the bound.
    pub fn holds(&self, n: u32) -> bool {
        n >= self.min && self.max.is_none_or(|max| n <= max)
    }
}

/// When to use one component and when not to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// The tool name.
    pub name: &'static str,
    pub lane: Lane,
    pub use_when: &'static str,
    pub avoid_when: &'static str,
    /// The countable part of `use_when`, where it has one.
    pub count: Option<Count>,
}

const fn count(min: u32, max: Option<u32>, of: &'static str) -> Option<Count> {
    Some(Count { min, max, of })
}

/// Every core show and ask component this build knows, show first. The
/// widgets of the found tier are offered one at a time once the model
/// finds them, never told in the catalog, so they have no entry.
pub const ENTRIES: &[Entry] = &[
    Entry {
        name: "show_table",
        lane: Lane::Show,
        use_when: "comparing 3 or more items on shared columns",
        avoid_when: "fewer than 3 items, or the details of one item",
        count: count(3, None, "items"),
    },
    Entry {
        name: "show_steps",
        lane: Lane::Show,
        use_when: "a procedure the person will follow",
        avoid_when: "a single step, or work you do yourself",
        count: None,
    },
    Entry {
        name: "show_metrics",
        lane: Lane::Show,
        use_when: "2 to 6 headline numbers",
        avoid_when: "one number (say it), or more than 6 (use a table)",
        count: count(2, Some(6), "numbers"),
    },
    Entry {
        name: "show_chart",
        lane: Lane::Show,
        use_when: "a trend or a share that needs a picture",
        avoid_when: "numbers whose shape does not matter",
        count: None,
    },
    Entry {
        name: "ask_user",
        lane: Lane::Ask,
        use_when: "one blocking choice with 2 to 4 options",
        avoid_when: "you can go on without the answer, or an action needs consent",
        count: count(2, Some(4), "options"),
    },
    Entry {
        name: "ask_decisions",
        lane: Lane::Ask,
        use_when: "several yes or no questions at once",
        avoid_when: "one question (use ask_user)",
        count: count(2, Some(5), "questions"),
    },
    Entry {
        name: "ask_form",
        lane: Lane::Ask,
        use_when: "2 to 6 typed fields are needed to continue",
        avoid_when: "one fact (ask in words), or more than 6",
        count: count(2, Some(6), "fields"),
    },
    Entry {
        name: "ask_time_slot",
        lane: Lane::Ask,
        use_when: "the answer is a start time on one day",
        avoid_when: "the person already gave the time",
        count: None,
    },
    Entry {
        name: "ask_period",
        lane: Lane::Ask,
        use_when: "the answer is a date or a range of dates",
        avoid_when: "the person already gave the dates",
        count: None,
    },
    Entry {
        name: "ask_amount",
        lane: Lane::Ask,
        use_when: "the answer is one number within a range",
        avoid_when: "the person already gave the number",
        count: None,
    },
];

/// The entry for a component, by tool name.
pub fn entry(name: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.name == name)
}

/// Why [`catalog`] built nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    /// A name with no [`Entry`].
    Unknown(String),
    /// The text would be this many bytes, over [`MAX_COMPONENTS_BYTES`].
    TooLong(usize),
}

/// The components text for a session offered `names`, in that order: the
/// catalog rules, then one line per component.
pub fn catalog(names: &[&str]) -> Result<String, CatalogError> {
    let mut text = String::from("Components\n");
    for rule in rules(Place::Catalog) {
        text.push_str(&format!("- {}\n", rule.text));
    }
    for name in names {
        let entry = entry(name).ok_or_else(|| CatalogError::Unknown(name.to_string()))?;
        text.push_str(&format!(
            "- {}: use for {}; not for {}.\n",
            entry.name, entry.use_when, entry.avoid_when
        ));
    }
    match text.len() {
        n if n > MAX_COMPONENTS_BYTES => Err(CatalogError::TooLong(n)),
        _ => Ok(text),
    }
}

/// The rules for the preset's tools section, one per line.
pub fn tools_rules() -> String {
    rules(Place::Tools)
        .map(|r| format!("- {}\n", r.text))
        .collect()
}

/// Check the components text of a `sessions.create`: over
/// [`MAX_COMPONENTS_BYTES`] is `invalid_preset`, "components: too long".
pub fn check(text: &str) -> Result<(), WireError> {
    if text.len() > MAX_COMPONENTS_BYTES {
        return Err(WireError::new(
            ErrorCode::InvalidPreset,
            "components: too long",
        ));
    }
    Ok(())
}

/// Check the prompt section ids of a preset on `presets.put`: the id
/// [`SECTION_ID`] is the engine's, for the components text, and a preset
/// that uses it is `invalid_preset`, "prompt[i].id: components is
/// reserved", with `i` the index of the first such section.
pub fn check_sections<'a>(ids: impl IntoIterator<Item = &'a str>) -> Result<(), WireError> {
    match ids.into_iter().position(|id| id == SECTION_ID) {
        Some(i) => Err(WireError::new(
            ErrorCode::InvalidPreset,
            format!("prompt[{i}].id: {SECTION_ID} is reserved"),
        )),
        None => Ok(()),
    }
}

/// The components text a session's model is given: `text`, only where
/// display tools are offered on this profile and model; `None` elsewhere,
/// since the components it describes are not offered.
pub fn offered<'a>(
    text: Option<&'a str>,
    profile: Option<&Profile>,
    model: &str,
) -> Option<&'a str> {
    text.filter(|_| display::display_capable(profile, model))
}

/// Whether a set of always-offered tools keeps within the caps: at most
/// [`MAX_SHOW_TOOLS`] show tools and [`MAX_ASK_TOOLS`] ask widgets, each a
/// known one of the core tier, none twice. A widget of the found tier
/// (`display::Tier::Found`) is offered only once the model finds it with
/// `find_widget`, so it is never in this set.
pub fn within_caps(shows: &[&str], asks: &[&str]) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for name in shows.iter().chain(asks) {
        if !seen.insert(name) {
            return Err(format!("{name} is offered twice"));
        }
    }
    if let Some(name) = shows.iter().find(|n| display::display_spec(n).is_none()) {
        return Err(format!("{name} is not a show tool"));
    }
    if let Some(name) = asks.iter().find(|n| ask::ask_spec(n).is_none()) {
        return Err(format!("{name} is not an ask widget"));
    }
    let found = |tier: Option<display::Tier>| tier == Some(display::Tier::Found);
    let shown_tier = |n: &&&str| found(display::display_spec(n).map(|s| s.tier));
    let asked_tier = |n: &&&str| found(ask::ask_spec(n).map(|s| s.tier));
    if let Some(name) = shows
        .iter()
        .find(shown_tier)
        .or(asks.iter().find(asked_tier))
    {
        return Err(format!(
            "{name} is found with find_widget, never always offered"
        ));
    }
    if shows.len() > MAX_SHOW_TOOLS {
        return Err(format!("at most {MAX_SHOW_TOOLS} show tools"));
    }
    if asks.len() > MAX_ASK_TOOLS {
        return Err(format!("at most {MAX_ASK_TOOLS} ask widgets"));
    }
    Ok(())
}

/// What becomes of one show or ask call in a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    /// It goes ahead.
    Yes,
    /// It is refused with this code; a show shows its fallback text, an ask
    /// tells the model [`ASK_IN_WORDS`].
    Refused(&'static str),
}

/// The per-turn limits, counted for one turn. A refused call counts too,
/// so a model that keeps calling stays refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnLimits {
    shows: u32,
    asks: u32,
}

impl TurnLimits {
    /// Count a call to `tool`. A tool of neither lane is always admitted.
    pub fn admit(&mut self, tool: &str) -> Admit {
        let (seen, max, code) = match lane(tool) {
            Some(Lane::Show) => (&mut self.shows, MAX_SHOWS_PER_TURN, SHOW_LIMIT),
            Some(Lane::Ask) => (&mut self.asks, MAX_ASKS_PER_TURN, ASK_LIMIT),
            None => return Admit::Yes,
        };
        *seen += 1;
        match *seen > max {
            true => Admit::Refused(code),
            false => Admit::Yes,
        }
    }
}
