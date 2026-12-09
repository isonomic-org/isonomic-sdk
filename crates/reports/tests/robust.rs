// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Scrubbing never fails on any text, gives the same text when run again,
//! and takes time in step with the text's length.

use std::time::{Duration, Instant};

use isonomic_reports::scrub::{line, message, value};
use serde_json::{json, Value};

const HOME: Option<&str> = Some("/Users/omar");

/// Pieces that the rules react to, mixed at random.
const PIECES: &[&str] = &[
    "omar",
    "Omar",
    "did:iso:",
    "isonomic:",
    "x",
    "7",
    " ",
    "\t",
    "\n",
    "password",
    "token",
    "key",
    "=",
    ":",
    "::",
    "\"",
    "'",
    "/Users/",
    "/home/",
    "/root",
    "C:\\Users\\",
    "@",
    ".com",
    "?",
    "&",
    "#",
    "https://",
    "Bearer ",
    "eyJ",
    "tok-",
    "ua-",
    "é",
    "日本",
    "—",
    "…",
    "-----BEGIN ",
    "-----END ",
    "-----",
    "[key removed]",
    "[text removed]",
    "[name removed]",
    "a1B2c3D4e5F6",
    "0123456789abcdef",
    "~",
    "secret ",
    "AKIAIOSFODNN7EXAMPLE",
    "Authorization",
    "Cookie: ",
    "pаss",
    "ｐｗｄ",
    "_",
    "-",
    ".",
    "/",
    "\\",
    "mysql ",
    "-p",
    "--token ",
    "\\\\Users\\\\",
    "max_tokens=",
    "512",
    "pin=",
    "dsn=",
    "/mnt/c/Users/",
];

/// A small fixed generator, so every run tries the same texts.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

#[test]
fn any_text_scrubs_without_failing_and_scrubs_the_same_again() {
    let mut rng = Rng(7);
    for _ in 0..4_000 {
        let len = 1 + rng.next() % 14;
        let text: String = (0..len)
            .map(|_| PIECES[rng.next() % PIECES.len()])
            .collect();
        let once = line(&text, HOME);
        assert_eq!(line(&once, HOME), once, "{text:?}");
        let cut = message(&text.repeat(12), HOME);
        assert_eq!(line(&cut, HOME), line(&line(&cut, HOME), HOME), "{text:?}");
    }
}

fn fastest(text: &str) -> Duration {
    (0..3)
        .map(|_| {
            let start = Instant::now();
            line(text, HOME);
            start.elapsed()
        })
        .min()
        .unwrap()
}

/// Four times the text takes well under sixteen times as long: no rule goes
/// back over the text for each thing it finds.
#[test]
fn time_grows_in_step_with_length() {
    let repeated = [
        "bearer ",
        "did:iso:",
        "isonomic:",
        "password=abc ",
        "?a",
        "/Users/",
        "é/home/",
        "eyJ",
        "a@b.",
        "-----BEGIN ",
        "a://",
        "omar ",
        "token\n",
        "secret ",
        "pаss ",
        "x=1&",
        "'",
        "--password ",
        "mysql -px ",
        "/mnt/c/Users/a",
        "dsn=a://u:p@h ",
        "pin=1 ",
    ];
    for piece in repeated {
        let small = piece.repeat(16_384 / piece.len());
        let large = piece.repeat(4 * 16_384 / piece.len());
        let (t1, t4) = (fastest(&small), fastest(&large));
        let ratio = t4.as_secs_f64() / t1.as_secs_f64().max(1e-4);
        assert!(ratio < 10.0, "{piece:?}: {t1:?} then {t4:?}");
        assert!(t4 < Duration::from_secs(5), "{piece:?}: {t4:?}");
    }
}

/// A random JSON value built from the same pieces, names included.
fn random_value(rng: &mut Rng, depth: usize) -> Value {
    let text = |rng: &mut Rng| -> String {
        let len = 1 + rng.next() % 5;
        (0..len)
            .map(|_| PIECES[rng.next() % PIECES.len()])
            .collect()
    };
    match (depth, rng.next() % 5) {
        (0, _) | (_, 0) => Value::String(text(rng)),
        (_, 1) => json!(rng.next() % 1000),
        (_, 2) => Value::Array(
            (0..rng.next() % 4)
                .map(|_| random_value(rng, depth - 1))
                .collect(),
        ),
        _ => Value::Object(
            (0..rng.next() % 4)
                .map(|_| (text(rng), random_value(rng, depth - 1)))
                .collect(),
        ),
    }
}

#[test]
fn any_value_scrubs_the_same_again() {
    let mut rng = Rng(11);
    for _ in 0..1_000 {
        let mut once = random_value(&mut rng, 3);
        value(&mut once, HOME);
        let mut twice = once.clone();
        value(&mut twice, HOME);
        assert_eq!(twice, once);
    }
}
