// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Capability tokens: granted only for valid manifests, unknown tokens
//! refused, and a token without a capability refused on every interface.
//! The calls come from the frozen fixtures, so a new method is covered the
//! day its fixture lands.

use std::collections::BTreeSet;

use isonomic_proto::agents::PurgeSessions;
use isonomic_proto::auth::Interface;
use isonomic_proto::documents::DocumentsAccess;
use isonomic_proto::manifest::{
    AgentsAccess, BlobAccess, MemoryAccess, ModelAccess, SkillsAccess, SqlAccess,
};
use isonomic_proto::wallet::WalletAccess;
use isonomic_proto::{Call, Capabilities, ClientMessage, ErrorCode, Json, Token};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

const FIXTURES: &[&str] = &[
    include_str!("../../proto/fixtures/v0/system.jsonl"),
    include_str!("../../proto/fixtures/v0/apps.jsonl"),
    include_str!("../../proto/fixtures/v0/models.jsonl"),
    include_str!("../../proto/fixtures/v0/models-2.jsonl"),
    include_str!("../../proto/fixtures/v0/blobs.jsonl"),
    include_str!("../../proto/fixtures/v0/events.jsonl"),
    include_str!("../../proto/fixtures/v0/sql.jsonl"),
    include_str!("../../proto/fixtures/v0/agents.jsonl"),
    include_str!("../../proto/fixtures/v0/agents-2.jsonl"),
    include_str!("../../proto/fixtures/v0/agents-3.jsonl"),
    include_str!("../../proto/fixtures/v0/identity.jsonl"),
    include_str!("../../proto/fixtures/v0/connections.jsonl"),
    include_str!("../../proto/fixtures/v0/connections-2.jsonl"),
    include_str!("../../proto/fixtures/v0/makers.jsonl"),
    include_str!("../../proto/fixtures/v0/permissions.jsonl"),
    include_str!("../../proto/fixtures/v0/memory.jsonl"),
    include_str!("../../proto/fixtures/v0/skills.jsonl"),
    // The device link's frames and refusals: no requests, listed so the
    // list stays whole.
    include_str!("../../proto/fixtures/v0/link.jsonl"),
    include_str!("../../proto/fixtures/v0/files.jsonl"),
    include_str!("../../proto/fixtures/v0/settings.jsonl"),
    include_str!("../../proto/fixtures/v0/account.jsonl"),
    include_str!("../../proto/fixtures/v0/agent.jsonl"),
    include_str!("../../proto/fixtures/v0/backup.jsonl"),
    include_str!("../../proto/fixtures/v0/wallet.jsonl"),
    include_str!("../../proto/fixtures/v0/documents.jsonl"),
    include_str!("../../proto/fixtures/v0/shared.jsonl"),
];

/// Every call in the fixtures, in order.
pub(crate) fn fixture_calls() -> Result<Vec<Call>, String> {
    let mut calls = Vec::new();
    for line in FIXTURES.iter().flat_map(|f| f.lines()) {
        if !line.contains(r#""type":"request""#) {
            continue;
        }
        match serde_json::from_str::<ClientMessage>(line) {
            Ok(ClientMessage::Request { call, .. }) => calls.push(call),
            Ok(_) => {}
            Err(error) => return Err(format!("fixture does not decode ({error}): {line}")),
        }
    }
    Ok(calls)
}

/// Every capability there is, with nothing in reach beyond the app itself.
pub(crate) fn everything() -> Capabilities {
    Capabilities {
        models: Some(ModelAccess {
            any: true,
            remote: true,
            ..Default::default()
        }),
        blobs: Some(BlobAccess::default()),
        sql: Some(SqlAccess::default()),
        memory: Some(MemoryAccess::default()),
        wallet: Some(WalletAccess::default()),
        documents: Some(DocumentsAccess::default()),
        ..Default::default()
    }
}

/// The shell grants valid manifests, including one with the agents
/// capability, and refuses invalid ones.
pub async fn grant(target: Target) -> Outcome {
    let valid = manifest("grant", everything(), &["conformance_grant"]);
    let token = ok(target.shell.grant(valid.clone()).await, "a valid manifest")?;
    ensure(!token.as_str().is_empty(), || "an empty token".into())?;

    let mut bad_version = valid.clone();
    bad_version.version = "one".into();
    let result = target.shell.grant(bad_version).await;
    refused(result, ErrorCode::InvalidManifest, "version \"one\"")?;

    let mut bad_id = valid.clone();
    bad_id.id = "Conformance".into();
    let result = target.shell.grant(bad_id).await;
    refused(result, ErrorCode::InvalidManifest, "id \"Conformance\"")?;

    let mut agents = valid;
    agents.capabilities.agents = Some(AgentsAccess::default());
    ok(target.shell.grant(agents).await, "the agents capability").map(|_| ())
}

/// A token the engine never issued: `unknown_token`, on any interface.
pub async fn unknown_token(target: Target) -> Outcome {
    let stranger = target.shell.scoped(Token::new("conformance-never-issued"));
    let calls = [
        Call::ModelsList,
        Call::BlobsInfo {
            handle: "conformance-none".into(),
        },
        Call::EventsPublish {
            topic: "conformance.ping".into(),
            data: Json::default(),
            sender: None,
            app: None,
        },
        Call::SqlQuery {
            sql: "select 1".into(),
            params: vec![],
            schema: None,
        },
    ];
    for call in calls {
        let method = call.method();
        refused(stranger.call(call).await, ErrorCode::UnknownToken, method)?;
    }
    Ok(())
}

/// Even an app with every capability never reaches `system`, `apps`,
/// `identity`, `connections`, the model install calls (`models.download`,
/// `download_cancel`, `recommended`, `catalogue`, `remove`, `providers`,
/// `provider_add`, `provider_remove`, `provider_test`, `provider_edit`,
/// `usage`, `remote`, `remote_state`), `approvals.user_action`,
/// `questions.user_action`, `sessions.purge` (whichever app it names, its
/// own included), `permissions.grant`, `permissions.revoke`, `files.undo`,
/// `account`, `skills.approve`, `enable`, `pin`, `remove` or
/// `user_action`, or the shell's memory calls (`memory.export`,
/// `settings`, `configure`, `user_action`). (`system.shutdown` is checked
/// last, on its own.)
pub async fn shell_only(target: Target) -> Outcome {
    let mut capabilities = everything();
    capabilities.agents = Some(AgentsAccess {
        skills: Some(SkillsAccess { save: true }),
        ..Default::default()
    });
    let app = target
        .app(manifest("shell-only", capabilities, &[]))
        .await?;
    for call in fixture_calls()? {
        let shell_only = call.interface().shell_only() || call.window_only();
        if !shell_only || matches!(call, Call::SystemShutdown) {
            continue;
        }
        let method = call.method();
        refused(app.call(call).await, ErrorCode::CapabilityDenied, method)?;
    }
    // The fixtures name other apps; the app's own name is refused too.
    for named in [None, Some("com.isonomic.conformance.shell-only".into())] {
        let purge = Call::SessionsPurge(PurgeSessions { app: named });
        let result = app.call(purge).await;
        refused(result, ErrorCode::CapabilityDenied, "sessions.purge")?;
    }
    Ok(())
}

/// An app with no capabilities is refused every method of every interface
/// that needs one (all but `events`, `settings` and `shared`), and the fixtures cover every such
/// method.
pub async fn every_interface(target: Target) -> Outcome {
    let app = target
        .app(manifest("no-capabilities", Capabilities::default(), &[]))
        .await?;
    let mut covered = BTreeSet::new();
    for call in fixture_calls()? {
        let needs_one = matches!(
            call.interface(),
            Interface::System
                | Interface::Apps
                | Interface::Identity
                | Interface::Connections
                | Interface::Models
                | Interface::Blobs
                | Interface::Sql
                | Interface::Agents
                | Interface::Permissions
                | Interface::Memory
                | Interface::Skills
                | Interface::Files
                | Interface::Account
                | Interface::Agent
                | Interface::Backup
                | Interface::Wallet
                | Interface::Makers
                | Interface::Documents
        );
        if !needs_one || matches!(call, Call::SystemShutdown) {
            continue;
        }
        let method = call.method();
        covered.insert(method);
        refused(app.call(call).await, ErrorCode::CapabilityDenied, method)?;
    }
    let missing: Vec<&str> = Call::METHODS
        .iter()
        .filter(|m| {
            !["events.", "settings.", "shared."]
                .iter()
                .any(|p| m.starts_with(p))
        })
        .filter(|m| **m != "system.shutdown")
        .filter(|m| !covered.contains(*m))
        .copied()
        .collect();
    ensure(missing.is_empty(), || {
        format!("no fixture call for {}", missing.join(", "))
    })
}

/// Models access names models: one outside the list is refused.
pub async fn named_model(target: Target) -> Outcome {
    let only = Capabilities {
        models: Some(ModelAccess {
            ids: vec!["conformance-model".into()],
            ..Default::default()
        }),
        ..Default::default()
    };
    let app = target.app(manifest("one-model", only, &[])).await?;
    let result = app.models().info("conformance-other-model").await;
    refused(
        result,
        ErrorCode::CapabilityDenied,
        "a model outside the list",
    )
}

/// Events need no capability, but an app reaches only its own scope.
pub async fn other_scope(target: Target) -> Outcome {
    let app = target
        .app(manifest("scope", Capabilities::default(), &[]))
        .await?;
    let other = Some("com.isonomic.conformance.elsewhere".to_string());
    let publish = Call::EventsPublish {
        topic: "conformance.ping".into(),
        data: Json::default(),
        sender: None,
        app: other.clone(),
    };
    let subscribe = Call::EventsSubscribe {
        topics: vec![],
        app: other,
    };
    refused(
        app.call(publish).await,
        ErrorCode::CapabilityDenied,
        "publish elsewhere",
    )?;
    refused(
        app.call(subscribe).await,
        ErrorCode::CapabilityDenied,
        "listen elsewhere",
    )
}

/// An app cannot stop the engine, and the engine is still there after it
/// tried.
pub async fn shutdown_refused(target: Target) -> Outcome {
    let app = target.app(manifest("shutdown", everything(), &[])).await?;
    let result = app.call(Call::SystemShutdown).await;
    refused(result, ErrorCode::CapabilityDenied, "system.shutdown")?;
    ok(target.shell.status().await, "status after the refusal").map(|_| ())
}

#[cfg(test)]
mod fixture_files {
    /// The list above names every fixture file, `-2` files included, so
    /// none is left out of the token check.
    #[test]
    fn every_fixture_file_is_checked() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../proto/fixtures/v0");
        let mut files = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(super::FIXTURES.contains(&text.as_str()));
            files += 1;
        }
        assert_eq!(files, super::FIXTURES.len());
    }
}
