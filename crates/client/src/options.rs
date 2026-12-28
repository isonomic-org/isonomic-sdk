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
    /// [`waits_long`]) are not timed by it, and those that reach a service
    /// (see [`reaches_service`]) wait `service_call_timeout` instead. `Client::with_call_timeout`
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
    /// How long a call that reaches a service over the network (see
    /// [`reaches_service`]) waits for its reply, in place of
    /// `call_timeout`: the engine itself waits on the service, which may
    /// be slow. `None` waits for as long as the connection lasts.
    /// [`SERVICE_CALL_TIMEOUT`] unless set.
    pub service_call_timeout: Option<Duration>,
}

/// The call timeout `Options::new` sets.
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// The timeout `Options::new` sets for a call that reaches a service.
pub const SERVICE_CALL_TIMEOUT: Duration = Duration::from_secs(90);

impl Options {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            reconnect_min: Duration::from_millis(100),
            reconnect_max: Duration::from_secs(2),
            call_timeout: Some(DEFAULT_CALL_TIMEOUT),
            shell_status: true,
            service_call_timeout: Some(SERVICE_CALL_TIMEOUT),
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

    pub fn with_service_call_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.service_call_timeout = timeout;
        self
    }

    /// The timeouts a handle made from these options uses.
    pub(crate) fn timeouts(&self) -> CallTimeout {
        CallTimeout::Default {
            call: self.call_timeout,
            service: self.service_call_timeout,
        }
    }
}

/// Whether a call may rightly take longer than a default timeout, and so
/// waits for its reply with no limit unless a handle sets one: a model's
/// first stream or embedding (it may have to load), adding a model
/// provider or a tool server (each reaches out and checks), exporting or
/// restoring the recovery kit, starting a download, waiting for the
/// person on the sign-in page or a paired phone wallet (a backup's
/// wallet link included), a backup's save or fetch, an approval behind
/// the Mac's password or Touch ID, and the person's decision on a wallet
/// request.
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
            | Call::BackupRestore(_)
            | Call::BackupWalletLink(_)
            | Call::BackupApprove(_)
            | Call::WalletResult(_)
            | Call::WalletApprove(_)
    )
}

/// Whether a call reaches a service over the network, so the engine's
/// answer waits on that service: the account calls that reach the sign-in
/// service (`proto::account::needs_network`), testing or editing a model
/// provider (each lists the provider's models again), a connection's
/// sign-in page, and a backup call that names Cloud Vault
/// (`proto::backup::names_vault`). Timed by
/// `Options::service_call_timeout`, unless it is one of [`waits_long`].
pub fn reaches_service(call: &Call) -> bool {
    isonomic_proto::account::needs_network(call)
        || isonomic_proto::backup::names_vault(call)
        || matches!(
            call,
            Call::ModelsProviderTest(_) | Call::ModelsProviderEdit(_) | Call::ConnectionsSignIn(_)
        )
}

/// How long one handle's calls wait for a reply.
#[derive(Debug, Clone, Copy)]
pub(crate) enum CallTimeout {
    /// From `Options`: no limit for the long calls, `service` for those
    /// that reach a service, `call` for every other.
    Default {
        call: Option<Duration>,
        service: Option<Duration>,
    },
    /// From `with_call_timeout`: every call.
    Every(Option<Duration>),
}

impl CallTimeout {
    pub(crate) fn of(self, call: &Call) -> Option<Duration> {
        match self {
            CallTimeout::Default { .. } if waits_long(call) => None,
            CallTimeout::Default { service, .. } if reaches_service(call) => service,
            CallTimeout::Default { call, .. } | CallTimeout::Every(call) => call,
        }
    }
}

#[cfg(test)]
mod tests {
    use isonomic_proto::account::{EmailBegin, SignInSession};
    use isonomic_proto::backup::{Destination, ListSnapshots};
    use isonomic_proto::connections::SignIn;

    use super::*;

    fn email() -> Call {
        Call::AccountEmailBegin(EmailBegin {
            email: "name@example.com".into(),
        })
    }

    #[test]
    fn service_calls_wait_longer_and_long_calls_have_no_limit() {
        let timeouts = Options::new("test").timeouts();
        assert_eq!(timeouts.of(&email()), Some(SERVICE_CALL_TIMEOUT));
        let sign_in = Call::ConnectionsSignIn(SignIn { id: "c".into() });
        assert_eq!(timeouts.of(&sign_in), Some(SERVICE_CALL_TIMEOUT));
        let vault = Call::BackupSnapshots(ListSnapshots::of(Some(&Destination::VAULT)).unwrap());
        assert_eq!(timeouts.of(&vault), Some(SERVICE_CALL_TIMEOUT));
        let page = Call::AccountSignInFinish(SignInSession {
            session: "si-1".into(),
        });
        assert!(reaches_service(&page) && waits_long(&page));
        assert_eq!(timeouts.of(&page), None);
        let local = Call::AccountGet(Default::default());
        assert!(!reaches_service(&local));
        assert_eq!(timeouts.of(&local), Some(DEFAULT_CALL_TIMEOUT));
    }

    #[test]
    fn each_timeout_is_set_on_its_own_and_a_handle_sets_every_one() {
        let options = Options::new("test")
            .with_call_timeout(Some(Duration::from_secs(1)))
            .with_service_call_timeout(None);
        let timeouts = options.timeouts();
        assert_eq!(timeouts.of(&email()), None);
        let local = Call::AccountGet(Default::default());
        assert_eq!(timeouts.of(&local), Some(Duration::from_secs(1)));
        let every = CallTimeout::Every(Some(Duration::from_secs(2)));
        assert_eq!(every.of(&email()), Some(Duration::from_secs(2)));
    }
}
