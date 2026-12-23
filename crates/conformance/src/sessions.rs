// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `sessions.fork`, `sessions.rename`, `sessions.archive` and `presets.put`
//! beyond what `agents.registry` covers: what each refuses, and that a
//! refused call changes nothing (`docs/interfaces/agents.md`).
//!
//! A fork that succeeds needs a finished turn, and a turn needs input,
//! which no check sends (see `agents.rs`): the fork check covers its
//! refusals only.

use isonomic_proto::agents::{CreateSession, ForkPoint, ListSessions, SessionId, TurnId};
use isonomic_proto::ErrorCode;

use crate::agents::{agents, app_id, purge, PRESET};
use crate::{ensure, ok, refused, Outcome, Target};

/// "Another app's ids answer `not_found`, exactly as if they did not
/// exist": a fork of another app's session, or of a session that does not
/// exist, is `not_found` at either kind of fork point, and makes no
/// session.
pub async fn fork(target: Target) -> Outcome {
    let owner = agents(&target, "agents-fork-owner").await?;
    let other = agents(&target, "agents-fork-other").await?;
    let session = ok(owner.create(PRESET).await, "sessions.create")?;
    let result = async {
        let turn = TurnId::new("t-1");
        let points = [
            ForkPoint::AfterTurn(turn.clone()),
            ForkPoint::BeforeTurn(turn),
        ];
        for at in points {
            let what = format!("another app forks the session ({at:?})");
            let forked = other.fork(&session, at.clone(), None).await;
            refused(forked, ErrorCode::NotFound, &what)?;
            let missing = SessionId::new("conformance-no-such-session");
            let what = format!("a fork of a session that does not exist ({at:?})");
            refused(
                owner.fork(&missing, at, None).await,
                ErrorCode::NotFound,
                &what,
            )?;
        }
        let (listed, _) = ok(other.list(ListSessions::default()).await, "list")?;
        ensure(listed.is_empty(), || {
            format!("a refused fork left {} sessions", listed.len())
        })?;
        let (listed, _) = ok(owner.list(ListSessions::default()).await, "list")?;
        ensure(listed.len() == 1, || {
            format!("the owner has {} sessions, not 1", listed.len())
        })
    }
    .await;
    purge(&target, "agents-fork-owner").await?;
    purge(&target, "agents-fork-other").await?;
    result
}

/// A title over 200 bytes or holding a control character is `bad_request`
/// on `sessions.rename`, and the title stays; another app's rename or
/// archive is `not_found` and changes nothing.
pub async fn rename_archive(target: Target) -> Outcome {
    let owner = agents(&target, "agents-titles").await?;
    let other = agents(&target, "agents-titles-other").await?;
    let request = CreateSession {
        preset: PRESET.into(),
        title: Some("Conformance".into()),
        location_opt_in: false,
        model: None,
        project: None,
        components: None,
        batch: false,
    };
    let session = ok(owner.create_with(request).await, "sessions.create")?;
    let result = async {
        let long = "a".repeat(201);
        let what = "a rename to 201 bytes";
        refused(
            owner.rename(&session, &long).await,
            ErrorCode::BadRequest,
            what,
        )?;
        let control = "Bell\u{7}";
        let what = "a rename to a title holding a control character";
        refused(
            owner.rename(&session, control).await,
            ErrorCode::BadRequest,
            what,
        )?;
        let renamed = other.rename(&session, "Taken").await;
        refused(renamed, ErrorCode::NotFound, "another app's rename")?;
        let archived = other.archive(&session, true).await;
        refused(archived, ErrorCode::NotFound, "another app's archive")?;
        let opened = ok(owner.open(&session).await, "sessions.open")?;
        ensure(
            opened.summary.title.as_deref() == Some("Conformance"),
            || format!("refused renames left {:?}", opened.summary.title),
        )?;
        ensure(!opened.summary.archived, || {
            "another app's refused archive archived it".into()
        })?;
        let fits = "b".repeat(200);
        ok(owner.rename(&session, &fits).await, "a rename to 200 bytes")?;
        let opened = ok(owner.open(&session).await, "open after rename")?;
        ensure(
            opened.summary.title.as_deref() == Some(fits.as_str()),
            || format!("a 200-byte title came back as {:?}", opened.summary.title),
        )
    }
    .await;
    purge(&target, "agents-titles").await?;
    result
}

/// A preset the app may store, at `version`.
fn preset(id: &str, version: u32) -> String {
    format!(
        "id = \"{id}\"\nversion = {version}\nname = \"Conformance put\"\n\
         class = \"interactive\"\n\n[persona]\nprompt = \"Be brief.\"\n\n\
         [model]\nid = \"conformance-model\"\nmax_output_tokens = 256\n\
         reasoning = \"off\"\n\n[limits]\ntokens = 20000\nsteps = 8\nwall_ms = 60000\n"
    )
}

/// `presets.put` answers `preset_saved` with the preset's id; `presets.get`
/// gives back the text and the owner, and `presets.list` lists it under
/// the app. "The host decides what an app reaches: its own ... presets
/// only. Another app's ids answer `not_found`": another app neither reads
/// nor lists it.
///
/// There is no call that deletes a preset, so this one stays. It is
/// stored one version above the one listed, so a second run also stores.
pub async fn presets_put(target: Target) -> Outcome {
    const ID: &str = "conformance-put";
    let owner = agents(&target, "agents-presets-owner").await?;
    let other = agents(&target, "agents-presets-other").await?;
    let listed = ok(owner.presets().await, "presets.list")?;
    let stored = listed
        .iter()
        .filter(|p| p.reference.id.to_string() == ID)
        .map(|p| p.reference.version)
        .max()
        .unwrap_or(0);
    // A new version each run, so an engine that refuses to store a version
    // it already holds still passes on a rerun.
    let text = preset(ID, stored + 1);
    let saved = ok(owner.put_preset(&text).await, "presets.put")?;
    ensure(saved.id.to_string() == ID, || {
        format!("presets.put saved {saved:?}, not {ID}")
    })?;
    let back = ok(owner.preset(ID).await, "presets.get")?;
    ensure(back.text == text, || {
        "presets.get gave back other text".into()
    })?;
    let id = app_id("agents-presets-owner");
    ensure(back.reference == saved, || {
        format!("presets.get gave {:?}, put saved {saved:?}", back.reference)
    })?;
    ensure(
        back.owner.as_ref().map(|o| o.to_string()) == Some(id.clone()),
        || format!("presets.get names the owner {:?}", back.owner),
    )?;
    let listed = ok(owner.presets().await, "presets.list after put")?;
    let mine = listed.iter().find(|p| p.reference.id.to_string() == ID);
    ensure(
        mine.is_some_and(|p| p.owner.as_ref().map(|o| o.to_string()) == Some(id.clone())),
        || format!("presets.list has no {ID} owned by {id}: {mine:?}"),
    )?;
    refused(
        other.preset(ID).await,
        ErrorCode::NotFound,
        "another app's presets.get",
    )?;
    let theirs = ok(other.presets().await, "another app's presets.list")?;
    ensure(
        theirs.iter().all(|p| p.reference.id.to_string() != ID),
        || format!("another app's presets.list shows {ID}"),
    )
}

/// Components text on `sessions.create`: over 4,096 bytes is
/// `invalid_preset` ("components: too long") and makes no session; at the
/// limit the session is created. `presets.put` refuses a preset with a
/// prompt section of the reserved id `components` with `invalid_preset`.
pub async fn components(target: Target) -> Outcome {
    use isonomic_proto::agents::components::MAX_COMPONENTS_BYTES;
    let owner = agents(&target, "agents-components").await?;
    let result = async {
        let with = |n: usize| {
            let mut create = CreateSession::new(PRESET);
            create.components = Some("a".repeat(n));
            create
        };
        let over = owner.create_with(with(MAX_COMPONENTS_BYTES + 1)).await;
        refused(
            over,
            ErrorCode::InvalidPreset,
            "components over 4,096 bytes",
        )?;
        let (listed, _) = ok(owner.list(ListSessions::default()).await, "list")?;
        ensure(listed.is_empty(), || {
            format!("refused components left {} sessions", listed.len())
        })?;
        let at = owner.create_with(with(MAX_COMPONENTS_BYTES)).await;
        ok(at, "sessions.create with 4,096 bytes of components")?;
        let reserved = format!(
            "{}\n[[prompt]]\nid = \"components\"\ntext = \"Use tables.\"\n",
            preset("conformance-reserved", 1)
        );
        refused(
            owner.put_preset(&reserved).await,
            ErrorCode::InvalidPreset,
            "a preset with a components section",
        )
    }
    .await;
    purge(&target, "agents-components").await?;
    result
}
