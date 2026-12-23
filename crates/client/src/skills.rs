// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `skills` interface: the skills agent sessions are offered. An app
//! reads those enabled for it and may propose one when the person acts;
//! the window reads every kept skill and approves, switches, pins and
//! removes.

use std::collections::BTreeMap;

use isonomic_proto::agents::UserActionToken;
use isonomic_proto::skills::{
    ApproveSkill, EnableSkill, GetSkill, ListSkills, MintSkillAction, PinSkill, PutSkill,
    RemoveSkill, Skill, SkillAction, SkillDetail, SkillRoot,
};
use isonomic_proto::{Call, Reply, Token};
use tokio::sync::watch;

use crate::{Client, ClientError};

/// The newest state the engine announced for each skill, by root and name,
/// since this client connected: a removed skill stays, with the state
/// `removed`. Cleared when the connection to the engine drops or the
/// engine ends the status subscription.
pub type SkillStates = BTreeMap<(SkillRoot, String), Skill>;

/// Skill calls, made as the shell or under an app's token.
#[derive(Clone)]
pub struct Skills {
    client: Client,
    token: Option<Token>,
}

impl Skills {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self { client, token }
    }

    async fn detail(&self, call: Call) -> Result<SkillDetail, ClientError> {
        match self.client.send(self.token.clone(), call, None).await? {
            Reply::Skill(detail) => Ok(*detail),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Under an app's token with `None`: the skills enabled for the app,
    /// by root and name. As the shell: every kept skill in any state with
    /// `None`, or what is enabled for the app it names.
    pub async fn list(&self, app: Option<&str>) -> Result<Vec<Skill>, ClientError> {
        let app = app.map(Into::into);
        let call = Call::SkillsList(ListSkills { app });
        match self.client.send(self.token.clone(), call, None).await? {
            Reply::Skills(skills) => Ok(skills),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// One skill with its `SKILL.md` and the names of its files. With no
    /// `root`, the skill of that name that wins. An app reaches only what
    /// is enabled for it; anything else is `not_found`.
    pub async fn get(
        &self,
        name: &str,
        root: Option<SkillRoot>,
    ) -> Result<SkillDetail, ClientError> {
        let name = name.to_string();
        self.detail(Call::SkillsGet(GetSkill { name, root })).await
    }

    /// Propose a new personal skill. It is kept off, and offered to no
    /// session, until the person approves it in the window. An app passes
    /// the person's `user_action` token, or the engine refuses with
    /// `missing_user_action`. A name any kept skill has is `skill_exists`;
    /// a skill that breaks the format is `invalid_skill`.
    pub async fn put(
        &self,
        name: &str,
        description: &str,
        text: &str,
        user_action: Option<&UserActionToken>,
    ) -> Result<SkillDetail, ClientError> {
        self.detail(Call::SkillsPut(PutSkill {
            name: name.to_string(),
            description: description.to_string(),
            text: text.to_string(),
            user_action: user_action.cloned(),
        }))
        .await
    }

    /// Shell only: the person read a proposed skill and approved it. It
    /// is on from then. Needs the person's `user_action` token.
    pub async fn approve(
        &self,
        name: &str,
        user_action: Option<&UserActionToken>,
    ) -> Result<SkillDetail, ClientError> {
        self.detail(Call::SkillsApprove(ApproveSkill {
            name: name.to_string(),
            user_action: user_action.cloned(),
        }))
        .await
    }

    /// Shell only: switch a skill on or off.
    pub async fn enable(
        &self,
        name: &str,
        root: Option<SkillRoot>,
        on: bool,
    ) -> Result<SkillDetail, ClientError> {
        let name = name.to_string();
        self.detail(Call::SkillsEnable(EnableSkill { name, root, on }))
            .await
    }

    /// Shell only: pin or unpin a skill. Pinned skills are offered first.
    pub async fn pin(
        &self,
        name: &str,
        root: Option<SkillRoot>,
        pinned: bool,
    ) -> Result<SkillDetail, ClientError> {
        let name = name.to_string();
        self.detail(Call::SkillsPin(PinSkill { name, root, pinned }))
            .await
    }

    /// Shell only: delete a personal skill, in any state.
    pub async fn remove(&self, name: &str) -> Result<(), ClientError> {
        let name = name.to_string();
        let call = Call::SkillsRemove(RemoveSkill { name });
        match self.client.send(self.token.clone(), call, None).await? {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Shell only: mint the person's token when they act on a skill. For
    /// `SkillAction::Put`, `app` is the app that will call `put` with that
    /// name; for `SkillAction::Approve` the token is the shell's own and
    /// `app` is `None`. The token is good for that one call. It is minted
    /// only for something the decider can act on: otherwise `not_found`,
    /// or `skill_exists` for a put of a name already kept.
    pub async fn user_action(
        &self,
        skill: &str,
        action: SkillAction,
        app: Option<&str>,
    ) -> Result<UserActionToken, ClientError> {
        let call = Call::SkillsUserAction(MintSkillAction {
            skill: skill.to_string(),
            action,
            app: app.map(Into::into),
        });
        match self.client.send(self.token.clone(), call, None).await? {
            Reply::UserAction { token } => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Every `skill` event, folded by root and name; a removed skill
    /// stays in it, with the state `removed`. Await `changed()`; never
    /// poll. Empty after a reconnect or an ended status subscription: call
    /// [`list`](Self::list) then.
    /// The shell's alone: `None` under an app's token, since the events
    /// tell of every app's skills. An app lists again when it needs to.
    pub fn changes(&self) -> Option<watch::Receiver<SkillStates>> {
        match self.token {
            None => Some(self.client.skills_live.clone()),
            Some(_) => None,
        }
    }
}
