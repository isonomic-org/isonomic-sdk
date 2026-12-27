// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which call closes the subscription a reply opened, for the actor to
//! send when a stream's queue overflows.

use isonomic_proto::documents::Close;
use isonomic_proto::shared_state::CloseState;
use isonomic_proto::{Call, Reply};

/// The call that closes the subscription `reply` opened, if it has one.
/// Downloads have none: the engine owns them, and they run on regardless.
pub(super) fn closing(reply: &Reply) -> Option<Call> {
    let call = match *reply {
        Reply::Subscribed { subscription, .. } => Call::SystemUnsubscribe { subscription },
        Reply::Stream { subscription, .. } => Call::ModelsCancel { subscription },
        Reply::Listening { subscription } => Call::EventsUnsubscribe { subscription },
        Reply::LiveQuery { subscription, .. } => Call::SqlUnsubscribe { subscription },
        Reply::SessionStream { subscription } => Call::SessionsUnsubscribe { subscription },
        Reply::Shared(ref opened) => Call::SharedClose(CloseState {
            subscription: opened.subscription,
        }),
        Reply::DocumentOpened(ref opened) => Call::DocumentsClose(Close {
            subscription: opened.subscription,
        }),
        _ => return None,
    };
    Some(call)
}
