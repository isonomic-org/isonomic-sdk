// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The client's reassembly of a chunked blob, against a minimal engine of
//! its own: an honest one, one that stops short of the size, and one that
//! ignores `offset`.

use std::sync::Arc;
use std::time::Duration;

use isonomic_client::{BoxedStream, Client, ClientError, Connector, Options};
use isonomic_proto::blobs::CHUNK_BYTES;
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::lenient::{decode_client, FromClient};
use isonomic_proto::{
    BlobInfo, Bytes, Call, ClientMessage, Outcome, Reply, ServerMessage, PROTOCOL_VERSION,
};

const SIZE: usize = 2 * CHUNK_BYTES as usize + 100;

fn body() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

#[derive(Clone, Copy)]
enum Fault {
    None,
    /// Answers with no bytes once past the first chunk.
    Short,
    /// Answers every read from offset 0.
    IgnoresOffset,
    /// Answers with the offset asked for but always a whole chunk from 0,
    /// so the last read runs past the size.
    MislabelsOffset,
}

fn info() -> BlobInfo {
    serde_json::from_value(serde_json::json!({
        "handle": "blob-1", "content_type": "application/pdf",
        "size": SIZE, "written": SIZE
    }))
    .unwrap()
}

/// An engine that serves one complete blob, with `fault` in its reads.
fn engine(fault: Fault) -> Connector {
    Arc::new(move || {
        Box::pin(async move {
            let (client_side, engine_side) = tokio::io::duplex(4 << 20);
            tokio::spawn(async move {
                let (mut reader, mut writer) = tokio::io::split(engine_side);
                while let Ok(Some(frame)) = read_frame(&mut reader).await {
                    let answer = match decode_client(&frame) {
                        FromClient::Message(ClientMessage::Hello { .. }) => {
                            ServerMessage::Welcome {
                                version: PROTOCOL_VERSION,
                                engine: "fake".into(),
                                schema: None,
                            }
                        }
                        FromClient::Message(ClientMessage::Request {
                            id,
                            call: Call::BlobsGet { offset, .. },
                            ..
                        }) => {
                            let (said, from) = match fault {
                                Fault::None | Fault::Short => (offset, offset),
                                Fault::IgnoresOffset => (0, 0),
                                Fault::MislabelsOffset => (offset, 0),
                            };
                            let start = from as usize;
                            let mut end = (start + CHUNK_BYTES as usize).min(SIZE);
                            if matches!(fault, Fault::Short) && start > 0 {
                                end = start;
                            }
                            let reply = Reply::BlobData {
                                info: info(),
                                offset: said,
                                data: Bytes(body()[start..end].to_vec()),
                            };
                            ServerMessage::Response {
                                id,
                                outcome: Outcome::Result(reply),
                            }
                        }
                        _ => continue,
                    };
                    if write_message(&mut writer, &answer).await.is_err() {
                        return;
                    }
                }
            });
            Ok(Box::new(client_side) as BoxedStream)
        })
    })
}

async fn read(fault: Fault) -> Result<(BlobInfo, Vec<u8>), ClientError> {
    let client = Client::start(
        &tokio::runtime::Handle::current(),
        engine(fault),
        Options::new("blob-chunks"),
    );
    let mut live = client.live();
    tokio::time::timeout(Duration::from_secs(5), live.wait_for(|l| l.connected))
        .await
        .expect("connected within 5 s")
        .unwrap();
    drop(live);
    client.blobs().get("blob-1").await
}

fn refused(result: Result<(BlobInfo, Vec<u8>), ClientError>) {
    match result {
        Err(ClientError::UnexpectedReply) => {}
        Ok((info, bytes)) => panic!("returned {} of {} bytes", bytes.len(), info.size),
        Err(other) => panic!("expected UnexpectedReply, got {other:?}"),
    }
}

#[tokio::test]
async fn a_blob_comes_back_whole_from_its_chunks() {
    let (info, bytes) = read(Fault::None).await.unwrap();
    assert_eq!(info.size, SIZE as u64);
    assert!(bytes == body(), "the bytes read back differ");
}

#[tokio::test]
async fn a_read_that_stops_short_of_the_size_is_refused() {
    refused(read(Fault::Short).await);
}

#[tokio::test]
async fn an_engine_that_ignores_offset_is_refused() {
    refused(read(Fault::IgnoresOffset).await);
}

#[tokio::test]
async fn a_chunk_that_runs_past_the_size_is_refused() {
    refused(read(Fault::MislabelsOffset).await);
}
