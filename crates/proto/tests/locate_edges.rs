// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Edge cases of where the engine listens: the Unix socket path and the
//! Windows pipe name. The engine binds and the window connects with the
//! same functions, so two spellings of one Capsule root must give one
//! address, and every address must fit the platform's limits.

use std::path::{Path, PathBuf};

use isonomic_proto::locate::{
    engine_pipe, engine_socket, run_dir, ENGINE_PIPE_PREFIX, LONGEST_RUN_ENTRY, SOCKET_PATH_MAX,
};
use proptest::prelude::*;

fn deep(len: usize) -> String {
    format!("/{}", "d".repeat(len))
}

#[test]
fn a_deep_root_names_one_socket_however_it_is_spelled() {
    let root = deep(150);
    let socket = engine_socket(Path::new(&root), 501);
    for spelling in [
        format!("{root}/"),
        format!("{root}//"),
        format!("/{root}"),
        format!("{root}/."),
    ] {
        assert_eq!(
            engine_socket(Path::new(&spelling), 501),
            socket,
            "{spelling}"
        );
    }
}

#[test]
fn a_shallow_root_names_one_socket_however_it_is_spelled() {
    let socket = engine_socket(Path::new("/c"), 501);
    assert_eq!(engine_socket(Path::new("/c/"), 501), socket);
    assert_eq!(engine_socket(Path::new("//c//"), 501), socket);
}

#[test]
fn the_run_dir_switches_to_tmp_exactly_at_the_socket_limit() {
    // `<root>/run/<longest entry>` is root + 5 + the entry's length.
    let fits = SOCKET_PATH_MAX - "/run/".len() - LONGEST_RUN_ENTRY.len();
    let at_limit = deep(fits - 1);
    assert_eq!(
        run_dir(Path::new(&at_limit), 1),
        Path::new(&at_limit).join("run")
    );
    let over = deep(fits);
    assert!(run_dir(Path::new(&over), 1).starts_with("/tmp"));
}

#[test]
fn a_canonical_windows_root_names_the_same_pipe_as_the_plain_one() {
    // `std::fs::canonicalize` gives the verbatim form on Windows.
    let pipe = engine_pipe(Path::new(r"C:\Users\u\Capsule"));
    assert_eq!(pipe, r"\\.\pipe\com.isonomic.engine-efbc0708");
    assert_eq!(pipe, engine_pipe(Path::new(r"\\?\C:\Users\u\Capsule")));
    assert_eq!(pipe, engine_pipe(Path::new(r"\\?\c:\users\u\capsule\")));
    let share = engine_pipe(Path::new(r"\\server\share\Capsule"));
    assert_eq!(
        share,
        engine_pipe(Path::new(r"\\?\UNC\server\share\Capsule"))
    );
    assert_eq!(
        share,
        engine_pipe(Path::new(r"\\?\unc\server\share\Capsule"))
    );
    assert_ne!(share, pipe);
}

#[test]
fn pipe_names_stay_distinct_for_distinct_roots() {
    let roots = [
        r"C:\a",
        r"C:\b",
        r"D:\a",
        r"C:\a\b",
        r"\\server\a",
        r"C:\a b",
        r"C:\a.b",
    ];
    let mut names: Vec<String> = roots.iter().map(|r| engine_pipe(Path::new(r))).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), roots.len());
}

/// Windows ignores case beyond ASCII too: `Ä` and `ä` are one directory.
/// The hash folds ASCII only, so these roots get two pipes, and an engine
/// and a window that spell the root differently do not meet.
#[test]
#[ignore = "known bug, tests/catalog/test-failures.md, proto.locate.pipe_non_ascii_case"]
fn pipe_names_ignore_case_beyond_ascii() {
    assert_eq!(
        engine_pipe(Path::new(r"C:\Users\Ärzte\Capsule")),
        engine_pipe(Path::new(r"C:\Users\ärzte\Capsule"))
    );
}

proptest! {
    #[test]
    fn every_socket_and_run_entry_fits_the_limit(
        parts in prop::collection::vec("[A-Za-z0-9 ._-]{1,40}", 1..12),
        user in any::<u32>(),
    ) {
        let root: PathBuf = std::iter::once("/".to_string()).chain(parts).collect();
        let run = run_dir(&root, user);
        prop_assert!(run.join(LONGEST_RUN_ENTRY).as_os_str().len() <= SOCKET_PATH_MAX);
        prop_assert!(engine_socket(&root, user).as_os_str().len() <= SOCKET_PATH_MAX);
        prop_assert!(run.is_absolute());
    }

    #[test]
    fn every_pipe_name_is_the_prefix_and_eight_hex_digits(root in ".{0,80}") {
        let name = engine_pipe(Path::new(&root));
        let hash = name.strip_prefix(ENGINE_PIPE_PREFIX).unwrap();
        prop_assert_eq!(hash.len(), 8);
        prop_assert!(hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[test]
    fn pipe_names_ignore_ascii_case_separators_and_trailing_slashes(
        parts in prop::collection::vec("[A-Za-z0-9 ._-]{1,12}", 1..6),
        trailing in 0usize..3,
    ) {
        let plain = format!(r"C:\{}", parts.join(r"\"));
        let other = format!("c:/{}{}", parts.join("/").to_ascii_uppercase(), "/".repeat(trailing));
        prop_assert_eq!(engine_pipe(Path::new(&plain)), engine_pipe(Path::new(&other)));
    }
}
