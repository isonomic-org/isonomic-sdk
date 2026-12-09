// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The skills interface: only the window changes a kept skill, a proposed
//! skill exists for no app until the person approves it, and an app
//! reaches skills only as far as its manifest says.
//!
//! Each check proposes one personal skill as the shell, under a name that
//! starts with `conformance-`, and removes it again. No check approves a
//! skill: that takes the person.

use isonomic_client::{AppClient, Skills};
use isonomic_proto::manifest::{AgentsAccess, SkillsAccess};
use isonomic_proto::skills::SkillState;
use isonomic_proto::{Capabilities, ErrorCode};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

const DESCRIPTION: &str = "A skill the conformance checks propose and remove.";
const TEXT: &str = "Nothing to do.";

/// A test app with `agents.skills` and this `save`, or without
/// `agents.skills`.
async fn app(target: &Target, name: &str, skills: Option<bool>) -> Result<AppClient, String> {
    let capabilities = Capabilities {
        agents: Some(AgentsAccess {
            skills: skills.map(|save| SkillsAccess { save }),
            ..Default::default()
        }),
        ..Default::default()
    };
    target.app(manifest(name, capabilities, &[])).await
}

/// Propose `name` as the shell, dropping what an earlier run left.
async fn propose(shell: &Skills, name: &str) -> Outcome {
    let _ = shell.remove(name).await;
    let kept = ok(shell.put(name, DESCRIPTION, TEXT, None).await, "skills.put")?;
    ensure(kept.skill.state == SkillState::Proposed, || {
        format!("a put skill is {:?}, not proposed", kept.skill.state)
    })
}

async fn state(shell: &Skills, name: &str) -> Result<Option<SkillState>, String> {
    let all = ok(shell.list(None).await, "the shell's skills.list")?;
    Ok(all.iter().find(|s| s.name == name).map(|s| s.state))
}

/// An app token is refused `skills.approve`, `enable`, `pin` and `remove`,
/// whatever its manifest says, and the skill stays as it was.
pub async fn shell_only(target: Target) -> Outcome {
    let name = "conformance-shell-only";
    let app = app(&target, "skills-shell-only", Some(true)).await?;
    let shell = target.shell.skills();
    propose(&shell, name).await?;
    let result = async {
        let own = app.skills();
        let denied = ErrorCode::CapabilityDenied;
        let forged = Some("conformance-never-minted");
        refused(own.approve(name, forged).await, denied, "approve")?;
        refused(own.enable(name, None, true).await, denied, "enable")?;
        refused(own.pin(name, None, true).await, denied, "pin")?;
        refused(own.remove(name).await, denied, "remove")?;
        let left = state(&shell, name).await?;
        ensure(left == Some(SkillState::Proposed), || {
            format!("an app's own calls left the skill {left:?}")
        })
    }
    .await;
    let removed = shell.remove(name).await;
    result?;
    ok(removed, "skills.remove")
}

/// `skills.approve` without the person's user-action token, or with one
/// the engine never minted, is refused; the skill stays proposed, and
/// proposed it exists for no app.
pub async fn approve_needs_person(target: Target) -> Outcome {
    let name = "conformance-approve";
    let app = app(&target, "skills-approve", Some(false)).await?;
    let shell = target.shell.skills();
    propose(&shell, name).await?;
    let result = async {
        let missing = ErrorCode::MissingUserAction;
        refused(shell.approve(name, None).await, missing, "no token")?;
        let forged = shell.approve(name, Some("conformance-never-minted")).await;
        refused(forged, missing, "a token never minted")?;
        let on = shell.enable(name, None, true).await;
        refused(on, ErrorCode::BadRequest, "switch a proposed skill on")?;
        let left = state(&shell, name).await?;
        ensure(left == Some(SkillState::Proposed), || {
            format!("a refused approval left the skill {left:?}")
        })?;
        let listed = ok(app.skills().list(None).await, "an app's skills.list")?;
        ensure(listed.iter().all(|s| s.name != name), || {
            "a proposed skill is listed for an app".into()
        })?;
        let read = app.skills().get(name, None).await;
        refused(read, ErrorCode::NotFound, "an app reads a proposed skill")
    }
    .await;
    let removed = shell.remove(name).await;
    result?;
    ok(removed, "skills.remove")?;
    let gone = shell.remove(name).await;
    refused(gone, ErrorCode::NotFound, "remove a skill twice")
}

/// An app reaches skills only as its manifest says: none without
/// `agents.skills`, no other app's list, no `skills.put` without `save`,
/// and none without the person's token. Nothing is kept by a refused put.
pub async fn scoped(target: Target) -> Outcome {
    let name = "conformance-scoped";
    let plain = app(&target, "skills-none", None).await?;
    let reader = app(&target, "skills-reader", Some(false)).await?;
    let writer = app(&target, "skills-writer", Some(true)).await?;
    let shell = target.shell.skills();
    let _ = shell.remove(name).await;
    let denied = ErrorCode::CapabilityDenied;
    refused(
        plain.skills().list(None).await,
        denied,
        "list without skills",
    )?;
    let read = plain.skills().get(name, None).await;
    refused(read, denied, "get without skills")?;
    ok(reader.skills().list(None).await, "an app's skills.list")?;
    let other = "com.isonomic.conformance.skills-writer";
    let named = reader.skills().list(Some(other)).await;
    refused(named, denied, "list another app")?;
    let forged = Some("conformance-never-minted");
    let put = reader.skills().put(name, DESCRIPTION, TEXT, forged).await;
    refused(put, denied, "put without save")?;
    let missing = ErrorCode::MissingUserAction;
    let put = writer.skills().put(name, DESCRIPTION, TEXT, None).await;
    refused(put, missing, "put without a token")?;
    let put = writer.skills().put(name, DESCRIPTION, TEXT, forged).await;
    refused(put, missing, "put with a token never minted")?;
    let left = state(&shell, name).await?;
    ensure(left.is_none(), || {
        format!("a refused put kept a skill: {left:?}")
    })
}

/// A put adds and never replaces, and is held to the format: a name a
/// kept skill has is `skill_exists`, and a name, description or text the
/// format refuses is `invalid_skill`.
pub async fn put_rules(target: Target) -> Outcome {
    let name = "conformance-put";
    let shell = target.shell.skills();
    propose(&shell, name).await?;
    let result = async {
        let again = shell.put(name, DESCRIPTION, TEXT, None).await;
        refused(again, ErrorCode::SkillExists, "a name already kept")?;
        let invalid = ErrorCode::InvalidSkill;
        let free = "conformance-put-invalid";
        for (name, description, text, what) in [
            ("Conformance-Put", DESCRIPTION, TEXT, "an upper-case name"),
            (
                "conformance--put",
                DESCRIPTION,
                TEXT,
                "two hyphens in a row",
            ),
            ("personal", DESCRIPTION, TEXT, "a root's name"),
            (free, "", TEXT, "an empty description"),
            (free, DESCRIPTION, " ", "an empty text"),
            (
                free,
                DESCRIPTION,
                "Do\u{200b} this.",
                "a character that does not show",
            ),
        ] {
            let put = shell.put(name, description, text, None).await;
            refused(put, invalid, what)?;
        }
        let kept = ok(shell.get(name, None).await, "skills.get")?;
        ensure(kept.document.contains(TEXT), || {
            format!("the kept skill does not hold its text: {kept:?}")
        })
    }
    .await;
    let removed = shell.remove(name).await;
    result?;
    ok(removed, "skills.remove")
}
