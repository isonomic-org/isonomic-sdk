// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The assistant's places through `agent.*`: one main channel from the
//! first call, threads by channel, messages a page at a time, and the
//! capability that gates it.

use isonomic_client::ClientError;
use isonomic_proto::agent::{
    AgentSessionId, Author, Body, Channel, ChannelId, ChannelKind, Message, MessageId, PersonId,
    Place, Thread, ThreadId, ThreadKind, ThreadState, Trust, MAX_PAGE,
};
use isonomic_proto::manifest::AgentAccess;
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::{TestEngine, MAIN_CHANNEL};

fn app(id: &str, agent: bool) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Agent".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            agent: agent.then(AgentAccess::default),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> ErrorCode {
    match result {
        Err(ClientError::Engine(error)) => error.code,
        other => panic!("expected an engine error, got {other:?}"),
    }
}

fn main_place() -> Place {
    Place::Channel(ChannelId::from(MAIN_CHANNEL))
}

fn message(n: usize, place: Place, text: String) -> Message {
    Message {
        id: MessageId(format!("ms_{n:026}")),
        author: match n % 2 {
            0 => Author::Person(PersonId::from("pe_1")),
            _ => Author::Assistant(AgentSessionId::from("se_1")),
        },
        trust: match n % 2 {
            0 => Trust::Principal,
            _ => Trust::Peer,
        },
        place,
        body: Body::Text(text),
        at: 1_700_000_000_000 + n as i64,
        edited: None,
        reply_to: None,
        chips: vec![],
        outputs: vec![],
    }
}

#[tokio::test]
async fn a_fresh_engine_has_exactly_one_main_channel() {
    let engine = TestEngine::new();
    assert!(engine.agent().channels().is_empty(), "made on first call");
    let agent = engine.client().agent();
    let channels = agent.channels(false).await.unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0].kind, ChannelKind::Main);
    let again = agent.channels(true).await.unwrap();
    assert_eq!(again, channels, "a second call makes no second main");
    assert_eq!(agent.main().await.unwrap().id.as_str(), MAIN_CHANNEL);
    let page = agent.messages(main_place(), None, 0).await.unwrap();
    assert!(page.items.is_empty() && page.earlier.is_none());
}

#[tokio::test]
async fn archived_channels_only_when_asked() {
    let engine = TestEngine::new();
    let trips = Channel {
        id: ChannelId::from("ch_trips"),
        name: "Trips".into(),
        topic: Some("Travel".into()),
        instructions: None,
        kind: ChannelKind::Subject,
        created_at: 1_700_000_100_000,
        archived: true,
    };
    engine.agent().add_channel(trips.clone());
    let agent = engine.client().agent();
    let open = agent.channels(false).await.unwrap();
    assert_eq!(open.len(), 1, "{open:?}");
    let all = agent.channels(true).await.unwrap();
    assert_eq!(all[0].kind, ChannelKind::Main, "main first");
    assert_eq!(all[1], trips);
}

#[tokio::test]
async fn threads_by_channel() {
    let engine = TestEngine::new();
    let main = engine.agent().main();
    let root = message(0, main_place(), "Book the train".into());
    engine.agent().add_message(root.clone());
    let thread = Thread {
        id: ThreadId::from("th_1"),
        channel: main.id.clone(),
        root: root.id,
        title: "Book the train".into(),
        task: None,
        kind: ThreadKind::Work,
        state: ThreadState::Working,
        resolved: false,
    };
    engine.agent().add_thread(thread.clone());
    let agent = engine.client().agent();
    assert_eq!(agent.threads(&main.id).await.unwrap(), vec![thread]);
    let none = agent.threads(&ChannelId::from("ch_missing")).await;
    assert_eq!(code(none), ErrorCode::NotFound);
    let in_thread = Place::Thread(ThreadId::from("th_1"));
    engine
        .agent()
        .add_message(message(1, in_thread.clone(), "On it".into()));
    let page = agent.messages(in_thread, None, 0).await.unwrap();
    assert_eq!(page.items.len(), 1);
    let gone = agent.messages(Place::Thread(ThreadId::from("th_2")), None, 0);
    assert_eq!(code(gone.await), ErrorCode::NotFound);
}

#[tokio::test]
async fn messages_page_back_from_the_newest() {
    let engine = TestEngine::new();
    engine.agent().main();
    for n in 0..120 {
        engine
            .agent()
            .add_message(message(n, main_place(), format!("line {n}")));
    }
    let agent = engine.client().agent();
    let first = agent.messages(main_place(), None, 0).await.unwrap();
    assert_eq!(first.items.len(), 50, "the default page");
    assert_eq!(first.items[0].id, message(70, main_place(), "".into()).id);
    assert_eq!(first.items[49].at, 1_700_000_000_119, "newest last");
    let before = first.earlier.clone().expect("older remain");
    let second = agent
        .messages(main_place(), Some(before), 60)
        .await
        .unwrap();
    assert_eq!(second.items.len(), 60);
    let last = agent
        .messages(main_place(), second.earlier.clone(), MAX_PAGE + 5)
        .await
        .unwrap();
    assert_eq!(last.items.len(), 10);
    assert_eq!(last.earlier, None, "nothing older");
    let unknown = Some(MessageId::from("ms_nope"));
    let wrong = agent.messages(main_place(), unknown, 0).await;
    assert_eq!(code(wrong), ErrorCode::NotFound);
}

#[tokio::test]
async fn a_page_stops_before_it_would_pass_a_frame() {
    let engine = TestEngine::new();
    engine.agent().main();
    let big = "x".repeat(200 * 1024);
    for n in 0..8 {
        engine
            .agent()
            .add_message(message(n, main_place(), big.clone()));
    }
    let agent = engine.client().agent();
    let page = agent.messages(main_place(), None, 0).await.unwrap();
    assert!(
        page.items.len() < 8 && !page.items.is_empty(),
        "{}",
        page.items.len()
    );
    assert_eq!(page.items.last().unwrap().at, 1_700_000_000_007);
    let rest = agent.messages(main_place(), page.earlier, 0).await.unwrap();
    assert_eq!(rest.items.len() + page.items.len(), 8, "every message once");
    assert_eq!(rest.earlier, None);
}

#[tokio::test]
async fn only_an_app_with_the_capability_reads_it() {
    let engine = TestEngine::new();
    let with = engine.app_client(&app("com.isonomic.agent", true));
    let channels = with.agent().channels(false).await.unwrap();
    assert_eq!(channels.len(), 1);
    let without = engine.app_client(&app("com.isonomic.notes", false));
    let denied = without.agent().channels(false).await;
    assert_eq!(code(denied), ErrorCode::CapabilityDenied);
    let page = without.agent().messages(main_place(), None, 0).await;
    assert_eq!(code(page), ErrorCode::CapabilityDenied);
}
