// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `account.*` variants of [`Call`](crate::Call), kept apart so
//! `call.rs` stays under the file size limit. `declare_call!` takes the
//! enum as `call.rs` writes it and declares it with these variants added.

macro_rules! declare_call {
    ($(#[$meta:meta])* pub enum Call { $($variants:tt)* }) => {
        $(#[$meta])*
        pub enum Call {
            $($variants)*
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
            #[serde(rename = "account.sign_in_finish")]
            AccountSignInFinish(account::SignInSession),
            #[serde(rename = "account.sign_in_cancel")]
            AccountSignInCancel(account::SignInSession),
            #[serde(rename = "account.passkey")]
            AccountPasskey(account::GetPasskey),
            #[serde(rename = "account.wallet_create")]
            AccountWalletCreate(account::WalletCreate),
            #[serde(rename = "account.wallet_connect_begin")]
            AccountWalletConnectBegin(account::PairingBegin),
            /// Waits for the state after `after`.
            #[serde(rename = "account.wallet_connect_status")]
            AccountWalletConnectStatus(account::PairingStatus),
            #[serde(rename = "account.wallet_connect_cancel")]
            AccountWalletConnectCancel(account::PairingSession),
        }
    };
}

pub(crate) use declare_call;
