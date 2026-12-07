// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the background task sends what the engine says: replies to the
//! calls waiting for them, events to the streams that opened their
//! subscriptions, status into the live views. Also what the client must
//! close at the engine because nobody else can.

use std::collections::{HashMap, HashSet};

use isonomic_proto::lenient::FromServer;
use isonomic_proto::{Call, Event, Outcome, Reply, ServerMessage, Token};
use tokio::sync::{mpsc, oneshot, watch};

use crate::{ClientError, Closing, ConnectionStates, Live};

/// What the actor keeps current for views.
pub(crate) struct Watches {
    pub(crate) live: watch::Sender<Live>,
    /// The newest state of each connection, from `connection` events.
    pub(crate) connections: watch::Sender<ConnectionStates>,
}

/// The status subscription always uses this id; caller requests start at 1.
pub(crate) const SUBSCRIBE_ID: u64 = 0;

pub(crate) struct Pending {
    pub(crate) reply: oneshot::Sender<Result<Reply, ClientError>>,
    pub(crate) events: Option<mpsc::UnboundedSender<Event>>,
    /// The caller's token, to close what its reply opened if the caller
    /// stopped waiting.
    pub(crate) token: Option<Token>,
    /// The connection a `connections.remove` names: it leaves the view
    /// when the engine answers.
    pub(crate) removes: Option<String>,
}

/// A call the client makes for itself, with nobody waiting for its answer.
pub(crate) type Close = (Option<Token>, Call);

/// Per-connection routing state. Dropped on disconnect, which ends every
/// open subscription and fails every pending call.
#[derive(Default)]
pub(crate) struct Routes {
    pub(crate) pending: HashMap<u64, Pending>,
    subscriptions: HashMap<u64, Stream>,
    /// The id the engine gave the client's own status subscription. Only
    /// events under it are folded into the views.
    status: Option<u64>,
    /// Connections removed here. A change the engine sent just before it
    /// removed one can arrive after the answer; no event says a
    /// connection is gone, so such a change must not bring it back.
    removed: HashSet<String>,
}

/// One open subscription: where its events go, and what opened it.
struct Stream {
    events: mpsc::UnboundedSender<Event>,
    kind: Kind,
}

/// The kinds of stream that have a last event.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Model,
    Download,
    Session,
    /// A live query, an event stream, a status stream: ended only by
    /// its close.
    Endless,
}

impl Stream {
    fn opened(reply: &Reply, events: mpsc::UnboundedSender<Event>) -> Self {
        let kind = match reply {
            Reply::Stream { .. } => Kind::Model,
            Reply::Downloading { .. } => Kind::Download,
            Reply::SessionStream { .. } => Kind::Session,
            _ => Kind::Endless,
        };
        Self { events, kind }
    }

    /// Whether `event` is this stream's last. Only its own kind's last
    /// event ends a stream: one of another kind sent under its id is no
    /// reason to stop routing a subscription still open at the engine,
    /// which would then run on with no stream left to close it.
    fn ends_with(&self, event: &Event) -> bool {
        let own = match event {
            Event::ModelChunk(_) => Kind::Model,
            Event::DownloadProgress(_) => Kind::Download,
            Event::SessionEnded(_) => Kind::Session,
            _ => return false,
        };
        event.is_final() && self.kind == own
    }
}

/// The call that ends the subscription `reply` opened. A download has
/// none: it goes on at the engine whoever follows it.
pub(crate) fn closing(reply: &Reply) -> Option<Call> {
    let subscription = reply.opened_subscription()?;
    match reply {
        Reply::Subscribed { .. } => Some(Call::SystemUnsubscribe { subscription }),
        Reply::Stream { .. } => Some(Call::ModelsCancel { subscription }),
        Reply::Listening { .. } => Some(Call::EventsUnsubscribe { subscription }),
        Reply::LiveQuery { .. } => Some(Call::SqlUnsubscribe { subscription }),
        Reply::SessionStream { .. } => Some(Call::SessionsUnsubscribe { subscription }),
        _ => None,
    }
}

/// The subscription a closing call names.
fn closed_subscription(call: &Call) -> Option<u64> {
    match call {
        Call::SystemUnsubscribe { subscription }
        | Call::ModelsCancel { subscription }
        | Call::EventsUnsubscribe { subscription }
        | Call::SqlUnsubscribe { subscription }
        | Call::SessionsUnsubscribe { subscription } => Some(*subscription),
        _ => None,
    }
}

/// The close to send for a dropped stream, if this connection still
/// routes to it. Its receiver is open only while this connection holds
/// the sender: one from an earlier connection, or one that already ended,
/// has nothing here to close. The route goes with the stream: kept, it
/// would hold the stream's queue for as long as the connection lives.
pub(crate) fn close_of(closing: Closing, routes: &mut Routes) -> Option<Close> {
    if closing.events.is_closed() {
        return None;
    }
    if let Some(subscription) = closed_subscription(&closing.call) {
        routes.subscriptions.remove(&subscription);
    }
    Some((closing.token, closing.call))
}

/// Route one frame from the engine. Returns the call to make when a reply
/// opened a subscription that has no stream: its caller is gone, or asked
/// for none. Nobody else can close it.
pub(crate) fn route(incoming: FromServer, routes: &mut Routes, watches: &Watches) -> Option<Close> {
    let live = &watches.live;
    let message = match incoming {
        FromServer::Message(message) => message,
        FromServer::UnreadableResponse { id } => {
            if let Some(pending) = routes.pending.remove(&id) {
                let _ = pending.reply.send(Err(ClientError::UnexpectedReply));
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
            // The status call is made once per connection, so it has one
            // answer: a second one must not replace the view, nor move
            // the subscription whose events are believed.
            if let (
                None,
                Outcome::Result(Reply::Subscribed {
                    subscription,
                    snapshot,
                }),
            ) = (routes.status, outcome)
            {
                routes.status = Some(subscription);
                live.send_modify(|view| view.system = Some(snapshot));
            }
        }
        ServerMessage::Response { id, outcome } => {
            let pending = routes.pending.remove(&id)?;
            let asked = pending.events.is_some();
            let result = match outcome {
                Outcome::Result(reply) => {
                    // Register before delivering, so no event can slip past.
                    if let (Some(events), Some(subscription)) =
                        (pending.events, reply.opened_subscription())
                    {
                        let stream = Stream::opened(&reply, events);
                        routes.subscriptions.insert(subscription, stream);
                    }
                    if let (Some(id), Reply::Done {}) = (pending.removes, &reply) {
                        let gone = |states: &mut ConnectionStates| states.remove(&id).is_some();
                        watches.connections.send_if_modified(gone);
                        routes.removed.insert(id);
                    }
                    Ok(reply)
                }
                Outcome::Error(error) => Err(ClientError::Engine(error)),
            };
            let unasked = match &result {
                Ok(reply) if !asked => closing(reply),
                _ => None,
            };
            // A caller that stopped waiting (its future was dropped) never
            // gets the stream whose `Drop` would close the subscription,
            // so it is closed here instead of running on unheard.
            if let Err(Ok(reply)) = pending.reply.send(result) {
                if let Some(subscription) = reply.opened_subscription() {
                    routes.subscriptions.remove(&subscription);
                }
                return closing(&reply).map(|call| (pending.token, call));
            }
            // A subscription opened in answer to a call that asked for
            // none has no stream either: the caller was handed the reply,
            // and nothing will ever close what it opened but this.
            return unasked.map(|call| (pending.token, call));
        }
        ServerMessage::Event {
            subscription,
            event,
        } => {
            if let Some(stream) = routes.subscriptions.get(&subscription) {
                let last = stream.ends_with(&event);
                if stream.events.send(event).is_err() || last {
                    routes.subscriptions.remove(&subscription);
                }
            } else if routes.status == Some(subscription) {
                // The status subscription: service and connection changes.
                // An event under any other id belongs to nobody here, and
                // must not pass for the engine's state.
                match event {
                    Event::ServiceStatus(change) => live.send_modify(|view| {
                        if let Some(system) = &mut view.system {
                            system.apply(change);
                        }
                    }),
                    Event::Connection(change) if !routes.removed.contains(&change.id) => {
                        watches.connections.send_modify(|states| {
                            states.insert(change.id.clone(), change);
                        })
                    }
                    _ => {}
                }
            }
        }
        ServerMessage::Welcome { .. } => {}
    }
    None
}
