// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A folder a check makes under the system's temporary directory, and
//! removes with what the engine put in it.

use std::path::PathBuf;

/// An empty folder under the temporary directory, removed on drop.
pub(crate) struct ScratchFolder(PathBuf);

impl ScratchFolder {
    pub(crate) fn new(name: &str) -> Result<Self, String> {
        let unique = format!("isonomic-conformance-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).map_err(|e| format!("a scratch folder: {e}"))?;
        Ok(Self(path))
    }

    /// The full path, as the wire takes it.
    pub(crate) fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for ScratchFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
