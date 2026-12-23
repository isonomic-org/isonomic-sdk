// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `permissions` interface of the in-memory engine. Grants live in
//! memory, in the agent host's own `MemoryGrants`, so what the shell grants
//! here is what the host checks when it offers and judges kit tools. A
//! linked folder is also linked, empty, in the host's in-memory file store,
//! which is what the files kit reads and changes.
//!
//! Folders on disk are never opened. A path can be linked only when it lies
//! strictly inside the scratch root ([`FakePermissions::scratch_root`]);
//! anything else, the root included, is `not_linkable`, as the engine
//! answers for the places a person can never link.
//!
//! Not modelled: a grant for one session or with an end time answers
//! `unsupported`, and no remembered approval is listed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use harness_toolkit::files::MemoryFs;
use harness_toolkit::{MemoryGrants, Standing};
use isonomic_proto::agents::kits::{Effect, Scope, ScopeKind, KITS};
use isonomic_proto::agents::{AppId, UserActionToken};
use isonomic_proto::auth::authorize_kit;
use isonomic_proto::permissions::{
    Asked, FolderAccess, GrantPermission, Grantable, KitState, KitSwitch, LinkFolder, LinkedFolder,
    Permissions, Revocable, FILES_KIT,
};
use isonomic_proto::{Call, ErrorCode, Manifest, Reply, Token, WireError};

use crate::{Grant, State};

/// The kit whose switch stands for two grants: fetch, and act asking first.
const WEB_KIT: &str = "web";

#[derive(Default)]
struct Held {
    folders: Vec<LinkedFolder>,
    kits: BTreeMap<String, KitState>,
}

#[derive(Default)]
pub(crate) struct PermissionsState {
    apps: BTreeMap<String, Held>,
    next_folder: u64,
    /// Every folder id ever linked, with its app.
    linked_once: HashSet<(String, String)>,
    next_action: u64,
    /// User-action tokens minted and not yet spent, by app.
    actions: HashSet<(String, String)>,
    /// What the window was asked to show, oldest first.
    requests: Vec<(String, Asked)>,
}

fn error(code: ErrorCode, message: impl Into<String>) -> WireError {
    WireError::new(code, message)
}

fn not_found() -> WireError {
    error(ErrorCode::NotFound, "no such permission for this app")
}

fn folder_scope(folder: &LinkedFolder) -> Scope {
    Scope {
        kind: ScopeKind::Folder,
        id: folder.id.clone(),
        label: folder.name.clone(),
    }
}

/// The grants a linked folder stands for: read without asking, and for
/// read and write a change that asks first.
fn folder_grants(app: &str, folder: &LinkedFolder) -> Vec<Standing> {
    let grant = |effect, ask_first| Standing {
        app: AppId::from(app),
        effect,
        scope: folder_scope(folder),
        ask_first,
    };
    let mut grants = vec![grant(Effect::ReadsPrivateData, false)];
    if folder.access == FolderAccess::ReadWrite {
        grants.push(grant(Effect::ModifiesData, true));
    }
    grants
}

/// The two grants web access stands for: fetch on the web without asking,
/// and act on any site asking first.
fn web_grants(app: &str) -> Vec<Standing> {
    let grant = |effect, kind, label: &str, ask_first| Standing {
        app: AppId::from(app),
        effect,
        scope: Scope {
            kind,
            id: "*".into(),
            label: label.into(),
        },
        ask_first,
    };
    vec![
        grant(
            Effect::IngestsUntrustedContent,
            ScopeKind::Web,
            "The web",
            false,
        ),
        grant(Effect::ActsOutward, ScopeKind::Site, "Any site", true),
    ]
}

fn replace(grants: &MemoryGrants, standing: Vec<Standing>) {
    for grant in &standing {
        grants.revoke(&grant.app, &grant.scope);
    }
    standing.into_iter().for_each(|grant| grants.issue(grant));
}

fn withdraw(grants: &MemoryGrants, standing: Vec<Standing>) {
    for grant in &standing {
        grants.revoke(&grant.app, &grant.scope);
    }
}

/// The scratch root: the only place a folder can be linked from.
fn scratch_root() -> PathBuf {
    std::env::temp_dir()
}

/// Strictly inside the scratch root, by its components alone: nothing is
/// opened or resolved. The comparison is case-sensitive, so on Windows a
/// path spelled with a different case from the root is refused.
fn linkable(path: &str) -> bool {
    let path = Path::new(path);
    let root = scratch_root();
    path.is_absolute()
        && plain(path.components().map(Part::of))
        && path.starts_with(&root)
        && path != root
}

/// What [`plain`] needs to know of a path component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// A drive or share, as `C:` on Windows.
    Prefix,
    Root,
    Normal,
    /// `.` or `..`.
    Relative,
}

impl Part {
    fn of(component: Component<'_>) -> Self {
        match component {
            Component::Prefix(_) => Part::Prefix,
            Component::RootDir => Part::Root,
            Component::Normal(_) => Part::Normal,
            Component::CurDir | Component::ParentDir => Part::Relative,
        }
    }
}

/// Only a root and names, after at most one leading prefix: a Windows
/// path starts with its drive, so every absolute one has a prefix.
fn plain(parts: impl IntoIterator<Item = Part>) -> bool {
    let mut parts = parts.into_iter().peekable();
    parts.next_if_eq(&Part::Prefix);
    parts.all(|p| matches!(p, Part::Root | Part::Normal))
}

impl PermissionsState {
    /// Whether `folder` is linked to `app` now.
    pub(crate) fn links(&self, app: &str, folder: &str) -> bool {
        let held = self.apps.get(app);
        held.is_some_and(|h| h.folders.iter().any(|f| f.id == folder))
    }

    /// The name of `folder` when it is linked to `app` for reading only.
    pub(crate) fn read_only_name(&self, app: &str, folder: &str) -> Option<String> {
        let held = self.apps.get(app)?;
        let found = held.folders.iter().find(|f| f.id == folder);
        let read = found.filter(|f| f.access == FolderAccess::Read);
        read.map(|f| f.name.clone())
    }

    /// Whether `folder` is or once was linked to `app`.
    pub(crate) fn linked_once(&self, app: &str, folder: &str) -> bool {
        let key = (app.to_string(), folder.to_string());
        self.linked_once.contains(&key)
    }

    /// Whether any folder was ever linked to any app.
    pub(crate) fn ever_linked(&self) -> bool {
        self.next_folder > 0
    }

    fn list(&self, manifest: &Manifest) -> Permissions {
        let held = self.apps.get(&manifest.id);
        let named = manifest.capabilities.agents.as_ref();
        let kits = named.map(|a| a.kits.as_slice()).unwrap_or_default();
        let switch = |kit: &String| KitSwitch {
            kit: kit.clone(),
            state: held
                .and_then(|h| h.kits.get(kit).copied())
                .unwrap_or(KitState::NotAsked),
        };
        Permissions {
            app: AppId::from(manifest.id.as_str()),
            folders: held.map(|h| h.folders.clone()).unwrap_or_default(),
            kits: kits
                .iter()
                .filter(|kit| *kit != FILES_KIT)
                .map(switch)
                .collect(),
            approvals: Vec::new(),
        }
    }

    fn link(
        &mut self,
        app: &str,
        link: LinkFolder,
        (grants, files): (&MemoryGrants, &MemoryFs),
    ) -> Result<(), WireError> {
        if link.access == FolderAccess::Unrecognized {
            return Err(error(ErrorCode::BadRequest, "no such folder access"));
        }
        if !linkable(&link.path) {
            let message = "This folder cannot be linked.";
            return Err(error(ErrorCode::NotLinkable, message));
        }
        let held = self.apps.entry(app.to_string()).or_default();
        let folder = match held.folders.iter_mut().find(|f| f.path == link.path) {
            Some(folder) => {
                folder.access = link.access;
                folder.clone()
            }
            None => {
                self.next_folder += 1;
                let last = Path::new(&link.path).file_name();
                let base = last.unwrap_or_default().to_string_lossy().into_owned();
                // Names are how files are addressed, so each is unique.
                let taken = |name: &str| held.folders.iter().any(|f| f.name == name);
                let name = (1..)
                    .map(|n| match n {
                        1 => base.clone(),
                        n => format!("{base} {n}"),
                    })
                    .find(|name| !taken(name))
                    .unwrap_or_default();
                let folder = LinkedFolder {
                    id: format!("folder-{}", self.next_folder),
                    name,
                    path: link.path,
                    access: link.access,
                    reachable: true,
                };
                held.folders.push(folder.clone());
                let once = (app.to_string(), folder.id.clone());
                self.linked_once.insert(once);
                folder
            }
        };
        replace(grants, folder_grants(app, &folder));
        files.unlink(app, &folder.id);
        let read_only = folder.access == FolderAccess::Read;
        files.link(app, &folder.id, &folder.name, read_only);
        Ok(())
    }

    fn switch(&mut self, app: &str, kit: &str, on: bool, grants: &MemoryGrants) {
        let state = match on {
            true => KitState::On,
            false => KitState::Off,
        };
        let held = self.apps.entry(app.to_string()).or_default();
        held.kits.insert(kit.to_string(), state);
        match (kit, on) {
            (WEB_KIT, true) => replace(grants, web_grants(app)),
            (WEB_KIT, false) => withdraw(grants, web_grants(app)),
            _ => {}
        }
    }

    fn revoke(
        &mut self,
        manifest: &Manifest,
        permission: Revocable,
        (grants, files): (&MemoryGrants, &MemoryFs),
    ) -> Result<(), WireError> {
        let app = manifest.id.as_str();
        match permission {
            Revocable::Folder(id) => {
                let held = self.apps.get_mut(app).ok_or_else(not_found)?;
                let at = held.folders.iter().position(|f| f.id == id);
                let folder = held.folders.remove(at.ok_or_else(not_found)?);
                withdraw(grants, folder_grants(app, &folder));
                files.unlink(app, &folder.id);
            }
            Revocable::Kit(kit) => {
                if kit == FILES_KIT || authorize_kit(manifest, &kit).is_err() {
                    return Err(not_found());
                }
                self.switch(app, &kit, false, grants);
            }
            Revocable::Approval(_) => return Err(not_found()),
        }
        Ok(())
    }

    /// Drop what the app holds for every kit `manifest` does not name: its
    /// folders without `files`, and each other kit's switch and grants.
    fn narrow(&mut self, manifest: &Manifest, (grants, files): (&MemoryGrants, &MemoryFs)) {
        let app = manifest.id.as_str();
        let Some(held) = self.apps.get_mut(app) else {
            return;
        };
        let named = |kit: &str| authorize_kit(manifest, kit).is_ok();
        if !named(FILES_KIT) {
            for folder in held.folders.drain(..) {
                withdraw(grants, folder_grants(app, &folder));
                files.unlink(app, &folder.id);
            }
        }
        held.kits.retain(|kit, _| named(kit));
        if !named(WEB_KIT) {
            withdraw(grants, web_grants(app));
        }
    }

    /// Give a fresh host every grant the permissions here stand for.
    pub(crate) fn reissue(&self, grants: &MemoryGrants) {
        for (app, held) in &self.apps {
            for folder in &held.folders {
                replace(grants, folder_grants(app, folder));
            }
            if held.kits.get(WEB_KIT) == Some(&KitState::On) {
                replace(grants, web_grants(app));
            }
        }
    }
}

/// The shell approved `manifest`, perhaps naming fewer kits than the one
/// before it: the app keeps nothing for a kit it no longer names. Called
/// with `grants` held, from the manifest's replacement on, so no grant is
/// made between the two.
pub(crate) fn narrow(state: &State, manifest: &Manifest) {
    let agents = state.agents.lock().unwrap();
    let mut permissions = state.permissions.lock().unwrap();
    let held = (&*agents.memory.grants, &*agents.files);
    permissions.narrow(manifest, held);
}

/// The newest manifest the shell approved for `app`. Keep `grants` locked
/// until what the manifest allowed is done: the shell replaces a manifest,
/// and drops what it no longer names, only under that lock.
fn manifest_of(grants: &HashMap<Token, Grant>, app: &str) -> Result<Manifest, WireError> {
    let found = grants.values().find(|g| g.manifest.id == app);
    found
        .map(|g| g.manifest.clone())
        .ok_or_else(|| error(ErrorCode::NotFound, "no such app"))
}

fn grant(state: &State, request: GrantPermission) -> Result<Reply, WireError> {
    // The kit is checked, and the folder linked or the switch turned on,
    // under the manifest that is current all the while.
    let approved = state.grants.lock().unwrap();
    let manifest = manifest_of(&approved, request.app.as_str())?;
    authorize_kit(&manifest, request.grant.kit())?;
    #[cfg(test)]
    at_once::checked();
    if request.session.is_some() || request.expires_at.is_some() {
        let message = "the test engine grants neither for one session nor until a time";
        return Err(error(ErrorCode::Unsupported, message));
    }
    let agents = state.agents.lock().unwrap();
    let mut permissions = state.permissions.lock().unwrap();
    let grants = &agents.memory.grants;
    match request.grant {
        Grantable::Folder(link) => permissions.link(&manifest.id, link, (grants, &agents.files))?,
        Grantable::Kit(kit) if kit == FILES_KIT => {
            let message = "the files kit is granted by linking a folder";
            return Err(error(ErrorCode::BadRequest, message));
        }
        Grantable::Kit(kit) if !KITS.contains(&kit.as_str()) => {
            return Err(error(ErrorCode::BadRequest, "no such kit"));
        }
        Grantable::Kit(kit) => permissions.switch(&manifest.id, &kit, true, grants),
    }
    Ok(Reply::Permissions(Box::new(permissions.list(&manifest))))
}

/// Answer one `permissions.*` call. `proto::auth` has already kept apps
/// out of grant and revoke, out of other apps' lists, and away from kits
/// their manifests do not name.
pub(crate) fn answer(state: &State, app: Option<&str>, call: Call) -> Result<Reply, WireError> {
    match call {
        Call::PermissionsGrant(request) => grant(state, request),
        Call::PermissionsList(request) => {
            let named = request.app.as_ref().map(AppId::as_str).or(app);
            let approved = state.grants.lock().unwrap();
            let manifest = manifest_of(&approved, named.unwrap_or_default())?;
            let permissions = state.permissions.lock().unwrap();
            Ok(Reply::Permissions(Box::new(permissions.list(&manifest))))
        }
        Call::PermissionsRevoke(request) => {
            // Another app's permissions, and an app the engine never
            // approved, answer as if they did not exist.
            let approved = state.grants.lock().unwrap();
            let manifest = manifest_of(&approved, request.app.as_str());
            let manifest = manifest.map_err(|_| not_found())?;
            let agents = state.agents.lock().unwrap();
            let mut permissions = state.permissions.lock().unwrap();
            let held = (&*agents.memory.grants, &*agents.files);
            permissions.revoke(&manifest, request.permission, held)?;
            Ok(Reply::Done {})
        }
        Call::PermissionsRequest(request) => {
            let app = app.unwrap_or_default().to_string();
            let mut permissions = state.permissions.lock().unwrap();
            let token = request.user_action.map(UserActionToken::into_string);
            let token = token.unwrap_or_default();
            if !permissions.actions.remove(&(app.clone(), token)) {
                let message = "Asking the person for a permission needs a user action.";
                return Err(error(ErrorCode::MissingUserAction, message));
            }
            permissions.requests.push((app, request.ask));
            Ok(Reply::Done {})
        }
        other => Err(error(
            ErrorCode::UnknownMethod,
            format!("the testkit has no method {}", other.method()),
        )),
    }
}

/// Scripting handle for the fake permissions. Cheap to clone.
#[derive(Clone)]
pub struct FakePermissions {
    pub(crate) state: Arc<State>,
}

impl FakePermissions {
    /// The scratch root: a folder can be linked only from strictly inside
    /// it. The test engine never opens or creates anything there.
    pub fn scratch_root(&self) -> PathBuf {
        scratch_root()
    }

    /// A user-action token for `app`, as the window mints one when the
    /// person acts. Pass it to `permissions.request`; it is spent by the
    /// first request that carries it, and cannot be worked out from `app`.
    pub fn user_action(&self, app: &str) -> UserActionToken {
        let mut permissions = self.state.permissions.lock().unwrap();
        permissions.next_action += 1;
        // Opaque, so an app cannot work one out from its id and a count.
        let n = permissions.next_action;
        let seed = std::collections::hash_map::RandomState::new();
        let token = format!(
            "ua-p{n}-{:016x}",
            std::hash::BuildHasher::hash_one(&seed, n)
        );
        permissions.actions.insert((app.to_string(), token.clone()));
        UserActionToken::new(token)
    }

    /// What the window was asked to show, oldest first: the app and what it
    /// asked for. A refused request is never here.
    pub fn requests(&self) -> Vec<(String, Asked)> {
        self.state.permissions.lock().unwrap().requests.clone()
    }
}

#[cfg(test)]
#[path = "permissions_at_once.rs"]
mod at_once;

impl crate::TestEngine {
    /// Linked folders, kit switches and the grants behind them: the scratch
    /// root, the person's user-action tokens, and what the window was asked
    /// to show.
    pub fn permissions(&self) -> FakePermissions {
        FakePermissions {
            state: Arc::clone(&self.state),
        }
    }
}
