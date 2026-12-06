// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Text of any script, cut at any length: a log line or a backtrace is
//! whatever a service printed, and a report is written while something is
//! already going wrong. Nothing here may panic on it (a cut inside a
//! character, a mark at the very end), and every limit holds in
//! characters whatever the bytes.

use isonomic_reports::backtrace::{frames, short_path, FRAMES, FRAME_LIMIT};
use isonomic_reports::filter::{allow_listed, any_log, database_log, LINE_LIMIT};
use isonomic_reports::scrub::MESSAGE_LIMIT;
use isonomic_reports::{Build, Component, Kind, Report, System, LOG_LINES};
use proptest::prelude::*;

/// Pieces a hostile line is made of: marks, separators, the words the
/// filters and the scrubber look for, and characters of one to four
/// bytes, some of them combining or changing direction.
fn piece() -> impl Strategy<Value = String> {
    let fixed = prop::sample::select(vec![
        "[stdout] ",
        "[stderr] ",
        "ERROR:  ",
        "LOG:  ",
        " STATEMENT:  ",
        ". ",
        ": ",
        "at ",
        "/Users/ines/",
        "C:\\Users\\Ines\\",
        "/src/",
        ":12:5",
        "\"",
        "'",
        "`",
        "«",
        "」",
        "\\",
        "isonomic:",
        "did:iso:",
        "sk-",
        " exited unexpectedly (",
        "unix_wait_status(",
        ")",
        "\u{202e}",
        "\u{301}",
        "\u{0}",
        "\r",
        "\t",
        "é",
        "日本",
        "😀",
        "0123456789abcdef",
    ]);
    prop_oneof![
        3 => fixed.prop_map(str::to_string),
        1 => ".{0,6}",
        1 => (0u32..40).prop_map(|n| n.to_string()),
    ]
}

fn line() -> impl Strategy<Value = String> {
    (prop::collection::vec(piece(), 0..24), 1usize..12)
        .prop_map(|(pieces, repeat)| pieces.concat().repeat(repeat))
}

fn within(text: &str, limit: usize) -> bool {
    // A cut text carries a short mark of its own after the limit.
    text.chars().count() <= limit + 16
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Any lines through each filter and the backtrace reader: no panic,
    /// no line longer than a line may be, no more frames than a report
    /// holds, and never more lines out than went in.
    #[test]
    fn filters_and_frames_take_any_lines_without_a_panic(
        lines in prop::collection::vec(line(), 0..12),
    ) {
        for kept in [database_log(&lines), any_log(&lines), allow_listed(&lines, &["ERROR", "é", ""])] {
            prop_assert!(kept.len() <= lines.len());
            for line in &kept {
                prop_assert!(within(line, LINE_LIMIT), "{} characters", line.chars().count());
            }
        }
        let trace = frames(&lines.join("\n"));
        prop_assert!(trace.len() <= FRAMES);
        for line in &lines {
            let short = short_path(line);
            prop_assert!(short.len() <= line.len() + 1, "a path grew: {short:?}");
        }
    }

    /// The same lines as every text field of a report, with a home folder
    /// that is itself any text: the document is written, is JSON that
    /// reads back as itself, holds each limit in characters, and stays
    /// small.
    #[test]
    fn a_report_of_any_text_is_written_whole_and_within_its_limits(
        lines in prop::collection::vec(line(), 1..8),
        home in prop_oneof![Just(None), line().prop_map(Some), Just(Some(String::new()))],
    ) {
        let text = |n: usize| lines[n % lines.len()].clone();
        let component = Component::ModelServer {
            model: text(0),
            runtime: text(1),
            version: text(2),
            restarts: u32::MAX,
            last_exit: Some(text(3)),
        };
        let mut report = Report::new(Kind::AppFailed, component, text(4));
        report.backtrace = lines.iter().cycle().take(FRAMES + 30).cloned().collect();
        report.log_tail = lines.iter().cycle().take(LOG_LINES + 30).cloned().collect();
        report.tab = Some(text(5));
        let doc = report.to_json(&Build::default(), &System::default(), home.as_deref(), u64::MAX);
        let written = serde_json::to_string(&doc).unwrap();
        let read: serde_json::Value = serde_json::from_str(&written).unwrap();
        prop_assert_eq!(&read, &doc);
        let message = doc["message"].as_str().unwrap();
        prop_assert!(within(message, MESSAGE_LIMIT), "{}", message.chars().count());
        let tail = doc["log_tail"].as_array().unwrap();
        prop_assert!(tail.len() <= LOG_LINES);
        for line in tail {
            prop_assert!(within(line.as_str().unwrap(), LINE_LIMIT));
        }
        let trace = doc["backtrace"].as_array().unwrap();
        prop_assert!(trace.len() <= FRAMES);
        for frame in trace {
            prop_assert!(within(frame.as_str().unwrap(), FRAME_LIMIT));
        }
        for short in [&doc["tab"], &doc["component"]["id"], &doc["model"]["last_exit"]] {
            prop_assert!(within(short.as_str().unwrap(), LINE_LIMIT));
        }
    }
}

/// A hundred kilobytes where a short text belongs, in each field in turn and then
/// in all at once: one frame, the tab, an app's id and version, a
/// service's name, version and exit, a model's id, runtime and exit. The
/// document stays under 64 KB, each such field is cut, and a report with
/// ordinary values is written as it was given.
#[test]
fn far_too_much_in_any_one_field_leaves_the_document_small() {
    let huge = "path/segment-".repeat(8_000);
    assert!(huge.len() > 100_000);
    let text = |long: bool, plain: &str| match long {
        true => huge.clone(),
        false => plain.to_string(),
    };
    let build = |long: &dyn Fn(usize) -> bool| {
        let components = [
            Component::App {
                id: text(long(0), "com.isonomic.chat"),
                version: text(long(1), "0.1.0"),
            },
            Component::Service {
                name: text(long(2), "postgres"),
                version: text(long(3), "17.2"),
                restarts: 2,
                last_exit: Some(text(long(4), "exit code 1")),
            },
            Component::ModelServer {
                model: text(long(5), "chat-small"),
                runtime: text(long(6), "runner"),
                version: text(long(7), "1.0"),
                restarts: 0,
                last_exit: Some(text(long(8), "signal 9")),
            },
        ];
        components.map(|component| {
            let mut report = Report::new(Kind::AppFailed, component, "it failed");
            report.backtrace = vec![text(long(9), "main (app/src/main.rs:3)"); 3];
            report.tab = Some(text(long(10), "chat"));
            report.to_json(
                &Build::default(),
                &System::default(),
                Some("/Users/ines"),
                1,
            )
        })
    };
    let plain = build(&|_| false);
    assert_eq!(plain[0]["component"]["id"], "com.isonomic.chat");
    assert_eq!(plain[1]["service"]["last_exit"], "exit code 1");
    assert_eq!(plain[2]["model"]["id"], "chat-small");
    assert_eq!(plain[2]["backtrace"][0], "main (app/src/main.rs:3)");
    assert_eq!(plain[0]["tab"], "chat");
    for field in 0..=11 {
        // Field 11 is every field at once.
        for doc in build(&|n| n == field || field == 11) {
            let size = doc.to_string().len();
            assert!(
                size < 64 * 1024,
                "field {field}: the document is {size} bytes"
            );
        }
    }
}
