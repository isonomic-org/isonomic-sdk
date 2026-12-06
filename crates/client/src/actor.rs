// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The background task behind a `Client`: connect, greet, subscribe, route
//! replies and events, fold status into the live view, and reconnect with
//! backoff.

use std::collections::VecDeque;

use isonomic_proto::agents::SchemaVersion;
use isonomic_proto::frame::{encode, FrameError};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_server, FromServer};
use isonomic_proto::{
    Call, ClientMessage, ErrorCode, ServerMessage, WireError, MAX_FRAME_BYTES, PROTOCOL_VERSION,
};
use tokio::io::{AsyncWrite, AsyncWriteExt, ReadHalf};
use tokio::sync::mpsc;

use crate::routes::{close_of, route, Close, Pending, Routes, Watches, SUBSCRIBE_ID};
use crate::{BoxedStream, ClientError, Closing, Connector, Options, Request};

/// What the client's handles send the task: calls, and dropped streams.
pub(crate) type Inbox = (mpsc::Receiver<Request>, mpsc::UnboundedReceiver<Closing>);

/// The calls waiting for the task, in the order they were made.
struct Calls {
    /// Calls taken off the queue while a connection was being opened, to
    /// learn whether anyone is still there. They are served first.
    early: VecDeque<Request>,
    queue: mpsc::Receiver<Request>,
}

/// The most calls held in `Calls::early`: as many as the queue holds.
const EARLY: usize = 64;

impl Calls {
    async fn recv(&mut self) -> Option<Request> {
        match self.early.pop_front() {
            Some(request) => Some(request),
            None => self.queue.recv().await,
        }
    }

    /// Returns once every `Client` handle is gone. Calls that arrive
    /// meanwhile are kept for `recv`, except those whose caller already
    /// stopped waiting.
    async fn abandoned(&mut self) {
        while self.early.len() < EARLY {
            match self.queue.recv().await {
                Some(request) if request.reply.is_closed() => {}
                Some(request) => self.early.push_back(request),
                None => return,
            }
        }
        std::future::pending().await
    }
}

/// Connect and complete the version handshake.
async fn open(connector: &Connector, name: &str) -> Option<(BoxedStream, Welcome)> {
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
        // The engine must pick a version this client offered; any other
        // would be spoken by an engine this build cannot read.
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
///
/// The caller must abort the task when the connection ends: it holds the
/// stream's read half, so while it waits on a quiet engine the connection
/// stays open.
fn spawn_reader(
    mut reader: ReadHalf<BoxedStream>,
) -> (mpsc::Receiver<FromServer>, tokio::task::JoinHandle<()>) {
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

/// Why a call could not be framed, as the error its caller sees. The code
/// is the engine's own for a call over a limit.
fn unsendable(error: FrameError) -> ClientError {
    let message = match error {
        FrameError::TooLarge(bytes) => {
            format!("the call is {bytes} bytes, over the {MAX_FRAME_BYTES}-byte frame limit")
        }
        other => format!("the call cannot be sent: {other}"),
    };
    ClientError::Engine(WireError::new(ErrorCode::TooLarge, message))
}

async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, frame: &[u8]) -> std::io::Result<()> {
    writer.write_all(frame).await?;
    writer.flush().await
}

/// Write one frame, routing what the engine sends meanwhile. An engine
/// that is busy writing answers does not read; if the client stopped
/// reading while it wrote, each would wait on the other for ever.
/// `false` when the connection is gone.
async fn write_routing<W: AsyncWrite + Unpin>(
    writer: &mut W,
    frame: &[u8],
    incoming: &mut mpsc::Receiver<FromServer>,
    routes: &mut Routes,
    watches: &Watches,
    closes: &mut Vec<Close>,
) -> bool {
    let write = write_frame(writer, frame);
    tokio::pin!(write);
    loop {
        tokio::select! {
            written = &mut write => return written.is_ok(),
            message = incoming.recv() => match message {
                Some(message) => closes.extend(route(message, routes, watches)),
                None => return false,
            },
        }
    }
}

/// Write every close that is waiting. `false` when the connection is gone.
async fn flush<W: AsyncWrite + Unpin>(
    closes: &mut Vec<Close>,
    next_id: &mut u64,
    writer: &mut W,
    incoming: &mut mpsc::Receiver<FromServer>,
    routes: &mut Routes,
    watches: &Watches,
) -> bool {
    while let Some((token, call)) = closes.pop() {
        let message = ClientMessage::Request {
            id: *next_id,
            token,
            call,
        };
        *next_id += 1;
        let Ok(frame) = encode(&message) else {
            continue;
        };
        if !write_routing(writer, &frame, incoming, routes, watches, closes).await {
            return false;
        }
    }
    true
}

/// What the engine said in `welcome`.
struct Welcome {
    engine: String,
    schema: Option<SchemaVersion>,
}

/// Run one connection until it drops. Returns `true` when every `Client`
/// handle is gone and the task should end.
async fn serve(
    stream: BoxedStream,
    welcome: Welcome,
    (inbox, dropped): &mut (Calls, mpsc::UnboundedReceiver<Closing>),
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
    let (mut incoming, reading) = spawn_reader(reader);
    live.send_modify(|view| {
        view.connected = true;
        view.engine = Some(welcome.engine);
        view.schema = welcome.schema;
    });

    let mut routes = Routes::default();
    let mut closes: Vec<Close> = Vec::new();
    let mut next_id = SUBSCRIBE_ID + 1;
    let mut leaving = false;
    let finished = loop {
        // First close what callers abandoned. Nobody waits for the
        // answers: they are dropped as replies to no pending call.
        let closed = flush(
            &mut closes,
            &mut next_id,
            &mut writer,
            &mut incoming,
            &mut routes,
            watches,
        );
        if !closed.await {
            break false;
        }
        if leaving {
            break true;
        }
        tokio::select! {
            message = incoming.recv() => match message {
                Some(message) => closes.extend(route(message, &mut routes, watches)),
                None => break false,
            },
            // A dropped stream. Its receiver is open only while this
            // connection routes to it: one from an earlier connection, or
            // one that already ended, has nothing here to close.
            Some(closing) = dropped.recv() => {
                closes.extend(close_of(closing, &mut routes));
            }
            request = inbox.recv() => match request {
                Some(Request { token, call, reply, events }) => {
                    // A stream dropped before this call was made asked
                    // for its close first, so the close goes first: the
                    // caller may count on the subscription being gone.
                    while let Ok(closing) = dropped.try_recv() {
                        closes.extend(close_of(closing, &mut routes));
                    }
                    let closed = flush(
                        &mut closes, &mut next_id, &mut writer, &mut incoming, &mut routes, watches,
                    );
                    if !closed.await {
                        let _ = reply.send(Err(ClientError::Disconnected));
                        break false;
                    }
                    let id = next_id;
                    next_id += 1;
                    let removes = match &call {
                        Call::ConnectionsRemove(remove) => Some(remove.id.clone()),
                        _ => None,
                    };
                    let message = ClientMessage::Request { id, token: token.clone(), call };
                    // A call that cannot be framed (too large) fails alone:
                    // nothing was written, so the connection is fine.
                    let frame = match encode(&message) {
                        Ok(frame) => frame,
                        Err(error) => {
                            let _ = reply.send(Err(unsendable(error)));
                            continue;
                        }
                    };
                    // Pending before the write: answers are routed while
                    // it is written, and a failed write fails it below.
                    routes.pending.insert(id, Pending { reply, events, token, removes });
                    let sent = write_routing(
                        &mut writer, &frame, &mut incoming, &mut routes, watches, &mut closes,
                    );
                    if !sent.await {
                        break false;
                    }
                }
                // Every handle is gone. A stream may have held the last
                // one: its close was sent before the handle dropped, so it
                // is waiting in `dropped`, and goes out before the end.
                None => {
                    while let Ok(closing) = dropped.try_recv() {
                        closes.extend(close_of(closing, &mut routes));
                    }
                    leaving = true;
                }
            },
        }
    };
    // Close the connection: the write half drops here, the read half
    // with the reader.
    reading.abort();
    let _ = reading.await;
    drop(writer);
    // The view first: a caller whose call fails here must not then read
    // a view that still says connected.
    if !finished {
        disconnected(watches);
    }
    for pending in routes.pending.into_values() {
        let _ = pending.reply.send(Err(ClientError::Disconnected));
    }
    finished
}

/// The connection is gone: the view says so, and what it knew of the
/// engine's state goes with it.
fn disconnected(watches: &Watches) {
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

pub(crate) async fn run(
    connector: Connector,
    options: Options,
    (queue, dropped): Inbox,
    watches: Watches,
) {
    // If the runtime drops this task, nothing is connected any more: the
    // views must not go on saying otherwise.
    struct Gone<'a>(&'a Watches);
    impl Drop for Gone<'_> {
        fn drop(&mut self) {
            disconnected(self.0);
        }
    }
    let _gone = Gone(&watches);
    let early = VecDeque::new();
    let mut inbox = (Calls { early, queue }, dropped);
    // The greatest wait holds even when the least is set above it.
    let least = options.reconnect_min.min(options.reconnect_max);
    let mut delay = least;
    loop {
        // An engine that accepts and then says nothing must not hold the
        // calls queued behind the handshake for ever.
        let opening =
            tokio::time::timeout(options.connect_timeout, open(&connector, &options.name));
        let opened = tokio::select! {
            opened = opening => opened,
            // Nobody is left to use a connection: stop trying for one,
            // instead of going on until the attempt runs out.
            _ = inbox.0.abandoned() => return,
        };
        if let Ok(Some((stream, welcome))) = opened {
            delay = least;
            if serve(stream, welcome, &mut inbox, &watches).await {
                return;
            }
        }
        // Wait before the next attempt. Requests made meanwhile fail fast
        // instead of queueing behind an engine that is not there.
        let wait = tokio::time::sleep(delay);
        tokio::pin!(wait);
        loop {
            tokio::select! {
                _ = &mut wait => break,
                // Streams dropped while there is no connection: theirs is
                // gone, and their subscriptions with it.
                Some(_) = inbox.1.recv() => {}
                request = inbox.0.recv() => match request {
                    Some(request) => {
                        let _ = request.reply.send(Err(ClientError::Disconnected));
                    }
                    None => return,
                },
            }
        }
        delay = delay.saturating_mul(2).min(options.reconnect_max);
    }
}
