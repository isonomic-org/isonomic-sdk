// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The wallet interface's checks that need no chain: malformed requests
//! refused first.

use isonomic_proto::wallet::{ChainCall, Request};
use isonomic_proto::{Call, ErrorCode};

use crate::{refused, Outcome, Target};

const TO: &str = "0x8c2f6e1a9d3b47c05e8a2d6f1b9c4e7a3d0f5b62";

fn call(to: &str, value: &str, data: &str) -> ChainCall {
    ChainCall {
        to: to.into(),
        value: value.into(),
        data: data.into(),
    }
}

/// A request with no calls, a call that is not an address, a whole number
/// and hex bytes, or no reason, is `bad_request` before anything else,
/// whether anyone is signed in or the chain is reachable.
pub async fn checked(target: Target) -> Outcome {
    let cases = [
        (vec![], "Pay", "a request with no calls"),
        (vec![call("0x12", "1", "")], "Pay", "a short address"),
        (
            vec![call(TO, "1.5", "")],
            "Pay",
            "a value that is not whole",
        ),
        (
            vec![call(TO, "0", "0xabc")],
            "Pay",
            "data that is not whole bytes",
        ),
        (vec![call(TO, "1", "")], " ", "a blank reason"),
    ];
    for (calls, reason, what) in cases {
        let reason = reason.into();
        let request = Call::WalletRequest(Request { calls, reason });
        refused(
            target.shell.call(request).await,
            ErrorCode::BadRequest,
            what,
        )?;
    }
    refused(
        target.shell.wallet().asks().result("").await,
        ErrorCode::BadRequest,
        "an empty request id",
    )
}
