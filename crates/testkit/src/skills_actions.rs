// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's user-action tokens for skills, as the window mints them
//! with `skills.user_action`: one for an app's put of one name, or one for
//! the shell's approval of one proposed skill. A token is good for that
//! decider, that action and that skill alone, and is void once the skill
//! is acted on by anyone: put under that name, approved or removed. Tokens
//! are opaque and cannot be worked out from what they are for.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;

use isonomic_proto::skills::SkillAction;

/// What a minted token is good for.
struct Minted {
    /// The app that will call, `None` for the shell.
    decider: Option<String>,
    action: SkillAction,
    skill: String,
}

#[derive(Default)]
pub(crate) struct Actions {
    minted: HashMap<String, Minted>,
    next: u64,
    seed: RandomState,
}

impl Actions {
    /// A token for `decider` to do `action` to `skill`.
    pub(crate) fn mint(
        &mut self,
        decider: Option<&str>,
        action: SkillAction,
        skill: &str,
    ) -> String {
        self.next += 1;
        // No one can work it out from the ids, or from another token.
        let token = format!("ua-{}-{:016x}", self.next, self.seed.hash_one(self.next));
        let minted = Minted {
            decider: decider.map(str::to_string),
            action,
            skill: skill.to_string(),
        };
        self.minted.insert(token.clone(), minted);
        token
    }

    /// Whether `token` is good for this decider, action and skill. It is
    /// not spent here: [`Self::acted`] voids it once the call is done, so
    /// a call the engine refuses spends none.
    pub(crate) fn good(
        &self,
        token: Option<&str>,
        decider: Option<&str>,
        action: SkillAction,
        skill: &str,
    ) -> bool {
        let minted = token.and_then(|t| self.minted.get(t));
        minted.is_some_and(|m| {
            m.decider.as_deref() == decider && m.action == action && m.skill == skill
        })
    }

    /// `skill` was acted on: every token for it is void, whatever it was
    /// for. A name just put voids the tokens to put it; a skill approved
    /// or removed voids the tokens to approve it.
    pub(crate) fn acted(&mut self, skill: &str) {
        self.minted.retain(|_, m| m.skill != skill);
    }
}
