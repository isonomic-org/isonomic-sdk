// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The agent interface: the assistant's one main channel, its places read
//! a page at a time, and the capability that gates it.
//!
//! The checks only read. The first of them may make the main channel, as
//! any first `agent.*` call does.

use isonomic_proto::agent::{ChannelKind, Place, ThreadId};
use isonomic_proto::manifest::AgentAccess;
use isonomic_proto::{Capabilities, ErrorCode};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

/// Exactly one main channel, the same on every call and to every caller
/// that may read it; an app without the capability is refused.
pub async fn main_channel(target: Target) -> Outcome {
    let shell = target.shell.agent();
    let first = ok(shell.channels(true).await, "channels")?;
    let mains = first.iter().filter(|c| c.kind == ChannelKind::Main);
    let mains: Vec<_> = mains.collect();
    ensure(mains.len() == 1, || {
        format!("{} main channels: {first:?}", mains.len())
    })?;
    ensure(first[0].kind == ChannelKind::Main, || {
        "the main channel is not listed first".into()
    })?;
    ensure(!first[0].archived, || "the main channel is archived".into())?;
    let again = ok(shell.channels(true).await, "channels again")?;
    ensure(again == first, || {
        format!("a second call answered {again:?}")
    })?;
    let reader = Capabilities {
        agent: Some(AgentAccess::default()),
        ..Default::default()
    };
    let app = target.app(manifest("agent-reader", reader, &[])).await?;
    let seen = ok(app.agent().channels(true).await, "an app's channels")?;
    ensure(seen == first, || format!("the app saw {seen:?}"))?;
    let other = target
        .app(manifest("agent-none", Capabilities::default(), &[]))
        .await?;
    refused(
        other.agent().channels(false).await,
        ErrorCode::CapabilityDenied,
        "an app without the agent capability",
    )
}

/// The main channel reads as pages, oldest first in each, with `earlier`
/// only while older messages remain; an unknown place is `not_found`.
pub async fn messages(target: Target) -> Outcome {
    let shell = target.shell.agent();
    let main = ok(shell.main().await, "the main channel")?;
    let place = Place::Channel(main.id.clone());
    let page = ok(shell.messages(place.clone(), None, 2).await, "a page")?;
    ensure(page.items.len() <= 2, || {
        format!("a page of 2 held {}", page.items.len())
    })?;
    ensure(page.items.windows(2).all(|w| w[0].at <= w[1].at), || {
        "a page is not oldest first".into()
    })?;
    ensure(page.items.iter().all(|m| m.place == place), || {
        "a message from another place".into()
    })?;
    if let Some(earlier) = page.earlier.clone() {
        let older = ok(shell.messages(place, Some(earlier), 2).await, "older")?;
        let first = page.items.first().map(|m| m.id.clone());
        ensure(
            older.items.iter().all(|m| Some(&m.id) != first.as_ref()),
            || "an older page repeats a message".into(),
        )?;
    }
    let unknown = Place::Thread(ThreadId::from("th_conformance_none"));
    refused(
        shell.messages(unknown, None, 0).await,
        ErrorCode::NotFound,
        "an unknown thread",
    )
}
