// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! `system.subscribe`: the engine's status as it is, then each service
//! change, and for the shell connection, file, account, remote-switch and
//! backup changes as they happen.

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
            let event = tokio::select! {
                // A lagged receiver skips what it missed and
                // goes on; only a closed one ends the stream.
                change = changes.recv() => match change {
                    Ok(change) => Event::ServiceStatus(change),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                },
                change = connection_changes.recv() => match change {
                    Ok(change) => Event::Connection(change),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                },
                change = skill_changes.recv() => match change {
                    Ok(change) => Event::Skill(change),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                },
                change = file_changes.recv() => match change {
                    Ok(change) => Event::FileChange(change),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                },
                change = account_changes.recv() => match change {
                    Ok(change) => Event::AccountChange(Box::new(change)),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                },
                change = remote_changes.recv() => match change {
                    Ok(on) => Event::RemoteState { on },
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                },
                change = backup_changes.recv() => match change {
                    Ok(backup) => Event::BackupChange(Box::new(backup)),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                },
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
