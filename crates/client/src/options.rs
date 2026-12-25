// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! How a client connects and how long its calls wait for a reply.

use std::time::Duration;

use isonomic_proto::Call;

/// How the client connects and times its calls. Start from
/// [`Options::new`] and change what you need with the `with_` setters.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Options {
    /// Sent in `hello`, for the engine's logs.
    pub name: String,
    /// First wait before reconnecting; doubles up to `reconnect_max`.
    pub reconnect_min: Duration,
    pub reconnect_max: Duration,
    /// How long a call waits for its reply once sent, before it fails with
    /// `ClientError::TimedOut`. `None` waits for as long as the connection
    /// lasts. Only the reply is timed: a subscription the reply opens stays
    /// open however long it runs. Calls that may rightly take longer (see
    /// [`waits_long`]) are not timed by it. `Client::with_call_timeout`
    /// sets a timeout for every call through one handle.
    /// [`DEFAULT_CALL_TIMEOUT`] unless set.
    pub call_timeout: Option<Duration>,
    /// Whether the client subscribes to the shell's system status on each
    /// connection, which fills `live().system` and `connections().changes()`.
    /// That call carries no token, so only the window's own connection
    /// may make it: a client on the engine endpoint, an app's own
    /// connection, sets this to `false` (see [`Options::for_app`]), and
    /// sends nothing on connecting but `hello`. `true` unless set.
    pub shell_status: bool,
}

/// The call timeout `Options::new` sets.
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(30);

impl Options {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            reconnect_min: Duration::from_millis(100),
            reconnect_max: Duration::from_secs(2),
            call_timeout: Some(DEFAULT_CALL_TIMEOUT),
            shell_status: true,
        }
    }

    /// Options for an app's own connection, on the engine endpoint: as
    /// [`Options::new`], without the shell's status subscription, which the
    /// engine refuses there.
    pub fn for_app(name: impl Into<String>) -> Self {
        Self::new(name).with_shell_status(false)
    }

    pub fn with_shell_status(mut self, subscribe: bool) -> Self {
        self.shell_status = subscribe;
        self
    }

    pub fn with_reconnect_min(mut self, wait: Duration) -> Self {
        self.reconnect_min = wait;
        self
    }

    pub fn with_reconnect_max(mut self, wait: Duration) -> Self {
        self.reconnect_max = wait;
        self
    }

    pub fn with_call_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.call_timeout = timeout;
        self
    }
}

/// Whether a call may rightly take longer than a default timeout, and so
/// waits for its reply with no limit unless a handle sets one: a model's
/// first stream or embedding (it may have to load), adding a model
/// provider or a tool server (each reaches out and checks), exporting or
/// restoring the recovery kit, starting a download, waiting for the
/// person on the sign-in page or a paired phone wallet, a backup's save
/// or fetch, and the person's decision on a wallet request.
pub fn waits_long(call: &Call) -> bool {
    matches!(
        call,
        Call::ModelsStream(_)
            | Call::ModelsEmbed { .. }
            | Call::ModelsDownload(_)
            | Call::ModelsProviderAdd(_)
            | Call::ConnectionsAdd(_)
            | Call::IdentityKitExport(_)
            | Call::IdentityKitRestore(_)
            | Call::AccountSignInFinish(_)
            | Call::AccountWalletPairStatus(_)
            | Call::BackupNow(_)
            | Call::WalletResult(_)
            | Call::WalletApprove(_)
            | Call::BackupRestore(_)
    )
}

/// How long one handle's calls wait for a reply.
#[derive(Debug, Clone, Copy)]
pub(crate) enum CallTimeout {
    /// From `Options`: every call but the long ones.
    Default(Option<Duration>),
    /// From `with_call_timeout`: every call.
    Every(Option<Duration>),
}

impl CallTimeout {
    pub(crate) fn of(self, call: &Call) -> Option<Duration> {
        match self {
            CallTimeout::Default(_) if waits_long(call) => None,
            CallTimeout::Default(timeout) | CallTimeout::Every(timeout) => timeout,
        }
    }
}
