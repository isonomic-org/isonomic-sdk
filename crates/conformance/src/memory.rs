// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory interface: what the window saves comes back revised and
//! resolvable and goes when forgotten, an app reaches only its own scope,
//! an app's writes need the person, changes reach a stream as the app's
//! grant is at each change, and the
//! engine never keeps a card number.
//!
//! Every check works in the scopes of its own test apps, never in the
//! person's, and forgets what it saved.

use std::time::Duration;

use isonomic_client::{AppClient, MemoryStream};
use isonomic_proto::manifest::MemoryAccess;
use isonomic_proto::memory::{
    ListMemories, MemoryChange, MemoryKind, MemoryOp, MemoryOrigin, Scope,
};
use isonomic_proto::{Capabilities, ErrorCode};

use crate::{ensure, manifest, ok, refused, Outcome, Target};

/// A test app with the memory capability, and its id.
async fn app(target: &Target, name: &str, user: bool) -> Result<(AppClient, String), String> {
    let capabilities = Capabilities {
        memory: Some(MemoryAccess { user }),
        ..Default::default()
    };
    let manifest = manifest(name, capabilities, &[]);
    let id = manifest.id.clone();
    Ok((target.app(manifest).await?, id))
}

fn in_scope(scope: Scope, query: Option<&str>) -> ListMemories {
    ListMemories {
        scope: Some(scope),
        query: query.map(str::to_string),
        ..Default::default()
    }
}

async fn next(stream: &mut MemoryStream, what: &str) -> Result<MemoryChange, String> {
    match tokio::time::timeout(Duration::from_secs(5), stream.next()).await {
        Ok(Some(change)) => Ok(change),
        Ok(None) => Err(format!("{what}: the stream ended")),
        Err(_) => Err(format!("{what}: no change within 5s")),
    }
}

/// Add, edit, list, resolve and forget, as the window, in a test app's
/// scope.
pub async fn round_trip(target: Target) -> Outcome {
    let (_, id) = app(&target, "memory-round-trip", false).await?;
    let memory = target.shell.memory();
    let scope = Scope::app(&id);
    let text = "Conformance likes quince jam";
    let saved = memory.add(scope.clone(), MemoryKind::Preference, text, None);
    let saved = ok(saved.await, "memory.add")?;
    ensure(saved.scope == scope && saved.revision == 1, || {
        format!("memory.add answered {saved:?}")
    })?;
    ensure(saved.origin == MemoryOrigin::Person, || {
        format!("the window's add has origin {:?}", saved.origin)
    })?;
    let again = memory.add(scope.clone(), MemoryKind::Preference, text, None);
    let again = ok(again.await, "memory.add of the same text")?;
    ensure(again.id == saved.id, || {
        "the same text made a second memory".into()
    })?;

    let edited = memory.edit(&saved.id, Some("Conformance likes fig jam"), None, None);
    let edited = ok(edited.await, "memory.edit")?;
    ensure(edited.revision == 2 && edited.hash != saved.hash, || {
        format!("memory.edit answered {edited:?}")
    })?;
    let detail = ok(memory.get(&saved.id).await, "memory.get")?;
    ensure(
        detail.revisions.len() == 2 && detail.memory == edited,
        || format!("memory.get answered {detail:?}"),
    )?;
    let found = memory.list(in_scope(scope.clone(), Some("fig jam")));
    let found = ok(found.await, "memory.list with a query")?;
    ensure(found.items.iter().any(|m| m.id == saved.id), || {
        "memory.list did not find the edited memory".into()
    })?;
    let old = ok(memory.resolve(&saved.reference()).await, "memory.resolve")?;
    ensure(old.text == text && !old.current, || {
        format!("resolving revision 1 answered {old:?}")
    })?;

    ok(memory.forget(&saved.id, None).await, "memory.forget")?;
    refused(
        memory.get(&saved.id).await,
        ErrorCode::NotFound,
        "memory.get after forget",
    )?;
    let gone = memory.resolve(&saved.reference()).await;
    refused(gone, ErrorCode::NotFound, "memory.resolve after forget")
}

/// An app reaches its own scope only, and the person's only when its
/// manifest asks.
pub async fn scoped(target: Target) -> Outcome {
    let (mine, mine_id) = app(&target, "memory-mine", false).await?;
    let (other, _) = app(&target, "memory-other", false).await?;
    let memory = target.shell.memory();
    let text = "Conformance keeps this to one app";
    let saved = memory.add(Scope::app(&mine_id), MemoryKind::Fact, text, None);
    let saved = ok(saved.await, "memory.add for an app")?;
    let outcome = async {
        let own = ok(mine.memory().list(ListMemories::default()).await, "list")?;
        ensure(own.items.iter().any(|m| m.id == saved.id), || {
            "an app does not see its own memory".into()
        })?;
        let theirs = ok(other.memory().list(ListMemories::default()).await, "list")?;
        ensure(theirs.items.iter().all(|m| m.id != saved.id), || {
            "an app sees another app's memory".into()
        })?;
        let get = other.memory().get(&saved.id).await;
        refused(get, ErrorCode::NotFound, "another app's memory.get")?;
        let resolve = other.memory().resolve(&saved.reference()).await;
        refused(resolve, ErrorCode::NotFound, "another app's memory.resolve")?;
        let named = other
            .memory()
            .list(in_scope(Scope::app(&mine_id), None))
            .await;
        refused(
            named,
            ErrorCode::CapabilityDenied,
            "naming another app's scope",
        )?;
        let user = other.memory().list(in_scope(Scope::user(), None)).await;
        refused(
            user,
            ErrorCode::CapabilityDenied,
            "the person's scope unasked",
        )?;
        Ok(())
    }
    .await;
    ok(memory.forget(&saved.id, None).await, "memory.forget")?;
    outcome
}

/// An app's write needs a token the window minted for it, spent once.
pub async fn needs_person(target: Target) -> Outcome {
    let (app, id) = app(&target, "memory-person", false).await?;
    let memory = app.memory();
    let text = "Conformance asked for this one";
    let unasked = memory.add(Scope::own(), MemoryKind::Fact, text, None).await;
    refused(
        unasked,
        ErrorCode::MissingUserAction,
        "memory.add without a token",
    )?;
    let shell = target.shell.memory();
    let token = ok(shell.user_action(&id).await, "memory.user_action")?;
    let add = memory.add(Scope::own(), MemoryKind::Fact, text, Some(&token));
    let saved = ok(add.await, "memory.add with the person's token")?;
    let spent = memory.forget(&saved.id, Some(&token)).await;
    let outcome = refused(spent, ErrorCode::MissingUserAction, "a spent token");
    ok(shell.forget(&saved.id, None).await, "memory.forget")?;
    outcome?;
    let left = ok(shell.list(in_scope(Scope::app(&id), None)).await, "list")?;
    ensure(left.items.is_empty(), || {
        "a refused write left a memory behind".into()
    })
}

/// A change in a scope reaches a stream on it as it happens.
pub async fn subscribe(target: Target) -> Outcome {
    let (_, id) = app(&target, "memory-stream", false).await?;
    let memory = target.shell.memory();
    let scope = Scope::app(&id);
    let stream = memory.subscribe(Some(scope.clone())).await;
    let mut stream = ok(stream, "memory.subscribe")?;
    let text = "Conformance watches this one";
    let saved = memory.add(scope.clone(), MemoryKind::Fact, text, None);
    let saved = ok(saved.await, "memory.add")?;
    let created = next(&mut stream, "after memory.add").await;
    ok(memory.forget(&saved.id, None).await, "memory.forget")?;
    let created = created?;
    ensure(
        created.op == MemoryOp::Created && created.id == saved.id,
        || format!("memory.add was streamed as {created:?}"),
    )?;
    let deleted = next(&mut stream, "after memory.forget").await?;
    ensure(
        deleted.op == MemoryOp::Deleted && deleted.memory.is_none(),
        || format!("memory.forget was streamed as {deleted:?}"),
    )
}

/// A card number is never kept, and the refusal does not repeat it.
pub async fn never_store(target: Target) -> Outcome {
    let (_, id) = app(&target, "memory-never", false).await?;
    let memory = target.shell.memory();
    let text = "Conformance card 4111 1111 1111 1111";
    let refusal = memory
        .add(Scope::app(&id), MemoryKind::Fact, text, None)
        .await;
    if let Err(isonomic_client::ClientError::Engine(error)) = &refusal {
        ensure(!error.message.contains("4111"), || {
            format!("the refusal repeats the number: {}", error.message)
        })?;
    }
    if let Ok(saved) = &refusal {
        let _ = memory.forget(&saved.id, None).await;
    }
    refused(refusal, ErrorCode::MemoryRefused, "a card number")
}

/// A stream follows the app's grant as it is at each change: granted again
/// without `memory`, the app's stream carries none of its scope's changes;
/// granted it back, the stream goes on.
pub async fn narrowed(target: Target) -> Outcome {
    let name = "memory-narrowed";
    let (chat, id) = app(&target, name, false).await?;
    let stream = chat.memory().subscribe(None).await;
    let mut stream = ok(stream, "memory.subscribe")?;
    let memory = target.shell.memory();
    let scope = Scope::app(&id);

    let without = manifest(name, Capabilities::default(), &[]);
    ok(target.shell.grant(without).await, "grant without memory")?;
    let hidden = memory.add(scope.clone(), MemoryKind::Fact, "Conformance hidden", None);
    let hidden = ok(hidden.await, "memory.add")?;
    app(&target, name, false).await?;
    let shown = memory.add(scope.clone(), MemoryKind::Fact, "Conformance shown", None);
    let shown = ok(shown.await, "memory.add")?;
    let first = next(&mut stream, "after the grant came back").await;
    ok(memory.forget(&hidden.id, None).await, "memory.forget")?;
    ok(memory.forget(&shown.id, None).await, "memory.forget")?;
    let first = first?;
    ensure(first.id == shown.id, || {
        format!("an app granted without memory was streamed {first:?}")
    })
}
