// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's permissions under attack: one folder spelled several
//! ways, grants and revokes racing each other, and a manifest narrowed
//! while a folder is being linked.

use std::time::Duration;

use harness_toolkit::Grants;
use isonomic_client::ClientError;
use isonomic_proto::agents::{AppId, SessionId};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::permissions::{
    FolderAccess, GrantPermission, Grantable, KitState, LinkFolder, Revocable,
};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);
const APP: &str = "com.isonomic.attacked";

fn manifest(kits: &[&str]) -> Manifest {
    Manifest {
        id: APP.into(),
        name: "Attacked".into(),
        version: "0.1.0".into(),
        icon: "chat".into(),
        capabilities: Capabilities {
            agents: Some(AgentsAccess {
                kits: kits.iter().map(|k| k.to_string()).collect(),
            }),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn root(engine: &TestEngine) -> String {
    let root = engine.permissions().scratch_root();
    root.to_string_lossy().trim_end_matches('/').to_string()
}

fn folder(path: String, access: FolderAccess) -> GrantPermission {
    GrantPermission {
        app: APP.into(),
        grant: Grantable::Folder(LinkFolder { path, access }),
        session: None,
        expires_at: None,
    }
}

fn web() -> GrantPermission {
    GrantPermission {
        app: APP.into(),
        grant: Grantable::Kit("web".into()),
        session: None,
        expires_at: None,
    }
}

/// How many grants the agent host holds for the app.
fn held(engine: &TestEngine) -> usize {
    let (app, session) = (AppId::from(APP), SessionId::from("s-any"));
    engine
        .agents()
        .with(|host| host.grants.held(&app, &session).len())
}

#[tokio::test]
async fn one_folder_spelled_several_ways_is_linked_once() {
    let engine = TestEngine::new();
    engine.grant(&manifest(&["files"]));
    let shell = engine.client().permissions();
    let root = root(&engine);
    let spellings = [
        format!("{root}/Design"),
        format!("{root}/Design/"),
        format!("{root}//Design"),
        format!("{root}/./Design"),
        format!("{root}/Design/."),
        format!("{root}/.//Design///"),
    ];
    let mut ids = Vec::new();
    for path in &spellings {
        let granted = shell.grant(folder(path.clone(), FolderAccess::Read)).await;
        let granted = granted.unwrap_or_else(|e| panic!("{path}: {e:?}"));
        let names: Vec<&str> = granted.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Design"], "after linking {path}");
        ids.push(granted.folders[0].id.clone());
    }
    assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
    assert_eq!(held(&engine), 1);
    // One revoke ends it: no second spelling keeps the folder readable.
    let revoke = shell.revoke(APP, Revocable::Folder(ids[0].clone()));
    revoke.await.unwrap();
    assert!(shell.list(Some(APP)).await.unwrap().folders.is_empty());
    assert_eq!(held(&engine), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_grants_and_revokes_leave_the_host_holding_what_the_list_says() {
    let engine = TestEngine::new();
    engine.grant(&manifest(&["files", "web"]));
    let root = root(&engine);
    let mut tasks = Vec::new();
    for worker in 0..6u32 {
        let shell = engine.client().permissions();
        let root = root.clone();
        tasks.push(tokio::spawn(async move {
            for round in 0..40u32 {
                let path = format!("{root}/shared-{}", (worker + round) % 3);
                let access = match round % 2 {
                    0 => FolderAccess::Read,
                    _ => FolderAccess::ReadWrite,
                };
                let listed = match (worker + round) % 4 {
                    0 => shell.grant(web()).await,
                    1 => {
                        let off = shell.revoke(APP, Revocable::Kit("web".into()));
                        off.await.unwrap();
                        shell.list(Some(APP)).await
                    }
                    _ => shell.grant(folder(path, access)).await,
                };
                // Someone else may revoke the folder between the two calls.
                if let Some(folder) = listed.unwrap().folders.first() {
                    let gone = shell.revoke(APP, Revocable::Folder(folder.id.clone()));
                    match gone.await {
                        Ok(()) => {}
                        Err(ClientError::Engine(e)) => assert_eq!(e.code, ErrorCode::NotFound),
                        Err(other) => panic!("{other:?}"),
                    }
                }
            }
        }));
    }
    for task in tasks {
        timeout(LIMIT, task).await.unwrap().unwrap();
    }
    let listed = engine.client().permissions().list(Some(APP)).await.unwrap();
    let mut expected = 0;
    for folder in &listed.folders {
        expected += match folder.access {
            FolderAccess::ReadWrite => 2,
            _ => 1,
        };
    }
    if listed
        .kits
        .iter()
        .any(|k| k.kit == "web" && k.state == KitState::On)
    {
        expected += 2;
    }
    assert_eq!(held(&engine), expected, "{listed:?}");
    let mut names: Vec<&str> = listed.folders.iter().map(|f| f.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), listed.folders.len(), "{listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_linked_while_the_manifest_loses_the_files_kit_is_not_kept() {
    let engine = TestEngine::new();
    let root = root(&engine);
    for round in 0..400 {
        engine.grant(&manifest(&["files"]));
        let shell = engine.client().permissions();
        let path = format!("{root}/raced-{round}");
        let linking =
            tokio::spawn(async move { shell.grant(folder(path, FolderAccess::ReadWrite)).await });
        let narrowed = engine.clone();
        let narrowing = tokio::spawn(async move {
            tokio::task::yield_now().await;
            narrowed.grant(&manifest(&[]));
        });
        let _ = timeout(LIMIT, linking).await.unwrap().unwrap();
        narrowing.await.unwrap();
        // Whichever came first, the app no longer names the kit.
        let listed = engine.client().permissions().list(Some(APP)).await.unwrap();
        assert!(listed.folders.is_empty(), "round {round}: {listed:?}");
        assert_eq!(held(&engine), 0, "round {round}");
    }
}
