// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What an app asks the window to do for it: things only the window may
//! do, such as installing a model, which is the shell's alone on the wire,
//! opening another app's link or a Settings page, and saving or opening
//! files, since an app never touches the file system itself.

use std::sync::{Arc, Mutex};

/// A request from an app to the window. More kinds will come; match with a
/// wildcard arm.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowRequest {
    /// Install this local model: the window runs its download step with
    /// the person. The app learns the outcome from `models.info` (`stopped`
    /// once installed), not from the request.
    InstallModel { model: String },
    /// Report a handled problem. The window adds the app's id and version,
    /// scrubs it with `isonomic-reports`, and shows the person the
    /// problem-report notice. Made by [`AppContext::report`](crate::AppContext::report),
    /// which keeps to one a minute.
    Report(Problem),
    /// Open a deep link, usually another app's (`isonomic://<app>/...`).
    /// The window routes it to the app it names, opening that app's tab,
    /// as it does a link from global search. Only `isonomic://` links:
    /// `false` for any other scheme (`https:`, `file:`, `mailto:`) and for
    /// a link no app takes, so an app cannot send anything out this way.
    OpenLink { url: String },
    /// Open a page of the window's Settings, by its key (`voice`,
    /// `models`, `account`, ...). `false` for a page the window does not
    /// have. [`OWN_PAGE`] (`app`) is the page of the app that asks, its
    /// [`App::settings`](crate::App::settings); an app cannot name
    /// another app's page: a key with `/` or `.` in it is refused.
    OpenSettings { page: String },
    /// Save a file the app made. The window asks the person where, with
    /// `name` filled in, and writes it; the app never learns the path. The
    /// window shows the outcome; a cancelled save writes nothing.
    SaveFile(SaveFile),
    /// Let the person pick files to open. The window shows its open
    /// dialog and hands what they chose to [`App::files_opened`](crate::App::files_opened)
    /// with this ask's `tag`, an empty list when they cancel. The app never
    /// learns the paths. If the tab was unloaded meanwhile, the window
    /// builds it again first.
    OpenFiles(OpenFiles),
}

/// The [`WindowRequest::OpenSettings`] page that is the asking app's own.
pub const OWN_PAGE: &str = "app";

impl WindowRequest {
    /// Open the asking app's own page in Settings.
    pub fn open_own_settings() -> Self {
        Self::OpenSettings {
            page: OWN_PAGE.to_string(),
        }
    }
}

/// The largest file the window hands an app, and the largest it saves:
/// 256 MiB. Bigger ones are left out of a pick, and a bigger save is
/// refused (`false`).
pub const MAX_OPENED_FILE: usize = 256 << 20;

impl WindowRequest {
    /// Whether the window may take this request at all: `false` for an
    /// `OpenLink` that is not an `isonomic://` link and for a `SaveFile`
    /// over [`MAX_OPENED_FILE`]. [`AppContext::request`](crate::AppContext::request)
    /// checks it before the window sees the request; a window handling
    /// requests from elsewhere checks it too. Also `false` for an
    /// `OpenSettings` whose page has `/` or `.` in it, as another app's
    /// page (`app/<id>`) does.
    pub fn allowed(&self) -> bool {
        match self {
            Self::OpenLink { url } => url.starts_with("isonomic://"),
            Self::SaveFile(file) => file.data.len() <= MAX_OPENED_FILE,
            Self::OpenSettings { page } => page == OWN_PAGE || !page.contains(['/', '.']),
            _ => true,
        }
    }
}

/// A file for [`WindowRequest::SaveFile`].
#[derive(Clone, PartialEq, Eq)]
pub struct SaveFile {
    /// The suggested file name, with its extension (`Poster.png`).
    pub name: String,
    /// Its media type (`image/png`), which the dialog uses for the format.
    pub content_type: String,
    pub data: Vec<u8>,
}

/// What [`WindowRequest::OpenFiles`] asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenFiles {
    /// The app's own name for this ask, handed back with the files.
    pub tag: String,
    /// The media types or extensions the app reads (`image/png`, `.svg`);
    /// empty for any file.
    pub types: Vec<String>,
    /// Whether the person may pick more than one; when `false` the window
    /// hands at most one.
    pub multiple: bool,
}

/// A file the person picked, given to [`App::files_opened`](crate::App::files_opened).
/// The window may leave out a file it cannot read, or one over
/// [`MAX_OPENED_FILE`].
#[derive(Clone, PartialEq, Eq)]
pub struct OpenedFile {
    /// The file's name, without its folder.
    pub name: String,
    /// Its media type, as the window worked it out.
    pub content_type: String,
    pub data: Vec<u8>,
}

/// File contents are not printed.
fn file_debug(
    f: &mut std::fmt::Formatter<'_>,
    kind: &str,
    name: &str,
    content_type: &str,
    data: &[u8],
) -> std::fmt::Result {
    f.debug_struct(kind)
        .field("name", &name)
        .field("content_type", &content_type)
        .field("bytes", &data.len())
        .finish()
}

impl std::fmt::Debug for SaveFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        file_debug(f, "SaveFile", &self.name, &self.content_type, &self.data)
    }
}

impl std::fmt::Debug for OpenedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        file_debug(f, "OpenedFile", &self.name, &self.content_type, &self.data)
    }
}

/// A handled problem an app reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// One line: what went wrong, in plain words. No content the person
    /// typed.
    pub summary: String,
    /// Optional detail, such as an error code or the step that failed.
    pub detail: Option<String>,
}

/// An app reports at most one problem in this long.
pub const REPORT_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

/// The window's side: it decides what to do with each request. `true` when
/// it took the request on, `false` when it cannot (it does not handle that
/// kind, or the person is mid-way through something else).
pub trait WindowRequests: Send + Sync + 'static {
    fn request(&self, app: &str, request: WindowRequest) -> bool;
}

/// Every request, recorded, each taken on: the test host's window.
#[derive(Debug, Default)]
pub struct RecordedRequests {
    seen: Mutex<Vec<(String, WindowRequest)>>,
}

impl RecordedRequests {
    /// Every request so far, oldest first, with the app that made it.
    pub fn all(&self) -> Vec<(String, WindowRequest)> {
        self.seen.lock().unwrap().clone()
    }

    /// The problems reported so far, oldest first, with the app.
    pub fn reports(&self) -> Vec<(String, Problem)> {
        let seen = self.seen.lock().unwrap();
        let reported = seen.iter().filter_map(|(app, request)| match request {
            WindowRequest::Report(problem) => Some((app.clone(), problem.clone())),
            _ => None,
        });
        reported.collect()
    }
}

impl WindowRequests for RecordedRequests {
    fn request(&self, app: &str, request: WindowRequest) -> bool {
        self.seen.lock().unwrap().push((app.to_string(), request));
        true
    }
}

pub(crate) type Window = Option<Arc<dyn WindowRequests>>;
