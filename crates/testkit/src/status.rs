// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `system.subscribe`: the engine's status as it is, then each service
//! change, and for the shell connection, file, account, remote-switch,
//! backup and wallet changes as they happen.

use std::sync::Arc;

use isonomic_proto::{Event, Reply, ServerMessage, Token};
use tokio::sync::broadcast;

use crate::conn::{result, Conn};
use crate::State;

/// Answer the subscribe and feed the subscription until it closes.
pub(crate) async fn subscribe(state: &Arc<State>, conn: &mut Conn, id: u64, token: Option<Token>) {
    let subscription = conn.open_subscription();
    let mut changes = state.changes.subscribe();
    let mut connection_changes = state.connection_changes.subscribe();
    let mut skill_changes = state.skills.changes.subscribe();
    let mut file_changes = state.file_changes.subscribe();
    let mut account_changes = state.account_changes.subscribe();
    let mut remote_changes = state.remote_changes.subscribe();
    let mut backup_changes = state.backup.changes.subscribe();
    let mut wallet_changes = state.wallet.changes.subscribe();
    let snapshot = state.system.lock().unwrap().clone();
    let _ = conn
        .out
        .send(result(
            id,
            Reply::Subscribed {
                subscription,
                snapshot,
            },
        ))
        .await;
    let events = conn.out.clone();
    // Service changes, and connection, skill and file changes for the
    // shell.
    let task = tokio::spawn(async move {
        loop {
            let got = tokio::select! {
                got = changes.recv() => take(got, Event::ServiceStatus),
                got = connection_changes.recv() => take(got, Event::Connection),
                got = skill_changes.recv() => take(got, Event::Skill),
                got = file_changes.recv() => take(got, Event::FileChange),
                got = account_changes.recv() => {
                    take(got, |change| Event::AccountChange(Box::new(change)))
                }
                got = remote_changes.recv() => take(got, |on| Event::RemoteState { on }),
                got = backup_changes.recv() => {
                    take(got, |backup| Event::BackupChange(Box::new(backup)))
                }
                got = wallet_changes.recv() => take(got, Event::WalletChange),
            };
            let event = match got {
                Some(Some(event)) => event,
                // A lagged receiver skips what it missed and goes on;
                // only a closed one ends the stream.
                Some(None) => continue,
                None => return,
            };
            let event = ServerMessage::Event {
                subscription,
                event,
            };
            if events.send(event).await.is_err() {
                return;
            }
        }
    });
    conn.track(subscription, task, None, token);
}

/// One change channel's next message as an event: `Some(None)` when the
/// receiver lagged, `None` once the channel closed.
fn take<T>(
    got: Result<T, broadcast::error::RecvError>,
    event: impl FnOnce(T) -> Event,
) -> Option<Option<Event>> {
    match got {
        Ok(change) => Some(Some(event(change))),
        Err(broadcast::error::RecvError::Lagged(_)) => Some(None),
        Err(broadcast::error::RecvError::Closed) => None,
    }
}
