// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which names and shapes count as secret, and what stays: model names,
//! backtrace places, versions, non-Latin text and prose come out as they
//! went in.

use isonomic_reports::scrub::line;
use isonomic_reports::secrets::{secret_key, token_shaped};

const HOME: Option<&str> = Some("/Users/omar");

#[test]
fn secret_names_match_in_any_case_and_by_word() {
    let secret = [
        "password",
        "PASSWORD",
        "user_passwd",
        "pwd",
        "api_key",
        "apiKey",
        "APIKEY",
        "x-api-key",
        "Authorization",
        "proxy-authorization",
        "cookie",
        "Set-Cookie",
        "secret",
        "clientSecret",
        "token",
        "access_token",
        "refreshToken",
        "id_token",
        "ISONOMIC_TOKEN",
        "sessionId",
        "private_key",
        "privateKey",
        "credentials",
        "signature",
        "bearer",
        "recovery_phrase",
        "mnemonic",
        "email",
        "userEmail",
        "phone",
        "phone_number",
        "pin",
        "PIN",
        "privkey",
        "ssn",
        "iban",
        "card_number",
        "cardNumber",
        "cvv",
        "cvc",
        "dsn",
        "database_url",
        "DATABASE_URL",
        "key",
        "session",
        "seed",
        "seed_phrase",
        "recovery_key",
    ];
    for name in secret {
        assert!(secret_key(name), "{name}");
    }
    // Look-alike and full-width letters, and one unknown letter inside.
    for name in [
        "p\u{0430}ssw\u{043e}rd",
        "\u{ff54}\u{ff4f}\u{ff4b}\u{ff45}\u{ff4e}",
        "pass\u{e9}ord",
    ] {
        assert!(secret_key(name), "{name}");
    }
    let plain = [
        "message",
        "tokenizer",
        "keyboard",
        "name",
        "version",
        "restarts",
        "pins",
        "count",
        "monkey",
        "path",
        "id",
        "kind",
        "sort_key",
        "session_count",
        "user_seed_count",
        "café",
        "日本語",
        "recovery_mode",
    ];
    for name in plain {
        assert!(!secret_key(name), "{name}");
    }
}

#[test]
fn token_shapes() {
    let tokens = [
        "tok-chat-1",
        "ua-77",
        "iso_tok_x",
        "9f86d081884c7d659a2f",
        "AbCdEfGhIjKlMnOpQrSt1u",
        "AKIAIOSFODNN7EXAMPLE",
        "x9Kf2LmQ8rTz-Pw4Vn7Bc1Ds6Hj3Yg",
    ];
    for part in tokens {
        assert!(token_shaped(part), "{part}");
    }
    let plain = [
        "tok-",
        "chat-small-4b-instruct-q4",
        "b12387",
        "abe8fe4",
        "Library",
        "main",
        "5-7B-Instruct-Q4_K_M",
        "SampleNet-R1-Distill-Small-14B-Q4_K_M",
    ];
    for part in plain {
        assert!(!token_shaped(part), "{part}");
    }
}

#[test]
fn ordinary_lines_stay_as_they_are() {
    for text in [
        "loaded chat-small-4b-instruct-q4.gguf on model-server b12387",
        "harness_host::session::open at src/session.rs:42:5",
        "main: server is listening on http://127.0.0.1:41000",
        "is it ok? yes, issue #12 is fixed",
        "database 18.4 exit code 1",
        "the key point and a token of thanks",
        "com.isonomic.chat 0.1.0",
        "key: Enter pressed, recovery: retrying, seed: 42 sampled",
        "sort_key=name session_count=3",
        "café — 日本語 ünïcödé /Users … done",
        "Model2.5-7B-Instruct-Q4_K_M.gguf",
        "Example-Chat-3.1-8B-Instruct-Q4_K_M.gguf",
        "SampleNet-R1-Distill-Small-14B-Q4_K_M.gguf",
        "Plain-7B-Instruct-v0.3.Q5_K_S.gguf",
        "Tiny-3.5-mini-instruct-Q6_K_L.gguf",
        "small-2-9b-it-Q8_0.gguf",
        "chat-3.2-3b-instruct-q8_0.gguf",
        "embed-text-v1.5.f16.gguf",
        "Model2.5-Coder-32B-Instruct-GGUF/model2.5-coder-32b-instruct-q4_k_m.gguf",
        "Mixed-8x7B-Instruct-v0.1.Q4_K_M.gguf",
        "max_tokens=8192 prompt_tokens=12 completion_tokens=40",
        "n_tokens = 512, tokens: 512, total_tokens: 64",
        "password hunter2 is prose",
        "psql -p 5432 -U app",
    ] {
        assert_eq!(line(text, HOME), text);
    }
}

#[test]
fn each_shape_is_removed() {
    let cases = [
        ("password=hunter2 ok", "password=[key removed] ok"),
        (
            "token: \"x\" and session_id = abc;",
            "token: \"[text removed]\" and session_id = [key removed];",
        ),
        (
            "Authorization: Bearer abc.def ghi",
            "Authorization: Bearer [key removed]",
        ),
        ("Bearer abcdefgh1234 sent", "Bearer [key removed] sent"),
        ("sent Bearer\tabcdefghijkl", "sent Bearer\t[key removed]"),
        ("token\n= value", "token\n= [key removed]"),
        (
            "at https://u:p@host/x?a=1&b",
            "at https://[key removed]@host/x?a=[text removed]&b",
        ),
        ("to a.b@example.com.", "to [email removed]."),
        (
            "/home/lena/x and file:///Users/lena/y",
            "~/x and file://~/y",
        ),
        ("/var/home/lena/x /root/.ssh and /root", "~/x ~/.ssh and ~"),
        (
            "Omar said hi to omar",
            "[name removed] said hi to [name removed]",
        ),
        ("t eyJhbGciOiJIUzI1NiJ9.e30.c2ln", "t [key removed]"),
        (
            "app tok-notes-1 and ua-83",
            "app [key removed] and [key removed]",
        ),
        ("id AKIAIOSFODNN7EXAMPLE ok", "id [key removed] ok"),
        (
            "secret wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "secret [key removed]",
        ),
        (
            "a -----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY----- b",
            "a [key removed] b",
        ),
        ("-----BEGIN PRIVATE KEY-----\nMIIEvQ", "[key removed]"),
        (
            "café password=été1 日本",
            "café password=[key removed] 日本",
        ),
        (
            "p\u{0430}ssword=x1 then",
            "p\u{0430}ssword=[key removed] then",
        ),
        (
            "\u{ff50}\u{ff57}\u{ff44}=x2",
            "\u{ff50}\u{ff57}\u{ff44}=[key removed]",
        ),
        (
            "ssn=1 iban: DE89 cvv=1 dsn=pg://h database_url=x PIN=1",
            "ssn=[key removed] iban: [key removed] cvv=[key removed] dsn=[key removed] \
             database_url=[key removed] PIN=[key removed]",
        ),
    ];
    for (text, want) in cases.into_iter().chain(more()) {
        let once = line(text, HOME);
        assert_eq!(once, want, "{text}");
        assert_eq!(line(&once, HOME), once, "{text}");
    }
}

fn more() -> Vec<(&'static str, &'static str)> {
    vec![
        ("dsn=db://u:p@h/db ok", "dsn=[key removed] ok"),
        (
            "pin=1234 sid=abc session=xyz key=k1",
            "pin=[key removed] sid=[key removed] session=[key removed] key=[key removed]",
        ),
        (
            "run --password hunter2 --token x --verbose",
            "run --password [key removed] --token [key removed] --verbose",
        ),
        (
            "mysql -u root -phunter2 db",
            "mysql -u root -p[key removed] db",
        ),
        (
            "mysql -psecret -h host; mysql -psecret db; mysql -pAdminSecret",
            "mysql -p[key removed] -h host; mysql -p[key removed] db; mysql -p[key removed]",
        ),
        (
            "token=abc max_tokens=abc",
            "token=[key removed] max_tokens=[key removed]",
        ),
        (
            "\\\\?\\C:\\Users\\alice\\x",
            "\\\\?\\C:\\Users\\[name removed]\\x",
        ),
        (
            "\\\\server\\Users\\alice\\x",
            "\\\\server\\Users\\[name removed]\\x",
        ),
        ("/mnt/c/Users/alice/x", "/mnt/c/Users/[name removed]/x"),
        (
            "/System/Volumes/Data/Users/alice/x",
            "/System/Volumes/Data/Users/[name removed]/x",
        ),
        (
            "{\"p\":\"C:\\\\Users\\\\alice\\\\x\"}",
            "{\"[text removed]\":\"[text removed]\"}",
        ),
        ("at C:\\\\Users\\\\alice\\\\x", "at ~\\\\x"),
    ]
}
