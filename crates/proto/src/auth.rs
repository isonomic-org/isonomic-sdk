// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Capability checks, shared by the engine and the testkit so both refuse
//! exactly the same calls.
//!
//! A call made without a token comes from the shell (the window itself),
//! but only on the window's own endpoint (`locate::window_socket`, or
//! `locate::window_pipe` on Windows). On the engine endpoint, where apps
//! connect, the engine refuses a call without a token (`capability_denied`)
//! before it gets here.
//! A call made with an app's token is checked against
//! the capabilities in that app's approved manifest. Shell-only interfaces
//! (`system`, `apps`, `identity`, `connections`, `account`) are refused to every app
//! token, and so are `sessions.purge`, `permissions.grant`,
//! `permissions.revoke`, `files.undo`, the skill calls that change a kept
//! skill, and the shell's memory calls (`memory.export`, `settings`,
//! `configure`, `user_action`). A call over the device link comes from a
//! [`Caller::Remote`], checked against the allow-list in [`crate::remote`]
//! and never against the shell's or an app's rules.

use crate::backup::{check_configure, check_list, check_restore};
use crate::manifest::{check_schema_name, Capabilities, Manifest, ManifestError};
use crate::memory::ScopeKind;
use crate::{agents, files, permissions, skills, Call, ErrorCode, WireError};

#[path = "auth_models.rs"]
mod models;
#[path = "auth_scopes.rs"]
mod scopes;
pub use models::{authorize_model, session_models};
use scopes::{app_scope, named_scope, names_no_app, skills_of};
pub use scopes::{authorize_skill_save, authorize_skills, memory_reaches, memory_scope};

/// The namespace a method belongs to: the part of its name before the dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Interface {
    System,
    Apps,
    Models,
    Blobs,
    Events,
    Sql,
    /// Agent sessions: `sessions`, `approvals`, `questions`, `tools`,
    /// `presets` and `artifacts`.
    Agents,
    /// The person's Isonomic ID.
    Identity,
    /// Tool servers the person connects.
    Connections,
    /// Linked folders, kit switches and remembered approvals.
    Permissions,
    /// The person's memories and each app's own.
    Memory,
    /// The skills agent sessions are offered.
    Skills,
    /// The changes sessions made in linked folders, and their undo.
    Files,
    /// Values the window and each app keep through the engine.
    Settings,
    /// The person's Isonomic Account, its computers and its sign-in.
    Account,
    /// The personal assistant's channels, threads and messages.
    Agent,
    /// Snapshots of the whole Capsule, and restoring one.
    Backup,
    /// The account's wallet: an app asks, the person decides.
    Wallet,
    /// Who makes a model or a connector.
    Makers,
    /// A view's `shared` scope, one store per artifact.
    Shared,
}

impl Interface {
    pub fn name(self) -> &'static str {
        match self {
            Interface::System => "system",
            Interface::Apps => "apps",
            Interface::Models => "models",
            Interface::Blobs => "blobs",
            Interface::Events => "events",
            Interface::Sql => "sql",
            Interface::Agents => "agents",
            Interface::Identity => "identity",
            Interface::Connections => "connections",
            Interface::Permissions => "permissions",
            Interface::Memory => "memory",
            Interface::Skills => "skills",
            Interface::Files => "files",
            Interface::Settings => "settings",
            Interface::Account => "account",
            Interface::Agent => "agent",
            Interface::Backup => "backup",
            Interface::Wallet => "wallet",
            Interface::Makers => "makers",
            Interface::Shared => "shared",
        }
    }

    /// Only the shell may call it; no app token is ever enough.
    pub fn shell_only(self) -> bool {
        matches!(
            self,
            Interface::System
                | Interface::Apps
                | Interface::Identity
                | Interface::Connections
                | Interface::Account
                | Interface::Backup
                | Interface::Makers
        )
    }
}

/// Who is making a call.
#[derive(Debug, Clone, Copy)]
pub enum Caller<'a> {
    /// The window, on its own endpoint, with no token. Never a call
    /// without a token on the engine endpoint.
    Shell,
    /// A first-party app, through the token issued for its manifest.
    App {
        id: &'a str,
        capabilities: &'a Capabilities,
    },
    /// Another of the person's devices, over the device link. The link sets
    /// it from the device key its handshake proved (`device`, the key's
    /// fingerprint) and the roles this host gives that device; a client
    /// cannot claim it or avoid it. Never the shell.
    Remote {
        device: &'a str,
        roles: &'a [crate::remote::Role],
    },
}

fn denied(app: &str, what: impl std::fmt::Display) -> WireError {
    WireError::new(
        ErrorCode::CapabilityDenied,
        format!("app {app} may not {what}"),
    )
}

/// The model a `sessions.create` names, if any.
fn session_model(call: &Call) -> Option<&str> {
    match call {
        Call::SessionsCreate(create) => create.model.as_deref(),
        _ => None,
    }
}

/// May this caller make this call? Checks what the call itself names. A
/// call that leaves a choice to the engine (a default model, say) is
/// checked again by the engine once it has chosen.
pub fn authorize(caller: Caller<'_>, call: &Call) -> Result<(), WireError> {
    if let Caller::Remote { device, roles } = caller {
        return crate::remote::authorize(device, roles, call);
    }
    let Caller::App { id, capabilities } = caller else {
        let bad = |why: &str| Err(WireError::new(ErrorCode::BadRequest, why));
        return match call {
            Call::SessionsPurge(purge) if purge.app.is_none() => {
                bad("the shell must name the app whose sessions to purge")
            }
            Call::PermissionsList(list) if list.app.is_none() => {
                bad("the shell must name the app whose permissions to list")
            }
            Call::FilesChanges(list) if list.app.is_none() => {
                bad("the shell must name the app whose changes to list")
            }
            // The window is what an app asks; it has nobody to ask.
            Call::PermissionsRequest(_) => bad("only an app asks the window for a permission"),
            Call::MemoryAdd(add) if names_no_app(&add.scope) => {
                bad("the shell must name the app whose memory to add to")
            }
            Call::MemoryReset(reset) if names_no_app(&reset.scope) => {
                bad("the shell must name the app whose memory to reset")
            }
            // A folder to back up to or restore from is a full path, and a
            // list or a restore names a folder or Vault, not both.
            Call::BackupConfigure(change) => check_configure(change),
            Call::BackupSnapshots(list) => check_list(list),
            Call::BackupRestore(restore) => check_restore(restore),
            _ => Ok(()),
        };
    };
    let interface = call.interface();
    if interface.shell_only() {
        return Err(denied(id, format_args!("call {}", call.method())));
    }
    match interface {
        // Installing models, minting a person's decision and purging an
        // app's sessions are the window's jobs, not an app's. A purge
        // clears the app's usage meter and the record of what it did, so
        // an app that could purge itself could hand its own budget back.
        _ if call.window_only() => Err(denied(id, format_args!("call {}", call.method()))),
        Interface::Models => {
            let Some(models) = &capabilities.models else {
                return Err(denied(id, "use models"));
            };
            let named = match call {
                Call::ModelsInfo { model } => Some(model.as_str()),
                Call::ModelsStream(request) => request.model.as_deref(),
                Call::ModelsEmbed { model, .. } => model.as_deref(),
                _ => None,
            };
            match named {
                Some(model) if !models.names(model) => {
                    Err(denied(id, format_args!("use model {model}")))
                }
                _ => Ok(()),
            }
        }
        Interface::Blobs => {
            let Some(blobs) = &capabilities.blobs else {
                return Err(denied(id, "store blobs"));
            };
            let size = match call {
                Call::BlobsPut { data, .. } => Some(data.0.len() as u64),
                Call::BlobsCreate { size, .. } => Some(*size),
                _ => None,
            };
            match (size, blobs.max_bytes) {
                (Some(size), Some(max)) if size > max => Err(too_large(size, max)),
                _ => Ok(()),
            }
        }
        // An app's own scope needs no capability; another app's is the
        // shell's alone.
        Interface::Events => match call {
            Call::EventsPublish { app: Some(app), .. }
            | Call::EventsSubscribe { app: Some(app), .. }
                if app != id =>
            {
                Err(denied(id, format_args!("reach the events of {app}")))
            }
            _ => Ok(()),
        },
        Interface::Sql if capabilities.sql.is_none() => Err(denied(id, "use sql")),
        Interface::Agents if capabilities.agents.is_none() => Err(denied(id, "use agents")),
        Interface::Agent if capabilities.agent.is_none() => Err(denied(id, "use the assistant")),
        // An app with the capability asks and waits for its own answers;
        // the rest of the interface is the window's, refused above.
        Interface::Wallet if capabilities.wallet.is_none() => Err(denied(id, "use the wallet")),
        // A session on a model of the app's choosing: the same rule as
        // `models.stream`. Whether it is remote is checked by the engine.
        Interface::Agents if session_model(call).is_some() => {
            let model = agents::model_name(session_model(call).unwrap_or_default())?;
            match &capabilities.models {
                Some(models) if models.names(model) => Ok(()),
                _ => Err(denied(id, format_args!("use model {model}"))),
            }
        }
        // As for events: an app's own scope, or the shell's naming any app.
        // Which sessions, presets and artifacts an app reaches beyond that
        // is the host's decision: another app's ids answer `not_found`.
        Interface::Agents => match call {
            Call::ApprovalsList(agents::ListApprovals { app: Some(app) }) if app.as_str() != id => {
                Err(denied(
                    id,
                    format_args!("reach the agent sessions of {app}"),
                ))
            }
            _ => Ok(()),
        },
        // Kits belong to the agents capability. An app lists only its own
        // permissions, and asks only for a kit its manifest names. Grant
        // and revoke were refused above: they are the window's alone.
        Interface::Permissions => {
            let Some(agents) = &capabilities.agents else {
                return Err(denied(id, "use agents"));
            };
            match call {
                Call::PermissionsList(permissions::ListPermissions { app: Some(app) })
                    if app.as_str() != id =>
                {
                    Err(denied(id, format_args!("reach the permissions of {app}")))
                }
                Call::PermissionsRequest(request) => kit_named(id, agents, request.ask.kit()),
                _ => Ok(()),
            }
        }
        // The app's own scope, and the person's when the manifest asks for
        // it. Which memories an id reaches is `memory_reaches`: another
        // scope's ids answer `not_found`.
        Interface::Memory => {
            let Some(memory) = &capabilities.memory else {
                return Err(denied(id, "use memory"));
            };
            match call {
                Call::MemoryReset(reset) if reset.scope.kind != ScopeKind::App => {
                    Err(denied(id, "reset the person's memory"))
                }
                _ => match named_scope(call) {
                    Some(scope) => app_scope(id, memory, scope),
                    None => Ok(()),
                },
            }
        }
        // Skills belong to the agents capability too: an app reads what is
        // enabled for it, and proposes only when its manifest says so.
        // Approve, enable, pin, remove and the token mint were refused
        // above.
        Interface::Skills => {
            let Some(access) = skills_of(capabilities) else {
                return Err(denied(id, "use skills"));
            };
            match call {
                Call::SkillsList(skills::ListSkills { app: Some(app) }) if app.as_str() != id => {
                    Err(denied(id, format_args!("reach the skills of {app}")))
                }
                Call::SkillsPut(_) if !access.save => Err(denied(id, "save skills")),
                _ => Ok(()),
            }
        }
        // Changes in linked folders belong to the files kit: an app whose
        // manifest names it lists its own. The undo was refused above: it
        // is the window's alone, made after the person acts.
        Interface::Files => {
            let Some(agents) = &capabilities.agents else {
                return Err(denied(id, "use agents"));
            };
            kit_named(id, agents, permissions::FILES_KIT)?;
            match call {
                Call::FilesChanges(files::ListChanges { app: Some(app), .. })
                    if app.as_str() != id =>
                {
                    Err(denied(id, format_args!("reach the file changes of {app}")))
                }
                _ => Ok(()),
            }
        }
        // As for settings: an app's own artifacts, no capability needed.
        Interface::Shared => match call {
            Call::SharedOpen(open) if open.app.as_ref().is_some_and(|a| a.as_str() != id) => {
                Err(denied(id, "reach another app's shared state"))
            }
            _ => Ok(()),
        },
        // An app's own settings need no capability; another app's are the
        // shell's alone.
        Interface::Settings => match settings_app(call) {
            Some(app) if app.as_str() != id => {
                Err(denied(id, format_args!("reach the settings of {app}")))
            }
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

/// The app a settings call names, if it names one.
fn settings_app(call: &Call) -> Option<&agents::AppId> {
    match call {
        Call::SettingsGet(c) => c.app.as_ref(),
        Call::SettingsList(c) => c.app.as_ref(),
        Call::SettingsSet(c) => c.app.as_ref(),
        Call::SettingsRemove(c) => c.app.as_ref(),
        Call::SettingsSubscribe(c) => c.app.as_ref(),
        _ => None,
    }
}

fn kit_named(
    app: &str,
    agents: &crate::manifest::AgentsAccess,
    kit: &str,
) -> Result<(), WireError> {
    match agents.names_kit(kit) {
        true => Ok(()),
        false => Err(denied(app, format_args!("offer the {kit} kit"))),
    }
}

/// May this app ever be offered `kit`? Only when its manifest names it
/// under `agents.kits`. The engine asks before it records any permission
/// for the app (a linked folder is the `files` kit), so a kit the manifest
/// does not name is never granted and never offered, whatever a preset
/// says. It asks again for everything the app holds when a new manifest is
/// approved, and ends what the manifest no longer names.
pub fn authorize_kit(manifest: &Manifest, kit: &str) -> Result<(), WireError> {
    match &manifest.capabilities.agents {
        Some(agents) => kit_named(&manifest.id, agents, kit),
        None => Err(denied(&manifest.id, "use agents")),
    }
}

/// What an app may do in the schema a sql call runs in. Whatever the access,
/// the engine runs every app call under that app's own database role, which
/// may read and write its own schemas and only read the ones it lists, as
/// one prepared statement (never several in one string), and resets the
/// session's state between calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaAccess {
    /// The app's own schema, or the shell: read and write.
    ReadWrite,
    /// A schema the app lists under `capabilities.sql.schemas` but does not
    /// own. The engine opens the transaction read-only from its start
    /// (`BEGIN READ ONLY`) and sends the statement as one prepared statement,
    /// so a statement that would change data fails whatever the method or
    /// the statement.
    ReadOnly,
}

/// Which schema a sql call runs in, and whether this app may use it there:
/// its own schemas for anything, the schemas its manifest lists for reads
/// only. `named` absent means the app's first own schema. The shell
/// (`manifest` absent) may use any schema it names. The same check as
/// [`schema_access`], without the access level.
pub fn authorize_schema(
    manifest: Option<&Manifest>,
    named: Option<&str>,
    write: bool,
) -> Result<String, WireError> {
    schema_access(manifest, named, write).map(|(schema, _)| schema)
}

/// [`authorize_schema`], also giving the access the engine must apply when
/// it runs the call: a [`SchemaAccess::ReadOnly`] call runs in a read-only
/// transaction. `write` is true for `sql.execute` and `sql.batch`, which a
/// read-only schema refuses outright.
pub fn schema_access(
    manifest: Option<&Manifest>,
    named: Option<&str>,
    write: bool,
) -> Result<(String, SchemaAccess), WireError> {
    let Some(manifest) = manifest else {
        let named = named
            .ok_or_else(|| WireError::new(ErrorCode::BadRequest, "the shell must name a schema"))?;
        // The shell may use reserved schemas, but only well-formed names.
        return match check_schema_name(named) {
            Err(e @ ManifestError::BadSchema(_)) => {
                Err(WireError::new(ErrorCode::BadRequest, e.to_string()))
            }
            _ => Ok((named.to_string(), SchemaAccess::ReadWrite)),
        };
    };
    let own = |s: &str| manifest.schemas.iter().any(|o| o.name == s);
    let schema = match named {
        Some(s) => s.to_string(),
        None => match manifest.schemas.first() {
            Some(first) => first.name.clone(),
            None => return Err(denied(&manifest.id, "use sql without a schema of its own")),
        },
    };
    let listed =
        (manifest.capabilities.sql.as_ref()).is_some_and(|sql| sql.schemas.contains(&schema));
    match (own(&schema), listed, write) {
        (true, _, _) => Ok((schema, SchemaAccess::ReadWrite)),
        (false, true, false) => Ok((schema, SchemaAccess::ReadOnly)),
        (false, true, true) => Err(denied(&manifest.id, format_args!("write to {schema}"))),
        _ => Err(denied(&manifest.id, format_args!("use schema {schema}"))),
    }
}

/// The check for `sql.query` and `sql.subscribe`: [`schema_access`] for a
/// read, and in a read-only schema `sql` must also be one plain read
/// ([`crate::sql::is_plain_read`]), else `capability_denied`. One call
/// carries one statement. The test engine relies on this check alone; the
/// engine makes it too, and its read-only transaction, the app's role and
/// the one prepared statement are what hold when a statement the check
/// lets through would still change data, such as a call to a function
/// that writes.
pub fn authorize_read(
    manifest: Option<&Manifest>,
    named: Option<&str>,
    sql: &str,
) -> Result<(String, SchemaAccess), WireError> {
    let (schema, access) = schema_access(manifest, named, false)?;
    if access == SchemaAccess::ReadOnly && !crate::sql::is_plain_read(sql) {
        let app = manifest.map_or("", |m| m.id.as_str());
        return Err(denied(app, format_args!("write to {schema}")));
    }
    Ok((schema, access))
}

/// A blob over a limit: the manifest's, or the engine's own.
pub fn too_large(size: u64, max: u64) -> WireError {
    WireError::new(
        ErrorCode::TooLarge,
        format!("{size} bytes is over the limit of {max}"),
    )
}
