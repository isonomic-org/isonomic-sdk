// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The connection under hostile or unusual traffic: the largest id, many
//! requests before any answer, a frame split into single bytes, params
//! nested past a parser's limit, a request that names its id twice (in
//! plain text or with an escaped key), an empty frame, a token that is
//! not text, a request as large as a frame can be, and a number too large
//! for its field.

use std::collections::BTreeSet;

use isonomic_proto::{
    Call, ClientMessage, ErrorCode, Outcome as Outcome_, Reply, ServerMessage, MAX_FRAME_BYTES,
};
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
/// once, under their own id, whatever the order, and each answer is the
/// answer to its own request: the status for an even id, the profile for
/// an odd one. An engine that hands one request's answer to another
/// answers every id and is still wrong.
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
            ServerMessage::Response { id, outcome } => {
                ensure((100..100 + COUNT).contains(&id), || {
                    format!("an answer for id {id}, which was never sent")
                })?;
                ensure(answered.insert(id), || format!("id {id} answered twice"))?;
                let own = match &outcome {
                    Outcome_::Result(Reply::Status(_)) => id % 2 == 0,
                    Outcome_::Result(Reply::Profile(_)) => id % 2 == 1,
                    _ => false,
                };
                ensure(own, || {
                    format!("id {id} was answered with {outcome:?}, not its own answer")
                })?;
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

/// A frame of no bytes is a bad frame like any other: `bad_request` with
/// id 0, each time, and the connection goes on.
pub async fn empty_frame(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    for _ in 0..3 {
        send_raw(&mut stream, b"").await?;
        expect_error(&mut stream, 0, ErrorCode::BadRequest).await?;
    }
    still_answers(&mut stream, 51).await
}

/// A key spelled with escapes is the same key: `"id"` is `id`. A
/// request naming its id once each way names it twice, and is a bad
/// frame, never answered under either id.
pub async fn escaped_id(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    let body = br#"{"type":"request","id":61,"\u0069d":62,"method":"system.status"}"#;
    send_raw(&mut stream, body).await?;
    expect_error(&mut stream, 0, ErrorCode::BadRequest).await?;
    let body = br#"{"type":"request","\u0069d":63,"method":"no.such_method"}"#;
    send_raw(&mut stream, body).await?;
    expect_error(&mut stream, 63, ErrorCode::UnknownMethod).await?;
    still_answers(&mut stream, 64).await
}

/// A token that is not text, `null` included, is no token the engine
/// issued, and not the absence of one either: the request is refused under its id with
/// `bad_request`, never run as the shell's.
pub async fn token_type(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    let tokens = [
        (71, "7"),
        (72, "true"),
        (73, r#"["t"]"#),
        (74, "{}"),
        (76, "null"),
    ];
    for (id, token) in tokens {
        let body =
            format!(r#"{{"type":"request","id":{id},"token":{token},"method":"system.status"}}"#);
        send_raw(&mut stream, body.as_bytes()).await?;
        expect_error(&mut stream, id, ErrorCode::BadRequest).await?;
    }
    still_answers(&mut stream, 75).await
}

/// A request exactly as large as a frame may be, nearly all of it a name
/// the engine does not know, is answered under its id. An answer that
/// quoted the name whole would not fit a frame: the caller must hear
/// back all the same, and the connection goes on.
pub async fn frame_sized_name(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    let request = |handle: String| ClientMessage::Request {
        id: 81,
        token: None,
        call: Call::BlobsInfo { handle },
    };
    let envelope = serde_json::to_vec(&request(String::new())).map_err(|e| e.to_string())?;
    let name = "n".repeat(MAX_FRAME_BYTES - envelope.len());
    send(&mut stream, &request(name)).await?;
    match next(&mut stream).await? {
        ServerMessage::Response { id: 81, .. } => {}
        other => return Err(format!("expected an answer for id 81, got {other:?}")),
    }
    still_answers(&mut stream, 82).await
}

/// A number past the range of a 32-bit float, in a field that is one, is
/// no number the field can hold: the request is refused under its id with
/// `bad_request`. Read as it stands it would be an infinity, a
/// temperature nobody sent.
pub async fn float_range(target: Target) -> Outcome {
    let mut stream = greeted(&target).await?;
    for (id, temperature) in [(91, "1e39"), (92, "-3.5e38"), (93, "1e308")] {
        let body = format!(
            r#"{{"type":"request","id":{id},"method":"models.stream","params":{{"messages":[],"temperature":{temperature}}}}}"#
        );
        send_raw(&mut stream, body.as_bytes()).await?;
        expect_error(&mut stream, id, ErrorCode::BadRequest).await?;
    }
    still_answers(&mut stream, 94).await
}
