// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `blobs` interface: store bytes, get a handle, read them back. Large
//! blobs are split into chunks here, so callers pass and receive whole
//! byte vectors.

use isonomic_proto::blobs::CHUNK_BYTES;
use isonomic_proto::{BlobInfo, Bytes, Call, Reply, Token};

use crate::{Client, ClientError};

/// `info` if it says all `size` bytes are stored: `put` must not hand back
/// a handle to a blob the engine holds only part of.
fn stored(info: BlobInfo, size: u64) -> Result<BlobInfo, ClientError> {
    match info.size == size && info.written == size {
        true => Ok(info),
        false => Err(ClientError::UnexpectedReply),
    }
}

/// Blob calls, made as the shell or under an app's token.
#[derive(Clone)]
pub struct Blobs {
    client: Client,
    token: Option<Token>,
}

impl Blobs {
    pub(crate) fn new(client: Client, token: Option<Token>) -> Self {
        Self { client, token }
    }

    async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        self.client.send(self.token.clone(), call, None).await
    }

    async fn info_of(&self, call: Call) -> Result<BlobInfo, ClientError> {
        match self.call(call).await? {
            Reply::Blob(info) => Ok(info),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    /// Store `bytes` and return its handle and size. One call when it fits
    /// in a chunk; otherwise a create and one write per chunk, in order.
    pub async fn put(&self, content_type: &str, bytes: &[u8]) -> Result<BlobInfo, ClientError> {
        let content_type = content_type.to_string();
        if bytes.len() as u64 <= CHUNK_BYTES {
            let data = Bytes(bytes.to_vec());
            let info = self.info_of(Call::BlobsPut { content_type, data }).await?;
            return stored(info, bytes.len() as u64);
        }
        let size = bytes.len() as u64;
        let mut info = self
            .info_of(Call::BlobsCreate { content_type, size })
            .await?;
        for (index, chunk) in bytes.chunks(CHUNK_BYTES as usize).enumerate() {
            let call = Call::BlobsWrite {
                handle: info.handle.clone(),
                offset: index as u64 * CHUNK_BYTES,
                data: Bytes(chunk.to_vec()),
            };
            let written = index as u64 * CHUNK_BYTES + chunk.len() as u64;
            let next = self.info_of(call).await?;
            // An engine that acknowledges another blob, or fewer bytes
            // than were sent, has not stored this one.
            if next.handle != info.handle || next.written != written {
                return Err(ClientError::UnexpectedReply);
            }
            info = next;
        }
        stored(info, size)
    }

    /// Read a whole blob, chunk by chunk.
    pub async fn get(&self, handle: &str) -> Result<(BlobInfo, Vec<u8>), ClientError> {
        let mut bytes = Vec::new();
        let mut size: Option<u64> = None;
        loop {
            let call = Call::BlobsGet {
                handle: handle.to_string(),
                offset: bytes.len() as u64,
                length: None,
            };
            let Reply::BlobData { info, offset, data } = self.call(call).await? else {
                return Err(ClientError::UnexpectedReply);
            };
            // An engine that ignores `offset`, answers about another blob
            // or one it holds only part of, changes the size between
            // chunks, or overruns the blob would corrupt it: refuse rather
            // than return the wrong bytes.
            let end = (bytes.len() as u64).checked_add(data.0.len() as u64);
            let same = info.handle == handle
                && info.complete()
                && size.replace(info.size).is_none_or(|size| size == info.size);
            if offset != bytes.len() as u64 || !same || end.is_none_or(|end| end > info.size) {
                return Err(ClientError::UnexpectedReply);
            }
            let progressed = !data.0.is_empty();
            bytes.extend_from_slice(&data.0);
            if bytes.len() as u64 >= info.size {
                return Ok((info, bytes));
            }
            // A chunk with nothing in it before the end would repeat for
            // ever, and what there is so far is not the blob.
            if !progressed {
                return Err(ClientError::UnexpectedReply);
            }
        }
    }

    pub async fn info(&self, handle: &str) -> Result<BlobInfo, ClientError> {
        let call = Call::BlobsInfo {
            handle: handle.to_string(),
        };
        // An answer about another blob is not this blob's.
        match self.info_of(call).await? {
            info if info.handle == handle => Ok(info),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub async fn delete(&self, handle: &str) -> Result<(), ClientError> {
        let handle = handle.to_string();
        match self.call(Call::BlobsDelete { handle }).await? {
            Reply::Deleted {} => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}
