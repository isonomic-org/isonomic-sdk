// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The calls only the shell makes, whatever an app's capabilities.

use crate::Call;

impl Call {
    /// Calls only the window makes, whatever an app's capabilities: the
    /// model install calls, minting a person's user-action token, granting
    /// or revoking a permission, undoing a change in a linked folder,
    /// approving, switching, pinning or removing a skill or minting its
    /// token, purging an app's sessions (which also clears the app's usage
    /// meter and the record of what it did), the person's memory export
    /// and switches, and every wallet call but asking and its answer.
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
                    | Call::WalletGet(_)
                    | Call::WalletPending(_)
                    | Call::WalletApprove(_)
                    | Call::WalletDecline(_)
                    | Call::WalletActivity(_)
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
