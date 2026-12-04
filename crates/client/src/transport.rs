// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! How the client reaches the engine on each platform: a Unix socket on
//! macOS and Linux, a named pipe on Windows. Both sides compute the address
//! with `isonomic_proto::locate`.

use std::sync::Arc;

#[cfg(windows)]
use std::ffi::OsString;
#[cfg(unix)]
use std::path::PathBuf;

use crate::{BoxedStream, Connector};

/// Connect to the engine's Unix socket.
#[cfg(unix)]
pub fn unix_connector(socket: impl Into<PathBuf>) -> Connector {
    let socket = socket.into();
    Arc::new(move || {
        let socket = socket.clone();
        Box::pin(async move {
            let stream = tokio::net::UnixStream::connect(socket).await?;
            Ok(Box::new(stream) as BoxedStream)
        })
    })
}

/// Connect to the engine's named pipe, as `isonomic_proto::locate::engine_pipe`
/// names it.
///
/// A pipe whose every instance is taken answers busy until the engine opens
/// the next one; the connector waits briefly and tries again rather than
/// counting that as the engine being away. A pipe that does not exist fails
/// at once, and the client's reconnect backoff takes over.
#[cfg(windows)]
pub fn pipe_connector(name: impl Into<OsString>) -> Connector {
    use std::time::Duration;
    use tokio::net::windows::named_pipe::ClientOptions;

    /// `ERROR_PIPE_BUSY` from the Win32 API.
    const PIPE_BUSY: i32 = 231;
    const BUSY_WAIT: Duration = Duration::from_millis(20);
    const BUSY_TRIES: u32 = 50;

    let name = name.into();
    Arc::new(move || {
        let name = name.clone();
        Box::pin(async move {
            let mut tries = 0;
            loop {
                match ClientOptions::new().open(&name) {
                    Ok(pipe) => return Ok(Box::new(pipe) as BoxedStream),
                    Err(e) if e.raw_os_error() == Some(PIPE_BUSY) && tries < BUSY_TRIES => {
                        tries += 1;
                        tokio::time::sleep(BUSY_WAIT).await;
                    }
                    Err(e) => return Err(e),
                }
            }
        })
    })
}
