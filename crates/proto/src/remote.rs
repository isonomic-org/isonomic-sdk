// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What another of the person's devices may call on this engine.
//!
//! A call that arrives over the device link (`crate::link`) comes from a
//! [`Caller::Remote`](crate::auth::Caller::Remote): the link sets it, from
//! the device key the handshake proved and the roles this host's access
//! list gives that device. A remote caller is never the shell and never an
//! app. [`rule`] is an allow-list: every call is classified in one match
//! with no catch-all, so a new call does not build until it is placed, and
//! a call placed nowhere else is [`RemoteRule::Never`].

use serde::{Deserialize, Serialize};

use crate::{Call, ErrorCode, WireError};

/// One thing a host lets another device do on it. Roles are given per
/// device, at the host, by a person's action there, and only one way:
/// pairing two computers lets neither control the other until each host
/// says so. A role this build does not know decodes as `Unrecognized` and
/// allows nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Role {
    /// Create, list, open, drive, cancel and watch sessions in the device's
    /// scope; answer questions; read artifacts and presets; attach files to
    /// its own messages; list the host's models. Approvals are still made
    /// at the host.
    Control,
    /// A role from a newer build.
    #[serde(other)]
    Unrecognized,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Control => "control",
            Role::Unrecognized => "unrecognized",
        }
    }
}

/// Who may make a call over the device link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteRule {
    /// Any connected device, whatever its roles (`system.status`).
    Any,
    /// A device this host gave the role.
    Needs(Role),
    /// No remote caller, whatever its roles.
    Never,
}

/// The allow-list. The engine still decides scope: a remote caller sees and
/// drives only the sessions of the apps its access entry names, as their
/// owner for these calls and nothing else, and blobs only for its own
/// messages and the sessions it sees. To a remote caller `system.status`
/// answers the engine's version and state, nothing of its services' logs.
pub fn rule(call: &Call) -> RemoteRule {
    use RemoteRule::{Any, Needs, Never};
    let control = Needs(Role::Control);
    match call {
        Call::SystemStatus => Any,
        Call::SessionsCreate(_)
        | Call::SessionsList(_)
        | Call::SessionsOpen(_)
        | Call::SessionsFork(_)
        | Call::SessionsArchive(_)
        | Call::SessionsRename(_)
        | Call::SessionsSend(_)
        | Call::SessionsContinue(_)
        | Call::SessionsCancel(_)
        | Call::SessionsSubscribe(_)
        | Call::SessionsUnsubscribe { .. }
        | Call::QuestionsAnswer(_)
        | Call::ApprovalsList(_)
        | Call::PresetsList(_)
        | Call::PresetsGet(_)
        | Call::ArtifactsGet(_)
        | Call::ArtifactsList(_) => control,
        Call::BlobsPut { .. }
        | Call::BlobsCreate { .. }
        | Call::BlobsWrite { .. }
        | Call::BlobsGet { .. }
        | Call::BlobsInfo { .. } => control,
        Call::ModelsList | Call::ModelsInfo { .. } => control,
        // Deciding an approval from another device needs a signed device
        // approval, which this version does not carry: approvals are made
        // at the host.
        Call::ApprovalsDecide(_) => Never,
        // The assistant's places are read on this computer only, for now.
        Call::AgentChannels(_) | Call::AgentThreads(_) | Call::AgentMessages(_) => Never,
        Call::SystemSubscribe
        | Call::SystemUnsubscribe { .. }
        | Call::SystemLogs { .. }
        | Call::SystemProfile
        | Call::SystemShutdown
        | Call::SystemRetry { .. }
        | Call::AppsGrant { .. }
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
        | Call::BlobsDelete { .. }
        | Call::EventsPublish { .. }
        | Call::EventsSubscribe { .. }
        | Call::EventsUnsubscribe { .. }
        | Call::SqlQuery { .. }
        | Call::SqlExecute { .. }
        | Call::SqlBatch { .. }
        | Call::SqlSubscribe { .. }
        | Call::SqlUnsubscribe { .. }
        | Call::SessionsPurge(_)
        | Call::ToolsRegisterClient(_)
        | Call::ToolsResult(_)
        | Call::PresetsPut(_)
        | Call::ApprovalsUserAction(_)
        | Call::IdentityGet(_)
        | Call::IdentityKitExport(_)
        | Call::IdentityKitRestore(_)
        | Call::IdentityKitSaved(_)
        | Call::IdentityKitStatus(_)
        | Call::ConnectionsList(_)
        | Call::ConnectionsAdd(_)
        | Call::ConnectionsSignIn(_)
        | Call::ConnectionsRemove(_)
        | Call::ConnectionsTools(_)
        | Call::ConnectionsCatalogue(_)
        | Call::MakersGet(_)
        | Call::PermissionsGrant(_)
        | Call::PermissionsList(_)
        | Call::PermissionsRevoke(_)
        | Call::PermissionsRequest(_)
        | Call::FilesChanges(_)
        | Call::FilesUndo(_) => Never,
        // Settings, the account, skills, memory and the shell's own model
        // and user-action calls stay at the host.
        Call::QuestionsUserAction(_)
        | Call::CallsUserAction(_)
        | Call::MemoryList(_)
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
        | Call::MemoryUserAction(_)
        | Call::ModelsProviderTest(_)
        | Call::ModelsProviderEdit(_)
        | Call::ModelsUsage(_)
        | Call::ModelsRemote(_)
        | Call::ModelsRemoteState(_)
        | Call::SkillsList(_)
        | Call::SkillsGet(_)
        | Call::SkillsPut(_)
        | Call::SkillsApprove(_)
        | Call::SkillsEnable(_)
        | Call::SkillsPin(_)
        | Call::SkillsRemove(_)
        | Call::SkillsUserAction(_)
        | Call::SettingsGet(_)
        | Call::SettingsList(_)
        | Call::SettingsSet(_)
        | Call::SettingsRemove(_)
        | Call::SettingsSubscribe(_)
        | Call::SettingsUnsubscribe { .. }
        | Call::AccountGet(_)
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
        | Call::AccountEmailAddBegin(_)
        | Call::AccountEmailAddFinish(_)
        | Call::AccountSignOut(_)
        | Call::AccountCloseBegin(_)
        | Call::AccountCloseFinish(_)
        | Call::AccountExport(_)
        | Call::AccountSignInBegin(_)
        | Call::AccountSignInFinish(_)
        | Call::AccountSignInCancel(_)
        | Call::AccountPasskey(_)
        | Call::AccountWalletCreate(_)
        | Call::AccountWalletPairBegin(_)
        | Call::AccountWalletPairStatus(_)
        | Call::AccountWalletPairCancel(_)
        | Call::BackupGet(_)
        | Call::BackupConfigure(_)
        | Call::BackupNow(_)
        | Call::BackupSnapshots(_)
        | Call::BackupRestore(_)
        | Call::BackupRestoreCancel(_)
        | Call::BackupWalletLink(_)
        | Call::BackupApprove(_)
        | Call::WalletGet(_)
        | Call::WalletRequest(_)
        | Call::WalletResult(_)
        | Call::WalletPending(_)
        | Call::WalletApprove(_)
        | Call::WalletDecline(_)
        | Call::WalletActivity(_)
        | Call::DocumentsCreate(_)
        | Call::DocumentsList(_)
        | Call::DocumentsOpen(_)
        | Call::DocumentsUpdates(_)
        | Call::DocumentsAppend(_)
        | Call::DocumentsSend(_)
        | Call::DocumentsSave(_)
        | Call::DocumentsCheckpoint(_)
        | Call::DocumentsCheckpoints(_)
        | Call::DocumentsClose(_)
        | Call::DocumentsDelete(_) => Never,
        // A view's shared state stays with the windows on this computer.
        Call::SharedOpen(_) | Call::SharedWrite(_) | Call::SharedClose(_) => Never,
    }
}

/// The check for a remote caller: the call's [`rule`] against the roles
/// this host gave `device`. Refusals are `device_not_allowed`.
pub fn authorize(device: &str, roles: &[Role], call: &Call) -> Result<(), WireError> {
    match rule(call) {
        RemoteRule::Any => Ok(()),
        RemoteRule::Needs(role) if roles.contains(&role) => Ok(()),
        RemoteRule::Needs(role) => Err(not_allowed(
            device,
            format_args!("call {} without the {} role", call.method(), role.name()),
        )),
        RemoteRule::Never => Err(not_allowed(device, format_args!("call {}", call.method()))),
    }
}

/// The answer to a request on the device link that carries an app token: a
/// device cannot borrow an app's capabilities. The engine answers it before
/// it looks the token up, so a remote caller cannot even learn whether a
/// token is live.
pub fn token_refused(device: &str) -> WireError {
    not_allowed(device, "send an app token")
}

/// The answer when a remote caller's session would run on a model that is
/// not on this host (a remote provider): sessions another device drives
/// stay on the person's own devices.
pub fn model_not_local(model: &str) -> WireError {
    WireError::new(
        ErrorCode::ModelNotLocal,
        format!("model {model} is not on this computer"),
    )
}

fn not_allowed(device: &str, what: impl std::fmt::Display) -> WireError {
    WireError::new(
        ErrorCode::DeviceNotAllowed,
        format!("device {device} may not {what}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientMessage;

    /// One example of every method, from the frozen fixtures' shapes.
    fn every_call() -> Vec<Call> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/v0");
        let mut calls = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            for line in text.lines() {
                if let Ok(ClientMessage::Request { call, .. }) = serde_json::from_str(line) {
                    calls.push(call);
                }
            }
        }
        calls
    }

    #[test]
    fn only_system_status_is_open_to_a_device_with_no_role() {
        for call in every_call() {
            let open = authorize("4f2a91c7", &[], &call).is_ok();
            assert_eq!(open, call.method() == "system.status", "{}", call.method());
        }
    }

    #[test]
    fn control_never_reaches_a_shell_only_or_window_only_call_but_status() {
        let roles = [Role::Control, Role::Unrecognized];
        for call in every_call() {
            let allowed = authorize("4f2a91c7", &roles, &call).is_ok();
            let shells = call.interface().shell_only() || call.window_only();
            if shells && call.method() != "system.status" {
                assert!(!allowed, "{}", call.method());
            }
            if let Err(error) = authorize("4f2a91c7", &roles, &call) {
                assert_eq!(error.code, ErrorCode::DeviceNotAllowed);
            }
        }
    }

    #[test]
    fn the_allow_list_names_exactly_these_calls() {
        let mut allowed: Vec<&str> = every_call()
            .iter()
            .filter(|call| rule(call) != RemoteRule::Never)
            .map(Call::method)
            .collect();
        allowed.sort();
        allowed.dedup();
        let expected = [
            "approvals.list",
            "artifacts.get",
            "artifacts.list",
            "blobs.create",
            "blobs.get",
            "blobs.info",
            "blobs.put",
            "blobs.write",
            "models.info",
            "models.list",
            "presets.get",
            "presets.list",
            "questions.answer",
            "sessions.archive",
            "sessions.cancel",
            "sessions.continue",
            "sessions.create",
            "sessions.fork",
            "sessions.list",
            "sessions.open",
            "sessions.rename",
            "sessions.send",
            "sessions.subscribe",
            "sessions.unsubscribe",
            "system.status",
        ];
        assert_eq!(allowed, expected);
    }

    #[test]
    fn an_unknown_role_decodes_and_allows_nothing() {
        let roles: Vec<Role> = serde_json::from_str(r#"["control","approve"]"#).unwrap();
        assert_eq!(roles, [Role::Control, Role::Unrecognized]);
        let decide = every_call()
            .into_iter()
            .find(|c| c.method() == "approvals.decide")
            .unwrap();
        assert!(authorize("4f2a91c7", &roles, &decide).is_err());
    }
}
