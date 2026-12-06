// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Agent sessions with many callers at once: a stream resumed from every
//! point of a log, inputs racing into one session from several
//! connections, and a purge racing the streams and the senders.

use std::collections::HashSet;
use std::time::Duration;

use isonomic_client::{AppClient, ClientError, SessionStream, SessionUpdate};
use isonomic_proto::agents::schema::Event;
use isonomic_proto::agents::{EndReason, ListSessions, SessionId};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;

const CHAT: &str = "com.isonomic.chat";
const LIMIT: Duration = Duration::from_secs(10);

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Agents app".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess::default()),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn app(engine: &TestEngine, id: &str) -> AppClient {
    engine.client().scoped(engine.grant(&manifest(id)))
}

/// The sequence numbers a stream delivers until it has `last`, with any
/// gap it names as a panic.
async fn seqs_until(stream: &mut SessionStream, last: u64) -> Vec<u64> {
    let mut seen = Vec::new();
    while seen.last() != Some(&last) {
        let next = tokio::time::timeout(LIMIT, stream.next()).await;
        match next.expect("no event in time").expect("the stream ended") {
            SessionUpdate::Event(event) => seen.push(event.seq),
            SessionUpdate::Delta(_) => {}
            other => panic!("{other:?} after {seen:?}"),
        }
    }
    seen
}

/// Nothing durable arrives on `stream` for a short while.
async fn quiet(stream: &mut SessionStream) {
    loop {
        match tokio::time::timeout(Duration::from_millis(60), stream.next()).await {
            Err(_) => return,
            Ok(Some(SessionUpdate::Delta(_))) => {}
            Ok(other) => panic!("expected nothing, got {other:?}"),
        }
    }
}

/// A stream opened after every sequence number of a three-turn log, and
/// after the last one: it carries exactly the durable events behind that
/// number, in order, none twice and no gap, and then the events of the
/// next turn as they are stored. Opened from the end, it carries nothing
/// until that turn.
#[tokio::test]
async fn a_stream_resumed_from_any_point_carries_exactly_the_events_after_it() {
    let engine = TestEngine::new();
    let agents = app(&engine, CHAT).agents();
    let session = agents.create("test").await.unwrap();
    for text in ["One", "Two", "Three"] {
        agents.send_text(&session, text).await.unwrap();
    }
    let last = engine.agents().log(&session).last().unwrap().seq;
    assert!(last >= 9, "three turns make a log worth resuming: {last}");
    let mut streams = Vec::new();
    for from in 0..=last {
        let mut stream = agents.subscribe(&session, from).await.unwrap();
        if from < last {
            let seen = seqs_until(&mut stream, last).await;
            assert_eq!(seen, (from + 1..=last).collect::<Vec<_>>(), "from {from}");
        }
        quiet(&mut stream).await;
        assert_eq!(stream.last_seq(), last, "from {from}");
        streams.push(stream);
    }
    agents.send_text(&session, "Four").await.unwrap();
    let newest = engine.agents().log(&session).last().unwrap().seq;
    assert!(newest > last);
    for (from, stream) in streams.iter_mut().enumerate() {
        let seen = seqs_until(stream, newest).await;
        assert_eq!(seen, (last + 1..=newest).collect::<Vec<_>>(), "from {from}");
    }
}

/// Eight callers on four connections each send five inputs into one
/// session at the same moment, while one stream reads from the start and
/// another joins part way. Every send is taken, the log's sequence
/// numbers run from one without a hole, each input is stored once, and
/// both streams carry every event once in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn inputs_racing_into_one_session_are_each_stored_once_in_one_order() {
    let engine = TestEngine::new();
    let first = app(&engine, CHAT);
    let session = first.agents().create("test").await.unwrap();
    let mut early = first.agents().subscribe(&session, 0).await.unwrap();
    let connections: Vec<AppClient> = (0..4).map(|_| app(&engine, CHAT)).collect();
    let mut senders = Vec::new();
    for caller in 0..8 {
        let agents = connections[caller % 4].agents();
        let session = session.clone();
        senders.push(tokio::spawn(async move {
            for n in 0..5 {
                let text = format!("input {caller}-{n}");
                agents.send_text(&session, &text).await.expect("a send");
                tokio::task::yield_now().await;
            }
        }));
    }
    let joined = engine.agents().log(&session).last().map_or(0, |e| e.seq);
    let mut late = connections[3]
        .agents()
        .subscribe(&session, joined)
        .await
        .unwrap();
    for sender in senders {
        sender.await.unwrap();
    }
    let log = engine.agents().log(&session);
    let seqs: Vec<u64> = log.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, (1..=log.len() as u64).collect::<Vec<_>>());
    let text = format!("{log:?}");
    for caller in 0..8 {
        for n in 0..5 {
            let input = format!("input {caller}-{n}");
            let stored = log.iter().filter(|e| {
                matches!(&e.event, Event::User(_)) && format!("{e:?}").contains(&input)
            });
            assert_eq!(stored.count(), 1, "{input} in {}", text.len());
        }
    }
    let last = log.len() as u64;
    assert_eq!(
        seqs_until(&mut early, last).await,
        (1..=last).collect::<Vec<_>>()
    );
    assert_eq!(
        seqs_until(&mut late, last).await,
        (joined + 1..=last).collect::<Vec<_>>()
    );
}

/// How a stream ended: the reason it gave, or `None` when it just closed.
async fn ending(mut stream: SessionStream) -> Option<EndReason> {
    let read = async {
        let mut last = None;
        while let Some(update) = stream.next().await {
            last = Some(update);
        }
        last
    };
    match tokio::time::timeout(LIMIT, read).await {
        Ok(Some(SessionUpdate::Ended(reason))) => Some(reason),
        Ok(other) => panic!("the stream closed without an ending: {other:?}"),
        Err(_) => panic!("a stream of a purged session never ended"),
    }
}

/// One app's sessions are purged while six callers send into them, three
/// streams read them, and two callers go on creating sessions. Every
/// stream of a session that was there ends as purged; a send is taken or
/// answers `not_found`, never anything else; afterwards each session made
/// is either whole (it opens and is listed) or gone from both; and
/// another app's session and stream are untouched throughout.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_racing_senders_and_streams_ends_each_stream_and_leaves_no_half_session() {
    let engine = TestEngine::new();
    let other = app(&engine, "com.isonomic.notes").agents();
    let kept = other.create("test").await.unwrap();
    let mut kept_stream = other.subscribe(&kept, 0).await.unwrap();
    for round in 0..12 {
        let chat = app(&engine, CHAT);
        let agents = chat.agents();
        let mut sessions = Vec::new();
        let mut streams = Vec::new();
        for _ in 0..3 {
            let session = agents.create("test").await.unwrap();
            streams.push(agents.subscribe(&session, 0).await.unwrap());
            sessions.push(session);
        }
        let mut senders = Vec::new();
        for caller in 0..6 {
            let agents = app(&engine, CHAT).agents();
            let session = sessions[caller % 3].clone();
            senders.push(tokio::spawn(async move {
                let mut taken = 0;
                for n in 0..6 {
                    match agents.send_text(&session, &format!("{caller}-{n}")).await {
                        Ok(_) => taken += 1,
                        Err(ClientError::Engine(e)) if e.code == ErrorCode::NotFound => {}
                        other => panic!("a send answered {other:?}"),
                    }
                    tokio::task::yield_now().await;
                }
                taken
            }));
        }
        let mut makers = Vec::new();
        for _ in 0..2 {
            let agents = app(&engine, CHAT).agents();
            makers.push(tokio::spawn(async move {
                let mut made = Vec::new();
                for _ in 0..4 {
                    made.push(agents.create("test").await.expect("a session"));
                    tokio::task::yield_now().await;
                }
                made
            }));
        }
        for _ in 0..round % 4 {
            tokio::task::yield_now().await;
        }
        let report = agents.purge(None).await.unwrap();
        assert!(report.sessions >= 3, "round {round}: {report:?}");
        for sender in senders {
            sender.await.unwrap();
        }
        for stream in streams {
            assert_eq!(ending(stream).await, Some(EndReason::Purged));
        }
        let mut made: Vec<SessionId> = sessions.clone();
        for maker in makers {
            made.extend(maker.await.unwrap());
        }
        let (listed, _) = agents.list(ListSessions::default()).await.unwrap();
        let listed: HashSet<String> = listed.iter().map(|s| s.id.to_string()).collect();
        for session in &made {
            match agents.open(session).await {
                Ok(_) => assert!(listed.contains(&session.to_string()), "open, not listed"),
                Err(ClientError::Engine(e)) if e.code == ErrorCode::NotFound => {
                    assert!(!listed.contains(&session.to_string()), "listed, not open");
                    assert!(
                        engine.agents().log(session).is_empty(),
                        "events left behind"
                    );
                }
                other => panic!("round {round}: {other:?}"),
            }
        }
        for session in &sessions {
            let gone = agents.open(session).await;
            assert!(gone.is_err(), "round {round}: a purged session opens");
        }
        agents.purge(None).await.unwrap();
    }
    other.send_text(&kept, "Still mine").await.unwrap();
    let last = engine.agents().log(&kept).last().unwrap().seq;
    let seen = seqs_until(&mut kept_stream, last).await;
    assert_eq!(seen, (1..=last).collect::<Vec<_>>());
}

/// A hundred and thirty sessions, some archived, read back a page at a
/// time with pages of one, seven, fifty, the default and more than there
/// are: following each cursor to the end gives every session exactly
/// once, no page is larger than asked, the archived filter splits them
/// cleanly, and a page asked for while more sessions are being made
/// still repeats none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pages_of_any_size_cover_every_session_exactly_once() {
    let engine = TestEngine::new();
    let agents = app(&engine, CHAT).agents();
    let mut made = HashSet::new();
    let mut archived = HashSet::new();
    for n in 0..130 {
        let session = agents.create("test").await.unwrap();
        if n % 5 == 0 {
            agents.archive(&session, true).await.unwrap();
            archived.insert(session.to_string());
        }
        made.insert(session.to_string());
    }
    let walk = |limit: u32, only: Option<bool>| {
        let agents = agents.clone();
        async move {
            let (mut seen, mut cursor, mut pages) = (Vec::new(), None, 0);
            loop {
                let filter = ListSessions {
                    archived: only,
                    cursor: cursor.take(),
                    limit,
                    ..Default::default()
                };
                let (page, next) = agents.list(filter).await.unwrap();
                let most = if limit == 0 { 50 } else { limit as usize };
                assert!(page.len() <= most, "a page of {} for {limit}", page.len());
                seen.extend(page.iter().map(|s| s.id.to_string()));
                pages += 1;
                assert!(pages <= 200, "the cursor of limit {limit} never ends");
                match next {
                    Some(next) => {
                        assert!(!page.is_empty(), "an empty page with a cursor");
                        cursor = Some(next);
                    }
                    None => return seen,
                }
            }
        }
    };
    for limit in [1, 7, 50, 0, 129, 130, 131, 1000, u32::MAX] {
        let seen = walk(limit, None).await;
        let distinct: HashSet<String> = seen.iter().cloned().collect();
        assert_eq!(
            seen.len(),
            distinct.len(),
            "limit {limit} repeats a session"
        );
        assert_eq!(distinct, made, "limit {limit}");
        let kept: HashSet<String> = walk(limit, Some(true)).await.into_iter().collect();
        assert_eq!(kept, archived, "limit {limit}, archived");
        let live = walk(limit, Some(false)).await;
        assert_eq!(live.len(), made.len() - archived.len(), "limit {limit}");
        assert!(live.iter().all(|id| !archived.contains(id)));
    }
    // Sessions made while a caller pages: none is listed twice, and all
    // that were there when the paging began are listed.
    let maker = {
        let agents = app(&engine, CHAT).agents();
        tokio::spawn(async move {
            for _ in 0..40 {
                agents.create("test").await.unwrap();
                tokio::task::yield_now().await;
            }
        })
    };
    let seen = walk(3, None).await;
    maker.await.unwrap();
    let distinct: HashSet<String> = seen.iter().cloned().collect();
    assert_eq!(seen.len(), distinct.len(), "a session listed twice");
    assert!(
        made.is_subset(&distinct),
        "a session there all along is missed"
    );
}
