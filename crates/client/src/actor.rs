// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The background task behind a `Client`: connect, greet, subscribe, route
//! replies and events, fold status into the live view, and reconnect with
//! backoff.

use std::collections::{BTreeSet, HashMap};

use isonomic_proto::agents::SchemaVersion;
use isonomic_proto::frame::{self, FrameError};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_server, FromServer};
use isonomic_proto::{
    Call, ClientMessage, Event, Outcome, Reply, ServerMessage, Token, MAX_FRAME_BYTES,
    PROTOCOL_VERSION,
};
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::queue::{self, Pushed};
use crate::{BoxedStream, ClientError, ConnectionStates, Connector, Live, Options, Request};

/// What the actor keeps current for views.
pub(crate) struct Watches {
    pub(crate) live: watch::Sender<Live>,
    /// The newest state of each connection, from `connection` events.
    pub(crate) connections: std::sync::Arc<watch::Sender<ConnectionStates>>,
}

/// What the actor reads requests from.
pub(crate) struct Inbox {
    /// Calls made through a `Client`.
    pub(crate) requests: mpsc::Receiver<Request>,
    /// Calls that close dropped streams, taken first.
    pub(crate) closes: mpsc::UnboundedReceiver<Request>,
}

/// The status subscription always uses this id; caller requests start at 1.
const SUBSCRIBE_ID: u64 = 0;

struct Pending {
    /// `None` once the call has timed out: only a reply that opens a
    /// subscription is still awaited, to close it again.
    reply: Option<oneshot::Sender<Result<(Reply, u64), ClientError>>>,
    events: Option<queue::Sender>,
    /// The request's token, to close what it opens if its caller is gone.
    token: Option<Token>,
    /// When the call times out while its caller waits; after that, when
    /// its route is dropped if no reply has come.
    deadline: Option<Instant>,
    /// The call's timeout, to set the second deadline from.
    timeout: std::time::Duration,
}

/// A call that timed out stays routed for this many timeouts in all, in
/// case a late reply opens a subscription to close; then it is forgotten,
/// so an engine that never answers cannot grow the routes without limit.
const LINGER: u32 = 10;

/// A call the actor makes on its own, with the token it is made under.
type Own = (Option<Token>, Call);

/// The call that closes the subscription `reply` opened, if it has one.
/// Downloads have none: the engine owns them, and they run on regardless.
fn closing(reply: &Reply) -> Option<Call> {
    let call = match *reply {
        Reply::Subscribed { subscription, .. } => Call::SystemUnsubscribe { subscription },
        Reply::Stream { subscription, .. } => Call::ModelsCancel { subscription },
        Reply::Listening { subscription } => Call::EventsUnsubscribe { subscription },
        Reply::LiveQuery { subscription, .. } => Call::SqlUnsubscribe { subscription },
        Reply::SessionStream { subscription } => Call::SessionsUnsubscribe { subscription },
        _ => return None,
    };
    Some(call)
}

/// Where one subscription's events go, and how to close it on overflow.
struct Route {
    events: queue::Sender,
    close: Option<Own>,
}

/// Per-connection routing state. Dropped on disconnect, which ends every
/// open subscription and fails every pending call.
#[derive(Default)]
struct Routes {
    pending: HashMap<u64, Pending>,
    /// The deadlines of pending calls, soonest first, with their ids.
    deadlines: BTreeSet<(Instant, u64)>,
    subscriptions: HashMap<u64, Route>,
    /// The status subscription's id, from its `subscribed` reply. Only its
    /// events reach the live view and the connection states.
    status: Option<u64>,
}

impl Routes {
    fn remove(&mut self, id: u64) -> Option<Pending> {
        let pending = self.pending.remove(&id)?;
        if let Some(deadline) = pending.deadline {
            self.deadlines.remove(&(deadline, id));
        }
        Some(pending)
    }

    /// Fail every call whose deadline has passed with `TimedOut`. A call
    /// whose reply may open a subscription stays routed without a caller
    /// until `LINGER` timeouts have passed, so a late reply closes what it
    /// opens; any other is forgotten at once. A late reply to a forgotten
    /// call is dropped.
    fn expire(&mut self, now: Instant) {
        while let Some(&(deadline, id)) = self.deadlines.first() {
            if deadline > now {
                break;
            }
            self.deadlines.pop_first();
            let Some(mut pending) = self.pending.remove(&id) else {
                continue;
            };
            let Some(reply) = pending.reply.take() else {
                // Its second deadline: no reply came at all.
                continue;
            };
            let _ = reply.send(Err(ClientError::TimedOut));
            if pending.events.is_some() {
                let forget = deadline + pending.timeout * (LINGER - 1);
                pending.deadline = Some(forget);
                self.deadlines.insert((forget, id));
                self.pending.insert(id, pending);
            }
        }
    }
}

/// Wait until `deadline`, or for ever without one.
async fn until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// How long connecting and the version handshake may take. Calls made
/// meanwhile wait for it, so an engine that accepts and never says
/// `welcome` holds them this long at most before they fail `Disconnected`.
const HANDSHAKE_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Connect and complete the version handshake, within `HANDSHAKE_LIMIT`.
async fn open(connector: &Connector, name: &str) -> Option<(BoxedStream, Welcome)> {
    tokio::time::timeout(HANDSHAKE_LIMIT, handshake(connector, name))
        .await
        .ok()
        .flatten()
}

async fn handshake(connector: &Connector, name: &str) -> Option<(BoxedStream, Welcome)> {
    let mut stream = connector().await.ok()?;
    let hello = ClientMessage::Hello {
        versions: vec![PROTOCOL_VERSION],
        client: name.to_string(),
    };
    write_message(&mut stream, &hello).await.ok()?;
    match read_frame(&mut stream)
        .await
        .ok()?
        .map(|body| decode_server(&body))
    {
        // Only a version this client offered can be spoken; any other is
        // an engine it cannot talk to, and counts as a failed attempt.
        Some(FromServer::Message(ServerMessage::Welcome {
            version,
            engine,
            schema,
        })) if version == PROTOCOL_VERSION => Some((stream, Welcome { engine, schema })),
        _ => None,
    }
}

/// Reading a frame cannot be cancelled halfway without losing bytes, so a
/// dedicated task reads and hands over whole frames. Frames this build
/// cannot read are skipped, except responses, whose callers must hear back.
/// The task owns the read half, so the connection stays open until it is
/// aborted through the returned handle.
fn spawn_reader(
    mut reader: ReadHalf<BoxedStream>,
) -> (mpsc::Receiver<(FromServer, usize)>, JoinHandle<()>) {
    let (messages, incoming) = mpsc::channel(64);
    let task = tokio::spawn(async move {
        while let Ok(Some(body)) = read_frame(&mut reader).await {
            let decoded = decode_server(&body);
            if matches!(decoded, FromServer::Skip) {
                continue;
            }
            if messages.send((decoded, body.len())).await.is_err() {
                return;
            }
        }
    });
    (incoming, task)
}

/// Route one message. Returns a call to make when a reply opened a
/// subscription whose caller has given up on it, so it is closed again.
fn route(
    incoming: FromServer,
    size: usize,
    connection: u64,
    routes: &mut Routes,
    watches: &Watches,
) -> Option<Own> {
    let live = &watches.live;
    let message = match incoming {
        FromServer::Message(message) => message,
        FromServer::UnreadableResponse { id } => {
            if let Some(reply) = routes.remove(id).and_then(|pending| pending.reply) {
                let _ = reply.send(Err(ClientError::UnexpectedReply));
            }
            return None;
        }
        FromServer::Skip => return None,
    };
    match message {
        ServerMessage::Response {
            id: SUBSCRIBE_ID,
            outcome,
        } => {
            if let Outcome::Result(Reply::Subscribed {
                subscription,
                snapshot,
            }) = outcome
            {
                routes.status = Some(subscription);
                live.send_modify(|view| view.system = Some(snapshot));
            }
            None
        }
        ServerMessage::Response { id, outcome } => {
            let pending = routes.remove(id)?;
            let result = match outcome {
                Outcome::Result(reply) => {
                    // Register before delivering, so no event can slip past.
                    if let (Some(events), Some(subscription)) =
                        (pending.events, reply.opened_subscription())
                    {
                        let close = closing(&reply).map(|call| (pending.token.clone(), call));
                        routes
                            .subscriptions
                            .insert(subscription, Route { events, close });
                    }
                    Ok((reply, connection))
                }
                Outcome::Error(error) => Err(ClientError::Engine(error)),
            };
            // The caller gave up (its own timeout, a `select!`) or the call
            // timed out: close what the reply opened, since no stream
            // exists to close it on drop.
            let unheard = match pending.reply {
                Some(caller) => caller.send(result).err(),
                None => Some(result),
            };
            if let Some(Ok((reply, _))) = unheard {
                let subscription = reply.opened_subscription()?;
                routes.subscriptions.remove(&subscription);
                return closing(&reply).map(|call| (pending.token, call));
            }
            None
        }
        ServerMessage::Event {
            subscription,
            event,
        } => {
            if let Some(route) = routes.subscriptions.get(&subscription) {
                let last = event.is_final();
                match route.events.push(event, size) {
                    Pushed::Kept if !last => None,
                    Pushed::Kept | Pushed::Gone => {
                        routes.subscriptions.remove(&subscription);
                        None
                    }
                    // Nobody reads it: close it rather than drop its
                    // events one by one. Its stream will not close it again.
                    Pushed::Overflowed => routes.subscriptions.remove(&subscription)?.close,
                }
            } else if routes.status == Some(subscription) {
                // The status subscription: service and connection changes.
                match event {
                    Event::ServiceStatus(change) => live.send_modify(|view| {
                        if let Some(system) = &mut view.system {
                            system.apply(change);
                        }
                    }),
                    Event::Connection(change) => watches.connections.send_modify(|states| {
                        states.insert(change.id.clone(), change);
                    }),
                    _ => {}
                }
                None
            } else {
                // A stream already closed, or one this client never
                // opened: nobody is listening.
                None
            }
        }
        ServerMessage::Welcome { .. } => None,
    }
}

/// What the engine said in `welcome`.
struct Welcome {
    engine: String,
    schema: Option<SchemaVersion>,
}

/// Run one connection until it drops. Returns `true` when every `Client`
/// handle is gone and the task should end.
async fn serve(
    connection: u64,
    stream: BoxedStream,
    welcome: Welcome,
    inbox: &mut Inbox,
    watches: &Watches,
) -> bool {
    let live = &watches.live;
    let (reader, mut writer) = tokio::io::split(stream);
    let subscribe = ClientMessage::Request {
        id: SUBSCRIBE_ID,
        token: None,
        call: Call::SystemSubscribe,
    };
    if write_message(&mut writer, &subscribe).await.is_err() {
        return false;
    }
    let (mut incoming, reader) = spawn_reader(reader);
    live.send_modify(|view| {
        view.connected = true;
        view.engine = Some(welcome.engine);
        view.schema = welcome.schema;
    });

    let mut routes = Routes::default();
    let mut next_id = SUBSCRIBE_ID + 1;
    let mut burst = 0;
    let mut lost = false;
    let finished = loop {
        let next_deadline = routes.deadlines.first().map(|&(deadline, _)| deadline);
        tokio::select! {
            // Closes first, so a drop's close cannot be passed by a call
            // made after it, nor by the last handle going.
            biased;
            Some(request) = inbox.closes.recv() => {
                if !write(request, connection, &mut next_id, &mut writer, &mut routes).await {
                    break false;
                }
                // After a burst of closes, take in what the engine already
                // sent, so neither side waits on a full buffer.
                burst += 1;
                if burst == CLOSE_BURST {
                    burst = 0;
                    loop {
                        match incoming.try_recv() {
                            Ok((message, size)) => {
                                let mut out = Out { connection, next_id: &mut next_id, writer: &mut writer };
                                if !deliver(message, size, &mut out, &mut routes, watches).await {
                                    lost = true;
                                    break;
                                }
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                lost = true;
                                break;
                            }
                        }
                    }
                    if lost {
                        break false;
                    }
                }
            }
            () = until(next_deadline) => routes.expire(Instant::now()),
            message = incoming.recv() => match message {
                Some((message, size)) => {
                    burst = 0;
                    let mut out = Out { connection, next_id: &mut next_id, writer: &mut writer };
                    if !deliver(message, size, &mut out, &mut routes, watches).await {
                        break false;
                    }
                }
                None => break false,
            },
            request = inbox.requests.recv() => match request {
                Some(request) => {
                    burst = 0;
                    if !write(request, connection, &mut next_id, &mut writer, &mut routes).await {
                        break false;
                    }
                }
                None => {
                    // Every handle is gone, the last perhaps with a drop:
                    // send the closes it queued before the connection ends.
                    while let Ok(close) = inbox.closes.try_recv() {
                        if !write(close, connection, &mut next_id, &mut writer, &mut routes).await {
                            break;
                        }
                    }
                    break true;
                }
            },
        }
    };
    // The reader holds the read half; stop it so the whole stream drops
    // with the write half and the engine sees the connection close.
    reader.abort();
    for reply in routes
        .pending
        .into_values()
        .filter_map(|pending| pending.reply)
    {
        let _ = reply.send(Err(ClientError::Disconnected));
    }
    finished
}

/// How many closes go out in a row before the actor takes in what the
/// engine sent meanwhile.
const CLOSE_BURST: usize = 32;

/// Where the actor writes a call of its own.
struct Out<'a> {
    connection: u64,
    next_id: &'a mut u64,
    writer: &'a mut WriteHalf<BoxedStream>,
}

/// Route one message from the engine, and make the call it needs, if any.
/// `false` when the connection failed.
async fn deliver(
    message: FromServer,
    size: usize,
    out: &mut Out<'_>,
    routes: &mut Routes,
    watches: &Watches,
) -> bool {
    let Some((token, call)) = route(message, size, out.connection, routes, watches) else {
        return true;
    };
    // Its answer finds no pending call and is dropped.
    let message = ClientMessage::Request {
        id: *out.next_id,
        token,
        call,
    };
    *out.next_id += 1;
    write_message(out.writer, &message).await.is_ok()
}

/// Write one request and record it as pending. `false` when the
/// connection failed and must be dropped.
async fn write(
    request: Request,
    connection: u64,
    next_id: &mut u64,
    writer: &mut WriteHalf<BoxedStream>,
    routes: &mut Routes,
) -> bool {
    let Request {
        token,
        call,
        reply,
        events,
        connection: only,
        timeout,
    } = request;
    if only.is_some_and(|only| only != connection) {
        // About a subscription of an earlier connection,
        // which ended with it. Its id may now be another's.
        let _ = reply.send(Err(ClientError::Disconnected));
        return true;
    }
    let id = *next_id;
    *next_id += 1;
    // Kept only when the reply may open a subscription.
    let kept = events.as_ref().and(token.clone());
    let message = ClientMessage::Request { id, token, call };
    let frame = match frame::encode(&message) {
        Ok(frame) => frame,
        // A value with no JSON form: this call fails alone.
        Err(FrameError::Json(_)) => {
            let _ = reply.send(Err(ClientError::Unencodable));
            return true;
        }
        // Over the frame limit: nothing is written, so the connection is
        // unharmed and this call fails alone.
        Err(FrameError::TooLarge(bytes)) => {
            let limit = MAX_FRAME_BYTES;
            let _ = reply.send(Err(ClientError::TooLarge { bytes, limit }));
            return true;
        }
        Err(FrameError::Io(_)) => {
            let _ = reply.send(Err(ClientError::Disconnected));
            return false;
        }
    };
    let written = async {
        writer.write_all(&frame).await?;
        writer.flush().await
    };
    if written.await.is_err() {
        let _ = reply.send(Err(ClientError::Disconnected));
        return false;
    }
    let deadline = timeout.map(|timeout| Instant::now() + timeout);
    if let Some(deadline) = deadline {
        routes.deadlines.insert((deadline, id));
    }
    let pending = Pending {
        reply: Some(reply),
        events,
        token: kept,
        deadline,
        timeout: timeout.unwrap_or_default(),
    };
    routes.pending.insert(id, pending);
    true
}

pub(crate) async fn run(
    connector: Connector,
    options: Options,
    mut inbox: Inbox,
    watches: Watches,
) {
    let mut delay = options.reconnect_min;
    // Numbers each connection, so calls about a subscription reach only
    // the connection it was opened on.
    let mut connection = 0u64;
    loop {
        if let Some((stream, welcome)) = open(&connector, &options.name).await {
            delay = options.reconnect_min;
            connection += 1;
            if serve(connection, stream, welcome, &mut inbox, &watches).await {
                return;
            }
            watches.live.send_modify(|view| {
                view.connected = false;
                view.system = None;
            });
            watches.connections.send_if_modified(|states| {
                let had = !states.is_empty();
                states.clear();
                had
            });
        }
        // Wait before the next attempt. Requests made meanwhile fail fast
        // instead of queueing behind an engine that is not there.
        let wait = tokio::time::sleep(delay);
        tokio::pin!(wait);
        loop {
            tokio::select! {
                _ = &mut wait => break,
                // Its subscription ended with the connection.
                Some(_) = inbox.closes.recv() => {}
                request = inbox.requests.recv() => match request {
                    Some(request) => {
                        let _ = request.reply.send(Err(ClientError::Disconnected));
                    }
                    None => return,
                },
            }
        }
        delay = (delay * 2).min(options.reconnect_max);
    }
}
