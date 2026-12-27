// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `documents` interface: open a shared document as a replica of its
//! own, keep its edits in the engine's log, and hear the other replicas'
//! edits and frames as they arrive. Snapshots travel as blobs; this module
//! moves them, so callers pass and receive whole byte vectors.

use std::collections::BTreeSet;

use isonomic_proto::documents::{
    Checkpoint, Close, Create, DocumentInfo, DocumentRef, List, Part, ReadAfter, Save, Update,
    WriteCheckpoint, MAX_PART,
};
use isonomic_proto::{Bytes, Call, ErrorCode, Event, Reply, SubscriptionEndReason, Token};

use crate::{Blobs, Client, ClientError, Subscription};

/// How many times [`Documents::open`] starts again when a save folds the
/// log into a new snapshot while it reads.
const OPEN_ATTEMPTS: usize = 3;

/// The content type of a snapshot this client saves.
const SNAPSHOT_TYPE: &str = "application/octet-stream";

/// Document calls, made as the shell or under an app's token. Needs the
/// `documents` and `blobs` capabilities.
#[derive(Clone)]
pub struct Documents {
    client: Client,
    token: Option<Token>,
}

impl Documents {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self { client, token }
    }

    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.send(self.token.clone(), call, None).await
    }

    fn blobs(&self) -> Blobs {
        Blobs::new(self.client.clone(), self.token.clone())
    }

    async fn info_of(&self, call: Call) -> Result<DocumentInfo, ClientError> {
        match self.call(call).await? {
            Reply::DocumentInfo(info) => Ok(info),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// A new, empty document of `kind` (`page`, say).
    pub async fn create(&self, kind: &str) -> Result<DocumentInfo, ClientError> {
        let kind = kind.to_string();
        self.info_of(Call::DocumentsCreate(Create { kind })).await
    }

    /// Every entry of a paged answer: `ask` makes the call for the page
    /// after the last entry so far, `page` takes the entries out of the
    /// reply.
    async fn every<T>(
        &self,
        mut ask: impl FnMut(Option<&T>) -> Call,
        page: fn(Reply) -> Option<(Vec<T>, bool)>,
    ) -> Result<Vec<T>, ClientError> {
        let mut all = Vec::new();
        loop {
            let reply = self.call(ask(all.last())).await?;
            let (entries, more) = page(reply).ok_or(ClientError::UnexpectedReply)?;
            let done = !more || entries.is_empty();
            all.extend(entries);
            if done {
                return Ok(all);
            }
        }
    }

    /// The caller's documents, oldest first: of `kind`, or every kind.
    pub async fn list(&self, kind: Option<&str>) -> Result<Vec<DocumentInfo>, ClientError> {
        let ask = |last: Option<&DocumentInfo>| {
            Call::DocumentsList(List {
                kind: kind.map(str::to_string),
                after: last.map(|info| info.id.clone()),
            })
        };
        self.every(ask, |reply| match reply {
            Reply::DocumentList(list) => Some((list.documents, list.more)),
            _ => None,
        })
        .await
    }

    /// Open a replica of `id`: its snapshot and every update logged after
    /// it, then the other replicas' updates and frames as they arrive. A
    /// save that folds the log away while this reads it starts the open
    /// again, a few times at most.
    pub async fn open(&self, id: &str) -> Result<OpenDocument, ClientError> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            match self.open_once(id).await {
                Err(ClientError::Engine(error))
                    if error.code == ErrorCode::DocumentCompacted && attempt < OPEN_ATTEMPTS => {}
                done => return done,
            }
        }
    }

    async fn open_once(&self, id: &str) -> Result<OpenDocument, ClientError> {
        let call = Call::DocumentsOpen(DocumentRef { id: id.to_string() });
        let (reply, events) = self.client.open(self.token.clone(), call).await?;
        let Reply::DocumentOpened(opened) = reply else {
            return Err(ClientError::UnexpectedReply);
        };
        // Closed again on drop if anything below fails.
        let mut document = OpenDocument {
            documents: self.clone(),
            info: opened.document,
            start: Start::default(),
            through: 0,
            ahead: BTreeSet::new(),
            events,
        };
        if let Some(blob) = opened.snapshot {
            document.start.snapshot = self.take_blob(&blob.handle).await?;
        }
        document.through = document.info.through;
        loop {
            let after = document.through;
            let read = ReadAfter {
                id: id.to_string(),
                after,
            };
            let Reply::DocumentUpdates(page) = self.call(Call::DocumentsUpdates(read)).await?
            else {
                return Err(ClientError::UnexpectedReply);
            };
            for update in page.updates {
                if update.seq != document.through + 1 {
                    return Err(ClientError::UnexpectedReply);
                }
                document.through = update.seq;
                document.start.updates.push(update);
            }
            if !page.more || document.through == after {
                return Ok(document);
            }
        }
    }

    /// Read a blob the engine made for this caller, and delete it whether
    /// or not it could be read.
    async fn take_blob(&self, handle: &str) -> Result<Vec<u8>, ClientError> {
        let blobs = self.blobs();
        let read = blobs.get(handle).await;
        let deleted = blobs.delete(handle).await;
        let (_, bytes) = read?;
        deleted?;
        Ok(bytes)
    }

    /// Replace the snapshot of `id` with `snapshot`, a replica's whole
    /// document holding every update up to `through`. Prefer
    /// [`OpenDocument::save`], which knows `through`.
    pub async fn save(
        &self,
        id: &str,
        snapshot: &[u8],
        through: u64,
    ) -> Result<DocumentInfo, ClientError> {
        let blob = self.blobs().put(SNAPSHOT_TYPE, snapshot).await?.handle;
        let save = Save {
            id: id.to_string(),
            blob: blob.clone(),
            through,
        };
        let saved = self.info_of(Call::DocumentsSave(save)).await;
        if saved.is_err() {
            // A refused save leaves the blob with the caller.
            let _ = self.blobs().delete(&blob).await;
        }
        saved
    }

    /// Keep `version`, the app's own bytes for a version of `id`, as a
    /// checkpoint named `name`.
    pub async fn checkpoint(
        &self,
        id: &str,
        name: &str,
        version: &[u8],
    ) -> Result<Checkpoint, ClientError> {
        let write = WriteCheckpoint {
            id: id.to_string(),
            name: name.to_string(),
            version: Bytes(version.to_vec()),
        };
        match self.call(Call::DocumentsCheckpoint(write)).await? {
            Reply::DocumentCheckpoint(checkpoint) => Ok(checkpoint),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The checkpoints of `id`, oldest first.
    pub async fn checkpoints(&self, id: &str) -> Result<Vec<Checkpoint>, ClientError> {
        let ask = |last: Option<&Checkpoint>| {
            Call::DocumentsCheckpoints(ReadAfter {
                id: id.to_string(),
                after: last.map_or(0, |checkpoint| checkpoint.number),
            })
        };
        self.every(ask, |reply| match reply {
            Reply::DocumentCheckpoints(page) => Some((page.checkpoints, page.more)),
            _ => None,
        })
        .await
    }

    /// Delete `id`, its log and its checkpoints. Every open replica's
    /// stream ends `access_lost`.
    pub async fn delete(&self, id: &str) -> Result<(), ClientError> {
        let call = Call::DocumentsDelete(DocumentRef { id: id.to_string() });
        match self.call(call).await? {
            Reply::Deleted {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}

/// What a replica starts from: the snapshot (empty before the first save)
/// and the updates logged after it, oldest first. Import both.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Start {
    pub snapshot: Vec<u8>,
    pub updates: Vec<Update>,
}

/// What arrives from the other replicas of an open document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// An update another replica logged: import it.
    Update(Update),
    /// A frame of the replicas' own sync protocol, for its session.
    Frame(Vec<u8>),
}

/// One open replica of a document. It counts the updates it has handed
/// over, so a snapshot saved through it never claims one the replica has
/// not seen. Dropping it closes the replica.
pub struct OpenDocument {
    documents: Documents,
    info: DocumentInfo,
    start: Start,
    /// Every update up to here was handed over, by the start, by
    /// [`OpenDocument::next`] or as this replica's own.
    through: u64,
    /// Updates handed over past a gap.
    ahead: BTreeSet<u64>,
    events: Subscription,
}

impl OpenDocument {
    /// The largest update or frame one call carries. Split a larger edit
    /// into several updates: a save never reaches the other replicas.
    pub const FRAME_BUDGET: usize = MAX_PART as usize;

    /// The document as it was opened.
    pub fn info(&self) -> &DocumentInfo {
        &self.info
    }

    /// What the replica starts from; empty after the first call.
    pub fn take_start(&mut self) -> Start {
        std::mem::take(&mut self.start)
    }

    /// The last update a snapshot of this replica holds, with every one
    /// before it, once the replica imported all it was given.
    pub fn through(&self) -> u64 {
        self.through
    }

    /// Note that the replica holds update `seq`.
    fn holds(&mut self, seq: u64) {
        if seq <= self.through {
            return;
        }
        self.ahead.insert(seq);
        while self.ahead.remove(&(self.through + 1)) {
            self.through += 1;
        }
    }

    async fn part(&self, call: Call) -> Result<Reply, ClientError> {
        let (connection, token) = (self.events.connection(), self.documents.token.clone());
        self.documents.client.send_on(connection, token, call).await
    }

    fn of(&self, data: &[u8]) -> Part {
        Part {
            subscription: self.events.id(),
            data: Bytes(data.to_vec()),
        }
    }

    /// Log `update`, an edit this replica made, and relay it to the
    /// others. Its sequence number comes back.
    pub async fn append(&mut self, update: &[u8]) -> Result<u64, ClientError> {
        let Reply::DocumentAppended(appended) =
            self.part(Call::DocumentsAppend(self.of(update))).await?
        else {
            return Err(ClientError::UnexpectedReply);
        };
        self.holds(appended.seq);
        Ok(appended.seq)
    }

    /// Relay `frame` to the other replicas; nothing is kept.
    pub async fn send(&self, frame: &[u8]) -> Result<(), ClientError> {
        match self.part(Call::DocumentsSend(self.of(frame))).await? {
            Reply::Published {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// The next update or frame from another replica. `None` once the
    /// connection drops, the engine ended the stream (`ended` says why:
    /// `behind` or `access_lost`, say), or the stream overflowed; open the
    /// document again to go on.
    pub async fn next(&mut self) -> Option<Incoming> {
        loop {
            match self.events.next().await? {
                Event::DocumentUpdate(update) if update.seq > self.through => {
                    if !self.ahead.contains(&update.seq) {
                        self.holds(update.seq);
                        let (seq, data) = (update.seq, update.data);
                        return Some(Incoming::Update(Update { seq, data }));
                    }
                }
                Event::DocumentFrame(frame) => return Some(Incoming::Frame(frame.data.0)),
                _ => continue,
            }
        }
    }

    /// Save `snapshot`, this replica's whole document, as of
    /// [`OpenDocument::through`]. Only once it imported every update it
    /// was given.
    pub async fn save(&self, snapshot: &[u8]) -> Result<DocumentInfo, ClientError> {
        (self.documents)
            .save(&self.info.id, snapshot, self.through)
            .await
    }

    /// Why the engine ended the stream, once `next` returned `None`.
    pub fn ended(&self) -> Option<SubscriptionEndReason> {
        self.events.ended()
    }

    /// Whether the client closed the stream because it was not read fast
    /// enough.
    pub fn overflowed(&self) -> bool {
        self.events.overflowed()
    }
}

impl std::fmt::Debug for OpenDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OpenDocument({}, {})", self.info.id, self.events.id())
    }
}

impl Drop for OpenDocument {
    fn drop(&mut self) {
        if !self.events.release() || self.events.ended().is_some() {
            return;
        }
        let call = Call::DocumentsClose(Close {
            subscription: self.events.id(),
        });
        let client = &self.documents.client;
        client.send_now(self.events.connection(), self.documents.token.clone(), call);
    }
}
