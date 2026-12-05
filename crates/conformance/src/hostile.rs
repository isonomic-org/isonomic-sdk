// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The connection under hostile or unusual traffic: the largest id, many
//! requests before any answer, a frame split into single bytes, params
//! nested past a parser's limit, and a request that names its id twice.

use std::collections::BTreeSet;

use isonomic_proto::{Call, ClientMessage, ErrorCode, ServerMessage};
use tokio::io::AsyncWriteExt;

use crate::wire::{expect_error, greeted, next, send, send_raw, still_answers};
use crate::{ensure, Outcome, Target};

/// A request with id `u64::MAX` is answered with that id.
pub async fn large_id(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    let body = format!(
        r#"{{"type":"request","id":{},"method":"no.such_method"}}"#,
        u64::MAX
    );
    send_raw(&mut stream, body.as_bytes()).await?;
    expect_error(&mut stream, u64::MAX, ErrorCode::UnknownMethod).await?;
    still_answers(&mut stream, 1).await
}

/// Many requests written before any answer is read are each answered
/// once, under their own id, whatever the order.
pub async fn pipelined(target: Target) -> Outcome {
    const COUNT: u64 = 32;
    let mut stream = greeted(&target).await?;
    for id in 100..100 + COUNT {
        let call = if id % 2 == 0 {
            Call::SystemStatus
        } else {
            Call::SystemProfile
        };
        let request = ClientMessage::Request {
            id,
            token: None,
            call,
        };
        send(&mut stream, &request).await?;
    }
    let mut answered = BTreeSet::new();
    while answered.len() < COUNT as usize {
        match next(&mut stream).await? {
            ServerMessage::Response { id, .. } => {
                ensure((100..100 + COUNT).contains(&id), || {
                    format!("an answer for id {id}, which was never sent")
                })?;
                ensure(answered.insert(id), || format!("id {id} answered twice"))?;
            }
            other => return Err(format!("expected answers, got {other:?}")),
        }
    }
    Ok(())
}

/// A request written one byte at a time is read as one frame.
pub async fn split_frame(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    let body = br#"{"type":"request","id":21,"method":"no.such_method"}"#;
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(body);
    for byte in frame {
        stream
            .write_all(&[byte])
            .await
            .map_err(|e| format!("write: {e}"))?;
        stream.flush().await.map_err(|e| format!("write: {e}"))?;
        tokio::task::yield_now().await;
    }
    expect_error(&mut stream, 21, ErrorCode::UnknownMethod).await?;
    still_answers(&mut stream, 22).await
}

/// Params nested deeper than a JSON parser goes still get an answer under
/// the request's id: a client can encode them, and its caller must not be
/// left waiting.
pub async fn deep_params(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    let depth = 10_000;
    let body = format!(
        r#"{{"type":"request","id":31,"method":"events.publish","params":{{"topic":"conformance.deep","data":{}{}}}}}"#,
        "[".repeat(depth),
        "]".repeat(depth)
    );
    send_raw(&mut stream, body.as_bytes()).await?;
    match next(&mut stream).await? {
        ServerMessage::Response { id: 31, .. } => {}
        other => return Err(format!("expected an answer for id 31, got {other:?}")),
    }
    still_answers(&mut stream, 32).await
}

/// A request that names `id` twice is not answered under either id: it is
/// a bad frame, answered with id 0.
pub async fn ambiguous_id(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    let body = br#"{"type":"request","id":41,"id":42,"method":"system.status"}"#;
    send_raw(&mut stream, body).await?;
    expect_error(&mut stream, 0, ErrorCode::BadRequest).await?;
    still_answers(&mut stream, 43).await
}
