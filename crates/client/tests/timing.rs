// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! When the client tries the engine again, to the millisecond, on a clock
//! the test holds: the wait doubles from `reconnect_min` to
//! `reconnect_max`, starts over after a connection that was welcomed,
//! and an engine that says nothing costs one `connect_timeout` each time.
//! No real time passes and nothing sleeps. In memory only.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::{ServerMessage, PROTOCOL_VERSION};
use tokio::io::DuplexStream;
use tokio::time::{sleep, Instant};

/// What the engine does with the next attempt to reach it.
#[derive(Clone, Copy, PartialEq)]
enum Engine {
    /// Nothing is listening.
    Away,
    /// Accepts and never says a word.
    Silent,
    /// Welcomes one connection, drops it, and is away again.
    WelcomesOnce,
}

struct World {
    engine: Engine,
    /// When each attempt was made, in milliseconds since the start.
    attempts: Vec<u64>,
    /// Connections held open and never answered.
    silent: Vec<DuplexStream>,
}

async fn welcome_and_drop(mut engine: DuplexStream) {
    let _hello = read_frame(&mut engine).await;
    let welcome = ServerMessage::Welcome {
        version: PROTOCOL_VERSION,
        engine: "scripted".into(),
        schema: None,
    };
    let _ = write_message(&mut engine, &welcome).await;
    // The client's status call, then the end of the connection.
    let _subscribe = read_frame(&mut engine).await;
}

fn start(options: Options, engine: Engine) -> (Client, Arc<Mutex<World>>) {
    let world = Arc::new(Mutex::new(World {
        engine,
        attempts: Vec::new(),
        silent: Vec::new(),
    }));
    let started = Instant::now();
    let shared = world.clone();
    let connector: Connector = Arc::new(move || {
        let world = shared.clone();
        Box::pin(async move {
            let mut world = world.lock().unwrap();
            world.attempts.push(started.elapsed().as_millis() as u64);
            let (client, engine) = tokio::io::duplex(1 << 16);
            match world.engine {
                Engine::Away => return Err(std::io::ErrorKind::ConnectionRefused.into()),
                Engine::Silent => world.silent.push(engine),
                Engine::WelcomesOnce => {
                    world.engine = Engine::Away;
                    tokio::spawn(welcome_and_drop(engine));
                }
            }
            Ok(Box::new(client) as BoxedStream)
        })
    });
    let client = Client::start(&tokio::runtime::Handle::current(), connector, options);
    (client, world)
}

fn options(min: u64, max: u64, connect: u64) -> Options {
    let mut options = Options::new("timing-test");
    options.reconnect_min = Duration::from_millis(min);
    options.reconnect_max = Duration::from_millis(max);
    options.connect_timeout = Duration::from_millis(connect);
    options
}

/// The waits between the attempts made so far.
fn gaps(world: &Arc<Mutex<World>>) -> Vec<u64> {
    let world = world.lock().unwrap();
    world.attempts.windows(2).map(|w| w[1] - w[0]).collect()
}

/// A call made now: how it ended, and how long the caller waited.
async fn call(client: &Client) -> (bool, u64) {
    let asked = Instant::now();
    let disconnected = matches!(client.status().await, Err(ClientError::Disconnected));
    (disconnected, asked.elapsed().as_millis() as u64)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn the_waits_between_attempts_double_to_the_limit_and_start_over_after_a_welcome() {
    // Nothing listening: 100 ms, doubling, never over a second.
    let (client, world) = start(options(100, 1000, 10_000), Engine::Away);
    sleep(Duration::from_millis(3550)).await;
    assert_eq!(gaps(&world), [100, 200, 400, 800, 1000, 1000]);
    // A call made between attempts is refused at once, not held.
    assert_eq!(call(&client).await, (true, 0));

    // The engine comes back for one connection and goes again: the wait
    // starts over from the least one.
    world.lock().unwrap().engine = Engine::WelcomesOnce;
    sleep(Duration::from_millis(2000)).await;
    assert_eq!(gaps(&world)[6..], [1000, 100, 200, 400]);
    drop(client);

    // An engine that accepts and says nothing costs the whole connect
    // limit each time, then the same doubling wait.
    let (client, world) = start(options(100, 1000, 10_000), Engine::Silent);
    sleep(Duration::from_millis(5000)).await;
    // A call made while it is being tried waits for that attempt only.
    assert_eq!(call(&client).await, (true, 5000));
    assert_eq!(call(&client).await, (true, 0));
    sleep(Duration::from_millis(35_000)).await;
    assert_eq!(gaps(&world), [10_100, 10_200, 10_400, 10_800]);
    drop(client);

    // A least wait set above the greatest: the greatest still holds.
    let (client, world) = start(options(3000, 1000, 10_000), Engine::Away);
    sleep(Duration::from_millis(3500)).await;
    assert_eq!(gaps(&world), [1000, 1000, 1000]);
    drop(client);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn the_last_handle_dropped_while_connecting_ends_the_attempt_at_once() {
    // A connection that never opens: the attempt holds `held` for as
    // long as it goes on.
    let held = Arc::new(());
    let attempt = Arc::downgrade(&held);
    let connector: Connector = Arc::new(move || {
        let held = held.clone();
        Box::pin(async move {
            let _held = held;
            std::future::pending().await
        })
    });
    let client = Client::start(
        &tokio::runtime::Handle::current(),
        connector,
        options(100, 1000, 3_600_000),
    );
    sleep(Duration::from_millis(5)).await;
    assert!(attempt.strong_count() > 1, "no attempt was under way");
    drop(client);
    sleep(Duration::from_millis(1)).await;
    assert_eq!(attempt.strong_count(), 0, "the attempt outlived the client");

    // An engine that accepted and has not welcomed yet: it sees the
    // connection close when the last handle goes, not an hour later.
    let (client, world) = start(options(100, 1000, 3_600_000), Engine::Silent);
    sleep(Duration::from_millis(5)).await;
    let mut engine = world
        .lock()
        .unwrap()
        .silent
        .pop()
        .expect("no attempt was made");
    let hello = read_frame(&mut engine).await.unwrap();
    assert!(hello.is_some(), "the client did not greet");
    // A call made meanwhile is waiting on the attempt; its caller leaves.
    let waiting = tokio::spawn({
        let client = client.clone();
        async move { client.status().await.map(drop) }
    });
    sleep(Duration::from_millis(5)).await;
    assert!(
        !waiting.is_finished(),
        "a call did not wait for the attempt"
    );
    let dropped = Instant::now();
    waiting.abort();
    let _ = waiting.await;
    drop(client);
    let closed = read_frame(&mut engine).await;
    assert!(matches!(closed, Ok(None)), "the engine read {closed:?}");
    assert!(
        dropped.elapsed() < Duration::from_secs(1),
        "closed after {:?}",
        dropped.elapsed()
    );
}
