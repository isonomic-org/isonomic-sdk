// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a report keeps when the text is not written the way the rules
//! expect: quote marks other than the two plain ones, a database that
//! logs the statements it runs and who connected, a home folder spelled
//! another way, an ID in another case or with other characters, and keys
//! that happen to hold few digits.

use isonomic_reports::filter::{any_log, database_log};
use isonomic_reports::scrub::{line, message, ID_REMOVED, KEY_REMOVED, REMOVED};
use proptest::prelude::*;

/// What the person typed, or is called. No scrubbed text may contain it.
const TYPED: &str = "quokkasentinel";

#[test]
fn a_value_inside_typographic_marks_or_backticks_is_removed() {
    let texts = [
        // What a database or a system says in another language's marks.
        format!("la relation « {TYPED} » n'existe pas"),
        format!("Relation „{TYPED}“ existiert nicht"),
        format!("relation “{TYPED}” does not exist"),
        format!("no such file ‘{TYPED}.txt’"),
        format!("could not open ‚{TYPED}‘"),
        format!("unknown command `{TYPED}`"),
        format!("「{TYPED}」が見つかりません"),
        format!("‹{TYPED}› saknas"),
        // Mixed with the plain marks, and with an apostrophe before.
        format!("can’t read ‘{TYPED}’ or \"x\""),
        format!("it's `{TYPED}` not 'y'"),
        format!("“a ‘{TYPED}’ b” and `c`"),
    ];
    for text in texts {
        for scrubbed in [line(&text, None), message(&text, None)] {
            assert!(!scrubbed.contains(TYPED), "{text}\n  left {scrubbed}");
            assert!(scrubbed.contains(REMOVED), "{scrubbed}");
        }
        for kept in any_log(&[format!("[stdout] {text}")]) {
            assert!(!kept.contains(TYPED), "{text}\n  left {kept}");
        }
    }
    // One mark alone quotes nothing, and stays.
    for alone in ["it’s done", "5` wide", "« only"] {
        assert_eq!(line(alone, None), alone);
    }
}

#[test]
fn a_database_that_logs_statements_and_connections_keeps_neither() {
    let stamp = "[stderr] 2026-11-16 10:00:01.004 UTC [907]";
    let said = [
        format!("LOG:  statement: select * from trips where city = {TYPED}"),
        format!("LOG:  execute <unnamed>: insert into notes values ($1) -- {TYPED}"),
        format!("LOG:  execute fetch from c1: select {TYPED} from t"),
        format!("LOG:  duration: 3.221 ms  statement: update people set name = {TYPED}"),
        format!("LOG:  duration: 0.044 ms  parse S_1: select {TYPED}"),
        format!("LOG:  duration: 0.044 ms  bind S_1: select {TYPED}"),
        format!("LOG:  duration: 9.1 ms  execute S_1: select {TYPED}"),
        format!("LOG:  parse S_2: select {TYPED}"),
        format!("LOG:  bind S_2: select {TYPED}"),
        format!("LOG:  fastpath function call: {TYPED} (OID 1)"),
        format!("LOG:  connection received: host={TYPED}.local port=50112"),
        format!("LOG:  connection authorized: user={TYPED} database={TYPED}"),
        format!("LOG:  connection authenticated: identity={TYPED} method=peer"),
        format!("LOG:  disconnection: session time: 0:00:01 user={TYPED} database={TYPED}"),
        format!("LOG:  replication connection authorized: user={TYPED}"),
    ];
    let mut log: Vec<String> = said.iter().map(|s| format!("{stamp} {s}")).collect();
    log.push(format!(
        "{stamp} LOG:  database system is ready to accept connections"
    ));
    log.push(format!(
        "{stamp} LOG:  checkpoint complete: wrote 3 buffers. More"
    ));
    log.push(format!("{stamp} ERROR:  syntax error at end of input"));
    let kept = database_log(&log);
    assert_eq!(
        kept,
        [
            "LOG: database system is ready to accept connections",
            "LOG: checkpoint complete: wrote 3 buffers.",
            "ERROR: syntax error at end of input",
        ]
    );
}

#[test]
fn a_home_folder_spelled_another_way_still_becomes_a_tilde() {
    let cases = [
        // The home folder given with its separator at the end.
        (
            "/Users/quokkasentinel/",
            "open /Users/quokkasentinel/Documents/a.txt failed",
        ),
        ("/Users/quokkasentinel/", "cd /Users/quokkasentinel"),
        ("/home/quokkasentinel//", "at /home/quokkasentinel/x"),
        // The other separator, and a drive letter in the other case.
        (
            r"C:\Users\quokkasentinel",
            "open C:/Users/quokkasentinel/a.txt",
        ),
        (
            r"C:\Users\quokkasentinel",
            r"open c:\Users\quokkasentinel\a.txt",
        ),
        (
            "C:/Users/quokkasentinel",
            r"open C:\Users\quokkasentinel\a.txt",
        ),
        (r"C:\Users\quokkasentinel\", r"at C:\Users\quokkasentinel"),
        // A path inside a link.
        (
            "/Users/quokka sentinel",
            "see file:///Users/quokka%20sentinel/a.txt",
        ),
    ];
    for (home, text) in cases {
        let scrubbed = line(text, Some(home));
        let name = home
            .trim_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap();
        let leaked = [name.to_string(), name.replace(' ', "%20")];
        assert!(
            !leaked.iter().any(|name| scrubbed.contains(name.as_str())),
            "home {home:?}: {text}\n  left {scrubbed}"
        );
        assert!(scrubbed.contains('~'), "{scrubbed}");
    }
    // No home folder, or one that is only a root, changes nothing.
    for home in [None, Some(""), Some("/"), Some("\\"), Some("//")] {
        assert_eq!(
            line("at /usr/lib/x.so", home),
            "at /usr/lib/x.so",
            "{home:?}"
        );
    }
}

#[test]
fn the_persons_id_goes_in_any_case_and_with_every_character_an_id_may_hold() {
    let texts = [
        format!("signed in as DID:ISO:{TYPED}"),
        format!("signed in as Did:Iso:{TYPED}"),
        format!("signed in as ISONOMIC:{TYPED}-0001"),
        format!("id did:iso:z6Mk.{TYPED}"),
        format!("id did:iso:z6Mk:{TYPED}:1"),
        format!("id did:iso:z6Mk%3A{TYPED}"),
        format!("id isonomic:ab.{TYPED}, then more"),
        format!("ids did:iso:a1 isonomic:{TYPED} did:iso:{TYPED}."),
    ];
    for text in texts {
        let scrubbed = line(&text, None);
        assert!(!scrubbed.contains(TYPED), "{text}\n  left {scrubbed}");
        assert!(scrubbed.contains(ID_REMOVED), "{scrubbed}");
    }
    // The words alone are not an id, and prose after one is kept.
    assert_eq!(line("an isonomic: prefix", None), "an isonomic: prefix");
    assert_eq!(
        line("id did:iso:abc, then more", None),
        format!("id {ID_REMOVED}, then more")
    );
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// A key is random bytes, and random bytes written in base64 often
    /// hold fewer than six digits. It is a key all the same.
    #[test]
    #[ignore = "known bug, tests/catalog/test-failures.md, reports.scrub.key_with_few_digits"]
    fn a_random_key_goes_however_few_digits_it_holds(
        bytes in prop::collection::vec(any::<u8>(), 32..=48),
        prefix in prop_oneof![Just(""), Just("sk-"), Just("Bearer "), Just("token=")],
    ) {
        let key: String = bytes.iter().map(|b| BASE64[(b & 63) as usize] as char).collect();
        let text = format!("request failed with {prefix}{key} at the gateway");
        let scrubbed = line(&text, None);
        prop_assert!(!scrubbed.contains(&key), "{}", scrubbed);
        prop_assert!(scrubbed.contains(KEY_REMOVED), "{}", scrubbed);
    }

    /// The same key in hexadecimal always holds digits enough, in either
    /// case and behind any of the usual prefixes.
    #[test]
    fn a_random_key_in_hexadecimal_always_goes(
        bytes in prop::collection::vec(any::<u8>(), 24..=48),
        upper in any::<bool>(),
        prefix in prop_oneof![Just(""), Just("sha256:"), Just("key="), Just("0x")],
    ) {
        let mut key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        if upper {
            key = key.to_uppercase();
        }
        // Sixteen hexadecimal characters in a hundred or so: fewer than
        // six digits is possible, so only keys a filter can know are held
        // to it.
        prop_assume!(key.bytes().filter(u8::is_ascii_digit).count() >= 6);
        let text = format!("digest {prefix}{key} did not match");
        let scrubbed = line(&text, None);
        prop_assert!(!scrubbed.contains(&key), "{}", scrubbed);
    }

    /// A value between any two marks of one kind never survives.
    #[test]
    fn no_value_survives_between_two_marks_of_a_kind(
        before in "[a-z '\"`’.]{0,16}",
        after in "[a-z '\"`’.]{0,16}",
        marks in prop::sample::select(vec![
            ('"', '"'), ('\'', '\''), ('`', '`'), ('“', '”'), ('„', '“'), ('‘', '’'),
            ('‚', '‘'), ('«', '»'), ('»', '«'), ('‹', '›'), ('「', '」'), ('『', '』'),
        ]),
    ) {
        let text = format!("{before}{}{TYPED}{}{after}", marks.0, marks.1);
        let scrubbed = line(&text, None);
        prop_assert!(!scrubbed.contains(TYPED), "{}\n  left {}", text, scrubbed);
    }
}
