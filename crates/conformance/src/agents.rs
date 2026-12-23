// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The agents interface for an app that holds the capability: presets, the
//! session registry, replay from a sequence number, isolation between apps
//! and purge.
//!
//! No check sends input. Sending runs the engine's model, whose words a
//! check cannot know; scripted turns stay in the testkit's own tests. Every
//! check has the shell purge what it created: purge is the shell's alone.

use std::time::Duration;

use isonomic_client::{Agents, SessionStream, SessionUpdate};
use isonomic_proto::agents::{CreateSession, ListSessions, SessionEvent};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::usage::MAX_PROJECT_BYTES;
use isonomic_proto::{Call, Capabilities, ErrorCode};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

/// The built-in preset every host ships.
pub(crate) const PRESET: &str = "chat";

pub(crate) async fn agents(target: &Target, name: &str) -> Result<Agents, String> {
    let capabilities = Capabilities {
        agents: Some(AgentsAccess::default()),
        ..Default::default()
    };
    let app = target.app(manifest(name, capabilities, &[])).await?;
    Ok(app.agents())
}

async fn event(stream: &mut SessionStream) -> Result<SessionEvent, String> {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), stream.next()).await {
            Ok(Some(SessionUpdate::Event(event))) => return Ok(*event),
            Ok(Some(SessionUpdate::Delta(_))) => continue,
            Ok(Some(SessionUpdate::Ended(reason))) => {
                return Err(format!("the session stream ended: {reason:?}"))
            }
            Ok(Some(SessionUpdate::Gap { after, next })) => {
                return Err(format!("the stream skipped from seq {after} to {next}"))
            }
            Ok(Some(SessionUpdate::Behind { after })) => {
                return Err(format!("the stream fell behind after seq {after}"))
            }
            Ok(Some(_)) => continue,
            Ok(None) => return Err("the session stream closed".into()),
            Err(_) => return Err("no session event within 5 s".into()),
        }
    }
}

/// The id `manifest` gives the app called `name`.
pub(crate) fn app_id(name: &str) -> String {
    format!("com.isonomic.conformance.{name}")
}

/// Purge is the shell's alone, so the shell cleans up after each check.
pub(crate) async fn purge(target: &Target, name: &str) -> Outcome {
    let purged = target.shell.agents().purge(Some(&app_id(name))).await;
    ok(purged, "the shell's purge").map(|_| ())
}

/// The built-in preset is listed and readable; invalid text is refused with
/// its diagnostics.
pub async fn presets(target: Target) -> Outcome {
    let agents = agents(&target, "agents-presets").await?;
    let listed = ok(agents.presets().await, "presets.list")?;
    ensure(
        listed.iter().any(|p| p.reference.id.to_string() == PRESET),
        || format!("presets.list has no {PRESET}: {listed:?}"),
    )?;
    let chat = ok(agents.preset(PRESET).await, "presets.get")?;
    ensure(!chat.text.is_empty(), || "presets.get: empty text".into())?;
    let broken = agents
        .put_preset("id = \"broken\"\nversion = \"one\"")
        .await;
    refused(
        broken,
        ErrorCode::InvalidPreset,
        "presets.put of invalid text",
    )
}

/// Create, list, open, rename, archive and restore, each visible in the next
/// read.
pub async fn registry(target: Target) -> Outcome {
    let agents = agents(&target, "agents-registry").await?;
    let request = CreateSession {
        preset: PRESET.into(),
        title: Some("Conformance".into()),
        location_opt_in: false,
        model: None,
        project: None,
        components: None,
        batch: false,
    };
    let session = ok(agents.create_with(request).await, "sessions.create")?;
    let result = async {
        let (listed, _) = ok(agents.list(ListSessions::default()).await, "list")?;
        ensure(listed.iter().any(|s| s.id == session), || {
            "sessions.list leaves out the new session".into()
        })?;
        ok(agents.rename(&session, "Renamed").await, "sessions.rename")?;
        let opened = ok(agents.open(&session).await, "sessions.open")?;
        ensure(opened.summary.title.as_deref() == Some("Renamed"), || {
            format!("title after rename: {:?}", opened.summary.title)
        })?;
        ok(agents.archive(&session, true).await, "sessions.archive")?;
        let archived = ListSessions {
            archived: Some(true),
            ..Default::default()
        };
        let (listed, _) = ok(agents.list(archived).await, "list archived")?;
        ensure(listed.iter().any(|s| s.id == session && s.archived), || {
            "an archived session is not listed as archived".into()
        })?;
        ok(agents.archive(&session, false).await, "restore")?;
        let opened = ok(agents.open(&session).await, "open after restore")?;
        ensure(!opened.summary.archived, || {
            "a restored session is still archived".into()
        })
    }
    .await;
    purge(&target, "agents-registry").await?;
    result
}

/// A new session's log starts with `session.start` at seq 1, and a
/// subscriber resuming from a seq gets the next one first.
pub async fn replay(target: Target) -> Outcome {
    let agents = agents(&target, "agents-replay").await?;
    let session = ok(agents.create(PRESET).await, "sessions.create")?;
    let result = async {
        let mut all = ok(agents.subscribe(&session, 0).await, "subscribe from 0")?;
        let first = event(&mut all).await?;
        ensure(first.seq == 1, || format!("first seq is {}", first.seq))?;
        ensure(first.event.type_name() == "session.start", || {
            format!("first event is {}", first.event.type_name())
        })?;
        let second = event(&mut all).await?;
        let mut resumed = ok(agents.subscribe(&session, 1).await, "subscribe from 1")?;
        let again = event(&mut resumed).await?;
        ensure(again == second, || {
            format!("from 1, got seq {} instead of {}", again.seq, second.seq)
        })
    }
    .await;
    purge(&target, "agents-replay").await?;
    result
}

/// Another app's session answers `not_found` everywhere, as if it did not
/// exist, and is not listed.
pub async fn isolated(target: Target) -> Outcome {
    let owner = agents(&target, "agents-owner").await?;
    let other = agents(&target, "agents-other").await?;
    let session = ok(owner.create(PRESET).await, "sessions.create")?;
    let result = async {
        refused(other.open(&session).await, ErrorCode::NotFound, "open")?;
        refused(
            other.subscribe(&session, 0).await,
            ErrorCode::NotFound,
            "subscribe",
        )?;
        let renamed = other.rename(&session, "Taken").await;
        refused(renamed, ErrorCode::NotFound, "rename")?;
        let sent = other.send_text(&session, "Hijack").await;
        refused(sent, ErrorCode::NotFound, "send")?;
        let owner_id = app_id("agents-owner");
        let owner_id = owner_id.as_str();
        let purged = other.purge(Some(owner_id)).await;
        refused(
            purged,
            ErrorCode::CapabilityDenied,
            "purge naming the owner",
        )?;
        let pending = other.approvals(Some(owner_id)).await;
        refused(
            pending,
            ErrorCode::CapabilityDenied,
            "approvals naming the owner",
        )?;
        ok(owner.open(&session).await, "the owner's session after that")?;
        let (listed, _) = ok(other.list(ListSessions::default()).await, "list")?;
        ensure(listed.iter().all(|s| s.id != session), || {
            "another app's session is listed".into()
        })
    }
    .await;
    purge(&target, "agents-owner").await?;
    result
}

/// An app cannot purge, not even its own sessions (a purge clears its
/// usage meter too). The shell's purge deletes the sessions of the app it
/// names and leaves every other app's.
pub async fn purge_shell_only(target: Target) -> Outcome {
    let mine = agents(&target, "agents-purge").await?;
    let theirs = agents(&target, "agents-kept").await?;
    let gone = ok(mine.create(PRESET).await, "create mine")?;
    let kept = ok(theirs.create(PRESET).await, "create theirs")?;
    let result = async {
        let id = app_id("agents-purge");
        for named in [None, Some(id.as_str())] {
            let what = format!("an app's purge of its own sessions ({named:?})");
            refused(mine.purge(named).await, ErrorCode::CapabilityDenied, &what)?;
        }
        ok(mine.open(&gone).await, "open after the refused purge")?;
        let shell = target.shell.agents();
        let report = ok(shell.purge(Some(&id)).await, "the shell's purge")?;
        ensure(report.sessions >= 1, || {
            format!("purge reported {report:?}")
        })?;
        refused(
            mine.open(&gone).await,
            ErrorCode::NotFound,
            "open after purge",
        )?;
        ok(
            theirs.open(&kept).await,
            "the other app's session after purge",
        )
        .map(|_| ())
    }
    .await;
    purge(&target, "agents-purge").await?;
    purge(&target, "agents-kept").await?;
    result
}

/// The shell's purge must name an app: `sessions.purge {}` is `bad_request`,
/// never a purge of everything, and no session goes.
pub async fn purge_names_app(target: Target) -> Outcome {
    let mine = agents(&target, "agents-purge-unnamed").await?;
    let session = ok(mine.create(PRESET).await, "sessions.create")?;
    let result = async {
        let unnamed = target.shell.agents().purge(None).await;
        let what = "the shell's sessions.purge naming no app";
        refused(unnamed, ErrorCode::BadRequest, what)?;
        ok(mine.open(&session).await, "open after the refused purge").map(|_| ())
    }
    .await;
    purge(&target, "agents-purge-unnamed").await?;
    result
}

/// Unsubscribing from a stream that is not open is refused.
pub async fn unknown_subscription(target: Target) -> Outcome {
    let capabilities = Capabilities {
        agents: Some(AgentsAccess::default()),
        ..Default::default()
    };
    let app = target
        .app(manifest("agents-unsubscribe", capabilities, &[]))
        .await?;
    let call = Call::SessionsUnsubscribe {
        subscription: u64::MAX,
    };
    let what = "sessions.unsubscribe";
    refused(app.call(call).await, ErrorCode::UnknownSubscription, what)
}

/// A preset an app may store, running on `model`.
pub(crate) fn preset_on(id: &str, model: &str) -> String {
    format!(
        "id = \"{id}\"\nversion = 1\nname = \"Conformance\"\nclass = \"interactive\"\n\n\
         [persona]\nprompt = \"Be brief.\"\n\n\
         [model]\nid = \"{model}\"\nmax_output_tokens = 256\nreasoning = \"off\"\n\n\
         [limits]\ntokens = 20000\nsteps = 8\nwall_ms = 60000\n"
    )
}

/// A session's model follows the app's manifest whether it is named on
/// `sessions.create` or reached through a preset the app stored.
pub async fn model_rules(target: Target) -> Outcome {
    use isonomic_proto::manifest::ModelAccess;
    let capabilities = Capabilities {
        agents: Some(AgentsAccess::default()),
        models: Some(ModelAccess {
            ids: vec!["conformance-allowed".into()],
            ..Default::default()
        }),
        ..Default::default()
    };
    let app = target
        .app(manifest("agents-models", capabilities, &[]))
        .await?;
    let agents = app.agents();
    let named = CreateSession {
        preset: PRESET.into(),
        title: None,
        location_opt_in: false,
        model: Some("conformance-other".into()),
        project: None,
        components: None,
        batch: false,
    };
    let refused = agents.create_with(named).await;
    refused_with(
        refused,
        ErrorCode::CapabilityDenied,
        "a named model outside the manifest",
    )?;
    // A bad project is refused before the engine looks for the model,
    // here one the manifest allows and the engine need not have.
    for bad in [" ".to_string(), "x".repeat(MAX_PROJECT_BYTES + 1)] {
        let badly = CreateSession {
            model: Some("conformance-allowed".into()),
            project: Some(bad),
            ..named_like()
        };
        let refused = agents.create_with(badly).await;
        refused_with(refused, ErrorCode::BadRequest, "a bad project on a session")?;
    }
    let stored = ok(
        agents
            .put_preset(&preset_on("conformance-other", "conformance-other"))
            .await,
        "presets.put",
    )?;
    let through = agents.create(&stored.id.to_string()).await;
    let reply = refused_with(
        through,
        ErrorCode::CapabilityDenied,
        "a model reached through the app's own preset",
    );
    let titled = preset_on("conformance-titled", "conformance-allowed").replace(
        "reasoning = \"off\"\n",
        "reasoning = \"off\"\ntitle_model = \"conformance-other\"\n",
    );
    let stored = ok(
        agents.put_preset(&titled).await,
        "presets.put with a title model",
    )?;
    let title = agents.create(&stored.id.to_string()).await;
    let title = refused_with(
        title,
        ErrorCode::CapabilityDenied,
        "a title model reached through the app's own preset",
    );
    purge(&target, "agents-models").await?;
    reply.and(title)
}

/// Purging a session ends its stream with `session_ended`, told apart from
/// a dropped connection.
pub async fn session_ended(target: Target) -> Outcome {
    let agents = agents(&target, "agents-ended").await?;
    let session = ok(agents.create(PRESET).await, "sessions.create")?;
    let mut stream = ok(agents.subscribe(&session, 0).await, "subscribe")?;
    event(&mut stream).await?;
    purge(&target, "agents-ended").await?;
    loop {
        match tokio::time::timeout(Duration::from_secs(5), stream.next()).await {
            Ok(Some(SessionUpdate::Ended(_))) => return Ok(()),
            Ok(Some(_)) => continue,
            Ok(None) => return Err("the stream closed without session_ended".into()),
            Err(_) => return Err("no session_ended within 5 s of the purge".into()),
        }
    }
}

fn refused_with<T: std::fmt::Debug>(
    result: Result<T, isonomic_client::ClientError>,
    code: ErrorCode,
    what: &str,
) -> Outcome {
    refused(result, code, what)
}

/// A session request on the conformance preset, naming nothing else.
fn named_like() -> CreateSession {
    CreateSession {
        preset: PRESET.into(),
        title: None,
        location_opt_in: false,
        model: None,
        project: None,
        components: None,
        batch: false,
    }
}
