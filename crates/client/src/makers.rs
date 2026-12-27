// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `makers` interface: who makes a model or a connector. Shell only;
//! an app's client has no way to reach it.

use isonomic_proto::makers::{GetMaker, Maker};
use isonomic_proto::{Call, Reply};

use crate::{Client, ClientError};

/// Maker calls, made as the shell.
#[derive(Clone)]
pub struct Makers {
    client: Client,
}

impl Makers {
    pub(crate) fn new(client: Client) -> Self {
        Self { client }
    }

    /// A maker by the `maker` id of a model's or a connector's facts: its
    /// name, links and whether its logo may be shown. `not_found` for an
    /// id the engine does not know; an engine older than the call answers
    /// `unknown_method`, and [`Models::maker`](crate::Models::maker) still
    /// answers a model's maker there.
    pub async fn get(&self, id: &str) -> Result<Maker, ClientError> {
        let call = Call::MakersGet(GetMaker { id: id.to_string() });
        match self.client.call(call).await? {
            Reply::Maker(maker) => Ok(maker),
            _ => Err(ClientError::UnexpectedReply),
        }
    }
}
