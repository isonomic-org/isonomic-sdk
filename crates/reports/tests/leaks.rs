// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Attempts to get typed text, a folder name or a repeated id past the
//! report rules: quote marks that do not pair the way they read, a
//! database line that imitates a severity, a backtrace from a machine
//! whose paths use the other separator, and ids made on many threads.

use std::collections::HashSet;

use isonomic_reports::backtrace::{frames, short_path};
use isonomic_reports::filter::{any_log, database_log};
use isonomic_reports::id::{derived_id, is_id, new_id, report_id};
use isonomic_reports::scrub::{line, message, REMOVED};
use proptest::prelude::*;

/// What the person typed. No scrubbed text may contain it.
const TYPED: &str = "quokkasentinel";

#[test]
fn an_apostrophe_or_an_escaped_mark_does_not_put_a_quoted_value_outside_its_pair() {
    let texts = [
        // An apostrophe before a quoted value pairs with its opening mark.
        format!("it's '{TYPED}'"),
        format!("can't insert value '{TYPED}' into trips"),
        format!("don't use '{TYPED}' or 'x', I can't"),
        format!("couldn't open \"my sister's {TYPED}.txt\""),
        // A mark escaped inside the value, as `{:?}` prints it.
        format!("bad input: {:?}", format!("say \"{TYPED}\" twice")),
        format!("ParseError({:?})", format!("\"{TYPED}\"")),
        format!("Err({:?})", format!("it's \"{TYPED}\" in '{TYPED}'")),
        format!("key \"a\\\\\" then \"{TYPED}\""),
        // Both kinds, each inside the other.
        format!("'a \"{TYPED}\" b' and \"c '{TYPED}' d\""),
    ];
    for text in texts {
        let scrubbed = line(&text, None);
        assert!(!scrubbed.contains(TYPED), "{text}\n  left {scrubbed}");
        assert!(scrubbed.contains(REMOVED), "{scrubbed}");
    }
    // One mark alone quotes nothing, and stays.
    assert_eq!(line("it's 5\" wide", None), "it's 5\" wide");
}

#[test]
fn a_statement_line_that_imitates_a_severity_is_dropped() {
    let log: Vec<String> = [
        "[stderr] 2026-11-16 10:00:01.004 UTC [907] ERROR:  syntax error at end of input",
        "[stderr] 2026-11-16 10:00:01.004 UTC [907] STATEMENT:  insert into notes (body) values ('first line",
        "[stderr] \tdear diary ERROR:  quokkasentinel went to Lisbon",
        "[stderr] \tLOG:  quokkasentinel again. And more",
        "[stderr]   FATAL:  quokkasentinel",
        "[stderr] \t')",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(database_log(&log), ["ERROR: syntax error at end of input"]);
}

#[test]
fn a_backtrace_from_windows_keeps_no_folder() {
    let trace = r"   0: std::backtrace::Backtrace::force_capture
             at C:\Users\quokkasentinel\toolchain\lib\rustlib\src\rust\library\std\src\backtrace.rs:312:13
   1: broker::conn::serve
             at C:\Users\quokkasentinel\Code\capsule\crates\broker\src\conn.rs:70:21
   2: broker::main
             at \\?\C:\Users\quokkasentinel\Code\capsule\build.rs:3:1
   3: mixed::separators
             at C:\Users\quokkasentinel/Code/capsule\crates/broker\src/io\pipe.rs:9:2";
    assert_eq!(
        frames(trace),
        [
            "std::backtrace::Backtrace::force_capture (std/src/backtrace.rs:312)",
            "broker::conn::serve (broker/src/conn.rs:70)",
            "broker::main (build.rs:3)",
            "mixed::separators (broker/src/io/pipe.rs:9)",
        ]
    );
    assert_eq!(short_path(r"C:\Users\quokkasentinel\build.rs"), "build.rs");
    // Code kept in the home folder's own `src`: the folder above it is
    // the person's name, not a crate's.
    for path in [
        "/Users/quokkasentinel/src/capsule/build.rs:3:1",
        "/home/quokkasentinel/src/capsule/build.rs:3:1",
        r"C:\Users\quokkasentinel\src\capsule\build.rs:3:1",
        r"c:\users\quokkasentinel\src\capsule\build.rs:3:1",
    ] {
        assert_eq!(short_path(path), "src/capsule/build.rs:3", "{path}");
    }
    assert_eq!(
        short_path(r"D:\quokkasentinel\x\src\lib.rs:1"),
        "x/src/lib.rs:1"
    );
}

#[test]
fn ids_made_on_many_threads_at_once_are_all_different() {
    let threads: Vec<_> = (0..8)
        .map(|_| std::thread::spawn(|| (0..2_000).map(|_| new_id()).collect::<Vec<_>>()))
        .collect();
    let mut seen = HashSet::new();
    for thread in threads {
        for id in thread.join().unwrap() {
            assert!(is_id(&id), "{id}");
            assert!(seen.insert(id), "an id was made twice");
        }
    }
    assert_eq!(seen.len(), 16_000);
}

/// Prose that may hold either quote mark and backslashes, but not the
/// typed text.
fn prose() -> impl Strategy<Value = String> {
    "[a-z '\"\\\\,.:()]{0,24}"
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn no_quoted_value_survives_whatever_surrounds_it(
        before in prose(),
        inside in (prose(), prose()),
        after in prose(),
        form in 0usize..4,
    ) {
        let value = format!("{}{TYPED}{}", inside.0, inside.1);
        let quoted = match form {
            0 => format!("\"{value}\""),
            1 => format!("'{value}'"),
            2 => format!("{value:?}"),
            _ => format!("{:?}", format!("{value:?}")),
        };
        let text = format!("{before}{quoted}{after}");
        for scrubbed in [line(&text, None), message(&text, None)] {
            prop_assert!(!scrubbed.contains(TYPED), "{}\n  left {}", text, scrubbed);
        }
        for kept in any_log(&[format!("[stderr] {text}")]) {
            prop_assert!(!kept.contains(TYPED), "{}\n  left {}", text, kept);
        }
    }

    #[test]
    fn scrubbing_what_was_scrubbed_changes_nothing(
        text in "[a-z0-9 '\"\\\\/~:._=+%`“”‘’«»„‹›-]{0,80}",
    ) {
        let home = Some("/home/ana");
        let text = text.replace('~', "/home/ana");
        let once = line(&text, home);
        prop_assert_eq!(line(&once, home), once.clone(), "from {}", text);
        let cut = message(&text.repeat(8), home);
        prop_assert_eq!(message(&cut, home), cut.clone());
    }

    #[test]
    fn no_frame_keeps_a_folder_above_the_crate(
        windows in any::<bool>(),
        above in prop::collection::vec(prop_oneof!["[a-z]{1,8}", Just("src".to_string())], 0..4),
        krate in "[a-z]{1,8}",
        inside in prop::collection::vec("[a-z]{1,8}", 0..3),
        file in "[a-z]{1,8}\\.rs",
        place in prop::option::of((1u32..9999, 1u32..200)),
        in_crate in any::<bool>(),
    ) {
        let home = if windows || above.len() % 2 == 0 { "Users" } else { "home" };
        let mut parts = vec![home.to_string(), TYPED.to_string()];
        parts.extend(above);
        if in_crate {
            parts.extend([krate.clone(), "src".to_string()]);
            parts.extend(inside);
        }
        parts.push(file.clone());
        let (start, sep) = if windows { ("C:\\", "\\") } else { ("/", "/") };
        let mut path = format!("{start}{}", parts.join(sep));
        if let Some((line, column)) = place {
            path.push_str(&format!(":{line}:{column}"));
        }
        let short = short_path(&path);
        let above_the_crate = short.split('/').any(|part| part == TYPED || part == home);
        prop_assert!(!above_the_crate, "{} from {}", short, path);
        prop_assert!(!short.contains('\\') && !short.starts_with('/'), "{}", short);
        prop_assert!(short.contains(&file), "{} from {}", short, path);
    }

    #[test]
    fn a_report_id_is_well_formed_whatever_the_file_says(
        own in prop_oneof![
            "[0-9a-f]{32}",
            "[0-9a-f]{31,33}",
            "[0-9A-F]{32}",
            ".{0,40}",
        ],
        file in ".{0,40}",
        capsule in ".{0,20}",
    ) {
        let doc = serde_json::json!({ "id": own });
        let id = report_id(&doc, &file, &capsule);
        prop_assert!(is_id(&id), "{}", id);
        let well_formed = own.len() == 32 && own.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        prop_assert_eq!(is_id(&own), well_formed);
        // Its own id only when that is one; else the stable derived one.
        let expected = if well_formed { own.clone() } else { derived_id(&file, &capsule) };
        prop_assert_eq!(&id, &expected);
        for not_text in [serde_json::json!({ "id": 7 }), serde_json::json!([own]), serde_json::json!(null)] {
            prop_assert_eq!(report_id(&not_text, &file, &capsule), derived_id(&file, &capsule));
        }
    }
}
