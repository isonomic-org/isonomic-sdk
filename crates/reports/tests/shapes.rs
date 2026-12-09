// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which names and shapes count as secret, and what stays: model names,
//! backtrace places, versions and prose come out as they went in.

use isonomic_reports::scrub::line;
use isonomic_reports::secrets::{secret_key, token_shaped};

#[test]
fn secret_names_match_in_any_case_and_by_word() {
    for name in [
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
        "session",
        "sessionId",
        "private_key",
        "privateKey",
        "credentials",
        "signature",
        "bearer",
        "recovery_phrase",
        "mnemonic",
        "seed",
        "email",
        "userEmail",
        "phone",
        "phone_number",
    ] {
        assert!(secret_key(name), "{name}");
    }
    for name in [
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
    ] {
        assert!(!secret_key(name), "{name}");
    }
}

#[test]
fn token_shapes() {
    for part in [
        "tok-chat-1",
        "ua-77",
        "iso_tok_x",
        "9f86d081884c7d659a2f",
        "AbCdEfGhIjKlMnOpQrSt1u",
    ] {
        assert!(token_shaped(part), "{part}");
    }
    for part in [
        "tok-",
        "chat-small-4b-instruct-q4",
        "b12387",
        "abe8fe4",
        "Library",
        "main",
    ] {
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
    ] {
        assert_eq!(line(text, Some("/Users/omar")), text);
    }
}

#[test]
fn each_shape_is_removed() {
    let cases = [
        ("password=hunter2 ok", "password=[key removed] ok"),
        (
            "token: \"x\" and sid = abc;",
            "token: \"[text removed]\" and sid = [key removed];",
        ),
        (
            "Authorization: Bearer abc.def ghi",
            "Authorization: Bearer [key removed]",
        ),
        ("Bearer abcdefgh1234 sent", "Bearer [key removed] sent"),
        (
            "at https://u:p@host/x?a=1&b",
            "at https://[key removed]@host/x?a=[text removed]&b",
        ),
        ("to a.b@example.com.", "to [email removed]."),
        (
            "/home/lena/x and file:///Users/lena/y",
            "~/x and file://~/y",
        ),
        (
            "Omar said hi to omar",
            "[name removed] said hi to [name removed]",
        ),
        ("t eyJhbGciOiJIUzI1NiJ9.e30.c2ln", "t [key removed]"),
        (
            "app tok-notes-1 and ua-83",
            "app [key removed] and [key removed]",
        ),
    ];
    for (text, want) in cases {
        let once = line(text, Some("/Users/omar"));
        assert_eq!(once, want, "{text}");
        assert_eq!(line(&once, Some("/Users/omar")), once, "{text}");
    }
}
