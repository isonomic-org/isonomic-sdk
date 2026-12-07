// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a cut, a link or a line break lets through: a key or the home
//! folder cut in two by a log line's limit, a home folder spelled as a
//! link spells it, an extra field named like one of the format's own,
//! and a quoted value that runs over two log lines.

use isonomic_reports::filter::{allow_listed, any_log, database_log, LINE_LIMIT};
use isonomic_reports::scrub::{line, message};
use isonomic_reports::{Build, Component, Kind, Report, System};
use serde_json::{json, Value};

/// What the person typed. No scrubbed text may contain it.
const TYPED: &str = "quokkasentinel";

type Filter = dyn Fn(&[String]) -> Vec<String>;

fn written(report: &Report, home: &str) -> String {
    let doc = report.to_json(&Build::default(), &System::default(), Some(home), 1);
    serde_json::to_string(&doc).unwrap()
}

fn with_log(log_tail: Vec<String>) -> Report {
    let mut report = Report::new(Kind::ServiceFailed, Component::Engine, "stopped");
    report.log_tail = log_tail;
    report
}

/// A key or a path under the home folder that starts anywhere before a
/// log line's limit is cut there by the filter. What is left of it is no
/// longer a key by its length, nor the whole folder: it must go all the
/// same, from the filtered line and from the report.
#[test]
fn a_key_or_home_folder_cut_by_the_line_limit_leaves_no_part_behind() {
    let key = "iso_tok_7f3a9c21b04e5d6f8a1b2c3d4e5f6a7b9c0d1e2f";
    let id = "did:iso:3f9c0a7e1b2d4c5f8e6a7b9c0d1e2f3a";
    let homes = [
        (
            "/Users/quokkafolder",
            "/Users/quokkafolder/Library/Logs/engine.log",
        ),
        (
            "/home/quokka folder",
            "/home/quokka folder/.local/state/engine.log",
        ),
        (
            "C:\\Users\\quokkafolder",
            "c:/Users/quokkafolder/AppData/engine.log",
        ),
        (
            "/Users/Zoë Quokka",
            "file:///Users/Zo%C3%AB%20Quokka/Library/engine.log",
        ),
    ];
    for before in LINE_LIMIT - 70..=LINE_LIMIT + 2 {
        let lead = "main: loading ".to_string() + &"x ".repeat(before / 2);
        let lead: String = lead.chars().take(before).collect();
        let filters: [&Filter; 3] = [
            &|lines| any_log(lines),
            &|lines| allow_listed(lines, &["main:"]),
            &|lines| {
                any_log(
                    &lines
                        .iter()
                        .map(|l| l.replace("[stderr] ", ""))
                        .collect::<Vec<_>>(),
                )
            },
        ];
        for (which, filter) in filters.iter().enumerate() {
            let at = format!("filter {which}, {before} characters before");
            for secret in [key, id] {
                let kept = filter(&[format!("[stderr] {lead}{secret} refused")]);
                let report = written(&with_log(kept.clone()), "/Users/quokkafolder");
                for text in [kept.join("\n"), report] {
                    // Eight characters of a key are already too many.
                    let leaked = secret.as_bytes().windows(8).any(|piece| {
                        let piece = std::str::from_utf8(piece).unwrap();
                        piece != "did:iso:" && text.contains(piece)
                    });
                    assert!(!leaked, "{at}: {text}");
                }
            }
            for (home, path) in homes {
                let kept = filter(&[format!("[stderr] {lead}{path} opened")]);
                let report = written(&with_log(kept), home);
                for part in ["quo", "Quo", "Zo"] {
                    assert!(!report.contains(part), "{at}, {home}: {report}");
                }
            }
        }
    }
    // A cut above the home folder names nobody, and a line that only ends
    // like a cut is left alone.
    let home = Some("/Users/quokkafolder");
    assert_eq!(line("opened /Users/…", home), "opened /Users/…");
    assert_eq!(line("in /Users/q…", home), "in ~…");
    assert_eq!(line("ten users…", home), "ten users…");
}

/// A link writes a folder's name as its bytes. A home folder named in
/// any script, or with a character a link may not hold, goes from a
/// link as it goes from a path, in either case of the hex digits.
#[test]
fn a_home_folder_spelled_as_a_link_spells_it_goes_whatever_its_letters() {
    let encode = |text: &str, upper: bool| -> String {
        let hex = |b: u8| match upper {
            true => format!("%{b:02X}"),
            false => format!("%{b:02x}"),
        };
        text.bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'.' | b'-' | b'_' => {
                    (b as char).to_string()
                }
                _ => hex(b),
            })
            .collect()
    };
    let names = [
        "Zoë",
        "Åsa Öberg",
        "山田太郎",
        "Οδυσσέας",
        "عمر",
        "r&d #7",
        "100% me",
        "o'neil+work",
        "plain",
    ];
    for name in names {
        for parent in ["/Users", "/home", "C:\\Users", "/mnt/people/staff"] {
            let home = match parent.contains('\\') {
                true => format!("{parent}\\{name}"),
                false => format!("{parent}/{name}"),
            };
            let slashed = home.replace('\\', "/");
            for upper in [true, false] {
                let texts = [
                    format!(
                        "could not open file://{}/Library/x.db",
                        encode(&slashed, upper)
                    ),
                    format!("at file:///{}/x.rs:3 and again", encode(&slashed, upper)),
                    format!("see {}/notes", encode(&slashed, upper)),
                    format!("see {}/notes", home),
                ];
                for text in texts {
                    for scrubbed in [line(&text, Some(&home)), message(&text, Some(&home))] {
                        let kept = [name.to_string(), encode(name, true), encode(name, false)];
                        let kept = kept
                            .iter()
                            .any(|form| scrubbed.to_lowercase().contains(&form.to_lowercase()));
                        assert!(!kept, "{home}: {text}\n  left {scrubbed}");
                        assert!(scrubbed.contains('~'), "{scrubbed}");
                    }
                }
            }
        }
    }
    // A name of plain letters is not touched where it is not the folder.
    let home = Some("/Users/plain");
    assert_eq!(
        line("plain text in %2Fplain", home),
        "plain text in %2Fplain"
    );
}

/// An extra field adds to a report. Named like a field of the format it
/// must not take that field's place: the reader would see unscrubbed
/// text where the format promises scrubbed text, or another id.
#[test]
fn an_extra_field_never_stands_in_for_a_field_of_the_format() {
    let home = "/Users/quokkafolder";
    let service = Component::Service {
        name: "database".into(),
        version: "18.4".into(),
        restarts: 2,
        last_exit: Some("exit code 1".into()),
    };
    let model = Component::ModelServer {
        model: "chat-small".into(),
        runtime: "model-server".into(),
        version: "b1".into(),
        restarts: 1,
        last_exit: None,
    };
    for component in [Component::Window, service, model] {
        let mut report = Report::new(Kind::ServiceFailed, component, "stopped at step 3");
        report.log_tail = vec!["main: started".into()];
        report.backtrace = vec!["broker::serve (broker/src/conn.rs:7)".into()];
        report.tab = Some("com.isonomic.chat".into());
        let plain: Value = serde_json::from_str(&written(&report, home)).unwrap();
        let planted = json!(format!("{home}/notes said \"{TYPED}\""));
        for key in plain.as_object().unwrap().keys() {
            report.extra.insert(key.clone(), planted.clone());
        }
        report.extra.insert("region".into(), json!("eu"));
        report.extra.insert("notes".into(), json!({ "attempt": 3 }));
        let text = written(&report, home);
        assert!(
            !text.contains(TYPED) && !text.contains("quokkafolder"),
            "{text}"
        );
        let mut doc: Value = serde_json::from_str(&text).unwrap();
        let fields = doc.as_object_mut().unwrap();
        // The extras that name nothing of the format are written as given.
        assert_eq!(fields.remove("region"), Some(json!("eu")));
        assert_eq!(fields.remove("notes"), Some(json!({ "attempt": 3 })));
        assert_eq!(doc, plain);
    }
}

/// A value quoted on one log line and closed on the next: each line
/// holds one mark alone, and a line is scrubbed by itself.
#[test]
#[ignore = "known bug, tests/catalog/test-failures.md, reports.filter.quote_across_lines"]
fn a_value_quoted_across_two_log_lines_goes_from_both() {
    let pairs = [
        ("\"", "\""),
        ("`", "`"),
        ("“", "”"),
        ("«", "»"),
        ("「", "」"),
        ("'", "'"),
    ];
    for (open, close) in pairs {
        let first = format!("ERROR:  unterminated value at or near {open}{TYPED} begins");
        let second = format!("and {TYPED} ends{close} at character 31");
        let stamp = "[stderr] 2026-11-16 10:00:01.004 UTC [907] ";
        let database = [format!("{stamp}{first}"), format!("[stderr] {second}")];
        let printed = [
            format!("[stderr] error: {first}"),
            format!("[stderr] {second}"),
        ];
        let own = [format!("engine: {first}"), second.clone()];
        let kept = [
            database_log(&database),
            allow_listed(&printed, &["error:"]),
            any_log(&printed),
            any_log(&own),
        ];
        for lines in kept {
            let report = written(&with_log(lines.clone()), "/Users/quokkafolder");
            assert!(!lines.join("\n").contains(TYPED), "{open}: {lines:?}");
            assert!(!report.contains(TYPED), "{open}: {report}");
        }
    }
}
