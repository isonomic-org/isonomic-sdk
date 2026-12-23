// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Wire types for the Isonomic engine API, protocol version 0.
//!
//! One Unix socket carries three kinds of message: requests, responses and
//! events. Each message is one frame: a 4-byte big-endian length followed by
//! that many bytes of UTF-8 JSON, so a person can read the traffic and paste
//! it into a bug report. A binary encoding can replace JSON behind these
//! types without changing them.
//!
//! The first message on a connection is `hello`; the engine answers
//! `welcome` with the version both sides will speak.

pub mod account;
pub mod agent;
pub mod agents;
pub mod auth;
pub mod blobs;
mod calls;
pub mod connections;
mod error;
pub mod events;
pub mod files;
pub mod frame;
pub mod identity;
#[cfg(feature = "tokio")]
pub mod io;
mod json;
pub mod lenient;
pub mod link;
pub mod locate;
pub mod manifest;
pub mod memory;
mod messages;
pub mod models;
pub mod permissions;
pub mod providers;
pub mod remote;
mod reply;
pub mod settings;
pub mod skills;
pub mod sql;
pub mod system;
pub mod usage;

use serde::{Deserialize, Serialize};

pub use blobs::{BlobInfo, Bytes};
pub use error::{ErrorCode, WireError};
pub use events::AppEvent;
pub use json::Json;
pub use manifest::{Capabilities, Manifest, Token};
pub use messages::{negotiate, ClientMessage, Outcome, ServerMessage};
pub use models::{
    MemoryRefusal, Message, ModelChunk, ModelDetail, ModelInfo, StopReason, StreamRequest,
};
pub use reply::{Event, Reply, SubscriptionEndReason, SubscriptionEnded};
pub use sql::{Rows, SqlValue};
pub use system::{HardwareProfile, ServiceState, ServiceStatus, SystemStatus};

/// The protocol version this crate describes.
pub const PROTOCOL_VERSION: u32 = 0;

/// Largest frame either side accepts.
pub const MAX_FRAME_BYTES: usize = 1 << 20;

/// Every method of every interface. Each method is named
/// `<interface>.<verb>`; new methods are added, never changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
#[non_exhaustive]
pub enum Call {
    /// Status of every service.
    #[serde(rename = "system.status")]
    SystemStatus,
    /// Status now, then an event for every change.
    #[serde(rename = "system.subscribe")]
    SystemSubscribe,
    #[serde(rename = "system.unsubscribe")]
    SystemUnsubscribe { subscription: u64 },
    /// The most recent log lines of one service.
    #[serde(rename = "system.logs")]
    SystemLogs { service: String, limit: Option<u32> },
    /// The hardware profile the engine chose.
    #[serde(rename = "system.profile")]
    SystemProfile,
    /// Stop every service in order, then the engine.
    #[serde(rename = "system.shutdown")]
    SystemShutdown,
    /// Start a degraded service again, clearing its restart window. The
    /// outcome arrives as `service_status` events.
    #[serde(rename = "system.retry")]
    SystemRetry { service: String },
    /// Shell only: record an app's approved manifest and issue its token.
    #[serde(rename = "apps.grant")]
    AppsGrant { manifest: Box<Manifest> },
    /// The models the caller may use.
    #[serde(rename = "models.list")]
    ModelsList,
    #[serde(rename = "models.info")]
    ModelsInfo { model: String },
    /// Start a chat completion. The reply names a subscription; its events
    /// are `model_chunk`s, the last with `stop` set.
    #[serde(rename = "models.stream")]
    ModelsStream(StreamRequest),
    /// Stop a stream. Its last chunk then arrives with `stop: cancelled`.
    #[serde(rename = "models.cancel")]
    ModelsCancel { subscription: u64 },
    /// Embed each input. `model: None` is the user's default embeddings
    /// model.
    #[serde(rename = "models.embed")]
    ModelsEmbed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        input: Vec<String>,
    },
    /// Shell only: fetch a local model's file, with progress events.
    #[serde(rename = "models.download")]
    ModelsDownload(models::DownloadModel),
    /// Shell only: stop a model's download, for every subscriber.
    #[serde(rename = "models.download_cancel")]
    ModelsDownloadCancel(models::DownloadModel),
    /// Shell only: the local model to start with on this machine.
    #[serde(rename = "models.recommended")]
    ModelsRecommended(models::RecommendModel),
    /// Store a blob of at most `CHUNK_BYTES` in one call.
    #[serde(rename = "blobs.put")]
    BlobsPut { content_type: String, data: Bytes },
    /// Reserve a larger blob, then send its bytes with `blobs.write`.
    #[serde(rename = "blobs.create")]
    BlobsCreate { content_type: String, size: u64 },
    /// Append the next chunk; `offset` must equal the bytes written so far.
    #[serde(rename = "blobs.write")]
    BlobsWrite {
        handle: String,
        offset: u64,
        data: Bytes,
    },
    /// Read up to `length` bytes (and at most `CHUNK_BYTES`) from `offset`.
    #[serde(rename = "blobs.get")]
    BlobsGet {
        handle: String,
        #[serde(default)]
        offset: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<u64>,
    },
    #[serde(rename = "blobs.info")]
    BlobsInfo { handle: String },
    #[serde(rename = "blobs.delete")]
    BlobsDelete { handle: String },
    /// Send `data` to every current subscriber of `topic` in the app's
    /// scope. Only the shell may name another `app`.
    #[serde(rename = "events.publish")]
    EventsPublish {
        topic: String,
        data: Json,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    /// Receive `app_event`s for `topics` (all topics when empty).
    #[serde(rename = "events.subscribe")]
    EventsSubscribe {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        topics: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    #[serde(rename = "events.unsubscribe")]
    EventsUnsubscribe { subscription: u64 },
    /// Run a query in `schema` (the app's first own schema when absent).
    #[serde(rename = "sql.query")]
    SqlQuery {
        sql: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        params: Vec<SqlValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schema: Option<String>,
    },
    #[serde(rename = "sql.execute")]
    SqlExecute {
        sql: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        params: Vec<SqlValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schema: Option<String>,
    },
    /// Run every statement in one transaction: all or nothing.
    #[serde(rename = "sql.batch")]
    SqlBatch {
        statements: Vec<sql::Statement>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schema: Option<String>,
    },
    /// A live query: the result now, then a `rows_changed` event with the
    /// whole new result whenever it changes.
    #[serde(rename = "sql.subscribe")]
    SqlSubscribe {
        sql: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        params: Vec<SqlValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schema: Option<String>,
    },
    #[serde(rename = "sql.unsubscribe")]
    SqlUnsubscribe { subscription: u64 },
    // The agents interface: agent sessions run by the engine's host.
    #[serde(rename = "sessions.create")]
    SessionsCreate(agents::CreateSession),
    #[serde(rename = "sessions.list")]
    SessionsList(agents::ListSessions),
    #[serde(rename = "sessions.open")]
    SessionsOpen(agents::SessionRef),
    #[serde(rename = "sessions.fork")]
    SessionsFork(agents::ForkSession),
    #[serde(rename = "sessions.archive")]
    SessionsArchive(agents::ArchiveSession),
    #[serde(rename = "sessions.rename")]
    SessionsRename(agents::RenameSession),
    #[serde(rename = "sessions.send")]
    SessionsSend(agents::SendInput),
    #[serde(rename = "sessions.continue")]
    SessionsContinue(agents::SessionRef),
    #[serde(rename = "sessions.cancel")]
    SessionsCancel(agents::SessionRef),
    /// Delete every session of the calling app, and what they own.
    #[serde(rename = "sessions.purge")]
    SessionsPurge(agents::PurgeSessions),
    #[serde(rename = "sessions.subscribe")]
    SessionsSubscribe(agents::SubscribeSession),
    #[serde(rename = "sessions.unsubscribe")]
    SessionsUnsubscribe { subscription: u64 },
    #[serde(rename = "approvals.list")]
    ApprovalsList(agents::ListApprovals),
    #[serde(rename = "approvals.decide")]
    ApprovalsDecide(agents::DecideApproval),
    #[serde(rename = "questions.answer")]
    QuestionsAnswer(agents::AnswerQuestion),
    #[serde(rename = "tools.register_client")]
    ToolsRegisterClient(agents::RegisterClientTools),
    #[serde(rename = "tools.result")]
    ToolsResult(agents::ClientToolResult),
    #[serde(rename = "presets.list")]
    PresetsList(agents::ListPresets),
    #[serde(rename = "presets.get")]
    PresetsGet(agents::GetPreset),
    #[serde(rename = "presets.put")]
    PresetsPut(agents::PutPreset),
    #[serde(rename = "artifacts.get")]
    ArtifactsGet(agents::GetArtifact),
    #[serde(rename = "artifacts.list")]
    ArtifactsList(agents::SessionRef),
    /// Shell only: the person's Isonomic ID, made on first need.
    #[serde(rename = "identity.get")]
    IdentityGet(identity::GetIdentity),
    /// Shell only: the recovery kit's words and document, when the person
    /// asked for them.
    #[serde(rename = "identity.kit_export")]
    IdentityKitExport(identity::KitExport),
    /// Shell only: take the ID back from a kit; the kit is spent and a new
    /// one replaces it.
    #[serde(rename = "identity.kit_restore")]
    IdentityKitRestore(identity::KitRestore),
    /// Shell only: the person confirmed they saved the kit.
    #[serde(rename = "identity.kit_saved")]
    IdentityKitSaved(identity::KitSaved),
    /// Shell only: whether the kit was saved and exported, and when.
    #[serde(rename = "identity.kit_status")]
    IdentityKitStatus(identity::GetKitStatus),
    /// Shell only: the user-action token for a person's decision.
    #[serde(rename = "approvals.user_action")]
    ApprovalsUserAction(agents::MintUserAction),
    /// Shell only: the user-action token for a person's answer to an open
    /// question.
    #[serde(rename = "questions.user_action")]
    QuestionsUserAction(agents::MintAnswerAction),
    /// Shell only: every local model this machine could install or has
    /// installed, with its state and whether it fits.
    #[serde(rename = "models.catalogue")]
    ModelsCatalogue(models::GetCatalogue),
    /// Shell only: delete an installed local model's file.
    #[serde(rename = "models.remove")]
    ModelsRemove(models::RemoveModel),
    /// Shell only: the tool servers the person connected.
    #[serde(rename = "connections.list")]
    ConnectionsList(connections::ListConnections),
    /// Shell only: connect a tool server.
    #[serde(rename = "connections.add")]
    ConnectionsAdd(connections::AddConnection),
    /// Shell only: start a server's browser sign-in. The outcome arrives as
    /// a `connection` event.
    #[serde(rename = "connections.sign_in")]
    ConnectionsSignIn(connections::SignIn),
    /// Shell only: disconnect a tool server and forget its sign-in.
    #[serde(rename = "connections.remove")]
    ConnectionsRemove(connections::RemoveConnection),
    /// Shell only: the tools a connection offers.
    #[serde(rename = "connections.tools")]
    ConnectionsTools(connections::ListConnectionTools),
    /// Shell only: link a folder to an app, or turn a kit on for it.
    #[serde(rename = "permissions.grant")]
    PermissionsGrant(permissions::GrantPermission),
    /// An app's linked folders, kit switches and remembered approvals: its
    /// own for an app, any app's for the shell.
    #[serde(rename = "permissions.list")]
    PermissionsList(permissions::ListPermissions),
    /// Shell only: end one permission. The next check refuses.
    #[serde(rename = "permissions.revoke")]
    PermissionsRevoke(permissions::RevokePermission),
    /// An app asks the window for the folder picker or a kit's first
    /// question. Needs a user-action token.
    #[serde(rename = "permissions.request")]
    PermissionsRequest(permissions::RequestPermission),
    /// Shell only: the remote model providers the person connected.
    #[serde(rename = "models.providers")]
    ModelsProviders(providers::ListProviders),
    /// Shell only: connect a remote model provider with the person's key.
    #[serde(rename = "models.provider_add")]
    ModelsProviderAdd(providers::AddProvider),
    /// Shell only: disconnect a provider and forget its key.
    #[serde(rename = "models.provider_remove")]
    ModelsProviderRemove(providers::RemoveProvider),
    /// Memories the caller reaches, a page at a time; `query` searches.
    #[serde(rename = "memory.list")]
    MemoryList(memory::ListMemories),
    /// One memory with its kept revisions.
    #[serde(rename = "memory.get")]
    MemoryGet(memory::GetMemory),
    /// Save the person's own words. An app needs a user-action token.
    #[serde(rename = "memory.add")]
    MemoryAdd(memory::AddMemory),
    /// A new revision. An app needs a user-action token.
    #[serde(rename = "memory.edit")]
    MemoryEdit(memory::EditMemory),
    /// Delete one memory, every revision and its salts. An app needs a
    /// user-action token.
    #[serde(rename = "memory.forget")]
    MemoryForget(memory::ForgetMemory),
    /// Forget every memory in one scope. An app resets only its own scope,
    /// with a user-action token.
    #[serde(rename = "memory.reset")]
    MemoryReset(memory::ResetMemories),
    /// The text a session's `memory_ref` names, within the caller's scopes.
    #[serde(rename = "memory.resolve")]
    MemoryResolve(memory::ResolveMemory),
    /// A `memory_changed` event for every change the caller may see.
    #[serde(rename = "memory.subscribe")]
    MemorySubscribe(memory::SubscribeMemory),
    #[serde(rename = "memory.unsubscribe")]
    MemoryUnsubscribe { subscription: u64 },
    /// Shell only: whole memories with their revisions, a page at a time.
    #[serde(rename = "memory.export")]
    MemoryExport(memory::ExportMemories),
    /// Shell only: the person's memory switches.
    #[serde(rename = "memory.settings")]
    MemorySettings(memory::GetMemorySettings),
    /// Shell only: change the person's memory switches.
    #[serde(rename = "memory.configure")]
    MemoryConfigure(memory::ConfigureMemory),
    /// Shell only: the user-action token for one memory write by an app.
    #[serde(rename = "memory.user_action")]
    MemoryUserAction(memory::MintMemoryAction),
    /// Shell only: list a connected provider's models again with its kept
    /// key, and answer where it stands.
    #[serde(rename = "models.provider_test")]
    ModelsProviderTest(providers::TestProvider),
    /// Shell only: change a provider's name, URL or key in place.
    #[serde(rename = "models.provider_edit")]
    ModelsProviderEdit(providers::EditProvider),
    /// Shell only: what remote models used, per app, project and model.
    #[serde(rename = "models.usage")]
    ModelsUsage(usage::GetUsage),
    /// Shell only: turn every remote model on or off. Turning them off
    /// ends each remote stream with a last chunk, `stop: cancelled`.
    #[serde(rename = "models.remote")]
    ModelsRemote(usage::SetRemote),
    /// Shell only: whether remote models are on.
    #[serde(rename = "models.remote_state")]
    ModelsRemoteState(usage::GetRemoteState),
    /// The skills enabled for an app; for the shell, every kept skill.
    #[serde(rename = "skills.list")]
    SkillsList(skills::ListSkills),
    /// One skill with its text.
    #[serde(rename = "skills.get")]
    SkillsGet(skills::GetSkill),
    /// Propose a new personal skill. It is off until the person approves
    /// it. An app's call needs a user-action token.
    #[serde(rename = "skills.put")]
    SkillsPut(skills::PutSkill),
    /// Shell only: the person approved a proposed skill. Needs a
    /// user-action token.
    #[serde(rename = "skills.approve")]
    SkillsApprove(skills::ApproveSkill),
    /// Shell only: switch a skill on or off.
    #[serde(rename = "skills.enable")]
    SkillsEnable(skills::EnableSkill),
    /// Shell only: pin or unpin a skill.
    #[serde(rename = "skills.pin")]
    SkillsPin(skills::PinSkill),
    /// Shell only: delete a personal skill.
    #[serde(rename = "skills.remove")]
    SkillsRemove(skills::RemoveSkill),
    /// Shell only: the user-action token for a person's put or approval
    /// of a skill.
    #[serde(rename = "skills.user_action")]
    SkillsUserAction(skills::MintSkillAction),
    /// The changes sessions made in linked folders, newest first: an app's
    /// own for an app, any app's for the shell.
    #[serde(rename = "files.changes")]
    FilesChanges(files::ListChanges),
    /// Shell only: put back what one change replaced.
    #[serde(rename = "files.undo")]
    FilesUndo(files::UndoChange),
    /// The caller's own settings, or (the shell's alone) an app's.
    #[serde(rename = "settings.get")]
    SettingsGet(settings::GetSetting),
    #[serde(rename = "settings.list")]
    SettingsList(settings::ListSettings),
    #[serde(rename = "settings.set")]
    SettingsSet(settings::SetSetting),
    #[serde(rename = "settings.remove")]
    SettingsRemove(settings::RemoveSetting),
    /// The scope now, then a `setting_changed` event for every change.
    #[serde(rename = "settings.subscribe")]
    SettingsSubscribe(settings::SubscribeSettings),
    #[serde(rename = "settings.unsubscribe")]
    SettingsUnsubscribe { subscription: u64 },
    // The account interface, shell only.
    #[serde(rename = "account.get")]
    AccountGet(account::GetAccount),
    #[serde(rename = "account.devices")]
    AccountDevices(account::ListDevices),
    #[serde(rename = "account.remove_device")]
    AccountRemoveDevice(account::RemoveDevice),
    #[serde(rename = "account.rename_device")]
    AccountRenameDevice(account::RenameDevice),
    #[serde(rename = "account.add_device_begin")]
    AccountAddDeviceBegin(account::AddDeviceBegin),
    #[serde(rename = "account.add_device_finish")]
    AccountAddDeviceFinish(account::AddDeviceFinish),
    #[serde(rename = "account.methods")]
    AccountMethods(account::GetMethods),
    #[serde(rename = "account.email_begin")]
    AccountEmailBegin(account::EmailBegin),
    #[serde(rename = "account.email_verify")]
    AccountEmailVerify(account::EmailVerify),
    #[serde(rename = "account.email_create")]
    AccountEmailCreate(account::EmailFinish),
    #[serde(rename = "account.email_join")]
    AccountEmailJoin(account::EmailFinish),
    #[serde(rename = "account.email_change_begin")]
    AccountEmailChangeBegin(account::EmailBegin),
    #[serde(rename = "account.email_change_finish")]
    AccountEmailChangeFinish(account::EmailChangeFinish),
    #[serde(rename = "account.email_remove")]
    AccountEmailRemove(account::EmailRemove),
    #[serde(rename = "account.email_strict")]
    AccountEmailStrict(account::EmailStrict),
    #[serde(rename = "account.sign_out")]
    AccountSignOut(account::SignOut),
    #[serde(rename = "account.close_begin")]
    AccountCloseBegin(account::CloseBegin),
    #[serde(rename = "account.close_finish")]
    AccountCloseFinish(account::CloseFinish),
    #[serde(rename = "account.export")]
    AccountExport(account::ExportAccount),
    #[serde(rename = "account.sign_in_begin")]
    AccountSignInBegin(account::SignInBegin),
    /// Waits until the person finishes on the page.
    #[serde(rename = "account.sign_in_finish")]
    AccountSignInFinish(account::SignInSession),
    #[serde(rename = "account.sign_in_cancel")]
    AccountSignInCancel(account::SignInSession),
    #[serde(rename = "account.passkey")]
    AccountPasskey(account::GetPasskey),
    // The agent interface: the personal assistant's places, read only.
    /// The person's channels; the main one is made on the first call.
    #[serde(rename = "agent.channels")]
    AgentChannels(agent::ListChannels),
    /// The threads of one channel.
    #[serde(rename = "agent.threads")]
    AgentThreads(agent::ListThreads),
    /// One page of a channel's or a thread's messages.
    #[serde(rename = "agent.messages")]
    AgentMessages(agent::ListMessages),
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_apps;
