// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a Capsule lives and where its engine listens.
//!
//! Pure functions, used by the engine to bind and by the window to connect,
//! so the two always compute the same path. Nothing here touches the disk.
//!
//! The engine listens in two places. The engine socket (or pipe) is for
//! apps: every call on it carries an app token. The window socket (or pipe)
//! is the window's alone: only there is a call without a token the shell's
//! (`docs/interfaces/apps.md`, "Who is the shell"). Both are the user's
//! only, and the client checks who serves either before it sends a byte.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Overrides the Capsule root. Must be an absolute path.
pub const ENV_CAPSULE_DIR: &str = "ISONOMIC_CAPSULE_DIR";

/// Longest socket path the engine binds or hands to a service. macOS limits
/// `sun_path` to 104 bytes including the terminator.
pub const SOCKET_PATH_MAX: usize = 103;

/// Longest name any socket, or its lock file, takes under the run directory.
pub const LONGEST_RUN_ENTRY: &str = "postgres/.s.PGSQL.5432.lock";

/// File name of the engine socket inside the run directory.
pub const ENGINE_SOCKET: &str = "engine.sock";

/// File name of the window socket inside the run directory.
pub const WINDOW_SOCKET: &str = "window.sock";

/// The per-user default root.
pub fn default_root(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Isonomic/Capsule")
    } else {
        home.join(".local/share/isonomic/capsule")
    }
}

/// Pick the root: an absolute override wins, else the default under `home`.
/// `None` when the override is relative or neither input is usable.
pub fn capsule_root(override_dir: Option<&OsStr>, home: Option<&Path>) -> Option<PathBuf> {
    match override_dir.map(Path::new) {
        Some(dir) if dir.is_absolute() => Some(dir.to_path_buf()),
        Some(_) => None,
        None => home.filter(|h| h.is_absolute()).map(default_root),
    }
}

/// Where sockets live: `<root>/run`, or a short per-user directory under
/// `/tmp` when the root is too deep for a socket path to fit.
pub fn run_dir(root: &Path, user_id: u32) -> PathBuf {
    let preferred = root.join("run");
    if preferred.join(LONGEST_RUN_ENTRY).as_os_str().len() <= SOCKET_PATH_MAX {
        preferred
    } else {
        PathBuf::from(format!("/tmp/isonomic-{user_id}-{:08x}", fnv1a(root)))
    }
}

/// The socket the engine's broker listens on for apps: a call on it
/// without a token is refused.
pub fn engine_socket(root: &Path, user_id: u32) -> PathBuf {
    run_dir(root, user_id).join(ENGINE_SOCKET)
}

/// The socket the engine's broker listens on for the window, next to
/// [`engine_socket`] and with the same permissions (the user's only). Only
/// the window connects here; a call on it without a token is the shell's.
pub fn window_socket(root: &Path, user_id: u32) -> PathBuf {
    run_dir(root, user_id).join(WINDOW_SOCKET)
}

/// Prefix of every engine pipe name on Windows.
pub const ENGINE_PIPE_PREFIX: &str = r"\\.\pipe\com.isonomic.engine-";

/// The named pipe the engine's broker listens on, on Windows, where it takes
/// the place of [`engine_socket`]. Pipes share one machine-wide namespace,
/// so the name carries a hash of the root: two Capsules never share a pipe.
/// The hash ignores ASCII case, as Windows paths do, reads `/` as `\`,
/// and ignores trailing separators, so `C:/Capsule/` and `C:\Capsule` name
/// the same pipe.
///
/// The engine creates the first instance with `first_pipe_instance`, so it
/// fails rather than join a pipe someone else made, rejects remote clients,
/// and limits the pipe's access to the user, as the Unix socket's
/// permissions do. Pure, like the rest of this module: it builds on every
/// platform.
pub fn engine_pipe(root: &Path) -> String {
    format!("{ENGINE_PIPE_PREFIX}{:08x}", pipe_key(root))
}

/// Prefix of every window pipe name on Windows.
pub const WINDOW_PIPE_PREFIX: &str = r"\\.\pipe\com.isonomic.window-";

/// The named pipe the engine's broker listens on for the window, on
/// Windows, where it takes the place of [`window_socket`]. Named from the
/// root as [`engine_pipe`] is, and made the same way: first instance only,
/// local clients only, the user's access only.
pub fn window_pipe(root: &Path) -> String {
    format!("{WINDOW_PIPE_PREFIX}{:08x}", pipe_key(root))
}

/// The hash of a root a pipe name carries, ignoring case, separator kind
/// and trailing separators.
fn pipe_key(root: &Path) -> u32 {
    let mut key: Vec<u8> = root
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .map(|b| {
            if *b == b'/' {
                b'\\'
            } else {
                b.to_ascii_lowercase()
            }
        })
        .collect();
    while key.len() > 1 && key.last() == Some(&b'\\') {
        key.pop();
    }
    fnv1a_bytes(&key)
}

/// Stable hash of the root, so two Capsules never share a short run directory.
fn fnv1a(path: &Path) -> u32 {
    fnv1a_bytes(path.as_os_str().as_encoded_bytes())
}

fn fnv1a_bytes(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in bytes {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_path_is_frozen() {
        // The engine and the window must agree on these forever.
        assert_eq!(
            engine_socket(Path::new("/c"), 501),
            Path::new("/c/run/engine.sock")
        );
        let deep = format!("/{}", "d".repeat(150));
        assert_eq!(
            engine_socket(Path::new(&deep), 501),
            Path::new("/tmp/isonomic-501-44e5f59e/engine.sock")
        );
    }

    #[test]
    fn the_pipe_name_is_frozen_and_its_own() {
        // The engine and the window must agree on this forever.
        let pipe = engine_pipe(Path::new(r"C:\Users\u\Capsule"));
        assert_eq!(pipe, engine_pipe(Path::new(r"c:\users\U\capsule")));
        assert_eq!(pipe, engine_pipe(Path::new("C:/Users/u/Capsule/")));
        assert_eq!(pipe, engine_pipe(Path::new(r"C:\Users\u\Capsule\\")));
        assert_eq!(pipe, r"\\.\pipe\com.isonomic.engine-efbc0708");
        assert_ne!(pipe, engine_pipe(Path::new(r"C:\Users\v\Capsule")));
    }

    #[test]
    fn the_window_socket_sits_beside_the_engine_socket_and_fits() {
        // The engine and the window must agree on these forever.
        assert_eq!(
            window_socket(Path::new("/c"), 501),
            Path::new("/c/run/window.sock")
        );
        for depth in [1, 60, 150] {
            let root = format!("/{}", "d".repeat(depth));
            let (window, engine) = (
                window_socket(Path::new(&root), 501),
                engine_socket(Path::new(&root), 501),
            );
            assert_eq!(window.parent(), engine.parent());
            assert_ne!(window, engine);
            assert!(window.as_os_str().len() <= SOCKET_PATH_MAX);
        }
        assert!(WINDOW_SOCKET.len() <= LONGEST_RUN_ENTRY.len());
        let deep = format!("/{}", "d".repeat(150));
        assert_eq!(
            window_socket(Path::new(&deep), 501),
            Path::new("/tmp/isonomic-501-44e5f59e/window.sock")
        );
    }

    #[test]
    fn the_window_pipe_is_frozen_and_not_the_engines() {
        let pipe = window_pipe(Path::new(r"C:\Users\u\Capsule"));
        assert_eq!(pipe, window_pipe(Path::new("c:/users/U/capsule/")));
        assert_eq!(pipe, r"\\.\pipe\com.isonomic.window-efbc0708");
        assert_ne!(pipe, engine_pipe(Path::new(r"C:\Users\u\Capsule")));
        assert_ne!(pipe, window_pipe(Path::new(r"C:\Users\v\Capsule")));
    }

    #[test]
    fn a_deep_root_gets_a_run_dir_that_fits_and_is_its_own() {
        let deep = format!("/{}", "d".repeat(150));
        let run = run_dir(Path::new(&deep), 7);
        assert!(run.join(LONGEST_RUN_ENTRY).as_os_str().len() <= SOCKET_PATH_MAX);
        assert_ne!(run, run_dir(Path::new(&format!("{deep}x")), 7));
        assert_ne!(run, run_dir(Path::new(&deep), 8));
    }

    #[test]
    fn the_root_is_the_override_or_the_default() {
        let home = Path::new("/home/u");
        assert_eq!(
            capsule_root(Some(OsStr::new("/data/x")), Some(home)),
            Some(PathBuf::from("/data/x"))
        );
        assert_eq!(capsule_root(None, Some(home)), Some(default_root(home)));
        assert_eq!(capsule_root(Some(OsStr::new("relative")), Some(home)), None);
        assert_eq!(capsule_root(None, None), None);
    }
}
