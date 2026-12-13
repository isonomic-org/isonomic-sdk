// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Frames and replies on one raw connection: a reply too large for a frame
//! fails its own request alone, and many requests in flight are each
//! answered under their own id. Also the status subscription and
//! embeddings, which these use to get replies of a chosen size.
//!
//! An engine under test needs a default embeddings model it can run: the
//! checks call `models.embed` without naming one.

use std::collections::HashMap;

use isonomic_client::BoxedStream;
use isonomic_proto::manifest::ModelAccess;
use isonomic_proto::{
    Call, Capabilities, ClientMessage, ErrorCode, Outcome as Answer, Reply, ServerMessage,
    MAX_FRAME_BYTES,
};

use crate::wire::{greeted, next, send, still_answers};
use crate::{ensure, manifest, ok, refused, Outcome, Target};

/// Send `call` as the shell under `id`.
async fn request(stream: &mut BoxedStream, id: u64, call: Call) -> Outcome {
    let message = ClientMessage::Request {
        id,
        token: None,
        call,
    };
    send(stream, &message).await
}

/// The next response, with its id.
async fn response(stream: &mut BoxedStream) -> Result<(u64, Answer), String> {
    match next(stream).await? {
        ServerMessage::Response { id, outcome } => Ok((id, outcome)),
        other => Err(format!("expected a response, got {other:?}")),
    }
}

fn embed(count: usize) -> Call {
    Call::ModelsEmbed {
        model: None,
        input: vec!["x".to_string(); count],
    }
}

/// "A reply that does not fit is answered with the error `too_large`, the
/// request's own id" and the frames after it still go
/// (`docs/versioning.md`, "Messages over the frame limit"). The reply is an
/// embedding of many short inputs, sized from one vector, so the call is
/// small and its answer is over the limit.
pub async fn oversize_reply(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    request(&mut stream, 1, embed(1)).await?;
    let one = match response(&mut stream).await? {
        (1, Answer::Result(Reply::Embeddings { vectors, .. })) if vectors.len() == 1 => {
            vectors.into_iter().next().unwrap_or_default()
        }
        other => return Err(format!("models.embed of one input answered {other:?}")),
    };
    let per = serde_json::to_vec(&one).map_err(|e| e.to_string())?.len() + 1;
    let count = MAX_FRAME_BYTES * 3 / 2 / per + 1;
    // Each input is `"x",` on the wire: the call itself must fit.
    ensure(count * 4 < MAX_FRAME_BYTES / 2, || {
        format!("a vector of {per} bytes is too small to fill a frame from one call")
    })?;
    request(&mut stream, 2, embed(count)).await?;
    match response(&mut stream).await? {
        (2, Answer::Error(error)) if error.code == ErrorCode::TooLarge => {}
        (id, Answer::Error(error)) => {
            return Err(format!(
                "{count} vectors: request {id} answered {:?} ({})",
                error.code, error.message
            ))
        }
        (id, Answer::Result(_)) => {
            return Err(format!("{count} vectors: request {id} got a whole reply"))
        }
    }
    still_answers(&mut stream, 3).await?;
    request(&mut stream, 4, embed(2)).await?;
    match response(&mut stream).await? {
        (4, Answer::Result(Reply::Embeddings { vectors, .. })) if vectors.len() == 2 => Ok(()),
        other => Err(format!("an embedding after the oversize one: {other:?}")),
    }
}

/// What request `index` of the burst asks, and the reply it must get.
fn burst_call(index: usize) -> Call {
    match index % 3 {
        0 => Call::SystemStatus,
        1 => embed(index + 1),
        _ => Call::BlobsInfo {
            handle: format!("conformance-none-{index}"),
        },
    }
}

fn answers(index: usize, answer: &Answer) -> bool {
    match (index % 3, answer) {
        (0, Answer::Result(Reply::Status(_))) => true,
        (1, Answer::Result(Reply::Embeddings { vectors, .. })) => vectors.len() == index + 1,
        (2, Answer::Error(error)) => error.code == ErrorCode::UnknownBlob,
        _ => false,
    }
}

/// Requests sent together, before any answer is read, are each answered
/// once, under the request's own id (`docs/versioning.md`): replies may
/// finish in any order, so each is matched by id and checked against what
/// its request asked (a status, an embedding of that many inputs, or
/// `unknown_blob`).
pub async fn in_flight(target: Target) -> Outcome {
    const COUNT: usize = 24;
    const FIRST: u64 = 100;
    let mut stream = greeted(&target).await?;
    for index in 0..COUNT {
        request(&mut stream, FIRST + index as u64, burst_call(index)).await?;
    }
    let mut seen: HashMap<u64, Answer> = HashMap::new();
    while seen.len() < COUNT {
        let (id, answer) = response(&mut stream).await?;
        let index = id.checked_sub(FIRST).map(|i| i as usize);
        ensure(index.is_some_and(|i| i < COUNT), || {
            format!("a response for request {id}, which was never sent")
        })?;
        ensure(!seen.contains_key(&id), || {
            format!("request {id} answered twice")
        })?;
        seen.insert(id, answer);
    }
    for (id, answer) in &seen {
        let index = (id - FIRST) as usize;
        ensure(answers(index, answer), || {
            format!("request {id} got another request's answer: {answer:?}")
        })?;
    }
    still_answers(&mut stream, FIRST + COUNT as u64).await
}

/// `system.subscribe` answers `subscribed` with a snapshot; the
/// subscription ends on `system.unsubscribe`, and a second unsubscribe is
/// `unknown_subscription` (`docs/interfaces/system.md`).
pub async fn system_subscribe(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    request(&mut stream, 1, Call::SystemSubscribe).await?;
    let subscription = match response(&mut stream).await? {
        (1, Answer::Result(Reply::Subscribed { subscription, .. })) => subscription,
        other => return Err(format!("system.subscribe answered {other:?}")),
    };
    let unsubscribe = Call::SystemUnsubscribe { subscription };
    request(&mut stream, 2, unsubscribe.clone()).await?;
    match response(&mut stream).await? {
        (2, Answer::Result(Reply::Unsubscribed {})) => {}
        other => return Err(format!("system.unsubscribe answered {other:?}")),
    }
    request(&mut stream, 3, unsubscribe).await?;
    match response(&mut stream).await? {
        (3, Answer::Error(error)) if error.code == ErrorCode::UnknownSubscription => Ok(()),
        other => Err(format!("a second system.unsubscribe answered {other:?}")),
    }
}

/// `models.embed` gives "one [vector] per input, in order", names the model
/// chosen when none is named, and refuses a model outside the app's
/// manifest with `capability_denied` (`docs/interfaces/models.md`). The
/// interface does not say a model gives the same text the same vector, so
/// the order is checked by count only.
pub async fn models_embed(target: Target) -> Outcome {
    let shell = target.shell.call(Call::ModelsEmbed {
        model: None,
        input: vec!["first".into(), "second".into(), "first".into()],
    });
    let (model, vectors) = match ok(shell.await, "models.embed")? {
        Reply::Embeddings { model, vectors } => (model, vectors),
        other => return Err(format!("models.embed answered {other:?}")),
    };
    ensure(!model.trim().is_empty(), || {
        "models.embed did not name the model it chose".into()
    })?;
    ensure(vectors.len() == 3, || {
        format!("3 inputs, {} vectors", vectors.len())
    })?;
    let width = vectors[0].len();
    ensure(
        width > 0 && vectors.iter().all(|v| v.len() == width),
        || "the vectors differ in length, or are empty".into(),
    )?;
    let capabilities = Capabilities {
        models: Some(ModelAccess {
            ids: vec![model.clone()],
            ..Default::default()
        }),
        ..Default::default()
    };
    let app = target
        .app(manifest("models-embed", capabilities, &[]))
        .await?;
    let named = app.models().embed(Some(&model), vec!["one".into()]).await;
    let named = ok(named, "an app's models.embed of its own model")?;
    ensure(named.len() == 1, || {
        format!("1 input, {} vectors", named.len())
    })?;
    let other = app
        .models()
        .embed(Some("conformance-other"), vec!["one".into()])
        .await;
    refused(
        other,
        ErrorCode::CapabilityDenied,
        "an app's models.embed of a model outside its manifest",
    )
}
