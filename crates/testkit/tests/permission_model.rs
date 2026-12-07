// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's permissions against a model of themselves. Any
//! sequence of linking folders (spelled several ways, sharing names,
//! inside each other, or outside the scratch root), switching web access,
//! revoking, and approving a manifest with other kits, for two apps, must
//! answer what a small reference model says after every step, and the
//! agent host must hold exactly the grants the lists imply.

use std::collections::{BTreeMap, HashSet};

use harness_toolkit::Grants;
use isonomic_client::ClientError;
use isonomic_proto::agents::{AppId, SessionId};
use isonomic_proto::manifest::AgentsAccess;
use isonomic_proto::permissions::{
    FolderAccess, GrantPermission, Grantable, KitState, LinkFolder, Revocable,
};
use isonomic_proto::{Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;
use proptest::prelude::*;

const APPS: [&str; 2] = ["com.isonomic.modelled", "com.isonomic.modelled2"];
const KIT_SETS: [&[&str]; 4] = [&[], &["files"], &["web"], &["files", "web"]];

/// A path to link: how it is spelled after the scratch root, the folder
/// it names (spellings of one folder share it), and the folder's name.
/// No folder: the path is not strictly inside the root.
const PATHS: [(&str, Option<(&str, &str)>); 16] = [
    ("/Design", Some(("d", "Design"))),
    ("/Design/", Some(("d", "Design"))),
    ("/./Design", Some(("d", "Design"))),
    ("/x/Design", Some(("xd", "Design"))),
    ("/y/Design", Some(("yd", "Design"))),
    ("/Design 2", Some(("d2", "Design 2"))),
    ("/x/Design 2", Some(("xd2", "Design 2"))),
    ("/Design 3", Some(("d3", "Design 3"))),
    ("/Notes", Some(("n", "Notes"))),
    ("/Design/inner", Some(("di", "inner"))),
    ("", None),
    ("/", None),
    ("/../Design", None),
    ("/x/../Design", None),
    ("x/Design", None),
    ("relative", None),
];

fn manifest(app: &str, kits: &[&str]) -> Manifest {
    Manifest {
        id: app.into(),
        name: "Modelled".into(),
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

fn spelled(root: &str, path: usize) -> String {
    match PATHS[path].0 {
        "relative" => "Design".to_string(),
        suffix => format!("{root}{suffix}"),
    }
}

fn link(app: &str, path: String, access: FolderAccess) -> GrantPermission {
    GrantPermission {
        app: app.into(),
        grant: Grantable::Folder(LinkFolder { path, access }),
        session: None,
        expires_at: None,
    }
}

fn web(app: &str) -> GrantPermission {
    GrantPermission {
        app: app.into(),
        grant: Grantable::Kit("web".into()),
        session: None,
        expires_at: None,
    }
}

/// How many grants the agent host holds for the app.
fn held(engine: &TestEngine, app: &str) -> usize {
    let (app, session) = (AppId::from(app), SessionId::from("s-any"));
    engine
        .agents()
        .with(|host| host.grants.held(&app, &session).len())
}

#[derive(Debug, Clone)]
enum Step {
    /// App, path, read and write.
    Link(usize, usize, bool),
    /// App, on or off.
    Web(usize, bool),
    /// App, and which of its folders (or, past them, an id nobody holds
    /// or the other app's first folder).
    Unlink(usize, usize),
    /// App and a kit that is no switch of its own.
    RevokeOther(usize, bool),
    /// App and the kits its next manifest names.
    Approve(usize, usize),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        5 => (0..2usize, 0..PATHS.len(), any::<bool>()).prop_map(|(a, p, w)| Step::Link(a, p, w)),
        2 => (0..2usize, any::<bool>()).prop_map(|(a, on)| Step::Web(a, on)),
        3 => (0..2usize, 0..6usize).prop_map(|(a, n)| Step::Unlink(a, n)),
        1 => (0..2usize, any::<bool>()).prop_map(|(a, f)| Step::RevokeOther(a, f)),
        1 => (0..2usize, 0..KIT_SETS.len()).prop_map(|(a, k)| Step::Approve(a, k)),
    ]
}

#[derive(Debug, Clone, PartialEq)]
struct Folder {
    id: String,
    name: String,
    key: &'static str,
    path: String,
    write: bool,
}

/// What the reference model holds for one app.
#[derive(Debug, Default)]
struct App {
    kits: Vec<&'static str>,
    folders: Vec<Folder>,
    web: Option<bool>,
}

impl App {
    fn names(&self, kit: &str) -> bool {
        self.kits.contains(&kit)
    }

    /// The grants the host holds for it: one to read each folder, one
    /// more to change it, and two for web access.
    fn grants(&self) -> usize {
        let folders: usize = self.folders.iter().map(|f| 1 + f.write as usize).sum();
        folders + 2 * (self.web == Some(true)) as usize
    }
}

fn code<T: std::fmt::Debug>(answer: Result<T, ClientError>) -> Result<T, ErrorCode> {
    match answer {
        Ok(value) => Ok(value),
        Err(ClientError::Engine(error)) => {
            assert!(error.message.len() < 200, "{}", error.message.len());
            Err(error.code)
        }
        Err(other) => panic!("{other:?}"),
    }
}

async fn run(steps: Vec<Step>) {
    let engine = TestEngine::new();
    let shell = engine.client().permissions();
    let root = root(&engine);
    let mut model = [App::default(), App::default()];
    for (app, held) in APPS.iter().zip(&mut model) {
        engine.grant(&manifest(app, KIT_SETS[3]));
        held.kits = KIT_SETS[3].to_vec();
    }
    let mut minted = 0u64;
    let mut ids = HashSet::new();
    for (at, step) in steps.into_iter().enumerate() {
        let at = format!("step {at}: {step:?}");
        match step {
            Step::Link(a, path, write) => {
                let access = match write {
                    true => FolderAccess::ReadWrite,
                    false => FolderAccess::Read,
                };
                let sent = spelled(&root, path);
                let got = code(shell.grant(link(APPS[a], sent.clone(), access)).await);
                let app = &mut model[a];
                let want = match PATHS[path].1 {
                    _ if !app.names("files") => Err(ErrorCode::CapabilityDenied),
                    None => Err(ErrorCode::NotLinkable),
                    Some((key, base)) => {
                        match app.folders.iter_mut().find(|f| f.key == key) {
                            Some(folder) => folder.write = write,
                            None => {
                                minted += 1;
                                let taken = |name: &str| app.folders.iter().any(|f| f.name == name);
                                let name = (1..)
                                    .map(|n| match n {
                                        1 => base.to_string(),
                                        n => format!("{base} {n}"),
                                    })
                                    .find(|name| !taken(name))
                                    .unwrap();
                                app.folders.push(Folder {
                                    id: format!("folder-{minted}"),
                                    name,
                                    key,
                                    path: sent,
                                    write,
                                });
                            }
                        }
                        Ok(())
                    }
                };
                assert_eq!(got.map(|_| ()), want, "{at}");
            }
            Step::Web(a, on) => {
                let got = match on {
                    true => code(shell.grant(web(APPS[a])).await).map(|_| ()),
                    false => code(shell.revoke(APPS[a], Revocable::Kit("web".into())).await),
                };
                let app = &mut model[a];
                let want = match (app.names("web"), on) {
                    (true, _) => {
                        app.web = Some(on);
                        Ok(())
                    }
                    (false, true) => Err(ErrorCode::CapabilityDenied),
                    (false, false) => Err(ErrorCode::NotFound),
                };
                assert_eq!(got, want, "{at}");
            }
            Step::Unlink(a, nth) => {
                let own = model[a].folders.get(nth).map(|f| f.id.clone());
                let other = model[1 - a].folders.first().map(|f| f.id.clone());
                let id = match (own, nth) {
                    (Some(id), _) => id,
                    (None, 5) => other.unwrap_or("folder-0".into()),
                    (None, _) => "folder-99999".into(),
                };
                let got = code(shell.revoke(APPS[a], Revocable::Folder(id.clone())).await);
                let folders = &mut model[a].folders;
                let want = match folders.iter().position(|f| f.id == id) {
                    Some(place) => {
                        folders.remove(place);
                        Ok(())
                    }
                    None => Err(ErrorCode::NotFound),
                };
                assert_eq!(got, want, "{at}");
            }
            Step::RevokeOther(a, files) => {
                let kit = match files {
                    true => "files",
                    false => "telepathy",
                };
                let got = code(shell.revoke(APPS[a], Revocable::Kit(kit.into())).await);
                assert_eq!(got, Err(ErrorCode::NotFound), "{at}");
            }
            Step::Approve(a, kits) => {
                engine.grant(&manifest(APPS[a], KIT_SETS[kits]));
                let app = &mut model[a];
                app.kits = KIT_SETS[kits].to_vec();
                if !app.names("files") {
                    app.folders.clear();
                }
                if !app.names("web") {
                    app.web = None;
                }
            }
        }
        // After every step each app's list, as the shell and as the app
        // itself read it, is the model's, and the host holds its grants.
        for (a, app) in model.iter().enumerate() {
            let own = engine.app_client(&manifest(APPS[a], &app.kits));
            let lists = [
                shell.list(Some(APPS[a])).await.unwrap(),
                own.permissions().list(None).await.unwrap(),
            ];
            for list in lists {
                let folders: Vec<Folder> = list
                    .folders
                    .iter()
                    .map(|f| Folder {
                        id: f.id.clone(),
                        name: f.name.clone(),
                        key: app
                            .folders
                            .iter()
                            .find(|m| m.id == f.id)
                            .map_or("", |m| m.key),
                        path: f.path.clone(),
                        write: f.access == FolderAccess::ReadWrite,
                    })
                    .collect();
                assert_eq!(folders, app.folders, "{at}: app {a}");
                assert!(list.folders.iter().all(|f| f.reachable), "{at}");
                let switches: BTreeMap<&str, KitState> = list
                    .kits
                    .iter()
                    .map(|k| (k.kit.as_str(), k.state))
                    .collect();
                let web = app.names("web").then_some(match app.web {
                    None => KitState::NotAsked,
                    Some(true) => KitState::On,
                    Some(false) => KitState::Off,
                });
                let want: BTreeMap<&str, KitState> = web.map(|s| ("web", s)).into_iter().collect();
                assert_eq!(switches, want, "{at}: app {a}");
                assert_eq!(list.app.as_str(), APPS[a], "{at}");
                let names: HashSet<&str> = list.folders.iter().map(|f| f.name.as_str()).collect();
                assert_eq!(names.len(), list.folders.len(), "{at}: a name twice");
            }
            assert_eq!(held(&engine, APPS[a]), app.grants(), "{at}: app {a}");
            for folder in &app.folders {
                ids.insert(folder.id.clone());
            }
        }
        // An id is minted once: as many ids were ever seen as were minted.
        assert!(ids.len() as u64 <= minted, "{at}: {ids:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_run_of_links_switches_revokes_and_approvals_matches_a_model(
        steps in proptest::collection::vec(step(), 1..40),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(run(steps));
    }
}
