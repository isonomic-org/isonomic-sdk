// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The agents interface: agent sessions the engine's host runs for the app.
//! One method per host call; the session's events arrive on a
//! [`SessionStream`].

use isonomic_proto::agents::*;
use isonomic_proto::{Call, Event, Reply, Token};

use crate::{Client, ClientError, Subscription};

/// Agent session calls, made as the shell or under an app's token.
#[derive(Clone)]
pub struct Agents {
    client: Client,
    token: Option<Token>,
}

impl Agents {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self { client, token }
    }

    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.send(self.token.clone(), call, None).await
    }

    async fn done(&self, call: Call) -> Result<(), ClientError> {
        match self.call(call).await? {
            Reply::Done {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    async fn created(&self, call: Call) -> Result<SessionId, ClientError> {
        match self.call(call).await? {
            Reply::SessionCreated { session } => Ok(session),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// A new session from a preset; its class comes from the preset.
    pub async fn create(&self, preset: &str) -> Result<SessionId, ClientError> {
        self.create_with(CreateSession {
            preset: PresetId::new(preset),
            title: None,
            location_opt_in: false,
            model: None,
            components: None,
        })
        .await
    }

    pub async fn create_with(&self, request: CreateSession) -> Result<SessionId, ClientError> {
        self.created(Call::SessionsCreate(request)).await
    }

    /// One page of sessions, and the cursor for the next.
    pub async fn list(
        &self,
        filter: ListSessions,
    ) -> Result<(Vec<SessionSummary>, Option<String>), ClientError> {
        match self.call(Call::SessionsList(filter)).await? {
            Reply::Sessions { items, next } => Ok((items, next)),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The session's summary and what is pending in it.
    pub async fn open(&self, session: &SessionId) -> Result<SessionSnapshot, ClientError> {
        let call = Call::SessionsOpen(SessionRef {
            session: session.clone(),
        });
        match self.call(call).await? {
            Reply::SessionSnapshot(snapshot) => Ok(*snapshot),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// A new session sharing this one's history up to a turn boundary.
    pub async fn fork(
        &self,
        session: &SessionId,
        at: ForkPoint,
        reason: Option<ForkReason>,
    ) -> Result<SessionId, ClientError> {
        let call = Call::SessionsFork(ForkSession {
            session: session.clone(),
            at,
            reason,
        });
        self.created(call).await
    }

    pub async fn archive(&self, session: &SessionId, archived: bool) -> Result<(), ClientError> {
        let session = session.clone();
        self.done(Call::SessionsArchive(ArchiveSession { session, archived }))
            .await
    }

    pub async fn rename(&self, session: &SessionId, title: &str) -> Result<(), ClientError> {
        let call = Call::SessionsRename(RenameSession {
            session: session.clone(),
            title: title.to_string(),
        });
        self.done(call).await
    }

    /// Send input. `true` when it waits behind a running turn.
    pub async fn send(
        &self,
        session: &SessionId,
        content: Vec<Block>,
    ) -> Result<bool, ClientError> {
        let call = Call::SessionsSend(SendInput {
            session: session.clone(),
            content,
            client_ref: None,
        });
        match self.call(call).await? {
            Reply::Accepted { queued } => Ok(queued),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub async fn send_text(&self, session: &SessionId, text: &str) -> Result<bool, ClientError> {
        self.send(session, vec![Block::text(text)]).await
    }

    /// Extend the last sealed partial reply.
    pub async fn continue_reply(&self, session: &SessionId) -> Result<(), ClientError> {
        let session = session.clone();
        self.done(Call::SessionsContinue(SessionRef { session }))
            .await
    }

    /// Stop the running turn. Safe to repeat.
    pub async fn cancel(&self, session: &SessionId) -> Result<(), ClientError> {
        let session = session.clone();
        self.done(Call::SessionsCancel(SessionRef { session }))
            .await
    }

    /// Delete every session of an app, and what they own. Restarting the
    /// app's usage meter with it is the engine's to do. Shell only: the
    /// shell names the app, and an app's own call is refused with
    /// `capability_denied`.
    pub async fn purge(&self, app: Option<&str>) -> Result<PurgeReport, ClientError> {
        let call = Call::SessionsPurge(PurgeSessions {
            app: app.map(AppId::from),
        });
        match self.call(call).await? {
            Reply::Purged(report) => {
                // The app's file changes went with its sessions.
                // A purge that named no app: drop them all, to be listed again.
                let gone = |c: &isonomic_proto::files::FileChange| {
                    app.is_none_or(|app| c.app.as_str() == app)
                };
                let files = &self.client.files_tx;
                files.send_if_modified(|states| {
                    let before = states.len();
                    states.retain(|_, change| !gone(change));
                    states.len() != before
                });
                Ok(report)
            }
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The session's durable events after `from_seq` (0 for all), then live
    /// ones, with no gap or duplicate between them.
    pub async fn subscribe(
        &self,
        session: &SessionId,
        from_seq: Seq,
    ) -> Result<SessionStream, ClientError> {
        let call = Call::SessionsSubscribe(SubscribeSession {
            session: session.clone(),
            from_seq,
        });
        let (reply, events) = self.client.open(self.token.clone(), call).await?;
        let Reply::SessionStream { .. } = reply else {
            return Err(ClientError::UnexpectedReply);
        };
        Ok(SessionStream {
            events,
            client: self.client.clone(),
            token: self.token.clone(),
            last_seq: from_seq,
            ended: false,
            held: None,
        })
    }

    /// Approvals waiting for a decision in the caller's sessions, or, for
    /// the shell, in one app's when `app` names it.
    pub async fn approvals(&self, app: Option<&str>) -> Result<Vec<PendingApproval>, ClientError> {
        let call = Call::ApprovalsList(ListApprovals {
            app: app.map(AppId::from),
        });
        match self.call(call).await? {
            Reply::Approvals(pending) => Ok(pending),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Decide an approval in `session` (approval ids are per session).
    /// `user_action` is the token the window minted when
    /// the person acted; without it the engine refuses.
    pub async fn decide(
        &self,
        session: &SessionId,
        approval: &ApprovalId,
        decision: DecisionInput,
        user_action: Option<&UserActionToken>,
    ) -> Result<(), ClientError> {
        let call = Call::ApprovalsDecide(DecideApproval {
            session: session.clone(),
            approval: approval.clone(),
            decision,
            user_action: user_action.cloned(),
            remember: None,
        });
        self.done(call).await
    }

    /// Decide an approval with every field: `remember` keeps an allow for
    /// the session or for good, within what the request's `remember`
    /// offers. A remembered answer needs the user-action token like any
    /// other.
    pub async fn decide_with(&self, decision: DecideApproval) -> Result<(), ClientError> {
        self.done(Call::ApprovalsDecide(decision)).await
    }

    /// Answer an open question. `answer.user_action` is the token the
    /// window minted when the person answered (`question_user_action`);
    /// an engine that checks answers refuses one without it
    /// (`missing_user_action`).
    pub async fn answer(&self, answer: AnswerQuestion) -> Result<(), ClientError> {
        self.done(Call::QuestionsAnswer(answer)).await
    }

    /// This app's client tools for a session, replacing any registered
    /// before. Calls to them arrive as `tool.call` events.
    pub async fn register_client_tools(
        &self,
        session: &SessionId,
        specs: Vec<ToolSpec>,
    ) -> Result<(), ClientError> {
        let session = session.clone();
        self.done(Call::ToolsRegisterClient(RegisterClientTools {
            session,
            specs,
        }))
        .await
    }

    /// What a client tool returned.
    pub async fn tool_result(&self, result: ClientToolResult) -> Result<(), ClientError> {
        self.done(Call::ToolsResult(result)).await
    }

    /// The app's presets and the built-ins.
    pub async fn presets(&self) -> Result<Vec<PresetSummary>, ClientError> {
        match self.call(Call::PresetsList(Default::default())).await? {
            Reply::Presets(presets) => Ok(presets),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub async fn preset(&self, preset: &str) -> Result<PresetDetail, ClientError> {
        let call = Call::PresetsGet(GetPreset {
            preset: PresetId::new(preset),
        });
        match self.call(call).await? {
            Reply::Preset(detail) => Ok(*detail),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Store a preset's TOML text as its next version.
    pub async fn put_preset(&self, text: &str) -> Result<PresetRef, ClientError> {
        let call = Call::PresetsPut(PutPreset {
            text: text.to_string(),
        });
        match self.call(call).await? {
            Reply::PresetSaved { reference } => Ok(reference),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// An artifact version, latest when `version` is `None`, with its whole
    /// body: read in chunks of at most `CHUNK_BYTES`, as blobs are. A chunk
    /// not for the offset asked, from another version, past the end, or a
    /// body that ends short is refused with `UnexpectedReply`.
    pub async fn artifact(
        &self,
        artifact: &ArtifactId,
        version: Option<u32>,
    ) -> Result<ArtifactVersion, ClientError> {
        let mut whole: Option<ArtifactVersion> = None;
        loop {
            let offset = whole.as_ref().map_or(0, |w| w.bytes.0.len() as u64);
            let call = Call::ArtifactsGet(GetArtifact {
                artifact: artifact.clone(),
                // Pin the version the first chunk found, so a new one
                // written meanwhile cannot mix in.
                version: whole.as_ref().map_or(version, |w| Some(w.meta.version)),
                offset,
                length: None,
            });
            let Reply::Artifact(chunk) = self.call(call).await? else {
                return Err(ClientError::UnexpectedReply);
            };
            let chunk = *chunk;
            let total = chunk.meta.bytes;
            let empty = chunk.bytes.0.is_empty();
            // An engine that ignores `offset`, mixes versions or overruns
            // the body would corrupt it: refuse rather than return it.
            let pinned = whole
                .as_ref()
                .is_none_or(|w| w.meta.version == chunk.meta.version);
            let fits = offset + chunk.bytes.0.len() as u64 <= total;
            if chunk.offset != offset || !pinned || !fits {
                return Err(ClientError::UnexpectedReply);
            }
            match &mut whole {
                None => whole = Some(ArtifactVersion { offset: 0, ..chunk }),
                Some(w) => w.bytes.0.extend_from_slice(&chunk.bytes.0),
            }
            let w = whole.as_ref().unwrap_or_else(|| unreachable!());
            if w.bytes.0.len() as u64 == total {
                return whole.ok_or(ClientError::UnexpectedReply);
            }
            // Nothing more before the end: the body is short.
            if empty {
                return Err(ClientError::UnexpectedReply);
            }
        }
    }

    /// Shell only: the user-action token for a person's decision on
    /// `approval` in `session`, for `app` to pass to `decide` (the shell's
    /// own when `None`). The window calls this when the person acts.
    pub async fn user_action(
        &self,
        session: &SessionId,
        approval: &ApprovalId,
        app: Option<&str>,
    ) -> Result<UserActionToken, ClientError> {
        let call = Call::ApprovalsUserAction(MintUserAction {
            session: session.clone(),
            approval: approval.clone(),
            app: app.map(AppId::from),
        });
        match self.call(call).await? {
            Reply::UserAction { token } => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Shell only: the user-action token for a person's answer to the open
    /// `question` of `session`, for `app` to pass to `answer` (the shell's
    /// own when `None`). The window calls this when the person answers.
    pub async fn question_user_action(
        &self,
        session: &SessionId,
        question: &QuestionId,
        app: Option<&str>,
    ) -> Result<UserActionToken, ClientError> {
        let call = Call::QuestionsUserAction(MintAnswerAction {
            session: session.clone(),
            question: question.clone(),
            app: app.map(AppId::from),
        });
        match self.call(call).await? {
            Reply::UserAction { token } => Ok(token),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub async fn artifacts(&self, session: &SessionId) -> Result<Vec<ArtifactEvent>, ClientError> {
        let session = session.clone();
        match self
            .call(Call::ArtifactsList(SessionRef { session }))
            .await?
        {
            Reply::Artifacts(list) => Ok(list),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}

/// One thing a session stream delivers. Later builds may add kinds, so a
/// `match` on it needs a `_` arm.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SessionUpdate {
    /// A durable event, in sequence order. Events this build does not know
    /// arrive as `schema::Event::Unknown`; render them generically.
    Event(Box<SessionEvent>),
    /// Reply text as it streams. Drop deltas once the `assistant` event for
    /// their step arrives.
    Delta(LiveDelta),
    /// The stream is over: nothing more will come, and `next` then
    /// returns `None`. `Purged`: the session is gone; do not subscribe
    /// again. `Revoked`: subscribe again only under a new token.
    /// `AccessLost`: only once the manifest allows it again.
    /// `EngineShutdown`: from `last_seq()` after reconnecting. A `None` with no
    /// `Ended` before it means the connection dropped: subscribe again from
    /// `last_seq()`.
    Ended(EndReason),
    /// Events after `after` and before `next` did not arrive (one was
    /// malformed, or too large for one frame). The stream goes on: the
    /// event at `next` comes as the following update, and `last_seq()`
    /// moves past the gap with it. A gap may be permanent: an event too
    /// large to send never comes. To try the missing events again, open a
    /// second stream from `after`; it re-reads what is still there and
    /// meets the same gap for what is not, then goes on in the same way.
    Gap { after: Seq, next: Seq },
    /// The stream was not read fast enough and has ended: `next` returns
    /// `None` after this. The client holds at most [`crate::MAX_QUEUED`]
    /// unread updates and [`crate::MAX_QUEUED_BYTES`] for one stream,
    /// dropping deltas first; when a durable event still does not fit, it
    /// closes the stream, which delivers what it held, then this. `after`
    /// is `last_seq()`: subscribe again from it to read on, missing nothing.
    Behind { after: Seq },
}

/// A session's events. Dropping it unsubscribes.
pub struct SessionStream {
    events: Subscription,
    client: Client,
    token: Option<Token>,
    last_seq: Seq,
    ended: bool,
    /// The event that showed a gap, delivered next.
    held: Option<Box<SessionEvent>>,
}

impl SessionStream {
    pub fn subscription(&self) -> u64 {
        self.events.id()
    }

    /// Updates received and not yet read: at most [`crate::MAX_QUEUED`],
    /// or one more when the last is the stream's final event, which is
    /// always kept.
    pub fn queued(&self) -> usize {
        self.events.queued()
    }

    /// The bytes of the frames that carried them: at most
    /// [`crate::MAX_QUEUED_BYTES`], unless one event alone is larger or a
    /// kept final event goes over.
    pub fn queued_bytes(&self) -> usize {
        self.events.queued_bytes()
    }

    /// The last durable sequence number delivered: subscribe from it after
    /// reconnecting to miss nothing.
    pub fn last_seq(&self) -> Seq {
        self.last_seq
    }

    /// The next update. When the engine ends the stream, `Ended` with the
    /// reason and then `None`; a `None` without `Ended` means the
    /// connection dropped (or the engine ended it for a reason sessions do
    /// not have): subscribe again from `last_seq()`.
    pub async fn next(&mut self) -> Option<SessionUpdate> {
        if self.ended {
            return None;
        }
        if let Some(event) = self.held.take() {
            self.last_seq = event.seq;
            return Some(SessionUpdate::Event(event));
        }
        loop {
            let Some(event) = self.events.next().await else {
                // Overflowed: say where the stream stopped, once.
                if !self.events.overflowed() {
                    return None;
                }
                self.ended = true;
                let after = self.last_seq;
                return Some(SessionUpdate::Behind { after });
            };
            match event {
                Event::SessionEvent(event) if event.seq <= self.last_seq => continue,
                // Say where the gap is, then go on from the event after it.
                Event::SessionEvent(event) if event.seq != self.last_seq + 1 => {
                    let gap = SessionUpdate::Gap {
                        after: self.last_seq,
                        next: event.seq,
                    };
                    self.held = Some(event);
                    return Some(gap);
                }
                Event::SessionEvent(event) => {
                    self.last_seq = event.seq;
                    return Some(SessionUpdate::Event(event));
                }
                Event::LiveDelta(delta) => return Some(SessionUpdate::Delta(delta)),
                // The session is gone (purged): say so once, then end.
                Event::SessionEnded(end) => {
                    self.ended = true;
                    return Some(SessionUpdate::Ended(end.reason));
                }
                // An engine ends a session stream with `session_ended`; a
                // general end with a reason sessions have reads the same
                // way. Any other ends it as a dropped connection does: no
                // `Ended`, so the caller subscribes again from `last_seq()`.
                Event::SubscriptionEnded(end) => {
                    use isonomic_proto::SubscriptionEndReason as Why;
                    self.ended = true;
                    let reason = match end.reason {
                        Why::Revoked => EndReason::Revoked,
                        Why::AccessLost => EndReason::AccessLost,
                        Why::EngineShutdown => EndReason::EngineShutdown,
                        _ => return None,
                    };
                    return Some(SessionUpdate::Ended(reason));
                }
                _ => continue,
            }
        }
    }
}

impl std::fmt::Debug for SessionStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SessionStream({}, after {})",
            self.events.id(),
            self.last_seq
        )
    }
}

impl Drop for SessionStream {
    fn drop(&mut self) {
        // Closed already if it overflowed, and the engine ended it after
        // a `session_ended` or `subscription_ended`: either way there is
        // nothing to unsubscribe from.
        if !self.events.release() || self.ended {
            return;
        }
        let call = Call::SessionsUnsubscribe {
            subscription: self.events.id(),
        };
        self.client
            .send_now(self.events.connection(), self.token.clone(), call);
    }
}
