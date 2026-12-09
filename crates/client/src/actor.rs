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
use tokio::io::{AsyncWriteExt, ReadHalf};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::{BoxedStream, ClientError, ConnectionStates, Connector, Live, Options, Request};

/// What the actor keeps current for views.
pub(crate) struct Watches {
    pub(crate) live: watch::Sender<Live>,
    /// The newest state of each connection, from `connection` events.
    pub(crate) connections: std::sync::Arc<watch::Sender<ConnectionStates>>,
}

/// The status subscription always uses this id; caller requests start at 1.
const SUBSCRIBE_ID: u64 = 0;

struct Pending {
    /// `None` once the call has timed out: only a reply that opens a
    /// subscription is still awaited, to close it again.
    reply: Option<oneshot::Sender<Result<(Reply, u64), ClientError>>>,
    events: Option<mpsc::UnboundedSender<Event>>,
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

/// Per-connection routing state. Dropped on disconnect, which ends every
/// open subscription and fails every pending call.
#[derive(Default)]
struct Routes {
    pending: HashMap<u64, Pending>,
    /// The deadlines of pending calls, soonest first, with their ids.
    deadlines: BTreeSet<(Instant, u64)>,
    subscriptions: HashMap<u64, mpsc::UnboundedSender<Event>>,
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
fn spawn_reader(mut reader: ReadHalf<BoxedStream>) -> (mpsc::Receiver<FromServer>, JoinHandle<()>) {
    let (messages, incoming) = mpsc::channel(64);
    let task = tokio::spawn(async move {
        while let Ok(Some(body)) = read_frame(&mut reader).await {
            let decoded = decode_server(&body);
            if matches!(decoded, FromServer::Skip) {
                continue;
            }
            if messages.send(decoded).await.is_err() {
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
                        routes.subscriptions.insert(subscription, events);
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
            if let Some(events) = routes.subscriptions.get(&subscription) {
                let last = event.is_final();
                if events.send(event).is_err() || last {
                    routes.subscriptions.remove(&subscription);
                }
                None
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
                    // The engine ended it (it is shutting down, say): no
                    // more changes come on it, so the view stops claiming
                    // to know. The next connection subscribes again.
                    Event::SubscriptionEnded(_) => {
                        routes.status = None;
                        live.send_modify(|view| view.system = None);
                    }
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
    inbox: &mut mpsc::Receiver<Request>,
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
    let finished = loop {
        let next_deadline = routes.deadlines.first().map(|&(deadline, _)| deadline);
        tokio::select! {
            () = until(next_deadline) => routes.expire(Instant::now()),
            message = incoming.recv() => match message {
                Some(message) => {
                    let Some((token, call)) = route(message, connection, &mut routes, watches)
                    else {
                        continue;
                    };
                    // Its answer finds no pending call and is dropped.
                    let message = ClientMessage::Request { id: next_id, token, call };
                    next_id += 1;
                    if write_message(&mut writer, &message).await.is_err() {
                        break false;
                    }
                }
                None => break false,
            },
            request = inbox.recv() => match request {
                Some(Request { token, call, reply, events, connection: only, timeout }) => {
                    if only.is_some_and(|only| only != connection) {
                        // About a subscription of an earlier connection,
                        // which ended with it. Its id may now be another's.
                        let _ = reply.send(Err(ClientError::Disconnected));
                        continue;
                    }
                    let id = next_id;
                    next_id += 1;
                    // Kept only when the reply may open a subscription.
                    let kept = events.as_ref().and(token.clone());
                    let message = ClientMessage::Request { id, token, call };
                    let frame = match frame::encode(&message) {
                        Ok(frame) => frame,
                        // A value with no JSON form: this call fails alone.
                        Err(FrameError::Json(_)) => {
                            let _ = reply.send(Err(ClientError::Unencodable));
                            continue;
                        }
                        // Over the frame limit: nothing is written, so the
                        // connection is unharmed and this call fails alone.
                        Err(FrameError::TooLarge(bytes)) => {
                            let limit = MAX_FRAME_BYTES;
                            let _ = reply.send(Err(ClientError::TooLarge { bytes, limit }));
                            continue;
                        }
                        Err(FrameError::Io(_)) => {
                            let _ = reply.send(Err(ClientError::Disconnected));
                            break false;
                        }
                    };
                    let written = async {
                        writer.write_all(&frame).await?;
                        writer.flush().await
                    };
                    if written.await.is_err() {
                        let _ = reply.send(Err(ClientError::Disconnected));
                        break false;
                    }
                    let deadline = timeout.map(|timeout| Instant::now() + timeout);
                    if let Some(deadline) = deadline {
                        routes.deadlines.insert((deadline, id));
                    }
                    let reply = Some(reply);
                    let timeout = timeout.unwrap_or_default();
                    let pending = Pending { reply, events, token: kept, deadline, timeout };
                    routes.pending.insert(id, pending);
                }
                None => break true,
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

pub(crate) async fn run(
    connector: Connector,
    options: Options,
    mut inbox: mpsc::Receiver<Request>,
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
                request = inbox.recv() => match request {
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
