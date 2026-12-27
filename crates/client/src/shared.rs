// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `shared` interface: a view's `shared` scope, one store per
//! artifact, kept live between every viewer. Open the artifact's state to
//! get a copy: its replica number, every write that still counts, and the
//! other copies' writes as they are made. The merge rules are the view
//! runtime's; this side only carries the writes (`proto::shared_state`).

use isonomic_proto::agents::{AppId, ArtifactId};
use isonomic_proto::shared_state::{CloseState, OpenState, StateWrite, WriteState};
use isonomic_proto::{Call, Event, Reply, SubscriptionEndReason, Token};

use crate::{Client, ClientError, Subscription};

/// The `shared` interface on one scope: the caller's own artifacts, or
/// (the shell's alone) an app's.
#[derive(Clone)]
pub struct Shared {
    client: Client,
    token: Option<Token>,
    app: Option<AppId>,
}

impl Client {
    /// The `shared` interface, as the shell: the window's own artifacts,
    /// and an app's with [`Shared::of`].
    pub fn shared(&self) -> Shared {
        Shared::new(self.clone(), None)
    }
}

impl Shared {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self {
            client,
            token,
            app: None,
        }
    }

    /// The same calls on `app`'s artifacts. Only the shell may name
    /// another app; an app naming one is refused with `capability_denied`.
    pub fn of(&self, app: &str) -> Self {
        Self {
            app: Some(AppId::from(app)),
            ..self.clone()
        }
    }

    /// Open `artifact`'s shared state: a copy with a replica number never
    /// given out before, the writes that still count, and the stream of
    /// the others' writes. An artifact no copy has opened yet starts
    /// empty.
    pub async fn open(&self, artifact: &ArtifactId) -> Result<SharedCopy, ClientError> {
        let artifact = artifact.clone();
        let app = self.app.clone();
        let call = Call::SharedOpen(OpenState { app, artifact });
        let (reply, events) = self.client.open(self.token.clone(), call).await?;
        let Reply::Shared(opened) = reply else {
            return Err(ClientError::UnexpectedReply);
        };
        Ok(SharedCopy {
            replica: opened.replica,
            writes: opened.writes,
            events,
            client: self.client.clone(),
            token: self.token.clone(),
            closed: false,
        })
    }
}

/// One open copy of an artifact's shared state. Dropping it closes it.
pub struct SharedCopy {
    replica: u64,
    writes: Vec<StateWrite>,
    events: Subscription,
    client: Client,
    token: Option<Token>,
    closed: bool,
}

impl SharedCopy {
    pub fn subscription(&self) -> u64 {
        self.events.id()
    }

    /// This copy's number: every write it makes carries it.
    pub fn replica(&self) -> u64 {
        self.replica
    }

    /// The writes that still counted when it opened, oldest first. Take
    /// them in before the first [`SharedCopy::next`].
    pub fn writes(&self) -> &[StateWrite] {
        &self.writes
    }

    /// Send writes made on this copy, oldest first, each stamped with
    /// [`SharedCopy::replica`]. Nothing is kept if the engine refuses
    /// them: `bad_request` for a write the rules forbid, `too_large` past
    /// a limit. The local store has taken them in already, so after a
    /// refusal it holds what no other copy does: drop it, open again and
    /// rebuild it from [`SharedCopy::writes`].
    pub async fn write(&self, writes: Vec<StateWrite>) -> Result<(), ClientError> {
        let subscription = self.events.id();
        let call = Call::SharedWrite(WriteState {
            subscription,
            writes,
        });
        let connection = self.events.connection();
        match self
            .client
            .send_on(connection, self.token.clone(), call)
            .await?
        {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The next writes another copy made. `None` once the stream ended:
    /// see [`SharedCopy::ended`] and [`SharedCopy::overflowed`], then open
    /// again and rebuild the local store under the new copy's replica
    /// number from its writes.
    pub async fn next(&mut self) -> Option<Vec<StateWrite>> {
        loop {
            match self.events.next().await? {
                Event::SharedWrites(writes) => return Some(writes.writes),
                _ => continue,
            }
        }
    }

    /// Why the engine ended the stream: `behind` when it dropped writes
    /// this copy had not taken.
    pub fn ended(&self) -> Option<SubscriptionEndReason> {
        self.events.ended()
    }

    /// The client's own queue overflowed: writes were lost here.
    pub fn overflowed(&self) -> bool {
        self.events.overflowed()
    }

    /// Close the copy and wait for the engine's answer.
    pub async fn close(mut self) -> Result<(), ClientError> {
        let call = Call::SharedClose(CloseState {
            subscription: self.events.id(),
        });
        let connection = self.events.connection();
        // Released first, so an overflow meanwhile sends no second close;
        // one the client already closed on overflow needs none.
        if !self.events.release() {
            self.closed = true;
            return Ok(());
        }
        let token = self.token.clone();
        let answer = self.client.send_on(connection, token, call).await;
        // Only now: dropped before the answer, the copy still closes.
        self.closed = true;
        match answer? {
            Reply::Unsubscribed {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}

impl Drop for SharedCopy {
    fn drop(&mut self) {
        // Nothing to close once it was closed, overflowed or ended.
        if self.closed || !self.events.release() || self.events.ended().is_some() {
            return;
        }
        let call = Call::SharedClose(CloseState {
            subscription: self.events.id(),
        });
        self.client
            .send_now(self.events.connection(), self.token.clone(), call);
    }
}

impl std::fmt::Debug for SharedCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SharedCopy({}, replica {})",
            self.events.id(),
            self.replica
        )
    }
}
