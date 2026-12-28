// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the engine answers (`Reply`) and what it pushes on a subscription
//! (`Event`).

use serde::{Deserialize, Serialize};

use crate::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Reply {
    Status(SystemStatus),
    Subscribed {
        subscription: u64,
        snapshot: SystemStatus,
    },
    Unsubscribed {},
    Logs {
        service: String,
        lines: Vec<String>,
    },
    Profile(HardwareProfile),
    ShuttingDown {},
    /// Answer to `system.retry`: the service is starting again.
    Retrying {},
    /// Answer to `apps.grant`.
    Granted {
        app: String,
        token: Token,
    },
    /// Answer to `models.list`.
    Models(Vec<ModelInfo>),
    /// Answer to `models.info`.
    Model(ModelDetail),
    /// Answer to `models.stream`: chunks follow on `subscription`. `model`
    /// is the model the engine chose.
    Stream {
        subscription: u64,
        model: String,
    },
    /// Answer to `models.cancel`.
    Cancelled {},
    /// Answer to `models.download`: `download_progress` events follow.
    Downloading {
        subscription: u64,
        model: String,
        /// Absent when the engine does not know the size yet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total_bytes: Option<u64>,
    },
    /// Answer to `models.recommended`.
    Recommended(models::Recommendation),
    /// Answer to `models.embed`: one vector per input, in order.
    Embeddings {
        model: String,
        vectors: Vec<Vec<f32>>,
    },
    /// Answer to `blobs.put`, `blobs.create`, `blobs.write` and
    /// `blobs.info`.
    Blob(BlobInfo),
    /// Answer to `blobs.get`: `data` starts at `offset`.
    BlobData {
        info: BlobInfo,
        offset: u64,
        data: Bytes,
    },
    /// Answer to `blobs.delete`.
    Deleted {},
    /// Answer to `events.publish`.
    Published {},
    /// Answer to `events.subscribe`: `app_event`s follow on `subscription`.
    Listening {
        subscription: u64,
    },
    /// Answer to `sql.query`.
    Rows(Rows),
    /// Answer to `sql.execute`.
    Executed {
        rows_affected: u64,
    },
    /// Answer to `sql.batch`: one count per statement, in order.
    ExecutedBatch {
        rows_affected: Vec<u64>,
    },
    /// Answer to `sql.subscribe`: the result now; changes follow.
    LiveQuery {
        subscription: u64,
        rows: Rows,
    },
    /// Answer to `sessions.create` and `sessions.fork`.
    SessionCreated {
        session: agents::SessionId,
    },
    /// Answer to `sessions.list`.
    Sessions {
        items: Vec<agents::SessionSummary>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    SessionSnapshot(Box<agents::SessionSnapshot>),
    /// Answer to a call that only acts.
    Done {},
    /// Answer to `sessions.send`: `queued` when a turn is already running.
    Accepted {
        queued: bool,
    },
    Purged(agents::PurgeReport),
    /// Answer to `sessions.subscribe`: `session_event` and `live_delta`
    /// events follow.
    SessionStream {
        subscription: u64,
    },
    Approvals(Vec<agents::PendingApproval>),
    Presets(Vec<agents::PresetSummary>),
    Preset(Box<agents::PresetDetail>),
    PresetSaved {
        reference: agents::PresetRef,
    },
    Artifact(Box<agents::ArtifactVersion>),
    Artifacts(Vec<agents::ArtifactEvent>),
    /// Answer to `identity.get`.
    Identity(identity::Identity),
    /// Answer to `identity.kit_export`.
    RecoveryKit(identity::RecoveryKit),
    /// Answer to `identity.kit_restore`.
    KitRestored(identity::KitRestored),
    /// Answer to `identity.kit_status`. (`identity.kit_saved` answers
    /// `done`.)
    KitStatus(identity::KitStatus),
    /// Answer to `approvals.user_action`, `questions.user_action` and
    /// `skills.user_action`. `Debug`
    /// never prints the token.
    UserAction {
        token: agents::UserActionToken,
    },
    /// Answer to `models.catalogue`. (`models.remove` answers `done`.)
    Catalogue(Vec<models::CatalogueEntry>),
    /// Answer to `makers.get` and `models.maker`.
    Maker(makers::Maker),
    /// Answer to `connections.list`.
    Connections(Vec<connections::Connection>),
    /// Answer to `connections.add`. (`connections.remove` answers `done`.)
    Connection(connections::Connection),
    /// Answer to `connections.sign_in`: the page to open.
    SignIn(connections::SignInStarted),
    /// Answer to `connections.tools`.
    ConnectionTools(Vec<connections::ConnectionTool>),
    /// Answer to `connections.catalogue`.
    Connectors(Vec<connections::CatalogueConnector>),
    /// Answer to `permissions.grant` and `permissions.list`: everything the
    /// app holds. (`permissions.revoke` and `permissions.request` answer
    /// `done`.)
    Permissions(Box<permissions::Permissions>),
    /// Answer to `models.providers`.
    Providers(Vec<providers::ModelProvider>),
    /// Answer to `models.provider_add`, `models.provider_test` and
    /// `models.provider_edit`. (`models.provider_remove` answers `done`.)
    Provider(providers::ModelProvider),
    /// Answer to `memory.list`.
    Memories(memory::MemoryPage),
    /// Answer to `memory.get`.
    MemoryDetail(Box<memory::MemoryDetail>),
    /// Answer to `memory.add` and `memory.edit`. (`memory.forget` answers
    /// `done`; `memory.user_action` answers `user_action`.)
    Memory(Box<memory::Memory>),
    /// Answer to `memory.reset`: how many memories were forgotten.
    Forgotten {
        count: u64,
    },
    /// Answer to `memory.resolve`.
    Resolved(memory::Resolved),
    /// Answer to `memory.subscribe`: `memory_changed` events follow.
    MemoryStream {
        subscription: u64,
    },
    /// Answer to `memory.export`.
    MemoryExport(memory::ExportPage),
    /// Answer to `memory.settings` and `memory.configure`.
    MemorySettings(memory::MemorySettings),
    /// Answer to `models.usage`.
    Usage(Vec<usage::ModelUsage>),
    /// Answer to `models.remote_state`. (`models.remote` answers `done`.)
    RemoteState {
        on: bool,
    },
    /// Answer to `skills.list`.
    Skills(Vec<skills::Skill>),
    /// Answer to `skills.get`, `skills.put`, `skills.approve`,
    /// `skills.enable` and `skills.pin`. (`skills.remove` answers `done`.)
    Skill(Box<skills::SkillDetail>),
    /// Answer to `files.changes`: one page, newest first. `next` is the
    /// cursor of the page after it, absent on the last.
    FileChanges {
        items: Vec<files::FileChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    /// Answer to `files.undo`: the change as it now stands, `undone`. Its
    /// `path` (and `to`, for a move) are the places put back as they were
    /// before it.
    Undone(Box<files::FileChange>),
    /// Answer to `settings.get`. (`settings.set` and `settings.remove`
    /// answer `done`.)
    Setting(settings::Setting),
    /// Answer to `settings.list`: every key of the scope, in key order.
    Settings(Vec<settings::Setting>),
    /// Answer to `settings.subscribe`: the scope now; `setting_changed`
    /// events follow on `subscription`.
    SettingsStream {
        subscription: u64,
        items: Vec<settings::Setting>,
    },
    /// Answer to `account.get`, `add_device_finish`, `email_create`,
    /// `email_join`, `sign_out` and `close_finish`: the account now.
    Account(account::Account),
    /// Answer to `account.devices`, `remove_device` and `rename_device`.
    Devices(Vec<account::Device>),
    /// Answer to `account.add_device_begin`: the code to show, and when it
    /// stops working (Unix seconds).
    Pairing {
        code: account::OneTimeCode,
        expires_at: u64,
    },
    /// Answer to `account.email_begin`, `email_change_begin`,
    /// `email_add_begin` and `close_begin`.
    Challenge(account::Challenge),
    /// Answer to `account.email_verify`.
    EmailVerified(account::EmailVerified),
    /// Answer to `account.methods`, `email_change_finish`, `email_remove`,
    /// `email_strict` and `email_add_finish`.
    SignInMethods(account::SignInMethods),
    /// Answer to `account.export`: one file's text, the account record,
    /// its key log and its sign-in methods. Opaque: save it as given.
    AccountExport {
        file: String,
    },
    /// Answer to `account.sign_in_begin`.
    SignInPage(account::SignInPage),
    /// Answer to `account.sign_in_finish`.
    SignedIn(account::SignedIn),
    /// Answer to `account.passkey`.
    Passkey(account::Passkey),
    /// Answer to `account.wallet_pair_begin`.
    WalletPairing(account::WalletPairing),
    /// Answer to `account.wallet_pair_status`.
    PairingStep(account::PairingStep),
    /// Answer to `agent.channels`: main first, then the rest by when they
    /// were made.
    AgentChannels(Vec<agent::Channel>),
    /// Answer to `agent.threads`: oldest first.
    AgentThreads(Vec<agent::Thread>),
    /// Answer to `agent.messages`.
    AgentMessages(agent::MessagePage),
    /// Answer to `backup.get` and `backup.configure`.
    Backup(Box<backup::Backup>),
    /// Answer to `backup.now`: the snapshot saved.
    Snapshot(backup::Snapshot),
    /// Answer to `backup.snapshots`.
    Snapshots(backup::Snapshots),
    /// Answer to `backup.restore`.
    RestoreReady(backup::RestoreReady),
    /// Answer to `wallet.get`.
    Wallet(wallet::Wallet),
    /// Answer to `wallet.request`: the request waits for the person.
    WalletRequest(wallet::RequestId),
    /// Answer to `wallet.result` and `wallet.approve`.
    WalletSent(wallet::Sent),
    /// Answer to `wallet.pending`.
    WalletPending(wallet::PendingList),
    /// Answer to `wallet.activity`.
    WalletActivity(wallet::Activity),
    /// Answer to `documents.create` and `documents.save`.
    DocumentInfo(documents::DocumentInfo),
    /// Answer to `documents.list`.
    DocumentList(documents::DocumentList),
    /// Answer to `documents.open`: `document_update` and `document_frame`
    /// events follow on `subscription`.
    DocumentOpened(documents::Opened),
    /// Answer to `documents.updates`.
    DocumentUpdates(documents::UpdatePage),
    /// Answer to `documents.append`.
    DocumentAppended(documents::Appended),
    /// Answer to `documents.checkpoint`.
    DocumentCheckpoint(documents::Checkpoint),
    /// Answer to `documents.checkpoints`.
    DocumentCheckpoints(documents::Checkpoints),
    /// Answer to `shared.open`: `shared_writes` events follow.
    Shared(shared_state::Opened),
}

impl Reply {
    /// The subscription this reply opened, if it opened one. Events for it
    /// follow on the same connection.
    pub fn opened_subscription(&self) -> Option<u64> {
        match self {
            Reply::Subscribed { subscription, .. }
            | Reply::Stream { subscription, .. }
            | Reply::Downloading { subscription, .. }
            | Reply::Listening { subscription }
            | Reply::LiveQuery { subscription, .. }
            | Reply::SessionStream { subscription }
            | Reply::MemoryStream { subscription }
            | Reply::SettingsStream { subscription, .. }
            | Reply::DocumentOpened(documents::Opened { subscription, .. }) => Some(*subscription),
            Reply::Shared(opened) => Some(opened.subscription),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Event {
    /// One service changed.
    ServiceStatus(ServiceStatus),
    /// Part of a model stream.
    ModelChunk(ModelChunk),
    /// Progress of a model download; the one with `outcome` is the last.
    DownloadProgress(models::DownloadProgress),
    /// A message published to an `events` subscription's scope.
    AppEvent(AppEvent),
    /// A live query's whole new result.
    RowsChanged(Rows),
    /// One durable agent session event, in sequence order.
    SessionEvent(Box<agents::SessionEvent>),
    /// Reply text as it streams; lossy, replaced by the `assistant` event.
    LiveDelta(agents::LiveDelta),
    /// A session stream's last event: the session is gone.
    SessionEnded(agents::SessionEnded),
    /// A tool server connection changed state. Sent to the shell on its
    /// status subscription (`system.subscribe`).
    Connection(connections::Connection),
    /// A memory the subscriber reaches was created, revised or deleted.
    MemoryChanged(Box<memory::MemoryChange>),
    /// A memory stream's last event: the engine dropped changes this
    /// subscriber had not taken yet. List again and subscribe again.
    MemoryBehind {},
    /// A kept skill changed: proposed, approved, switched, pinned or
    /// removed. The skill as it now stands. Sent to the shell on its
    /// status subscription (`system.subscribe`).
    Skill(skills::Skill),
    /// A change was made in a linked folder, or one changed state (it was
    /// undone, or can no longer be). Sent to the shell on its status
    /// subscription (`system.subscribe`).
    FileChange(files::FileChange),
    /// A key of a `settings.subscribe` scope changed or was removed.
    SettingChanged(settings::SettingChange),
    /// The account changed: a computer joined or left, a sign-in method
    /// changed, the person signed in or out. Sent to the shell on its
    /// status subscription (`system.subscribe`).
    AccountChange(Box<account::AccountChange>),
    /// "Only this device" was turned: `on` is whether remote models and
    /// the account's network side may be used. Sent to the shell on its
    /// status subscription (`system.subscribe`).
    RemoteState { on: bool },
    /// The backup changed: set up, started, progressed, saved, failed, or
    /// a restore was fetched. The backup as it now stands. Sent to the
    /// shell on its status subscription (`system.subscribe`).
    BackupChange(Box<backup::Backup>),
    /// The wallet changed: its balance, a request waiting or ended, an
    /// operation moved on. Sent to the shell on its status subscription
    /// (`system.subscribe`).
    WalletChange(wallet::WalletChange),
    /// Another replica of an open document logged an update.
    DocumentUpdate(documents::DocumentUpdate),
    /// Another replica of an open document sent a frame.
    DocumentFrame(documents::DocumentFrame),
    /// Writes another copy of an artifact's shared state made.
    SharedWrites(shared_state::Writes),

    /// The engine ended the subscription; nothing follows. Any kind of
    /// subscription may end this way (a session stream ends with
    /// `session_ended` instead). An unsubscribe answers `unsubscribed` and
    /// sends no `subscription_ended`.
    SubscriptionEnded(SubscriptionEnded),
}

/// Why the engine ended a subscription.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SubscriptionEnded {
    pub reason: SubscriptionEndReason,
}

impl SubscriptionEnded {
    pub fn new(reason: SubscriptionEndReason) -> Self {
        Self { reason }
    }
}

/// Why a subscription ended. A reason this build does not know decodes as
/// `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SubscriptionEndReason {
    /// The token it was opened under was revoked.
    Revoked,
    /// The caller may no longer read what it follows: an approved manifest
    /// no longer lists the schema a live query reads, say.
    AccessLost,
    /// The engine is shutting down.
    EngineShutdown,
    /// The engine dropped events this subscriber had not taken yet. Read
    /// or open again, then follow the new stream.
    Behind,
    /// Any other reason, or one from a newer engine.
    #[serde(other)]
    Other,
}

impl Event {
    /// Whether this is the last event of its subscription.
    pub fn is_final(&self) -> bool {
        match self {
            Event::ModelChunk(chunk) => chunk.stop.is_some(),
            Event::DownloadProgress(progress) => progress.outcome.is_some(),
            Event::SessionEnded(_) | Event::SubscriptionEnded(_) | Event::MemoryBehind {} => true,
            _ => false,
        }
    }
}
