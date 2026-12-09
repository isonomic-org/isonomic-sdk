// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The permissions interface's own tests: which paths link, and a grant
//! made while the shell approves a manifest that names fewer kits.

use std::cell::RefCell;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use harness_toolkit::Grants;
use isonomic_proto::agents::{AppId, SessionId};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::permissions::{FolderAccess, GrantPermission, Grantable, LinkFolder};
use isonomic_proto::{Call, Capabilities, Manifest};

use super::{answer, linkable, plain, scratch_root, Part};
use crate::TestEngine;

thread_local! {
    /// Run once, on this thread, right after a grant's kit is checked.
    static CHECKED: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
}

pub(super) fn checked() {
    if let Some(hook) = CHECKED.with(|hook| hook.borrow_mut().take()) {
        hook();
    }
}

#[test]
fn a_leading_prefix_is_plain() {
    use Part::*;
    assert!(plain([Root, Normal, Normal]));
    assert!(plain([Prefix, Root, Normal, Normal]));
    assert!(!plain([Prefix, Prefix, Root, Normal]));
    assert!(!plain([Root, Prefix, Normal]));
    assert!(!plain([Prefix, Root, Relative, Normal]));
    assert!(!plain([Root, Normal, Relative]));
}

#[test]
fn a_folder_inside_the_scratch_root_links() {
    let root = scratch_root();
    let inside = root.join("project");
    assert!(linkable(inside.to_str().unwrap()));
    assert!(!linkable(root.to_str().unwrap()));
    let escape = root.join("..").join("elsewhere");
    assert!(!linkable(escape.to_str().unwrap()));
    assert!(!linkable("project"));
}

const APP: &str = "com.isonomic.notes";

fn manifest(kits: &[&str]) -> Manifest {
    Manifest {
        id: APP.into(),
        name: "Notes".into(),
        version: "0.1.0".into(),
        icon: "notes".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess {
                kits: kits.iter().map(|k| k.to_string()).collect(),
                ..Default::default()
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

/// Make `grant` while the shell approves a manifest naming neither
/// `files` nor `web`: the approval starts once the grant's kit is checked,
/// and the grant goes on once the approval is done, or after a while if
/// the approval has to wait for the grant. Either way the app ends up
/// holding nothing.
fn grant_while_narrowing(grant: Grantable) {
    let engine = TestEngine::new();
    engine.grant(&manifest(&["files", "web"]));
    let (state, shell) = (engine.state.clone(), engine.state.clone());
    let (checked, on_check) = mpsc::channel();
    let (approved, on_approval) = mpsc::channel();
    let app = thread::spawn(move || {
        CHECKED.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                checked.send(()).unwrap();
                let _ = on_approval.recv_timeout(Duration::from_millis(300));
            }));
        });
        let request = GrantPermission {
            app: APP.into(),
            grant,
            session: None,
            expires_at: None,
        };
        answer(&state, None, Call::PermissionsGrant(request)).unwrap();
    });
    on_check.recv().unwrap();
    let narrower = thread::spawn(move || {
        shell.grant(manifest(&["memory"])).unwrap();
        let _ = approved.send(());
    });
    app.join().unwrap();
    narrower.join().unwrap();

    let held = engine.state.permissions.lock().unwrap();
    let kept = held.apps.get(APP).unwrap();
    assert!(kept.folders.is_empty(), "{:?}", kept.folders);
    assert!(kept.kits.is_empty(), "{:?}", kept.kits);
    let agents = engine.state.agents.lock().unwrap();
    let (app, session) = (AppId::from(APP), SessionId::from("s-any"));
    let standing = agents.memory.grants.held(&app, &session);
    assert!(standing.is_empty(), "{standing:?}");
}

#[test]
fn a_folder_linked_while_files_is_dropped_stays_unlinked() {
    let path = scratch_root().join("project");
    let link = LinkFolder {
        path: path.to_string_lossy().into_owned(),
        access: FolderAccess::ReadWrite,
    };
    grant_while_narrowing(Grantable::Folder(link));
}

#[test]
fn web_switched_on_while_web_is_dropped_stays_off() {
    grant_while_narrowing(Grantable::Kit("web".into()));
}
