// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed errors: a stable code and a readable message.

use serde::{Deserialize, Serialize};

use crate::MemoryRefusal;

/// A typed error: a stable code to branch on and a message a person can
/// read. Interface-specific detail rides in optional fields, so an older
/// client simply ignores detail it does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireError {
    pub code: ErrorCode,
    pub message: String,
    /// With `insufficient_memory`: what the memory gate measured. Boxed,
    /// as `snapshot` is, so every error stays small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<Box<MemoryRefusal>>,
    /// With `backup_conflict`: the other computer's snapshot, to show the
    /// person and to send back as `backup.now { after }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Box<crate::backup::Snapshot>>,
    /// With `backup_needs_wallet`, and with `backup_needs_approval` when
    /// the owner wallet can open the backup too: that wallet's address,
    /// to show before `backup.restore { wallet: true }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallet: Option<String>,
}

impl WireError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            memory: None,
            snapshot: None,
            wallet: None,
        }
    }

    /// The memory gate's refusal, with its numbers.
    pub fn memory(refusal: MemoryRefusal) -> Self {
        Self {
            code: ErrorCode::InsufficientMemory,
            message: refusal.reason.clone(),
            memory: Some(Box::new(refusal)),
            snapshot: None,
            wallet: None,
        }
    }
}

/// Stable error codes. A code this build does not know decodes as
/// `Unrecognized` instead of failing the whole message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ErrorCode {
    /// No protocol version in common.
    UnsupportedVersion,
    /// A request arrived before `hello`.
    HelloRequired,
    /// The frame was not a valid message.
    BadRequest,
    UnknownService,
    /// `system.retry` on a service that is not degraded.
    NotDegraded,
    UnknownSubscription,
    Internal,
    /// The engine does not implement this method (yet).
    UnknownMethod,
    /// The token was never issued, or was revoked.
    UnknownToken,
    /// The token's manifest does not allow this call.
    CapabilityDenied,
    /// The manifest broke a rule in [`Manifest::validate`].
    InvalidManifest,
    /// No model with that id, or no default model of the kind asked for.
    UnknownModel,
    /// The model cannot do this (embeddings from a chat-only model, say).
    Unsupported,
    /// The memory gate refused to load the model; see `WireError::memory`.
    InsufficientMemory,
    /// The model's worker is degraded or crashed.
    ModelUnavailable,
    /// The input (or the reply so far) is over the model's context or
    /// input limit. Not retryable as is: shorten the input or use a model
    /// with a larger context.
    ContextExceeded,
    /// Remote models are switched off by the user.
    RemoteDisabled,
    /// No blob with that handle for this caller.
    UnknownBlob,
    /// Over the manifest's `max_bytes` or the engine's own limit; a reply
    /// or model chunk that does not fit one frame.
    TooLarge,
    /// The blob is still being written.
    Incomplete,
    /// The database refused the statement; the message says why.
    SqlError,
    /// No such session, approval, question, preset or artifact for this
    /// caller; another app's ids answer this too.
    NotFound,
    /// The preset did not validate; the message lists why.
    InvalidPreset,
    /// The host runs interactive sessions only, for now.
    ClassNotSupported,
    /// A fork point that is not a turn boundary.
    NotAtTurnBoundary,
    /// There is nothing to continue, or the model cannot continue it.
    ContinueRefused,
    /// Views and third-party code may not decide approvals or answer questions.
    NotAllowedToDecide,
    /// Deciding an approval needs a user-action token.
    MissingUserAction,
    AlreadyDecided,
    /// The session failed and takes no more input.
    SessionFailed,
    /// `sessions.send` while as many messages already wait for the
    /// session's turn as it takes (16). Nothing was queued; send again
    /// once a turn has ended.
    SessionBusy,
    /// Client tool specs must be client tools with free names.
    InvalidTools,
    /// `models.download_cancel` for a model with no download running.
    NotDownloading,
    /// The engine could not make or read the person's ID (the key store
    /// refused, say). The message is plain words for the window to show.
    IdentityUnavailable,
    /// A recovery kit call the engine refused: an export the person did
    /// not ask for, words that are not the kit's, a damaged or spent kit,
    /// or a computer whose ID is already in use. The message is plain words for
    /// the window to show; nothing was changed.
    RecoveryRefused,
    /// `models.remove` for a local model whose file is not on this
    /// machine.
    NotInstalled,
    /// `models.remove` while the model's download runs: cancel it first.
    DownloadRunning,
    /// No connection with that id.
    ConnectionNotFound,
    /// The engine could not start a server's sign-in (a server with no
    /// browser sign-in, or one that did not answer). The message is plain
    /// words for the window to show.
    SignInFailed,
    /// `permissions.grant` of a folder that can never be linked: the
    /// engine's own directory, a key store, another app's data, a system
    /// folder or the home folder as a whole. Nothing was recorded.
    NotLinkable,
    /// No model provider with that id.
    ProviderNotFound,
    /// `models.provider_add` or `models.provider_edit` the engine
    /// refused: a URL it will not call, a provider it could not reach, or
    /// a key the provider turned down. The message is plain words for the
    /// window to show; nothing was kept or changed.
    ProviderRefused,
    /// `memory.add` or `memory.edit` of text the engine never stores: a
    /// password, a key, a card or account number, an id number, a recovery
    /// phrase or a one-time code. The message names what it looked like,
    /// never the text; nothing was kept.
    MemoryRefused,
    /// `skills.put` of a name a kept skill already has, in any root, any
    /// state and any app; or `skills.approve` of a proposal whose name
    /// another skill has taken since. Nothing was kept or changed.
    SkillExists,
    /// `skills.put` of a skill that breaks the format: its name, its
    /// description, its text, or a character that does not show. The
    /// message says which; nothing was kept.
    InvalidSkill,
    /// A call over the device link this host does not let that device
    /// make: a call on no row of the allow-list, one whose role the host
    /// did not give it, or any request carrying an app token.
    DeviceNotAllowed,
    /// A session another device drives would run on a model that is not
    /// on this computer. Nothing was changed.
    ModelNotLocal,
    /// `files.undo` of a change the engine holds nothing to undo with.
    NotUndoable,
    /// `files.undo` of a change that was already undone.
    AlreadyUndone,
    /// `files.undo` while a later change that is not undone touched one
    /// of the same places: undo that one first. Nothing was changed.
    ChangedSince,
    /// `files.undo` of a change in a folder that is no longer linked to
    /// the app.
    FolderNotLinked,
    /// `files.undo` where a place the change touched no longer holds what
    /// the change left: something else changed it since. Nothing was
    /// written; the message names the place.
    UndoConflict,
    /// An account call's one-time code is not the one sent. The message
    /// is plain words, and may say how many tries are left; the code is
    /// never repeated.
    CodeWrong,
    /// The one-time code, or the challenge it belongs to, expired or was
    /// given up on after too many wrong tries: start again.
    CodeExpired,
    /// The sign-in service refuses more of this for now (a code resent
    /// too soon, too many emails). The message says when to try again.
    RateLimited,
    /// The sign-in service or the network could not be reached. Nothing
    /// changed; try again.
    ServiceUnreachable,
    /// An account call the engine or the sign-in service refused: strict
    /// mode, the last sign-in method, the only computer without a saved
    /// recovery kit, a computer that may not join. The message is plain
    /// words for the window to show; nothing was changed.
    AccountRefused,
    /// `account.sign_in_finish`: the person declined on the sign-in page
    /// (a wallet signature refused, the page closed), or the window called
    /// `sign_in_cancel`. Nothing changed; start again.
    SignInDeclined,
    /// `backup.now` or `backup.restore` while a save or a fetch runs, or
    /// `backup.restore_cancel` while a save runs. Nothing was started.
    BackupRunning,
    /// `backup.now`, or turning `automatic` on, with no destination set.
    BackupNoDestination,
    /// `backup.now`: a snapshot was saved here since the last one this
    /// computer knows of: another computer's, or this one's own when the
    /// answer to its last save was lost (`snapshot.computer` shows which).
    /// `snapshot` is that one; the person chooses,
    /// and `backup.now { after: snapshot.number }` saves on top of it.
    /// Nothing was written over.
    BackupConflict,
    /// `backup.now`: the destination no longer has the last snapshot saved
    /// from here (it lost one, or hides it). Nothing was written.
    BackupWentBack,
    /// `backup.restore` on a computer that already holds chats, memory,
    /// automations or files: a restore never merges.
    BackupNotFresh,
    /// From an engine older than the backup's openers: `backup.restore`
    /// without the key that opens the backup. Newer engines answer
    /// `backup_needs_approval`, `backup_needs_wallet` or `backup_locked`.
    BackupKeyMissing,
    /// The destination could not be reached: a disk not plugged in, a
    /// folder that is gone. Nothing changed; try again.
    BackupUnreachable,
    /// A backup the engine will not use: the wrong key, damaged, or made
    /// by a newer version. The message is plain words for the window to
    /// show; nothing changed.
    BackupRefused,
    /// `backup.now` or `backup.restore` could not finish: the disk is full
    /// or refused a write, the data could not be read whole, an earlier
    /// restore is not finished, the Capsule is too large. The message is
    /// plain words for the window to show. The last snapshot is as it was,
    /// and a failed fetch changed nothing in use.
    BackupFailed,
    /// `backup.restore`: the window called `backup.restore_cancel` while
    /// the fetch ran. What was fetched is thrown away.
    BackupCancelled,
    /// `backup.restore`: no computer can approve this one, but the owner
    /// phone wallet can open the backup; `wallet` is its address. Call
    /// again with `wallet: true`.
    BackupNeedsWallet,
    /// `backup.wallet_link` or a wallet restore: a wallet other than the
    /// account's owner wallet signed. Nothing changed.
    BackupWalletMismatch,
    /// `backup.wallet_link` or a wallet restore: this wallet cannot open
    /// backups (a contract wallet, one whose two signatures differ, or an
    /// account with no phone wallet). Add a second computer instead.
    BackupWalletUnsupported,
    /// `backup.restore`: no computer or wallet left can open the backup.
    /// It is lost; start a fresh backup.
    BackupLocked,
    /// `backup.restore`: another computer of the account can open the
    /// backup and can let this one in (`backup.approve` there). `wallet`
    /// is set when the owner wallet could open it too.
    BackupNeedsApproval,
    /// `wallet.result`: the person or the window declined the request,
    /// or the account left this computer. `backup.wallet_link` or a
    /// wallet restore: the person refused on the phone, the pairing ran
    /// out, or the window stopped it. `wallet.approve`: the person
    /// cancelled the touch, and the request still waits. Nothing was
    /// signed.
    WalletDeclined,
    /// `wallet.approve`: the chain could not be reached, or is not live
    /// yet. Nothing was signed or sent; the request still waits.
    WalletUnavailable,
    /// No document with that id for this caller, or it was deleted.
    UnknownDocument,
    /// `documents.updates` after a sequence number a save folded into the
    /// snapshot: open the document again.
    DocumentCompacted,
    /// `documents.save` with a `through` below the stored snapshot's: a
    /// newer snapshot holds updates this one may lack. Open the document
    /// again, merge, and save that. Nothing was replaced.
    DocumentStale,
    /// A code from a newer engine.
    #[serde(other)]
    Unrecognized,
}
