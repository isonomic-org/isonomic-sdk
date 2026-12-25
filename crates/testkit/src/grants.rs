// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Granting an app: its manifest checked and a token issued.

use std::sync::atomic::Ordering;

use isonomic_proto::manifest::ManifestError;
use isonomic_proto::{ErrorCode, Manifest, Token, WireError};

use crate::{ending, files, permissions, skills, Grant, State};

impl State {
    /// Validate a manifest and issue a token for it. Granting the same app
    /// again replaces its manifest and keeps earlier tokens working, like an
    /// engine whose tokens are derived from the manifest. What the app held
    /// for a kit the new manifest no longer names is dropped.
    pub(crate) fn grant(&self, manifest: Manifest) -> Result<(String, Token), WireError> {
        let invalid = |e: ManifestError| WireError::new(ErrorCode::InvalidManifest, e.to_string());
        manifest.validate().map_err(invalid)?;
        let mut grants = self.grants.lock().unwrap();
        let mut owners = self.owners.lock().unwrap();
        manifest.check_owners(owners.values()).map_err(invalid)?;
        owners.insert(manifest.id.clone(), manifest.clone());
        drop(owners);
        let n = self.next_token.fetch_add(1, Ordering::SeqCst);
        let token = Token::new(format!("tok-{}-{n}", manifest.id));
        let app = manifest.id.clone();
        for grant in grants.values_mut() {
            if grant.manifest.id == app {
                grant.manifest = manifest.clone();
            }
        }
        grants.insert(
            token.clone(),
            Grant {
                manifest: manifest.clone(),
            },
        );
        // Narrow before `grants` is let go: a permission granted meanwhile
        // would be checked against the new manifest and kept.
        permissions::narrow(self, &manifest);
        skills::on_grant(self, &app, &manifest);
        drop(grants);
        ending::end_unreadable(self, &manifest);
        // A dropped folder's changes can no longer be undone.
        files::sync(self);
        Ok((app, token))
    }
}
