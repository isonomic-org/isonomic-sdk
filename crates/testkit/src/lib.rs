// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! An in-memory Isonomic engine for tests.
//!
//! It speaks the real protocol over in-memory streams and runs no services,
//! so a client, an app, or a whole window can be tested with no socket, no
//! engine binary and no database. Tests script it: change a service's
//! state, take the engine offline and bring it back, check whether shutdown
//! was requested, and see every call each app made.
//!
//! It enforces capability tokens exactly as the engine does (through
//! `isonomic_proto::auth`), so an app cannot pass its tests while calling
//! something its manifest does not allow.

mod account;
mod account_email;
mod agents;
mod agents_map;
mod agents_restart;
mod blobs;
mod catalogue;
mod components;
mod conn;
mod connections;
mod downloads;
mod ending;
mod events;
mod faults;
mod files;
mod identity;
mod model_limits;
mod models;
mod oversize;
mod permissions;
mod presence;
mod providers;
mod recovery;
mod settings;
mod skills;
mod skills_actions;
mod skills_store;
mod sql;
mod status;
mod system;
mod user_actions;

pub use account::{FakeAccount, CODE as ACCOUNT_CODE, LOCAL_ADDRESS, PAIRING_CODE};
pub use agents::FakeAgents;
pub use blobs::{FakeBlobs, DEFAULT_LIMIT as DEFAULT_BLOB_LIMIT};
pub use connections::{FakeConnections, SIGN_IN_PAGE};
pub use downloads::{DownloadStep, MEMORY_FLOOR};
pub use files::FakeFiles;
/// harness-host, whose `MemoryHost` serves the agents interface here.
pub use harness_host;
pub use identity::{FakeIdentity, DEFAULT_ID as DEFAULT_IDENTITY};
pub use isonomic_proto::auth::Interface;
pub use models::{FakeModels, Gate, Step};
pub use oversize::Unsent;
pub use permissions::FakePermissions;
pub use recovery::{kit_words, DEFAULT_NOW as DEFAULT_KIT_NOW, NOTE as KIT_RESTORE_NOTE};
pub use settings::FakeSettings;
pub use skills::FakeSkills;
pub use sql::{FakeSql, SqlCall};

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use isonomic_client::{AppClient, BoxedStream, Client, Connector, Options};
use isonomic_proto::manifest::ManifestError;
use isonomic_proto::{
    ErrorCode, HardwareProfile, Manifest, ServiceState, ServiceStatus, SystemStatus, Token,
    WireError,
};
use tokio::sync::{broadcast, watch};

/// One app's approved manifest, as the engine holds it.
#[derive(Debug, Clone)]
pub(crate) struct Grant {
    pub(crate) manifest: Manifest,
}

/// One call the engine received, for assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRecord {
    /// The calling app's id; `None` for the shell.
    pub app: Option<String>,
    pub method: String,
}

pub(crate) struct State {
    pub(crate) system: Mutex<SystemStatus>,
    pub(crate) logs: Mutex<HashMap<String, Vec<String>>>,
    pub(crate) changes: broadcast::Sender<ServiceStatus>,
    pub(crate) retries: Mutex<Vec<String>>,
    pub(crate) retry_outcomes: Mutex<HashMap<String, ServiceState>>,
    pub(crate) online: watch::Sender<bool>,
    pub(crate) shutdown_requested: AtomicBool,
    pub(crate) grants: Mutex<HashMap<Token, Grant>>,
    /// The newest manifest ever granted per app, kept after its tokens are
    /// revoked: the schemas it declared stay its own.
    owners: Mutex<HashMap<String, Manifest>>,
    pub(crate) calls: Mutex<Vec<CallRecord>>,
    /// How many calls were received, for `wait_for_calls`.
    pub(crate) call_count: watch::Sender<usize>,
    /// Messages over the frame limit, as they were left out.
    pub(crate) unsent: Mutex<Vec<oversize::Unsent>>,
    pub(crate) models: Mutex<models::ModelsState>,
    pub(crate) cancels: watch::Sender<u32>,
    pub(crate) blobs: Mutex<blobs::BlobsState>,
    pub(crate) events: Mutex<events::EventsState>,
    pub(crate) sql: Mutex<sql::SqlState>,
    pub(crate) downloads: Mutex<downloads::DownloadsState>,
    pub(crate) identity: Mutex<identity::IdentityState>,
    pub(crate) faults: Mutex<HashMap<Interface, faults::Fault>>,
    pub(crate) agents: Mutex<agents::AgentsState>,
    pub(crate) connections: Mutex<connections::ConnectionsState>,
    /// Lock `grants`, then `agents`, then `permissions`, when more than
    /// one is held.
    pub(crate) permissions: Mutex<permissions::PermissionsState>,
    /// The skills the host offers and the window lists. Locked last.
    pub(crate) skills: Arc<skills_store::Store>,
    /// Lock it last, after `permissions`.
    pub(crate) files: Mutex<files::FilesState>,
    /// Changes in linked folders, for every shell status subscription.
    pub(crate) file_changes: broadcast::Sender<isonomic_proto::files::FileChange>,
    /// Connection changes, for every shell status subscription.
    pub(crate) connection_changes: broadcast::Sender<isonomic_proto::connections::Connection>,
    /// Every connection's subscriptions, to end a revoked token's.
    pub(crate) streams: Mutex<Vec<std::sync::Weak<ending::Subs>>>,
    /// How many times every subscription was ended, and the last reason.
    pub(crate) ended_all: Mutex<(u64, Option<isonomic_proto::SubscriptionEndReason>)>,
    pub(crate) settings: Mutex<settings::SettingsState>,
    /// Lock it after `identity` and `models`.
    pub(crate) account: Mutex<account::AccountState>,
    /// Account changes and remote switch turns, for shell status
    /// subscriptions.
    pub(crate) account_changes: broadcast::Sender<isonomic_proto::account::AccountChange>,
    pub(crate) remote_changes: broadcast::Sender<bool>,
    /// Which apps have a connection open.
    pub(crate) presence: Mutex<presence::Presence>,
    next_token: AtomicU64,
}

impl State {
    fn set_service(&self, status: ServiceStatus) {
        self.system.lock().unwrap().apply(status.clone());
        let _ = self.changes.send(status);
    }

    fn set_state(&self, name: &str, state: ServiceState) {
        let services = self.system.lock().unwrap().services.clone();
        let Some(mut status) = services.into_iter().find(|s| s.name == name) else {
            return;
        };
        if state == ServiceState::Healthy && status.state != ServiceState::Healthy {
            status.restart_count += 1;
        }
        status.state = state;
        self.set_service(status);
    }

    /// Validate a manifest and issue a token for it. Granting the same app
    /// again replaces its manifest and keeps earlier tokens working, like an
    /// engine whose tokens are derived from the manifest. What the app held
    /// for a kit the new manifest no longer names is dropped.
    pub(crate) fn grant(&self, manifest: Manifest) -> Result<(String, Token), WireError> {
        let invalid = |e: ManifestError| WireError::new(ErrorCode::InvalidManifest, e.to_string());
        manifest.validate().map_err(invalid)?;
        let mut grants = self.grants.lock().unwrap();
        let mut owners = self.owners.lock().unwrap();
        manifest.check_owners(owners.values()).map_err(invalid)?;
        owners.insert(manifest.id.clone(), manifest.clone());
        drop(owners);
        let n = self.next_token.fetch_add(1, Ordering::SeqCst);
        let token = Token::new(format!("tok-{}-{n}", manifest.id));
        let app = manifest.id.clone();
        for grant in grants.values_mut() {
            if grant.manifest.id == app {
                grant.manifest = manifest.clone();
            }
        }
        grants.insert(
            token.clone(),
            Grant {
                manifest: manifest.clone(),
            },
        );
        // Narrow before `grants` is let go: a permission granted meanwhile
        // would be checked against the new manifest and kept.
        permissions::narrow(self, &manifest);
        let asked = manifest.capabilities.agents.as_ref();
        let skills = asked.and_then(|a| a.skills.as_ref()).map(|s| s.save);
        self.skills.allow(&manifest.id, skills);
        // The host offers `skill_save` only to sessions of an app that may
        // save; one already open keeps the tool but is refused at the call.
        let save = skills == Some(true);
        self.agents.lock().unwrap().allow_skill_save(&app, save);
        drop(grants);
        ending::end_unreadable(self, &manifest);
        // A dropped folder's changes can no longer be undone.
        files::sync(self);
        Ok((app, token))
    }
}

/// The scripted engine. Cheap to clone.
#[derive(Clone)]
pub struct TestEngine {
    state: Arc<State>,
}

impl Default for TestEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Client options with fast reconnects, for tests.
fn fast_reconnects() -> Options {
    Options::new("test")
        .with_reconnect_min(Duration::from_millis(5))
        .with_reconnect_max(Duration::from_millis(20))
}

/// A healthy service with no restarts.
pub fn healthy(name: &str, tier: u8) -> ServiceStatus {
    ServiceStatus {
        name: name.to_string(),
        tier,
        state: ServiceState::Healthy,
        restart_count: 0,
        last_healthy_unix: Some(1_700_000_000),
    }
}

impl TestEngine {
    /// An online engine with one healthy `postgres` service.
    pub fn new() -> Self {
        let system = SystemStatus {
            aggregate: ServiceState::Healthy,
            services: vec![healthy("postgres", 1)],
            cold_start_ms: Some(150),
        };
        let skills = Arc::new(skills_store::Store::default());
        Self {
            state: Arc::new(State {
                system: Mutex::new(system),
                logs: Mutex::new(HashMap::new()),
                changes: broadcast::channel(64).0,
                retries: Mutex::new(Vec::new()),
                retry_outcomes: Mutex::new(HashMap::new()),
                online: watch::channel(true).0,
                shutdown_requested: AtomicBool::new(false),
                grants: Mutex::new(HashMap::new()),
                owners: Mutex::new(HashMap::new()),
                calls: Mutex::new(Vec::new()),
                call_count: watch::channel(0).0,
                unsent: Mutex::new(Vec::new()),
                models: Mutex::new(models::ModelsState::default()),
                cancels: watch::channel(0).0,
                blobs: Mutex::new(blobs::BlobsState::default()),
                events: Mutex::new(events::EventsState::default()),
                sql: Mutex::new(sql::SqlState::default()),
                downloads: Mutex::new(downloads::DownloadsState::default()),
                identity: Mutex::new(identity::IdentityState::default()),
                faults: Mutex::new(HashMap::new()),
                agents: Mutex::new(agents::AgentsState::with_skills(skills.clone())),
                skills,
                connections: Mutex::new(connections::ConnectionsState::default()),
                permissions: Mutex::new(permissions::PermissionsState::default()),
                connection_changes: broadcast::channel(64).0,
                files: Mutex::new(files::FilesState::default()),
                file_changes: broadcast::channel(256).0,
                streams: Mutex::new(Vec::new()),
                ended_all: Mutex::new((0, None)),
                settings: Mutex::default(),
                account: Mutex::default(),
                account_changes: broadcast::channel(64).0,
                remote_changes: broadcast::channel(64).0,
                presence: Mutex::new(presence::Presence::default()),
                next_token: AtomicU64::new(1),
            }),
        }
    }

    /// How the window reaches this engine, as through the window endpoint
    /// (`locate::window_socket`): the one way in whose calls without a token
    /// are the shell's. Refused while it is offline.
    pub fn connector(&self) -> Connector {
        self.open(conn::Opened::Window)
    }

    /// How an app that opens a connection of its own reaches this engine,
    /// as through the engine endpoint (`locate::engine_socket`). Every call
    /// on it must carry the app's token: one without is refused with
    /// `capability_denied`, as the engine refuses it there. Refused while
    /// the engine is offline.
    pub fn app_connector(&self) -> Connector {
        self.open(conn::Opened::App)
    }

    fn open(&self, opened: conn::Opened) -> Connector {
        let state = Arc::clone(&self.state);
        Arc::new(move || {
            let state = Arc::clone(&state);
            Box::pin(async move {
                if !*state.online.borrow() {
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionRefused,
                        "engine offline",
                    ));
                }
                let (client_side, engine_side) = tokio::io::duplex(256 * 1024);
                tokio::spawn(conn::serve(engine_side, state, opened));
                Ok(Box::new(client_side) as BoxedStream)
            })
        })
    }

    /// A shell client connected to this engine, with fast reconnects. Must
    /// be called inside a Tokio runtime.
    pub fn client(&self) -> Client {
        self.client_on(&tokio::runtime::Handle::current())
    }

    /// The same, with the background task on a given runtime. Use this from
    /// a UI test, whose own executor is not Tokio.
    pub fn client_on(&self, runtime: &tokio::runtime::Handle) -> Client {
        Client::start(runtime, self.connector(), fast_reconnects())
    }

    /// Approve a manifest and issue its token, as the shell would through
    /// `apps.grant`. Panics on an invalid manifest; use the wire call to
    /// test refusals.
    pub fn grant(&self, manifest: &Manifest) -> Token {
        match self.state.grant(manifest.clone()) {
            Ok((_, token)) => token,
            Err(error) => panic!("invalid manifest: {}", error.message),
        }
    }

    /// A client scoped to a freshly granted token for `manifest`, on a
    /// connection of its own opened through [`app_connector`]: nothing on
    /// it speaks for the shell, and it sends no call without the token,
    /// not even the shell's status subscription ([`Options::for_app`]).
    /// Must be called inside a Tokio runtime, as [`client`] must; from a UI
    /// test, use [`app_client_on`].
    ///
    /// [`app_connector`]: TestEngine::app_connector
    /// [`client`]: TestEngine::client
    /// [`app_client_on`]: TestEngine::app_client_on
    pub fn app_client(&self, manifest: &Manifest) -> AppClient {
        self.app_client_on(&tokio::runtime::Handle::current(), manifest)
    }

    /// The same, with the background task on a given runtime. Use this from
    /// a UI test, whose own executor is not Tokio.
    pub fn app_client_on(
        &self,
        runtime: &tokio::runtime::Handle,
        manifest: &Manifest,
    ) -> AppClient {
        let options = fast_reconnects().with_shell_status(false);
        let client = Client::start(runtime, self.app_connector(), options);
        client.scoped(self.grant(manifest))
    }

    /// The fake models: add, script, refuse, fail.
    pub fn models(&self) -> FakeModels {
        FakeModels {
            state: Arc::clone(&self.state),
        }
    }

    /// The fake blob store: its limit and what apps stored.
    pub fn blobs(&self) -> FakeBlobs {
        FakeBlobs {
            state: Arc::clone(&self.state),
        }
    }

    /// The agent host (harness-host's `MemoryHost`): script the model, move
    /// the clock, mint the person's user-action tokens.
    pub fn agents(&self) -> FakeAgents {
        FakeAgents {
            state: Arc::clone(&self.state),
        }
    }

    /// The fake database: scripted results and the statements apps ran.
    pub fn sql(&self) -> FakeSql {
        FakeSql {
            state: Arc::clone(&self.state),
        }
    }

    /// The person's Isonomic ID: set it, refuse it, start again as on a
    /// first run.
    pub fn identity(&self) -> FakeIdentity {
        FakeIdentity {
            state: Arc::clone(&self.state),
        }
    }

    /// The tool servers the shell connected: their states, tools and
    /// secrets, and how sign-ins end.
    pub fn connections(&self) -> FakeConnections {
        FakeConnections {
            state: Arc::clone(&self.state),
        }
    }

    /// Linked folders, kit switches and the grants behind them: the scratch
    /// root, the person's user-action tokens, and what the window was asked
    /// to show.
    pub fn permissions(&self) -> FakePermissions {
        FakePermissions {
            state: Arc::clone(&self.state),
        }
    }

    /// The skills the engine keeps: add bundled, app and personal skills,
    /// and mint the person's user-action tokens.
    pub fn skills(&self) -> FakeSkills {
        FakeSkills {
            state: Arc::clone(&self.state),
        }
    }

    /// The folders the files kit works on: put a file there, read one
    /// back, or have a folder keep nothing for undo.
    pub fn files(&self) -> FakeFiles {
        FakeFiles {
            state: Arc::clone(&self.state),
        }
    }

    /// The machine `system.profile` describes and `models.recommended`
    /// chooses for. `standard` at the 16 GiB floor by default.
    pub fn set_profile(&self, profile: HardwareProfile) {
        self.state.downloads.lock().unwrap().profile = profile;
    }

    /// Make every call on `interface` wait `delay` before it is answered.
    pub fn slow(&self, interface: Interface, delay: Duration) {
        let mut faults = self.state.faults.lock().unwrap();
        faults.entry(interface).or_default().delay = Some(delay);
    }

    /// Answer every call on `interface` with `error`, after any delay.
    pub fn fail(&self, interface: Interface, error: WireError) {
        let mut faults = self.state.faults.lock().unwrap();
        faults.entry(interface).or_default().error = Some(error);
    }

    /// Clear `slow` and `fail` for `interface`.
    pub fn recover(&self, interface: Interface) {
        self.state.faults.lock().unwrap().remove(&interface);
    }

    /// Every call received so far, oldest first.
    pub fn calls(&self) -> Vec<CallRecord> {
        self.state.calls.lock().unwrap().clone()
    }

    /// Wait until at least `count` calls of `method` have been received.
    pub async fn wait_for_calls(&self, method: &str, count: usize) {
        let mut received = self.state.call_count.subscribe();
        loop {
            let seen = (self.state.calls.lock().unwrap().iter())
                .filter(|c| c.method == method)
                .count();
            if seen >= count {
                return;
            }
            if received.changed().await.is_err() {
                return;
            }
        }
    }

    /// Every message that would have been over the frame limit, oldest
    /// first: what was answered or left out in its place.
    pub fn unsent(&self) -> Vec<Unsent> {
        self.state.unsent.lock().unwrap().clone()
    }

    /// Replace (or add) one service and tell every subscriber.
    pub fn set_service(&self, status: ServiceStatus) {
        self.state.set_service(status);
    }

    /// Change one existing service's state, counting a restart when it comes
    /// back to healthy from anything else.
    pub fn set_state(&self, name: &str, state: ServiceState) {
        self.state.set_state(name, state);
    }

    /// The services `system.retry` restarted, oldest first.
    pub fn retries(&self) -> Vec<String> {
        self.state.retries.lock().unwrap().clone()
    }

    /// What a retry of `service` leads to after `starting`: `Healthy`, or
    /// `Degraded` again. Unscripted, the service stays `starting` until the
    /// test calls `set_state`.
    pub fn on_retry(&self, service: &str, outcome: ServiceState) {
        let mut outcomes = self.state.retry_outcomes.lock().unwrap();
        outcomes.insert(service.to_string(), outcome);
    }

    pub fn set_logs(&self, service: &str, lines: &[&str]) {
        let lines = lines.iter().map(|l| l.to_string()).collect();
        self.state
            .logs
            .lock()
            .unwrap()
            .insert(service.to_string(), lines);
    }

    pub fn system(&self) -> SystemStatus {
        self.state.system.lock().unwrap().clone()
    }

    /// Drop every connection and refuse new ones, like a crashed engine.
    /// The agent host hears that each app that had called on a dropped
    /// connection went (as with [`FakeAgents::disconnect`]) before the
    /// client sees the connection end, and that it is back when it calls
    /// again on a new connection.
    pub fn go_offline(&self) {
        self.state.online.send_replace(false);
    }

    pub fn go_online(&self) {
        self.state.online.send_replace(true);
    }

    pub fn shutdown_requested(&self) -> bool {
        self.state.shutdown_requested.load(Ordering::SeqCst)
    }
}
