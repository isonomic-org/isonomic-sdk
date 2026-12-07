// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! How a service ended, read from its log. The supervisor writes that
//! line; the service writes everything marked as printed. Whatever a
//! service prints, it cannot choose what the report says of its own end,
//! and no status, however odd, breaks the reading.

use isonomic_reports::filter::last_exit;
use proptest::prelude::*;

/// What a Unix wait status means, by the rule of the platform: the low
/// seven bits are the signal, and without one the next eight the code.
fn meaning(raw: i32) -> String {
    match raw & 0x7f {
        0 => format!("exit code {}", (raw >> 8) & 0xff),
        signal => format!("signal {signal}"),
    }
}

fn supervisor(service: &str, raw: i32) -> String {
    format!("{service} exited unexpectedly (Ok(ExitStatus(unix_wait_status({raw}))))")
}

/// One log line: the supervisor's word on an exit, or something the
/// service printed, which may imitate it.
#[derive(Debug, Clone)]
enum Line {
    Exit(i32),
    Printed(bool, i32),
    Chatter(String),
}

fn line() -> impl Strategy<Value = Line> {
    prop_oneof![
        2 => any::<i32>().prop_map(Line::Exit),
        1 => (0i32..=255).prop_map(|code| Line::Exit(code << 8)),
        1 => (1i32..=64).prop_map(Line::Exit),
        3 => (any::<bool>(), any::<i32>()).prop_map(|(err, raw)| Line::Printed(err, raw)),
        2 => "\\PC{0,60}".prop_map(Line::Chatter),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn the_last_exit_is_the_supervisors_last_word_whatever_the_service_printed(
        lines in prop::collection::vec(line(), 0..24),
    ) {
        let mut wanted = None;
        let mut log = Vec::new();
        for line in &lines {
            log.push(match line {
                Line::Exit(raw) => {
                    wanted = Some(meaning(*raw));
                    supervisor("database", *raw)
                }
                Line::Printed(false, raw) => format!("[stdout] {}", supervisor("database", *raw)),
                Line::Printed(true, raw) => format!("[stderr] {}", supervisor("database", *raw)),
                Line::Chatter(text) => format!("[stdout] {text}"),
            });
        }
        prop_assert_eq!(last_exit(&log), wanted);
    }

    #[test]
    fn any_log_at_all_reads_as_no_exit_or_a_short_one(
        lines in prop::collection::vec("\\PC{0,200}", 0..12),
        status in "\\PC{0,300}",
    ) {
        // Never a panic, whatever the lines hold.
        let _ = last_exit(&lines);
        // And a status of any text and length comes out short.
        let mut log = lines.clone();
        log.push(format!("cache exited unexpectedly ({status})"));
        let exit = last_exit(&log).expect("the supervisor's line is there");
        prop_assert!(exit.chars().count() <= 81, "{} characters", exit.chars().count());
    }
}

#[test]
fn statuses_at_the_edges_and_of_other_platforms_read_without_surprise() {
    let exit = |status: &str| last_exit(&[format!("cache exited unexpectedly ({status})")]);
    let wait = |raw: &str| exit(&format!("Ok(ExitStatus(unix_wait_status({raw})))"));
    // A signal with a memory dump is still that signal.
    assert_eq!(wait("134").as_deref(), Some("signal 6"));
    assert_eq!(wait("0").as_deref(), Some("exit code 0"));
    assert_eq!(wait("65280").as_deref(), Some("exit code 255"));
    // A number no status can be, an empty one and a negative one are
    // said as they stand, not read as a code.
    for odd in ["99999999999999999999", "", "1.5", "0x100", " 256", "256 "] {
        let said = wait(odd).unwrap();
        assert!(
            said.contains("unix_wait_status("),
            "{odd:?} read as {said:?}"
        );
    }
    // Another platform words its status otherwise: kept as written.
    let other = exit("Ok(ExitStatus(ExitStatus(3221225477)))").unwrap();
    assert!(other.contains("3221225477"), "{other}");
    let failed = exit("Err(Os { code: 2, kind: NotFound })").unwrap();
    assert!(failed.contains("NotFound"), "{failed}");
    // The line names the exit only where the supervisor writes it.
    assert_eq!(last_exit(&["cache exited unexpectedly".to_string()]), None);
    assert_eq!(last_exit(&[]), None);
}
