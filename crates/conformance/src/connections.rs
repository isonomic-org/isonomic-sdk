// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The shell's model setup and tool server connections. Apps are kept out
//! by `tokens.shell_only`, which sends every fixture call; these check what
//! the shell gets.
//!
//! The one connection added is a remote server at an unused local port,
//! removed again at once. No check signs in or names a real server; the
//! built-in connectors named are ones no catalogue holds.

use std::collections::HashSet;

use isonomic_proto::connections::{AddConnection, Availability, Server};
use isonomic_proto::providers::EditProvider;
use isonomic_proto::usage::MAX_PROJECT_BYTES;
use isonomic_proto::{ErrorCode, Message, StreamRequest};

use crate::{ensure, ok, refused, Outcome, Target};

const NO_SUCH: &str = "conformance-no-such-connection";

/// A connection the shell adds is listed with the name and key it gave,
/// and is gone once removed.
pub async fn round_trip(target: Target) -> Outcome {
    let connections = target.shell.connections();
    let add = AddConnection {
        name: "Conformance".into(),
        key: Some("conformance".into()),
        server: Server::Remote {
            url: "http://127.0.0.1:9/conformance".into(),
        },
        secret: None,
    };
    let added = ok(connections.add(add).await, "add")?;
    ensure(!added.id.is_empty(), || "an empty id".into())?;
    ensure(
        added.name == "Conformance" && added.key.as_deref() == Some("conformance"),
        || format!("add answered {added:?}"),
    )?;
    let listed = ok(connections.list().await, "list")?;
    ensure(listed.iter().any(|c| c.id == added.id), || {
        format!("{} is not listed", added.id)
    })?;
    ok(connections.remove(&added.id).await, "remove")?;
    let listed = ok(connections.list().await, "list after remove")?;
    ensure(listed.iter().all(|c| c.id != added.id), || {
        format!("{} is still listed", added.id)
    })?;
    refused(
        connections.remove(&added.id).await,
        ErrorCode::ConnectionNotFound,
        "remove twice",
    )
}

/// A built-in server naming a connector the engine's catalogue does not
/// hold, or a connector that is no catalogue key at all: `bad_request`,
/// and nothing is added.
pub async fn builtin_unknown(target: Target) -> Outcome {
    let connections = target.shell.connections();
    for (connector, what) in [
        ("conformance-no-such-connector", "an unknown connector"),
        ("Conformance Connector", "a malformed connector"),
    ] {
        let add = AddConnection {
            name: "Conformance".into(),
            key: None,
            server: Server::Builtin {
                connector: connector.into(),
            },
            secret: None,
        };
        let answer = connections.add(add).await;
        if let Ok(added) = &answer {
            // Leave nothing behind for the checks after this one.
            let _ = connections.remove(&added.id).await;
        }
        refused(answer, ErrorCode::BadRequest, what)?;
    }
    Ok(())
}

/// An id the engine never minted: `connection_not_found` everywhere.
pub async fn unknown_id(target: Target) -> Outcome {
    let connections = target.shell.connections();
    let found = ErrorCode::ConnectionNotFound;
    refused(connections.sign_in(NO_SUCH).await, found, "sign_in")?;
    refused(connections.remove(NO_SUCH).await, found, "remove")?;
    refused(connections.tools(NO_SUCH).await, found, "tools")
}

/// Each connector the catalogue lists has a key once and a name; one coming
/// soon says why. Every maker one names answers `makers.get` under that
/// id, and an id the engine does not know is `not_found`.
pub async fn catalogue(target: Target) -> Outcome {
    let listed = ok(target.shell.connections().catalogue().await, "catalogue")?;
    let makers = target.shell.makers();
    let mut seen = HashSet::new();
    for connector in &listed {
        let key = &connector.key;
        ensure(seen.insert(key.clone()), || format!("{key} twice"))?;
        ensure(!connector.name.is_empty(), || format!("{key} has no name"))?;
        if let Availability::ComingSoon { reason } = &connector.availability {
            ensure(!reason.is_empty(), || {
                format!("{key} is coming soon, no reason")
            })?;
        }
        if let Some(maker) = &connector.facts.maker {
            let found = ok(makers.get(maker).await, "makers.get")?;
            ensure(&found.id == maker, || {
                format!("{key}: maker {maker} answers {}", found.id)
            })?;
        }
    }
    let unknown = makers.get("conformance-no-such-maker").await;
    refused(unknown, ErrorCode::NotFound, "makers.get")
}

/// The catalogue holds local models only, each once; only a model that
/// does not fit names the memory it needs, and that is more than none.
/// Every maker an entry names answers `models.maker` under that id, and
/// an id the engine does not know is `not_found`.
pub async fn catalogue_local(target: Target) -> Outcome {
    let entries = ok(target.shell.models().catalogue().await, "catalogue")?;
    let mut seen = HashSet::new();
    for entry in &entries {
        let id = &entry.detail.info.id;
        ensure(!entry.detail.info.remote, || format!("{id} is remote"))?;
        ensure(seen.insert(id.clone()), || format!("{id} twice"))?;
        let needs = entry.required_bytes.is_some();
        ensure(!(entry.fits && needs), || {
            format!("{id} fits but has required_bytes")
        })?;
        ensure(entry.required_bytes != Some(0), || {
            format!("{id} needs required_bytes 0")
        })?;
        if let Some(maker) = &entry.facts.maker {
            let found = ok(target.shell.models().maker(maker).await, "models.maker")?;
            ensure(&found.id == maker, || {
                format!("{id}: maker {maker} answers {}", found.id)
            })?;
        }
    }
    let unknown = target
        .shell
        .models()
        .maker("conformance-no-such-maker")
        .await;
    refused(unknown, ErrorCode::NotFound, "models.maker")
}

/// Removing a model the engine does not know: `unknown_model`.
pub async fn remove_unknown(target: Target) -> Outcome {
    refused(
        target
            .shell
            .models()
            .remove("conformance-no-such-model")
            .await,
        ErrorCode::UnknownModel,
        "models.remove",
    )
}

/// Removing a model provider the engine never minted: `provider_not_found`.
/// No check adds a provider: that would call out to one.
pub async fn provider_unknown(target: Target) -> Outcome {
    let models = target.shell.models();
    ok(models.providers().await, "providers")?;
    refused(
        models.remove_provider("conformance-no-such-provider").await,
        ErrorCode::ProviderNotFound,
        "models.provider_remove",
    )
}

/// The shell's remote model calls, without calling out to a provider: an
/// id the engine never minted is `provider_not_found` for a test and an
/// edit, usage has one row per app, project and model and narrows to an
/// app, and the switch reads back what it was set to. The switch is only
/// ever set to what it already is.
pub async fn remote_calls(target: Target) -> Outcome {
    const NO_SUCH: &str = "conformance-no-such-provider";
    let models = target.shell.models();
    let found = ErrorCode::ProviderNotFound;
    let tested = models.test_provider(NO_SUCH).await;
    refused(tested, found, "models.provider_test")?;
    let edit = EditProvider {
        id: NO_SUCH.into(),
        name: Some("Conformance".into()),
        url: None,
        secret: None,
    };
    let edited = models.edit_provider(edit).await;
    refused(edited, found, "models.provider_edit")?;

    let rows = ok(models.usage(None).await, "models.usage")?;
    let mut seen = HashSet::new();
    for row in &rows {
        let key = (row.app.clone(), row.project.clone(), row.model.clone());
        ensure(seen.insert(key), || format!("two usage rows for {row:?}"))?;
    }
    const APP: &str = "com.isonomic.conformance.no-usage";
    let narrowed = ok(models.usage(Some(APP)).await, "models.usage of an app")?;
    ensure(
        narrowed.iter().all(|r| r.app.as_deref() == Some(APP)),
        || format!("usage of {APP} holds another app's rows"),
    )?;

    let on = ok(models.remote().await, "models.remote_state")?;
    ok(models.set_remote(on).await, "models.remote")?;
    let after = ok(models.remote().await, "models.remote_state")?;
    ensure(after == on, || {
        format!("the switch was set to {on} and reads {after}")
    })
}

/// A `project` that is not short plain text is `bad_request`, before a
/// model is chosen, on `models.stream`.
pub async fn project_checked(target: Target) -> Outcome {
    for bad in [" ".to_string(), "x".repeat(MAX_PROJECT_BYTES + 1)] {
        let request = StreamRequest {
            messages: vec![Message::user("conformance")],
            project: Some(bad),
            ..Default::default()
        };
        let stream = target.shell.models().stream(request).await;
        refused(stream.map(|_| ()), ErrorCode::BadRequest, "a bad project")?;
    }
    Ok(())
}
