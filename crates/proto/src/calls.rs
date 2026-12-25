// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Method names and interfaces of every call.

use crate::{auth, Call};

impl Call {
    /// Every method this build knows, in interface order.
    pub const METHODS: &'static [&'static str] = &[
        "system.status",
        "system.subscribe",
        "system.unsubscribe",
        "system.logs",
        "system.profile",
        "system.shutdown",
        "system.retry",
        "apps.grant",
        "models.list",
        "models.info",
        "models.stream",
        "models.cancel",
        "models.embed",
        "models.download",
        "models.download_cancel",
        "models.recommended",
        "blobs.put",
        "blobs.create",
        "blobs.write",
        "blobs.get",
        "blobs.info",
        "blobs.delete",
        "events.publish",
        "events.subscribe",
        "events.unsubscribe",
        "sql.query",
        "sql.execute",
        "sql.batch",
        "sql.subscribe",
        "sql.unsubscribe",
        "sessions.create",
        "sessions.list",
        "sessions.open",
        "sessions.fork",
        "sessions.archive",
        "sessions.rename",
        "sessions.send",
        "sessions.continue",
        "sessions.cancel",
        "sessions.purge",
        "sessions.subscribe",
        "sessions.unsubscribe",
        "approvals.list",
        "approvals.decide",
        "questions.answer",
        "tools.register_client",
        "tools.result",
        "presets.list",
        "presets.get",
        "presets.put",
        "artifacts.get",
        "artifacts.list",
        "approvals.user_action",
        "questions.user_action",
        "calls.user_action",
        "identity.get",
        "identity.kit_export",
        "identity.kit_restore",
        "identity.kit_saved",
        "identity.kit_status",
        "models.catalogue",
        "models.remove",
        "connections.list",
        "connections.add",
        "connections.sign_in",
        "connections.remove",
        "connections.tools",
        "permissions.grant",
        "permissions.list",
        "permissions.revoke",
        "permissions.request",
        "models.providers",
        "models.provider_add",
        "models.provider_remove",
        "memory.list",
        "memory.get",
        "memory.add",
        "memory.edit",
        "memory.forget",
        "memory.reset",
        "memory.resolve",
        "memory.subscribe",
        "memory.unsubscribe",
        "memory.export",
        "memory.settings",
        "memory.configure",
        "memory.user_action",
        "models.provider_test",
        "models.provider_edit",
        "models.usage",
        "models.remote",
        "models.remote_state",
        "models.maker",
        "skills.list",
        "skills.get",
        "skills.put",
        "skills.approve",
        "skills.enable",
        "skills.pin",
        "skills.remove",
        "skills.user_action",
        "files.changes",
        "files.undo",
        "settings.get",
        "settings.list",
        "settings.set",
        "settings.remove",
        "settings.subscribe",
        "settings.unsubscribe",
        "account.get",
        "account.devices",
        "account.remove_device",
        "account.rename_device",
        "account.add_device_begin",
        "account.add_device_finish",
        "account.methods",
        "account.email_begin",
        "account.email_verify",
        "account.email_create",
        "account.email_join",
        "account.email_change_begin",
        "account.email_change_finish",
        "account.email_remove",
        "account.email_strict",
        "account.sign_out",
        "account.close_begin",
        "account.close_finish",
        "account.export",
        "account.sign_in_begin",
        "account.sign_in_finish",
        "account.sign_in_cancel",
        "account.passkey",
        "agent.channels",
        "agent.threads",
        "agent.messages",
    ];

    /// The method name on the wire, for logs and the Activity tab.
    pub fn method(&self) -> &'static str {
        match self {
            Call::SystemStatus => "system.status",
            Call::SystemSubscribe => "system.subscribe",
            Call::SystemUnsubscribe { .. } => "system.unsubscribe",
            Call::SystemLogs { .. } => "system.logs",
            Call::SystemProfile => "system.profile",
            Call::SystemShutdown => "system.shutdown",
            Call::SystemRetry { .. } => "system.retry",
            Call::AppsGrant { .. } => "apps.grant",
            Call::ModelsList => "models.list",
            Call::ModelsInfo { .. } => "models.info",
            Call::ModelsStream(_) => "models.stream",
            Call::ModelsCancel { .. } => "models.cancel",
            Call::ModelsEmbed { .. } => "models.embed",
            Call::ModelsDownload(_) => "models.download",
            Call::ModelsDownloadCancel(_) => "models.download_cancel",
            Call::ModelsRecommended(_) => "models.recommended",
            Call::BlobsPut { .. } => "blobs.put",
            Call::BlobsCreate { .. } => "blobs.create",
            Call::BlobsWrite { .. } => "blobs.write",
            Call::BlobsGet { .. } => "blobs.get",
            Call::BlobsInfo { .. } => "blobs.info",
            Call::BlobsDelete { .. } => "blobs.delete",
            Call::EventsPublish { .. } => "events.publish",
            Call::EventsSubscribe { .. } => "events.subscribe",
            Call::EventsUnsubscribe { .. } => "events.unsubscribe",
            Call::SqlQuery { .. } => "sql.query",
            Call::SqlExecute { .. } => "sql.execute",
            Call::SqlBatch { .. } => "sql.batch",
            Call::SqlSubscribe { .. } => "sql.subscribe",
            Call::SqlUnsubscribe { .. } => "sql.unsubscribe",
            Call::SessionsCreate(_) => "sessions.create",
            Call::SessionsList(_) => "sessions.list",
            Call::SessionsOpen(_) => "sessions.open",
            Call::SessionsFork(_) => "sessions.fork",
            Call::SessionsArchive(_) => "sessions.archive",
            Call::SessionsRename(_) => "sessions.rename",
            Call::SessionsSend(_) => "sessions.send",
            Call::SessionsContinue(_) => "sessions.continue",
            Call::SessionsCancel(_) => "sessions.cancel",
            Call::SessionsPurge(_) => "sessions.purge",
            Call::SessionsSubscribe(_) => "sessions.subscribe",
            Call::SessionsUnsubscribe { .. } => "sessions.unsubscribe",
            Call::ApprovalsList(_) => "approvals.list",
            Call::ApprovalsDecide(_) => "approvals.decide",
            Call::QuestionsAnswer(_) => "questions.answer",
            Call::ToolsRegisterClient(_) => "tools.register_client",
            Call::ToolsResult(_) => "tools.result",
            Call::PresetsList(_) => "presets.list",
            Call::PresetsGet(_) => "presets.get",
            Call::PresetsPut(_) => "presets.put",
            Call::ArtifactsGet(_) => "artifacts.get",
            Call::ArtifactsList(_) => "artifacts.list",
            Call::ApprovalsUserAction(_) => "approvals.user_action",
            Call::QuestionsUserAction(_) => "questions.user_action",
            Call::CallsUserAction(_) => "calls.user_action",
            Call::IdentityGet(_) => "identity.get",
            Call::IdentityKitExport(_) => "identity.kit_export",
            Call::IdentityKitRestore(_) => "identity.kit_restore",
            Call::IdentityKitSaved(_) => "identity.kit_saved",
            Call::IdentityKitStatus(_) => "identity.kit_status",
            Call::ModelsCatalogue(_) => "models.catalogue",
            Call::ModelsRemove(_) => "models.remove",
            Call::ModelsMaker(_) => "models.maker",
            Call::ConnectionsList(_) => "connections.list",
            Call::ConnectionsAdd(_) => "connections.add",
            Call::ConnectionsSignIn(_) => "connections.sign_in",
            Call::ConnectionsRemove(_) => "connections.remove",
            Call::ConnectionsTools(_) => "connections.tools",
            Call::PermissionsGrant(_) => "permissions.grant",
            Call::PermissionsList(_) => "permissions.list",
            Call::PermissionsRevoke(_) => "permissions.revoke",
            Call::PermissionsRequest(_) => "permissions.request",
            Call::ModelsProviders(_) => "models.providers",
            Call::ModelsProviderAdd(_) => "models.provider_add",
            Call::ModelsProviderRemove(_) => "models.provider_remove",
            Call::MemoryList(_) => "memory.list",
            Call::MemoryGet(_) => "memory.get",
            Call::MemoryAdd(_) => "memory.add",
            Call::MemoryEdit(_) => "memory.edit",
            Call::MemoryForget(_) => "memory.forget",
            Call::MemoryReset(_) => "memory.reset",
            Call::MemoryResolve(_) => "memory.resolve",
            Call::MemorySubscribe(_) => "memory.subscribe",
            Call::MemoryUnsubscribe { .. } => "memory.unsubscribe",
            Call::MemoryExport(_) => "memory.export",
            Call::MemorySettings(_) => "memory.settings",
            Call::MemoryConfigure(_) => "memory.configure",
            Call::MemoryUserAction(_) => "memory.user_action",
            Call::ModelsProviderTest(_) => "models.provider_test",
            Call::ModelsProviderEdit(_) => "models.provider_edit",
            Call::ModelsUsage(_) => "models.usage",
            Call::ModelsRemote(_) => "models.remote",
            Call::ModelsRemoteState(_) => "models.remote_state",
            Call::SkillsList(_) => "skills.list",
            Call::SkillsGet(_) => "skills.get",
            Call::SkillsPut(_) => "skills.put",
            Call::SkillsApprove(_) => "skills.approve",
            Call::SkillsEnable(_) => "skills.enable",
            Call::SkillsPin(_) => "skills.pin",
            Call::SkillsRemove(_) => "skills.remove",
            Call::SkillsUserAction(_) => "skills.user_action",
            Call::FilesChanges(_) => "files.changes",
            Call::FilesUndo(_) => "files.undo",
            Call::SettingsGet(_) => "settings.get",
            Call::SettingsList(_) => "settings.list",
            Call::SettingsSet(_) => "settings.set",
            Call::SettingsRemove(_) => "settings.remove",
            Call::SettingsSubscribe(_) => "settings.subscribe",
            Call::SettingsUnsubscribe { .. } => "settings.unsubscribe",
            Call::AccountGet(_) => "account.get",
            Call::AccountDevices(_) => "account.devices",
            Call::AccountRemoveDevice(_) => "account.remove_device",
            Call::AccountRenameDevice(_) => "account.rename_device",
            Call::AccountAddDeviceBegin(_) => "account.add_device_begin",
            Call::AccountAddDeviceFinish(_) => "account.add_device_finish",
            Call::AccountMethods(_) => "account.methods",
            Call::AccountEmailBegin(_) => "account.email_begin",
            Call::AccountEmailVerify(_) => "account.email_verify",
            Call::AccountEmailCreate(_) => "account.email_create",
            Call::AccountEmailJoin(_) => "account.email_join",
            Call::AccountEmailChangeBegin(_) => "account.email_change_begin",
            Call::AccountEmailChangeFinish(_) => "account.email_change_finish",
            Call::AccountEmailRemove(_) => "account.email_remove",
            Call::AccountEmailStrict(_) => "account.email_strict",
            Call::AccountSignOut(_) => "account.sign_out",
            Call::AccountCloseBegin(_) => "account.close_begin",
            Call::AccountCloseFinish(_) => "account.close_finish",
            Call::AccountExport(_) => "account.export",
            Call::AccountSignInBegin(_) => "account.sign_in_begin",
            Call::AccountSignInFinish(_) => "account.sign_in_finish",
            Call::AccountSignInCancel(_) => "account.sign_in_cancel",
            Call::AccountPasskey(_) => "account.passkey",
            Call::AgentChannels(_) => "agent.channels",
            Call::AgentThreads(_) => "agent.threads",
            Call::AgentMessages(_) => "agent.messages",
        }
    }

    pub fn interface(&self) -> auth::Interface {
        use auth::Interface;
        match self {
            Call::SystemStatus
            | Call::SystemSubscribe
            | Call::SystemUnsubscribe { .. }
            | Call::SystemLogs { .. }
            | Call::SystemProfile
            | Call::SystemShutdown
            | Call::SystemRetry { .. } => Interface::System,
            Call::AppsGrant { .. } => Interface::Apps,
            Call::ModelsList
            | Call::ModelsInfo { .. }
            | Call::ModelsStream(_)
            | Call::ModelsCancel { .. }
            | Call::ModelsEmbed { .. }
            | Call::ModelsDownload(_)
            | Call::ModelsDownloadCancel(_)
            | Call::ModelsRecommended(_)
            | Call::ModelsCatalogue(_)
            | Call::ModelsRemove(_)
            | Call::ModelsMaker(_)
            | Call::ModelsProviders(_)
            | Call::ModelsProviderAdd(_)
            | Call::ModelsProviderRemove(_)
            | Call::ModelsProviderTest(_)
            | Call::ModelsProviderEdit(_)
            | Call::ModelsUsage(_)
            | Call::ModelsRemote(_)
            | Call::ModelsRemoteState(_) => Interface::Models,
            Call::BlobsPut { .. }
            | Call::BlobsCreate { .. }
            | Call::BlobsWrite { .. }
            | Call::BlobsGet { .. }
            | Call::BlobsInfo { .. }
            | Call::BlobsDelete { .. } => Interface::Blobs,
            Call::EventsPublish { .. }
            | Call::EventsSubscribe { .. }
            | Call::EventsUnsubscribe { .. } => Interface::Events,
            Call::SqlQuery { .. }
            | Call::SqlExecute { .. }
            | Call::SqlBatch { .. }
            | Call::SqlSubscribe { .. }
            | Call::SqlUnsubscribe { .. } => Interface::Sql,
            Call::SessionsCreate(_)
            | Call::SessionsList(_)
            | Call::SessionsOpen(_)
            | Call::SessionsFork(_)
            | Call::SessionsArchive(_)
            | Call::SessionsRename(_)
            | Call::SessionsSend(_)
            | Call::SessionsContinue(_)
            | Call::SessionsCancel(_)
            | Call::SessionsPurge(_)
            | Call::SessionsSubscribe(_)
            | Call::SessionsUnsubscribe { .. }
            | Call::ApprovalsList(_)
            | Call::ApprovalsDecide(_)
            | Call::QuestionsAnswer(_)
            | Call::ToolsRegisterClient(_)
            | Call::ToolsResult(_)
            | Call::PresetsList(_)
            | Call::PresetsGet(_)
            | Call::PresetsPut(_)
            | Call::ArtifactsGet(_)
            | Call::ArtifactsList(_)
            | Call::ApprovalsUserAction(_)
            | Call::QuestionsUserAction(_)
            | Call::CallsUserAction(_) => Interface::Agents,
            Call::IdentityGet(_)
            | Call::IdentityKitExport(_)
            | Call::IdentityKitRestore(_)
            | Call::IdentityKitSaved(_)
            | Call::IdentityKitStatus(_) => Interface::Identity,
            Call::ConnectionsList(_)
            | Call::ConnectionsAdd(_)
            | Call::ConnectionsSignIn(_)
            | Call::ConnectionsRemove(_)
            | Call::ConnectionsTools(_) => Interface::Connections,
            Call::PermissionsGrant(_)
            | Call::PermissionsList(_)
            | Call::PermissionsRevoke(_)
            | Call::PermissionsRequest(_) => Interface::Permissions,
            Call::MemoryList(_)
            | Call::MemoryGet(_)
            | Call::MemoryAdd(_)
            | Call::MemoryEdit(_)
            | Call::MemoryForget(_)
            | Call::MemoryReset(_)
            | Call::MemoryResolve(_)
            | Call::MemorySubscribe(_)
            | Call::MemoryUnsubscribe { .. }
            | Call::MemoryExport(_)
            | Call::MemorySettings(_)
            | Call::MemoryConfigure(_)
            | Call::MemoryUserAction(_) => Interface::Memory,
            Call::SkillsList(_)
            | Call::SkillsGet(_)
            | Call::SkillsPut(_)
            | Call::SkillsApprove(_)
            | Call::SkillsEnable(_)
            | Call::SkillsPin(_)
            | Call::SkillsRemove(_)
            | Call::SkillsUserAction(_) => Interface::Skills,
            Call::FilesChanges(_) | Call::FilesUndo(_) => Interface::Files,
            Call::SettingsGet(_)
            | Call::SettingsList(_)
            | Call::SettingsSet(_)
            | Call::SettingsRemove(_)
            | Call::SettingsSubscribe(_)
            | Call::SettingsUnsubscribe { .. } => Interface::Settings,
            Call::AccountGet(_)
            | Call::AccountDevices(_)
            | Call::AccountRemoveDevice(_)
            | Call::AccountRenameDevice(_)
            | Call::AccountAddDeviceBegin(_)
            | Call::AccountAddDeviceFinish(_)
            | Call::AccountMethods(_)
            | Call::AccountEmailBegin(_)
            | Call::AccountEmailVerify(_)
            | Call::AccountEmailCreate(_)
            | Call::AccountEmailJoin(_)
            | Call::AccountEmailChangeBegin(_)
            | Call::AccountEmailChangeFinish(_)
            | Call::AccountEmailRemove(_)
            | Call::AccountEmailStrict(_)
            | Call::AccountSignOut(_)
            | Call::AccountCloseBegin(_)
            | Call::AccountCloseFinish(_)
            | Call::AccountExport(_)
            | Call::AccountSignInBegin(_)
            | Call::AccountSignInFinish(_)
            | Call::AccountSignInCancel(_)
            | Call::AccountPasskey(_) => Interface::Account,
            Call::AgentChannels(_) | Call::AgentThreads(_) | Call::AgentMessages(_) => {
                Interface::Agent
            }
        }
    }

    /// Calls only the window makes, whatever an app's capabilities: the
    /// model install calls, minting a person's user-action token, granting
    /// or revoking a permission, undoing a change in a linked folder,
    /// approving, switching, pinning or removing a skill or minting its
    /// token, purging an app's sessions (which also clears the app's usage
    /// meter and the record of what it did), and the person's memory export
    /// and switches.
    pub fn window_only(&self) -> bool {
        self.installs_models()
            || matches!(
                self,
                Call::ApprovalsUserAction(_)
                    | Call::QuestionsUserAction(_)
                    | Call::CallsUserAction(_)
                    | Call::SessionsPurge(_)
                    | Call::PermissionsGrant(_)
                    | Call::PermissionsRevoke(_)
                    | Call::MemoryExport(_)
                    | Call::MemorySettings(_)
                    | Call::MemoryConfigure(_)
                    | Call::MemoryUserAction(_)
                    | Call::SkillsApprove(_)
                    | Call::SkillsEnable(_)
                    | Call::SkillsPin(_)
                    | Call::SkillsRemove(_)
                    | Call::SkillsUserAction(_)
                    | Call::FilesUndo(_)
            )
    }

    /// `models.download`, `download_cancel`, `recommended`, `catalogue`,
    /// `remove`, `maker`, the provider calls (`providers`, `provider_add`,
    /// `provider_remove`, `provider_test`, `provider_edit`), `usage`,
    /// `remote` and `remote_state`: the shell's alone, like `system.*`,
    /// whatever the app's capabilities.
    pub fn installs_models(&self) -> bool {
        matches!(
            self,
            Call::ModelsDownload(_)
                | Call::ModelsDownloadCancel(_)
                | Call::ModelsRecommended(_)
                | Call::ModelsCatalogue(_)
                | Call::ModelsRemove(_)
                | Call::ModelsMaker(_)
                | Call::ModelsProviders(_)
                | Call::ModelsProviderAdd(_)
                | Call::ModelsProviderRemove(_)
                | Call::ModelsProviderTest(_)
                | Call::ModelsProviderEdit(_)
                | Call::ModelsUsage(_)
                | Call::ModelsRemote(_)
                | Call::ModelsRemoteState(_)
        )
    }
}
