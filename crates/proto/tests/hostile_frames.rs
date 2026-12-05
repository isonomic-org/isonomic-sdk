// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Malformed, truncated and hostile frames, read the way the engine and the
//! client read them: through `io::read_frame` and the lenient decoders.
//! Each case says what a peer may rely on: an answer with the right id, a
//! clean error, no panic, no unbounded allocation, and no echo of input.

use isonomic_proto::frame::{self, FrameError};
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, decode_server, FromClient, FromServer};
use isonomic_proto::{Call, ClientMessage, ErrorCode, MAX_FRAME_BYTES};
use tokio::io::{AsyncRead, AsyncWriteExt, ReadBuf};

fn framed(body: &[u8]) -> Vec<u8> {
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(body);
    frame
}

async fn read_all(bytes: &[u8]) -> Result<Option<Vec<u8>>, FrameError> {
    let mut reader = bytes;
    read_frame(&mut reader).await
}

fn rejected(body: &[u8]) -> (u64, ErrorCode) {
    match decode_client(body) {
        FromClient::Rejected { id, error } => (id, error.code),
        other => panic!("expected a rejection, got {other:?}"),
    }
}

fn garbage(body: &[u8]) -> bool {
    matches!(decode_client(body), FromClient::Garbage(e) if e.code == ErrorCode::BadRequest)
}

fn nested(depth: usize) -> String {
    format!("{}{}", "[".repeat(depth), "]".repeat(depth))
}

#[tokio::test]
async fn a_close_inside_the_length_prefix_is_an_error_not_a_clean_close() {
    for cut in 1..4 {
        let frame = framed(b"{}");
        match read_all(&frame[..cut]).await {
            Err(FrameError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof),
            other => panic!("a {cut}-byte prefix read as {other:?}"),
        }
    }
    assert!(read_all(&[]).await.unwrap().is_none());
}

#[tokio::test]
async fn a_close_inside_the_body_is_an_error() {
    let frame = framed(br#"{"type":"hello","versions":[0],"client":"x"}"#);
    for cut in [4, 5, frame.len() - 1] {
        assert!(matches!(
            read_all(&frame[..cut]).await,
            Err(FrameError::Io(_))
        ));
    }
}

#[tokio::test]
async fn a_length_over_the_limit_is_refused_before_reading_the_body() {
    for len in [MAX_FRAME_BYTES as u32 + 1, u32::MAX] {
        // Only the prefix is there: a refusal that tried to read or
        // allocate the body would fail differently.
        match read_all(&len.to_be_bytes()).await {
            Err(FrameError::TooLarge(n)) => assert_eq!(n, len as usize),
            other => panic!("{len}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_frame_of_exactly_the_limit_is_read() {
    let body = vec![b' '; MAX_FRAME_BYTES];
    let body_read = read_all(&framed(&body)).await.unwrap().unwrap();
    assert_eq!(body_read.len(), MAX_FRAME_BYTES);
}

#[test]
fn encode_refuses_a_message_over_the_limit() {
    let message = ClientMessage::Hello {
        versions: vec![0],
        client: "x".repeat(MAX_FRAME_BYTES),
    };
    assert!(matches!(
        frame::encode(&message),
        Err(FrameError::TooLarge(_))
    ));
}

#[tokio::test]
async fn frames_split_into_single_bytes_reassemble_in_order() {
    let (mut writer, mut reader) = tokio::io::duplex(1);
    let messages: Vec<ClientMessage> = (1..=3)
        .map(|id| ClientMessage::Request {
            id,
            token: None,
            call: Call::SystemStatus,
        })
        .collect();
    let sent = messages.clone();
    let writing = tokio::spawn(async move {
        for message in &sent {
            write_message(&mut writer, message).await.unwrap();
        }
    });
    for message in &messages {
        let body = read_frame(&mut reader).await.unwrap().unwrap();
        assert!(matches!(decode_client(&body), FromClient::Message(m) if &m == message));
    }
    writing.await.unwrap();
    assert!(read_frame(&mut reader).await.unwrap().is_none());
}

#[tokio::test]
async fn a_garbage_frame_between_good_ones_keeps_the_stream_aligned() {
    let mut stream = Vec::new();
    stream.extend(framed(
        br#"{"type":"request","id":1,"method":"system.status"}"#,
    ));
    stream.extend(framed(b"\xff\xfe not json \x00"));
    stream.extend(framed(b""));
    stream.extend(framed(
        br#"{"type":"request","id":2,"method":"system.status"}"#,
    ));
    let (mut writer, mut reader) = tokio::io::duplex(64);
    tokio::spawn(async move { writer.write_all(&stream).await });
    let mut kinds = Vec::new();
    while let Some(body) = read_frame(&mut reader).await.unwrap() {
        kinds.push(match decode_client(&body) {
            FromClient::Message(ClientMessage::Request { id, .. }) => id,
            FromClient::Garbage(_) => 0,
            other => panic!("{other:?}"),
        });
    }
    assert_eq!(kinds, [1, 0, 0, 2]);
}

#[test]
fn bodies_that_are_not_json_objects_are_garbage() {
    let bodies: [&[u8]; 9] = [
        b"",
        b"null",
        b"42",
        b"\"request\"",
        br#"["request",1,"system.status"]"#,
        b"\xef\xbb\xbf{\"type\":\"hello\",\"versions\":[0],\"client\":\"x\"}",
        b"\xc3\x28",
        br#"{"type":"hello","versions":[0],"client":"x"} {}"#,
        b"{\"type\":\"request\",\"id\":1",
    ];
    for body in bodies {
        assert!(garbage(body), "{:?}", String::from_utf8_lossy(body));
    }
}

#[test]
fn a_request_id_that_is_not_a_u64_is_garbage() {
    for id in ["-1", "1.0", "18446744073709551616", "\"1\"", "null", "true"] {
        let body = format!(r#"{{"type":"request","id":{id},"method":"system.status"}}"#);
        assert!(garbage(body.as_bytes()), "{id}");
    }
}

#[test]
fn the_largest_id_is_answered_with_itself() {
    let body = format!(
        r#"{{"type":"request","id":{},"method":"no.such"}}"#,
        u64::MAX
    );
    assert_eq!(
        rejected(body.as_bytes()),
        (u64::MAX, ErrorCode::UnknownMethod)
    );
}

#[test]
fn a_request_naming_its_id_twice_is_garbage_not_answered_to_either() {
    let body = br#"{"type":"request","id":1,"id":2,"method":"system.status"}"#;
    assert!(garbage(body));
    let body = br#"{"type":"request","id":1,"method":"system.status","method":"no.such"}"#;
    assert!(garbage(body));
}

#[test]
fn params_nested_past_the_parser_limit_still_get_their_answer() {
    // The client can encode this, so the engine must answer its id, or the
    // caller waits for ever.
    let body = format!(
        r#"{{"type":"request","id":3,"method":"events.publish","params":{{"topic":"t","data":{}}}}}"#,
        nested(200_000)
    );
    assert!(body.len() <= MAX_FRAME_BYTES);
    assert_eq!(rejected(body.as_bytes()), (3, ErrorCode::BadRequest));
}

#[test]
fn a_number_out_of_range_in_params_still_gets_its_answer() {
    let body = br#"{"type":"request","id":4,"method":"events.publish","params":{"topic":"t","data":1e999}}"#;
    assert_eq!(rejected(body), (4, ErrorCode::BadRequest));
}

#[test]
fn a_lone_surrogate_in_params_still_gets_its_answer() {
    let body = br#"{"type":"request","id":5,"method":"system.logs","params":{"service":"\ud800"}}"#;
    assert_eq!(rejected(body), (5, ErrorCode::BadRequest));
}

#[test]
fn a_whole_frame_nested_to_the_frame_limit_does_not_overflow_the_stack() {
    let body = nested(MAX_FRAME_BYTES / 2);
    assert!(garbage(body.as_bytes()));
    assert!(matches!(decode_server(body.as_bytes()), FromServer::Skip));
    let object = format!(r#"{{"a":{}}}"#, nested(MAX_FRAME_BYTES / 2 - 4));
    assert!(garbage(object.as_bytes()));
}

#[test]
fn known_method_with_params_of_the_wrong_shape_is_bad_request() {
    for params in [r#"{}"#, "[1]", r#""x""#, r#"{"subscription":-5}"#] {
        let body = format!(
            r#"{{"type":"request","id":6,"method":"system.unsubscribe","params":{params}}}"#
        );
        assert_eq!(
            rejected(body.as_bytes()),
            (6, ErrorCode::BadRequest),
            "{params}"
        );
    }
}

#[test]
fn an_unknown_method_is_never_quoted_back() {
    let body = br#"{"type":"request","id":7,"method":"zebra.walrus.sentinel"}"#;
    let FromClient::Rejected { error, .. } = decode_client(body) else {
        panic!("not rejected");
    };
    assert_eq!(error.code, ErrorCode::UnknownMethod);
    assert!(!error.message.contains("zebra") && !error.message.contains("walrus"));
}

#[test]
fn a_server_response_too_deep_to_read_still_fails_its_call() {
    let body = format!(
        r#"{{"type":"response","id":9,"result":{{"logs":{{"lines":{}}}}}}}"#,
        nested(100_000)
    );
    assert!(matches!(
        decode_server(body.as_bytes()),
        FromServer::UnreadableResponse { id: 9 }
    ));
}

#[test]
fn unreadable_server_frames_other_than_responses_are_skipped() {
    let bodies: [&[u8]; 5] = [
        b"not json",
        br#"{"type":"event","subscription":1,"weather":{}}"#,
        br#"{"type":"response","result":{"status":{}}}"#,
        br#"["response",1]"#,
        br#"{"type":"telemetry","id":3}"#,
    ];
    for body in bodies {
        assert!(
            matches!(decode_server(body), FromServer::Skip),
            "{:?}",
            String::from_utf8_lossy(body)
        );
    }
}

/// A stream that gives its bytes a few at a time, and before each read
/// first reports an interrupted read, then that nothing is ready yet.
struct Flaky {
    bytes: Vec<u8>,
    at: usize,
    turn: usize,
}

impl AsyncRead for Flaky {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        self.turn += 1;
        match self.turn % 3 {
            1 => std::task::Poll::Ready(Err(std::io::ErrorKind::Interrupted.into())),
            2 => {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
            _ => {
                let step = (1 + self.turn % 5).min(buf.remaining());
                let end = (self.at + step).min(self.bytes.len());
                buf.put_slice(&self.bytes[self.at..end]);
                self.at = end;
                std::task::Poll::Ready(Ok(()))
            }
        }
    }
}

#[tokio::test]
async fn interrupted_and_short_reads_still_deliver_whole_frames() {
    let bodies: [&[u8]; 4] = [
        br#"{"type":"request","id":1,"method":"system.status"}"#,
        b"",
        &[b' '; 3000],
        br#"{"type":"request","id":2,"method":"system.status"}"#,
    ];
    let bytes: Vec<u8> = bodies.iter().flat_map(|body| framed(body)).collect();
    let mut reader = Flaky {
        bytes,
        at: 0,
        turn: 0,
    };
    for body in bodies {
        assert_eq!(read_frame(&mut reader).await.unwrap().unwrap(), body);
    }
    assert!(read_frame(&mut reader).await.unwrap().is_none());
    // Cut inside the last body: still an error, not a wait or a clean end.
    let mut cut = framed(bodies[0]);
    cut.truncate(cut.len() - 1);
    let mut reader = Flaky {
        bytes: cut,
        at: 0,
        turn: 0,
    };
    match read_frame(&mut reader).await {
        Err(FrameError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof),
        other => panic!("{other:?}"),
    }
}
