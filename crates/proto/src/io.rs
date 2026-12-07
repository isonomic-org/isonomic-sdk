// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Async frame reading and writing over any byte stream. One implementation
//! for the engine and the client.

use serde::de::DeserializeOwned;
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::frame::{self, FrameError};

/// Read one frame's body without decoding it, so a caller can decode
/// leniently (see [`crate::lenient`]). `Ok(None)` means the peer closed the
/// connection cleanly between frames; a close part way through a frame,
/// its length prefix included, is an `UnexpectedEof` error.
pub async fn read_frame<R>(reader: &mut R) -> Result<Option<Vec<u8>>, FrameError>
where
    R: AsyncRead + Unpin,
{
    // A close before the first byte is clean; a close inside the prefix
    // is a truncated frame, and says so.
    let mut prefix = [0u8; 4];
    let mut filled = 0;
    while filled < prefix.len() {
        match reader.read(&mut prefix[filled..]).await {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "the connection closed inside a frame's length prefix",
                )
                .into())
            }
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    let mut body = vec![0u8; frame::body_len(prefix)?];
    reader.read_exact(&mut body).await?;
    Ok(Some(body))
}

/// Read one message. `Ok(None)` means the peer closed the connection cleanly
/// between frames.
pub async fn read_message<R, T>(reader: &mut R) -> Result<Option<T>, FrameError>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    match read_frame(reader).await? {
        Some(body) => frame::decode(&body).map(Some),
        None => Ok(None),
    }
}

/// Write one message and flush it.
pub async fn write_message<W, T>(writer: &mut W, message: &T) -> Result<(), FrameError>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    writer.write_all(&frame::encode(message)?).await?;
    writer.flush().await?;
    Ok(())
}
