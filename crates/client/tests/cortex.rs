// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg(all(unix, feature = "cortex"))]

use isonomic_client::cortex::{Client, Failure, Query};
use std::os::unix::net::UnixStream;

#[test]
fn document_lookup_requires_a_distinct_stream_and_keeps_unicode() {
    let _: fn(UnixStream, u32) -> Result<Client, Failure> = Client::negotiate;
    let _: fn(UnixStream) -> Result<Client, Failure> = isonomic_client::cortex::connect;
    let query = Query::new("café 春");
    assert_eq!(query.text, "café 春");
    assert_eq!(query.limit, 20);
    assert_eq!(query.excerpt_bytes, 512);
    assert_eq!(Failure::Restart.status(), "restart");
    assert_eq!(Failure::UnsupportedMethod.status(), "unsupported_method");
}
