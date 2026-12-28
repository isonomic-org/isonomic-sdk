// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `documents` interface of the in-memory engine. Each document keeps
//! its snapshot, its update log and its checkpoints as opaque bytes, owned
//! by the app that created it; the shell reaches them all. Every open
//! replica is a member: what one logs or sends goes to every other member
//! of the document, on any connection, and never back to itself.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::{Arc, Mutex};

use isonomic_proto::documents::{
    self as proto, check, unknown, Appended, Checkpoints, DocumentFrame, DocumentInfo,
    DocumentList, DocumentUpdate, Opened, Part, UpdatePage,
};
use isonomic_proto::{
    Call, ErrorCode, Event, Reply, ServerMessage, SubscriptionEndReason, SubscriptionEnded, Token,
    WireError,
};
use tokio::sync::{mpsc, watch};

use crate::conn::{failure, respond, result, Conn};
use crate::State;

/// How many events a member may have waiting before it is behind, until a
/// test changes it.
pub const DEFAULT_FEED: usize = 256;
/// The clock checkpoints are stamped with, in Unix seconds, until a test
/// changes it.
pub const DEFAULT_NOW: u64 = 1_798_675_200;

/// One open replica: where its events go, and the end it gets once the
/// document lets it go.
struct Member {
    subscription: u64,
    /// The connection's outbox, which tells its subscriptions apart from
    /// another connection's with the same number.
    conn: mpsc::Sender<ServerMessage>,
    owner: Option<Token>,
    feed: mpsc::Sender<Event>,
    end: Arc<Mutex<Option<SubscriptionEndReason>>>,
}

impl Member {
    fn is(&self, subscription: u64, conn: &mpsc::Sender<ServerMessage>) -> bool {
        self.subscription == subscription && self.conn.same_channel(conn)
    }

    /// Let it go: its events still queued go out, then `reason`.
    fn release(self, reason: SubscriptionEndReason) {
        *self.end.lock().unwrap() = Some(reason);
    }
}

struct Doc {
    owner: Option<String>,
    info: DocumentInfo,
    /// `None` before the first save; a save may hold no bytes.
    snapshot: Option<Vec<u8>>,
    log: Vec<proto::Update>,
    checkpoints: Vec<proto::Checkpoint>,
    members: Vec<Member>,
}

impl Doc {
    /// Give `event` to every member but `from`. One whose feed is full is
    /// behind and let go; one whose subscription is gone is dropped.
    fn relay(&mut self, from: (u64, &mpsc::Sender<ServerMessage>), event: Event) {
        let members = std::mem::take(&mut self.members);
        for member in members {
            if member.is(from.0, from.1) {
                self.members.push(member);
                continue;
            }
            match member.feed.try_send(event.clone()) {
                Ok(()) => self.members.push(member),
                Err(mpsc::error::TrySendError::Full(_)) => {
                    member.release(SubscriptionEndReason::Behind)
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {}
            }
        }
    }
}

pub(crate) struct DocumentsState {
    /// By the number in the id, so lists come oldest first.
    docs: BTreeMap<u64, Doc>,
    next: u64,
    feed: usize,
    now: u64,
    /// While `true`, no member's events go out, so feeds fill.
    held: watch::Sender<bool>,
}

impl Default for DocumentsState {
    fn default() -> Self {
        Self {
            docs: BTreeMap::new(),
            next: 1,
            feed: DEFAULT_FEED,
            now: DEFAULT_NOW,
            held: watch::channel(false).0,
        }
    }
}

/// A document's id, from its number in the engine.
fn id_of(number: u64) -> String {
    format!("doc-{number}")
}

/// The number an id names, if it names one.
fn number_of(id: &str) -> Option<u64> {
    let number = id.strip_prefix("doc-")?.parse().ok()?;
    // One spelling per document: no `doc-01` or `doc-+1`.
    (id_of(number) == id).then_some(number)
}

impl DocumentsState {
    /// The caller's document. Another app's is as good as unknown.
    fn mine(&mut self, app: Option<&str>, id: &str) -> Result<&mut Doc, WireError> {
        match number_of(id).and_then(|n| self.docs.get_mut(&n)) {
            Some(doc) if app.is_none() || doc.owner.as_deref() == app => Ok(doc),
            _ => Err(unknown(id)),
        }
    }

    /// The document `subscription` opened on this connection, under `token`.
    fn opened(
        &mut self,
        subscription: u64,
        conn: &mpsc::Sender<ServerMessage>,
        token: Option<&Token>,
    ) -> Result<&mut Doc, WireError> {
        self.docs
            .values_mut()
            .find(|doc| {
                doc.members
                    .iter()
                    .any(|m| m.is(subscription, conn) && m.owner.as_ref() == token)
            })
            .ok_or_else(|| {
                let message = format!("no open document on subscription {subscription}");
                WireError::new(ErrorCode::UnknownSubscription, message)
            })
    }
}

/// Script and inspect the fake document store.
#[derive(Clone)]
pub struct FakeDocuments {
    pub(crate) state: Arc<State>,
}

impl FakeDocuments {
    /// How many events an open replica may have waiting before it is
    /// behind and its subscription ends `behind`.
    pub fn set_feed(&self, events: usize) {
        self.state.documents.lock().unwrap().feed = events.max(1);
    }

    /// Hold every open replica's events in the engine (`true`), as a
    /// reader too slow to take them would, or let them go again.
    pub fn hold(&self, held: bool) {
        self.state.documents.lock().unwrap().held.send_replace(held);
    }

    /// The clock new checkpoints are stamped with, in Unix seconds.
    pub fn set_now(&self, seconds: u64) {
        self.state.documents.lock().unwrap().now = seconds;
    }

    /// The saved snapshot of `id`, whoever owns it.
    pub fn snapshot(&self, id: &str) -> Option<Vec<u8>> {
        let mut documents = self.state.documents.lock().unwrap();
        documents
            .mine(None, id)
            .ok()
            .and_then(|doc| doc.snapshot.clone())
    }

    /// The sequence numbers still in the log of `id`.
    pub fn logged(&self, id: &str) -> Vec<u64> {
        let mut documents = self.state.documents.lock().unwrap();
        let doc = documents.mine(None, id);
        doc.map(|doc| doc.log.iter().map(|u| u.seq).collect())
            .unwrap_or_default()
    }

    /// How many replicas of `id` are open.
    pub fn replicas(&self, id: &str) -> usize {
        let mut documents = self.state.documents.lock().unwrap();
        let doc = documents.mine(None, id);
        doc.map(|doc| doc.members.iter().filter(|m| !m.feed.is_closed()).count())
            .unwrap_or_default()
    }
}

pub(crate) async fn dispatch(
    state: &Arc<State>,
    conn: &mut Conn,
    id: u64,
    app: Option<&str>,
    token: Option<Token>,
    call: Call,
) -> Option<ServerMessage> {
    if let Err(error) = check(&call) {
        return Some(failure(id, error));
    }
    match call {
        Call::DocumentsOpen(open) => {
            let (opened, feed) = match self::open(state, conn, app, token.clone(), &open.id) {
                Ok(opened) => opened,
                Err(error) => return Some(failure(id, error)),
            };
            let subscription = opened.subscription;
            let _ = conn
                .out
                .send(result(id, Reply::DocumentOpened(opened)))
                .await;
            let task = tokio::spawn(forward(conn.out.clone(), subscription, feed));
            conn.track(subscription, task, None, token);
            None
        }
        Call::DocumentsClose(close) => {
            let mut documents = state.documents.lock().unwrap();
            let closed = documents.opened(close.subscription, &conn.out, token.as_ref());
            Some(respond(
                id,
                closed.map(|doc| {
                    let at = doc
                        .members
                        .iter()
                        .position(|m| m.is(close.subscription, &conn.out));
                    doc.members.remove(at.expect("found by opened"));
                    conn.close(close.subscription);
                    Reply::Unsubscribed {}
                }),
            ))
        }
        call => Some(respond(id, answer(state, &conn.out, app, token, call))),
    }
}

/// Register a new member of `id`: what it starts from, and what feeds it.
fn open(
    state: &State,
    conn: &mut Conn,
    app: Option<&str>,
    owner: Option<Token>,
    id: &str,
) -> Result<(Opened, Feed), WireError> {
    let mut documents = state.documents.lock().unwrap();
    let feed_size = documents.feed;
    let held = documents.held.subscribe();
    let doc = documents.mine(app, id)?;
    let subscription = conn.open_subscription();
    let (feed, events) = mpsc::channel(feed_size);
    let end = Arc::new(Mutex::new(None));
    doc.members.push(Member {
        subscription,
        conn: conn.out.clone(),
        owner,
        feed,
        end: Arc::clone(&end),
    });
    let snapshot = doc.snapshot.clone().map(|bytes| {
        let mut blobs = state.blobs.lock().unwrap();
        blobs.hand_over(app.map(str::to_string), bytes)
    });
    let opened = Opened {
        subscription,
        document: doc.info.clone(),
        snapshot,
    };
    Ok((opened, Feed { events, end, held }))
}

/// What one member's subscription is fed from.
struct Feed {
    events: mpsc::Receiver<Event>,
    end: Arc<Mutex<Option<SubscriptionEndReason>>>,
    held: watch::Receiver<bool>,
}

/// Feed one member's subscription until the document lets it go.
async fn forward(out: mpsc::Sender<ServerMessage>, subscription: u64, mut feed: Feed) {
    loop {
        if feed.held.wait_for(|held| !held).await.is_err() {
            return;
        }
        let Some(event) = feed.events.recv().await else {
            break;
        };
        if out
            .send(ServerMessage::Event {
                subscription,
                event,
            })
            .await
            .is_err()
        {
            return;
        }
    }
    let Some(reason) = feed.end.lock().unwrap().take() else {
        return;
    };
    let event = Event::SubscriptionEnded(SubscriptionEnded::new(reason));
    let _ = out
        .send(ServerMessage::Event {
            subscription,
            event,
        })
        .await;
}

fn answer(
    state: &State,
    conn: &mpsc::Sender<ServerMessage>,
    app: Option<&str>,
    token: Option<Token>,
    call: Call,
) -> Result<Reply, WireError> {
    let mut documents = state.documents.lock().unwrap();
    match call {
        Call::DocumentsCreate(create) => {
            let number = documents.next;
            documents.next += 1;
            let info = DocumentInfo {
                id: id_of(number),
                kind: create.kind,
                size: 0,
                through: 0,
                seq: 0,
            };
            let doc = Doc {
                owner: app.map(str::to_string),
                info: info.clone(),
                snapshot: None,
                log: Vec::new(),
                checkpoints: Vec::new(),
                members: Vec::new(),
            };
            documents.docs.insert(number, doc);
            Ok(Reply::DocumentInfo(info))
        }
        Call::DocumentsList(list) => {
            let after = list.after.as_deref().map_or(Some(0), number_of);
            let after = after.ok_or_else(|| unknown(list.after.as_deref().unwrap_or_default()))?;
            let listed = documents
                .docs
                .range((Bound::Excluded(after), Bound::Unbounded))
                .map(|(_, doc)| doc)
                .filter(|doc| app.is_none() || doc.owner.as_deref() == app)
                .filter(|doc| list.kind.as_ref().is_none_or(|kind| &doc.info.kind == kind))
                .map(|doc| doc.info.clone());
            let (documents, more) = proto::page(listed);
            Ok(Reply::DocumentList(DocumentList { documents, more }))
        }
        Call::DocumentsUpdates(read) => {
            let doc = documents.mine(app, &read.id)?;
            if read.after < doc.info.through {
                let message = format!(
                    "{} keeps updates after {}; open it again",
                    read.id, doc.info.through
                );
                return Err(WireError::new(ErrorCode::DocumentCompacted, message));
            }
            let after = doc.log.iter().filter(|update| update.seq > read.after);
            let (updates, more) = proto::page(after.cloned());
            Ok(Reply::DocumentUpdates(UpdatePage { updates, more }))
        }
        Call::DocumentsAppend(Part { subscription, data }) => {
            let doc = documents.opened(subscription, conn, token.as_ref())?;
            doc.info.seq += 1;
            let seq = doc.info.seq;
            let document = doc.info.id.clone();
            doc.log.push(proto::Update {
                seq,
                data: data.clone(),
            });
            let update = DocumentUpdate {
                document,
                seq,
                data,
            };
            doc.relay((subscription, conn), Event::DocumentUpdate(update));
            Ok(Reply::DocumentAppended(Appended { seq }))
        }
        Call::DocumentsSend(Part { subscription, data }) => {
            let doc = documents.opened(subscription, conn, token.as_ref())?;
            let document = doc.info.id.clone();
            let frame = DocumentFrame { document, data };
            doc.relay((subscription, conn), Event::DocumentFrame(frame));
            Ok(Reply::Published {})
        }
        Call::DocumentsSave(save) => {
            let doc = documents.mine(app, &save.id)?;
            if save.through < doc.info.through {
                let message = format!(
                    "{} has a snapshot through {}; open it again and save after that",
                    save.id, doc.info.through
                );
                return Err(WireError::new(ErrorCode::DocumentStale, message));
            }
            if save.through > doc.info.seq {
                let message = format!(
                    "through {} is past the last update of {}, {}",
                    save.through, save.id, doc.info.seq
                );
                return Err(WireError::new(ErrorCode::BadRequest, message));
            }
            let snapshot = state.blobs.lock().unwrap().take(app, &save.blob)?;
            doc.info.size = snapshot.len() as u64;
            doc.info.through = save.through;
            doc.snapshot = Some(snapshot);
            doc.log.retain(|update| update.seq > save.through);
            Ok(Reply::DocumentInfo(doc.info.clone()))
        }
        Call::DocumentsCheckpoint(write) => {
            let at = documents.now;
            let doc = documents.mine(app, &write.id)?;
            let checkpoint = proto::Checkpoint {
                number: doc.checkpoints.len() as u64 + 1,
                name: write.name,
                version: write.version,
                seq: doc.info.seq,
                at,
            };
            doc.checkpoints.push(checkpoint.clone());
            Ok(Reply::DocumentCheckpoint(checkpoint))
        }
        Call::DocumentsCheckpoints(read) => {
            let doc = documents.mine(app, &read.id)?;
            let after = doc.checkpoints.iter().filter(|c| c.number > read.after);
            let (checkpoints, more) = proto::page(after.cloned());
            Ok(Reply::DocumentCheckpoints(Checkpoints {
                checkpoints,
                more,
            }))
        }
        Call::DocumentsDelete(named) => {
            documents.mine(app, &named.id)?;
            let number = number_of(&named.id).expect("named by mine");
            let doc = documents.docs.remove(&number).expect("found by mine");
            for member in doc.members {
                member.release(SubscriptionEndReason::AccessLost);
            }
            Ok(Reply::Deleted {})
        }
        other => Err(WireError::new(
            ErrorCode::UnknownMethod,
            format!("{} is not a documents method", other.method()),
        )),
    }
}
