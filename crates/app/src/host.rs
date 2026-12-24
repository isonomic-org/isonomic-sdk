// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The window's side: registering app crates, opening them as tabs, and
//! routing hooks to them.

use isonomic_proto::Manifest;
use isonomic_ui::{self as gpui, AnyView, AppContext as _, Context, IntoElement, Render, Window};

use crate::settings::{AnySetting, Choice, Page};
use crate::{App, AppContext, OpenedFile, SearchHit};

type Build = fn(AppContext, &mut Window, &mut gpui::App) -> AnyView;
type OpenLink = fn(&AnyView, &str, &mut gpui::App) -> bool;
type Search = fn(&AnyView, &str, &mut gpui::App) -> Vec<SearchHit>;
type Unload = fn(&AnyView, &mut gpui::App);
type FilesOpened = fn(&AnyView, &str, Vec<OpenedFile>, &mut gpui::App);
type Options = fn(&AnyView, &str, &mut gpui::App) -> Vec<Choice>;
type RunAct = fn(&AnyView, &str, &mut Window, &mut gpui::App) -> bool;
type RowNote = fn(&AnyView, &str, &gpui::App) -> Option<String>;

/// The page hooks, routed to the app's root view.
#[derive(Clone, Copy)]
struct PageHooks {
    options: Options,
    run_act: RunAct,
    row_note: RowNote,
}

/// An app crate linked into the window. Make one with [`register`].
#[derive(Clone)]
pub struct Registration {
    manifest: Manifest,
    hosts_shell_header: bool,
    build: Build,
    open_link: OpenLink,
    search: Search,
    unload: Unload,
    files_opened: FilesOpened,
    settings: Option<Page>,
    all_settings: &'static [&'static dyn AnySetting],
    page: PageHooks,
}

fn options<A: App>(view: &AnyView, id: &str, cx: &mut gpui::App) -> Vec<Choice> {
    match view.clone().downcast::<A>() {
        Ok(app) => app.update(cx, |app, cx| app.options(id, cx)),
        Err(_) => vec![],
    }
}

fn run_act<A: App>(view: &AnyView, id: &str, window: &mut Window, cx: &mut gpui::App) -> bool {
    match view.clone().downcast::<A>() {
        Ok(app) => {
            app.update(cx, |app, cx| app.run_act(id, window, cx));
            true
        }
        Err(_) => false,
    }
}

fn row_note<A: App>(view: &AnyView, id: &str, cx: &gpui::App) -> Option<String> {
    let app = view.clone().downcast::<A>().ok()?;
    app.read(cx).row_note(id, cx)
}

fn open_link<A: App>(view: &AnyView, url: &str, cx: &mut gpui::App) -> bool {
    match view.clone().downcast::<A>() {
        Ok(app) => app.update(cx, |app, _| app.open_link(url)),
        Err(_) => false,
    }
}

fn search<A: App>(view: &AnyView, q: &str, cx: &mut gpui::App) -> Vec<SearchHit> {
    match view.clone().downcast::<A>() {
        Ok(app) => app.update(cx, |app, _| app.search(q)),
        Err(_) => vec![],
    }
}

fn files_opened<A: App>(view: &AnyView, tag: &str, files: Vec<OpenedFile>, cx: &mut gpui::App) {
    if let Ok(app) = view.clone().downcast::<A>() {
        app.update(cx, |app, cx| app.files_opened(tag, files, cx));
    }
}

fn unload<A: App>(view: &AnyView, cx: &mut gpui::App) {
    if let Ok(app) = view.clone().downcast::<A>() {
        app.update(cx, |app, _| app.on_unload());
    }
}

/// Register an app crate with the window.
pub fn register<A: App>() -> Registration {
    Registration {
        manifest: A::manifest(),
        hosts_shell_header: A::hosts_shell_header(),
        build: A::build,
        open_link: open_link::<A>,
        search: search::<A>,
        unload: unload::<A>,
        files_opened: files_opened::<A>,
        settings: A::settings(),
        all_settings: A::all_settings(),
        page: PageHooks {
            options: options::<A>,
            run_act: run_act::<A>,
            row_note: row_note::<A>,
        },
    }
}

impl Registration {
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The app's [`App::hosts_shell_header`]: whether the window leaves out
    /// its rail beside it.
    pub fn hosts_shell_header(&self) -> bool {
        self.hosts_shell_header
    }

    /// The app's settings page, read once at [`register`]: there whether
    /// or not the app was ever built.
    pub fn settings(&self) -> Option<&Page> {
        self.settings.as_ref()
    }

    /// The app's settings page as plain data, as the window draws it
    /// ([`Page::data`]).
    pub fn page_data(&self) -> Option<isonomic_proto::settings_page::PageData> {
        self.settings.as_ref().map(Page::data)
    }

    /// Every setting the app keeps ([`App::all_settings`]).
    pub fn all_settings(&self) -> &'static [&'static dyn AnySetting] {
        self.all_settings
    }

    /// Make the slots of the app's settings ([`crate::settings::add`]),
    /// so its page reads and writes them while the app is not built.
    pub fn add_settings(&self, cx: &mut gpui::App) {
        crate::settings::add(self.all_settings, cx)
    }

    /// Build the app's root view, with the context the window made for it
    /// (its token, settings and attention).
    pub fn open(&self, cx: AppContext, window: &mut Window, app: &mut gpui::App) -> LoadedApp {
        LoadedApp {
            id: self.manifest.id.clone(),
            view: (self.build)(cx, window, app),
            open_link: self.open_link,
            search: self.search,
            unload: self.unload,
            files_opened: self.files_opened,
            page: self.page,
        }
    }
}

/// An app that is open in a tab.
pub struct LoadedApp {
    id: String,
    view: AnyView,
    open_link: OpenLink,
    search: Search,
    unload: Unload,
    files_opened: FilesOpened,
    page: PageHooks,
}

impl LoadedApp {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The root view, to place in the tab.
    pub fn view(&self) -> AnyView {
        self.view.clone()
    }

    pub fn open_link(&self, url: &str, cx: &mut gpui::App) -> bool {
        (self.open_link)(&self.view, url, cx)
    }

    pub fn search(&self, q: &str, cx: &mut gpui::App) -> Vec<SearchHit> {
        (self.search)(&self.view, q, cx)
    }

    /// Hand the files the person picked for the app's
    /// [`WindowRequest::OpenFiles`](crate::WindowRequest::OpenFiles) with
    /// `tag` (empty when they cancelled). A file over
    /// [`MAX_OPENED_FILE`](crate::MAX_OPENED_FILE) is left out.
    pub fn files_opened(&self, tag: &str, files: Vec<OpenedFile>, cx: &mut gpui::App) {
        let mut files = files;
        files.retain(|f| f.data.len() <= crate::MAX_OPENED_FILE);
        (self.files_opened)(&self.view, tag, files, cx)
    }

    /// The items of the app's settings list `id` ([`App::options`]).
    pub fn options(&self, id: &str, cx: &mut gpui::App) -> Vec<Choice> {
        (self.page.options)(&self.view, id, cx)
    }

    /// Run the app's settings act `id` ([`App::run_act`]). `false` when
    /// the root view is not the app's own type, so nothing ran.
    pub fn run_act(&self, id: &str, window: &mut Window, cx: &mut gpui::App) -> bool {
        (self.page.run_act)(&self.view, id, window, cx)
    }

    /// The live second line of the app's settings row `id`
    /// ([`App::row_note`]).
    pub fn row_note(&self, id: &str, cx: &gpui::App) -> Option<String> {
        (self.page.row_note)(&self.view, id, cx)
    }

    /// Tell the app, then drop it. Reopening builds it again.
    pub fn unload(self, cx: &mut gpui::App) {
        (self.unload)(&self.view, cx);
    }
}

/// The simplest host for one app: a view that draws the app's root. The
/// window's tab host does the same, with the rail around it unless the app
/// hosts the shell header.
pub struct Tab {
    app: LoadedApp,
}

impl Tab {
    /// Open `registration` in a new entity.
    pub fn open(
        registration: &Registration,
        cx: AppContext,
        window: &mut Window,
        tab: &mut Context<Self>,
    ) -> Self {
        Self {
            app: registration.open(cx, window, tab),
        }
    }

    pub fn app(&self) -> &LoadedApp {
        &self.app
    }

    /// A new tab entity for `registration`, as for a popped-out window.
    pub fn new_entity(
        registration: &Registration,
        cx: AppContext,
        window: &mut Window,
        app: &mut gpui::App,
    ) -> gpui::Entity<Self> {
        app.new(|tab| Self::open(registration, cx, window, tab))
    }
}

impl Render for Tab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.app.view()
    }
}
