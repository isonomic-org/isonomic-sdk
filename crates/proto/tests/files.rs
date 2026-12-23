// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The files interface under `proto::auth`: the undo is the window's
//! alone, and an app lists only its own changes, and only when its
//! manifest names the files kit.

use isonomic_proto::auth::{authorize, Caller, Interface};
use isonomic_proto::files::{ListChanges, UndoChange};
use isonomic_proto::lenient::{decode_server, FromServer};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::{Call, Capabilities, ErrorCode, Event, Manifest, ServerMessage};

const CHAT: &str = "com.isonomic.chat";

fn manifest(kits: Option<&[&str]>) -> Manifest {
    Manifest {
        id: CHAT.into(),
        name: "Chat".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: kits.map(|kits| AgentsAccess {
                kits: kits.iter().map(|k| k.to_string()).collect(),
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn as_app(manifest: &Manifest, call: &Call) -> Result<(), ErrorCode> {
    let caller = Caller::App {
        id: &manifest.id,
        capabilities: &manifest.capabilities,
    };
    authorize(caller, call).map_err(|e| e.code)
}

fn changes(app: Option<&str>) -> Call {
    Call::FilesChanges(ListChanges {
        app: app.map(Into::into),
        ..Default::default()
    })
}

fn undo(app: &str) -> Call {
    Call::FilesUndo(UndoChange {
        app: app.into(),
        change: "change-1".into(),
        overwrite: false,
    })
}

#[test]
fn an_app_token_never_undoes() {
    let app = manifest(Some(&["files"]));
    for call in [undo(CHAT), undo("com.isonomic.notes")] {
        assert_eq!(call.interface(), Interface::Files);
        assert!(call.window_only(), "{}", call.method());
        assert_eq!(as_app(&app, &call), Err(ErrorCode::CapabilityDenied));
        assert!(authorize(Caller::Shell, &call).is_ok());
    }
}

#[test]
fn an_app_lists_only_its_own_changes_and_only_with_the_files_kit() {
    let app = manifest(Some(&["files", "web"]));
    assert_eq!(as_app(&app, &changes(None)), Ok(()));
    assert_eq!(as_app(&app, &changes(Some(CHAT))), Ok(()));
    let other = changes(Some("com.isonomic.notes"));
    assert_eq!(as_app(&app, &other), Err(ErrorCode::CapabilityDenied));
    for narrow in [manifest(Some(&["web"])), manifest(None)] {
        let denied = Err(ErrorCode::CapabilityDenied);
        assert_eq!(as_app(&narrow, &changes(None)), denied);
    }
}

#[test]
fn the_shell_names_the_app() {
    assert!(authorize(Caller::Shell, &changes(Some(CHAT))).is_ok());
    let unnamed = authorize(Caller::Shell, &changes(None)).unwrap_err();
    assert_eq!(unnamed.code, ErrorCode::BadRequest);
}

/// An older client skips the event; this one reads it, whatever else a
/// newer engine adds to it.
#[test]
fn a_file_change_event_decodes_with_newer_fields() {
    let line = r#"{"type":"event","subscription":7,"event":"file_change","data":{"id":"change-1","app":"com.isonomic.chat","session":"s-1","call":"c-1","folder":"folder-1","path":"Design/a.md","kind":"write","at":1,"reversible":true,"undone":false,"waits_for":"change-2"}}"#;
    let FromServer::Message(message) = decode_server(line.as_bytes()) else {
        panic!("an event this build knows")
    };
    let ServerMessage::Event { event, .. } = message else {
        panic!("an event")
    };
    assert!(matches!(event, Event::FileChange(change) if change.can_undo()));
}
