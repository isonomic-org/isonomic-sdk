// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `skills` interface: the skills the engine keeps and offers to agent
//! sessions. A skill is a folder that teaches an agent one kind of task: a
//! `SKILL.md` with a short header and instructions, and optional files
//! beside it. It is data, never authority: nothing a skill says changes
//! what a session may do.
//!
//! An app whose manifest asks for skills reads the skills enabled for it,
//! and may propose a personal skill when the person acts. The window reads
//! every kept skill and is the only one that approves, switches, pins or
//! removes one. A proposed skill is off, for every app, until the person
//! reads and approves it in the window.
//!
//! Everything a client decodes here is tolerant: a root or a state from a
//! newer engine decodes as `unrecognized`.

use serde::{Deserialize, Serialize};

use crate::agents::AppId;

/// The longest skill name, in characters.
pub const MAX_NAME_CHARS: usize = 64;

/// The longest description, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 1024;

/// The longest instructions `skills.put` takes, in bytes. The person
/// reads all of it before they approve.
pub const MAX_TEXT_BYTES: usize = 16 * 1024;

/// Where a skill comes from. When two skills share a name, personal wins
/// over app, and app over bundled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SkillRoot {
    /// Shipped with the release, read only.
    Bundled,
    /// A first-party app's own skills: enabled for that app alone.
    App,
    /// Written, proposed or imported for the person, and theirs to approve.
    Personal,
    /// A root from a newer engine.
    #[serde(other)]
    Unrecognized,
}

/// Whether a skill is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SkillState {
    /// Enabled: sessions may be offered it.
    On,
    /// Switched off by the person.
    Off,
    /// A personal skill the person has not approved yet. It is off.
    Proposed,
    /// Gone. Only in a `skill` event, as the skill's last word.
    Removed,
    /// A state from a newer engine: treat as not enabled.
    #[serde(other)]
    Unrecognized,
}

/// One kept skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    /// The skill's name, which is its folder's: 1 to 64 characters of `a`
    /// to `z`, digits and single hyphens, no hyphen first or last.
    pub name: String,
    pub root: SkillRoot,
    pub state: SkillState,
    /// What the skill does and when to use it, from its header. Empty for
    /// a skill whose header does not read.
    pub description: String,
    /// The engine's hash of the skill's content: it changes when the
    /// content does, and is the `hash` a session's skill results record.
    pub hash: String,
    /// Whether the person pinned it: pinned skills are offered first.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    /// When a session last loaded its instructions, in milliseconds since
    /// the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used: Option<u64>,
    /// The app an `app` skill belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<AppId>,
    /// The app that proposed a personal skill, by `skills.put` or from one
    /// of its sessions. Absent for a skill the window put. Told to the
    /// shell only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_by: Option<AppId>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// A skill with its text. Answer to `skills.get`, `skills.put`,
/// `skills.approve`, `skills.enable` and `skills.pin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDetail {
    pub skill: Skill,
    /// The whole `SKILL.md`: the header, then the instructions.
    pub document: String,
    /// The files beside it that a session may be shown: paths under
    /// `references/` and `assets/`, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// Params of `skills.list`. An app's `{}` is what is enabled for it; the
/// shell's `{}` is every kept skill, and with `app` what is enabled for
/// that app.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSkills {
    /// Whose skills. Only the shell names another app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
}

/// Params of `skills.get`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetSkill {
    pub name: String,
    /// Which of the skills of that name; the one that wins when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<SkillRoot>,
}

/// Params of `skills.put`: propose a new personal skill. The engine writes
/// the `SKILL.md` itself, a header of `name` and `description` and then
/// `text`, so what is kept reads back as what was sent. An app's call
/// needs a user-action token (`skills.user_action`). `Debug` never prints
/// the token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutSkill {
    pub name: String,
    pub description: String,
    /// The instructions.
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_action: Option<String>,
}

impl std::fmt::Debug for PutSkill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PutSkill")
            .field("name", &self.name)
            .field("description", &self.description)
            .field("text", &self.text)
            .field("user_action", &crate::agents::hidden(&self.user_action))
            .finish()
    }
}

/// Params of `skills.approve`, shell only: the person read a proposed
/// personal skill and approved it. Needs a user-action token
/// (`skills.user_action`). `Debug` never prints the token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApproveSkill {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_action: Option<String>,
}

impl std::fmt::Debug for ApproveSkill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApproveSkill")
            .field("name", &self.name)
            .field("user_action", &crate::agents::hidden(&self.user_action))
            .finish()
    }
}

/// What a skill's user-action token is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SkillAction {
    /// An app's `skills.put` of that name.
    Put,
    /// The shell's `skills.approve` of that proposed skill.
    Approve,
    /// An action from a newer client: nothing is minted for it.
    #[serde(other)]
    Unrecognized,
}

/// Params of `skills.user_action`, shell only: the window mints the token
/// when the person acts. For `put`, `app` is the app that will propose
/// the skill; for `approve` the token is the shell's own and `app` is
/// absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MintSkillAction {
    /// The skill's name.
    pub skill: String,
    pub action: SkillAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppId>,
}

/// Params of `skills.enable`, shell only: switch a skill on or off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnableSkill {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<SkillRoot>,
    pub on: bool,
}

/// Params of `skills.pin`, shell only: pin or unpin a skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinSkill {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<SkillRoot>,
    pub pinned: bool,
}

/// Params of `skills.remove`, shell only: delete a personal skill, in any
/// state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveSkill {
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_prints_a_user_action_token() {
        let put = PutSkill {
            name: "tidy-notes".into(),
            description: "Tidy notes.".into(),
            text: "Steps.".into(),
            user_action: Some("ua-secret-1".into()),
        };
        let approve = ApproveSkill {
            name: "tidy-notes".into(),
            user_action: Some("ua-secret-2".into()),
        };
        let shown = format!(
            "{put:?} {approve:?} {:?} {:?}",
            crate::Call::SkillsPut(put.clone()),
            crate::Call::SkillsApprove(approve.clone())
        );
        assert!(!shown.contains("ua-secret"), "{shown}");
        assert!(shown.contains("user_action: Some(\"..\")"), "{shown}");
    }

    #[test]
    fn values_from_a_newer_engine_still_decode() {
        let json = r#"{"skill":{"name":"tidy-notes","root":"shared","state":"snoozed",
            "description":"Tidy notes.","hash":"h","stars":5},
            "document":"x","files":["references/a.md"],"later":true}"#;
        let got: SkillDetail = serde_json::from_str(json).unwrap();
        assert_eq!(got.skill.root, SkillRoot::Unrecognized);
        assert_eq!(got.skill.state, SkillState::Unrecognized);
        assert_eq!(got.files, ["references/a.md"]);
        assert!(!got.skill.pinned && got.skill.owner.is_none());
    }

    #[test]
    fn a_higher_root_wins() {
        assert!(SkillRoot::Bundled < SkillRoot::App && SkillRoot::App < SkillRoot::Personal);
    }
}
