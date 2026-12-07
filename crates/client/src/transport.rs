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
///
/// A capsule root too deep for a socket path puts the socket under
/// `/tmp`, in a directory anyone can make before the engine does
/// (`isonomic_proto::locate::run_dir`). So, as for the pipe below, the
/// connector checks before a byte is sent that the process serving the
/// socket runs as this user, and refuses the connection
/// (`PermissionDenied`) when it does not.
#[cfg(unix)]
pub fn unix_connector(socket: impl Into<PathBuf>) -> Connector {
    let socket = socket.into();
    Arc::new(move || {
        let socket = socket.clone();
        Box::pin(async move {
            let stream = tokio::net::UnixStream::connect(socket).await?;
            unix_peer::check(&stream)?;
            Ok(Box::new(stream) as BoxedStream)
        })
    })
}

/// Who serves a Unix socket.
#[cfg(unix)]
mod unix_peer {
    use std::io;
    use tokio::net::UnixStream;

    /// Fails unless the other end of `stream` runs as this user.
    pub(super) fn check(stream: &UnixStream) -> io::Result<()> {
        // Both ends of a pair made here are this process, so the peer of
        // one end is this user: the user id without a system call of
        // this crate's own.
        let (here, _there) = UnixStream::pair()?;
        same_user(stream.peer_cred()?.uid(), here.peer_cred()?.uid())
    }

    pub(super) fn same_user(server: u32, this: u32) -> io::Result<()> {
        if server == this {
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the engine socket is served by another user",
        ))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// A socket served by this process passes; one served by any
        /// other user id, the administrator's included, is refused as
        /// `PermissionDenied` in words that name no user. Only a socket
        /// pair is made: nothing listens and nothing touches a path.
        #[tokio::test]
        async fn a_socket_served_by_another_user_is_refused_before_a_byte_is_sent() {
            let (ours, theirs) = UnixStream::pair().unwrap();
            check(&ours).expect("this user's own socket");
            check(&theirs).expect("either end");
            let this = ours.peer_cred().unwrap().uid();
            same_user(this, this).unwrap();
            for other in [0, 1, this.wrapping_add(1), this ^ 0x8000_0000, u32::MAX] {
                if other == this {
                    continue;
                }
                let refused = same_user(other, this).unwrap_err();
                assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
                let text = refused.to_string();
                assert!(!text.chars().any(|c| c.is_ascii_digit()), "{text}");
            }
            // Nothing was written to either end by the check.
            assert!(theirs.try_read(&mut [0u8; 8]).is_err());
        }
    }
}

/// Connect to the engine's named pipe, as `isonomic_proto::locate::engine_pipe`
/// names it.
///
/// A pipe whose every instance is taken answers busy until the engine opens
/// the next one; the connector waits briefly and tries again rather than
/// counting that as the engine being away. A pipe that does not exist fails
/// at once, and the client's reconnect backoff takes over.
///
/// Pipe names are machine-wide, so anyone can create this one before the
/// engine does. Before a byte is sent, and so before any token, the
/// connector checks that the process serving the pipe runs as this user,
/// and refuses the connection (`PermissionDenied`) when it does not. The
/// client opens the pipe at identification level, so the server can learn
/// who connected but cannot act as them.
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
                    Ok(pipe) => {
                        same_user::check(std::os::windows::io::AsRawHandle::as_raw_handle(&pipe))?;
                        return Ok(Box::new(pipe) as BoxedStream);
                    }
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

/// Whether a pipe is served by a process of the current user.
#[cfg(windows)]
mod same_user {
    use std::io;
    use std::os::windows::io::RawHandle;
    use std::ptr;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        EqualSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// A handle this module opened, closed on drop.
    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the handle was opened here and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// `Ok` when the server end of `pipe` runs as the current user.
    pub(super) fn check(pipe: RawHandle) -> io::Result<()> {
        let mut pid = 0u32;
        // SAFETY: `pipe` is a live client pipe handle owned by the caller.
        if unsafe { GetNamedPipeServerProcessId(pipe as HANDLE, &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: plain call; a null result is handled.
        let server = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if server.is_null() {
            return Err(refused(io::Error::last_os_error()));
        }
        let server = Owned(server);
        let theirs = user_of(server.0).map_err(refused)?;
        // SAFETY: the pseudo-handle for this process needs no closing.
        let ours = user_of(unsafe { GetCurrentProcess() })?;
        // SAFETY: both buffers hold a `TOKEN_USER` whose SID lies inside them.
        if unsafe { EqualSid(sid(&theirs), sid(&ours)) } == 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the engine pipe is served by another user",
            ));
        }
        Ok(())
    }

    fn refused(cause: io::Error) -> io::Error {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("cannot tell who serves the engine pipe: {cause}"),
        )
    }

    /// The process's `TOKEN_USER`, in a buffer aligned for it.
    fn user_of(process: HANDLE) -> io::Result<Vec<u64>> {
        let mut token: HANDLE = ptr::null_mut();
        // SAFETY: `process` is a live process handle; `token` is written.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = Owned(token);
        let mut len = 0u32;
        // SAFETY: a size query with no buffer; it fails and sets `len`.
        unsafe { GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut len) };
        if (len as usize) < size_of::<TOKEN_USER>() {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        // SAFETY: `buf` holds at least `len` bytes, aligned for `TOKEN_USER`.
        let ok = unsafe {
            GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), len, &mut len)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(buf)
    }

    /// # Safety
    /// `buf` must hold a `TOKEN_USER` written by `GetTokenInformation`.
    unsafe fn sid(buf: &[u64]) -> *mut core::ffi::c_void {
        // SAFETY: per the contract, the buffer starts with a `TOKEN_USER`.
        unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::windows::named_pipe::ServerOptions;

    #[tokio::test]
    async fn a_pipe_served_by_this_user_connects_and_carries_bytes() {
        let name = isonomic_proto::locate::engine_pipe(std::path::Path::new(
            &std::env::temp_dir().join(format!("pipe-test-{}", std::process::id())),
        ));
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&name)
            .unwrap();
        let serve = tokio::spawn(async move {
            server.connect().await.unwrap();
            let mut server = server;
            let mut byte = [0u8; 1];
            server.read_exact(&mut byte).await.unwrap();
            server.write_all(&byte).await.unwrap();
        });
        let mut stream = (super::pipe_connector(name))().await.unwrap();
        stream.write_all(&[7]).await.unwrap();
        let mut back = [0u8; 1];
        stream.read_exact(&mut back).await.unwrap();
        assert_eq!(back, [7]);
        serve.await.unwrap();
    }

    #[tokio::test]
    async fn a_missing_pipe_fails_at_once() {
        let name = isonomic_proto::locate::engine_pipe(std::path::Path::new(r"C:\no-such-capsule"));
        assert!((super::pipe_connector(name))().await.is_err());
    }
}
