// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the window gives an app: a scoped client, settings, attention.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use isonomic_client::AppClient;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;

use crate::shell::{Shell, Sidebar};
use isonomic_ui as gpui;

/// Whether an app wants the user to look at it. Drives the dot on the rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Attention {
    #[default]
    None,
    /// Something new; no count.
    Dot,
    /// A number of things waiting, such as unread replies.
    Count(u32),
}

/// Where app settings are kept. The window supplies one; it keys every
/// value by app id, so one app never sees another's settings.
pub trait SettingsStore: Send + Sync + 'static {
    fn get(&self, app: &str, key: &str) -> Option<Value>;
    fn set(&self, app: &str, key: &str, value: Value);
    fn remove(&self, app: &str, key: &str);
}

/// A settings store in memory, for tests and until the engine stores
/// settings.
#[derive(Default)]
pub struct MemorySettings {
    values: Mutex<HashMap<(String, String), Value>>,
}

impl SettingsStore for MemorySettings {
    fn get(&self, app: &str, key: &str) -> Option<Value> {
        let key = (app.to_string(), key.to_string());
        self.values.lock().unwrap().get(&key).cloned()
    }

    fn set(&self, app: &str, key: &str, value: Value) {
        let key = (app.to_string(), key.to_string());
        self.values.lock().unwrap().insert(key, value);
    }

    fn remove(&self, app: &str, key: &str) {
        let key = (app.to_string(), key.to_string());
        self.values.lock().unwrap().remove(&key);
    }
}

/// One app's settings namespace. Values are plain JSON.
#[derive(Clone)]
pub struct Settings {
    app: Arc<str>,
    store: Arc<dyn SettingsStore>,
}

impl Settings {
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let value = self.store.get(&self.app, key)?;
        serde_json::from_value(value).ok()
    }

    pub fn set<T: Serialize>(&self, key: &str, value: &T) {
        if let Ok(value) = serde_json::to_value(value) {
            self.store.set(&self.app, key, value);
        }
    }

    pub fn remove(&self, key: &str) {
        self.store.remove(&self.app, key);
    }
}

/// Everything an app is given. Cheap to clone; pass it into views.
#[derive(Clone)]
pub struct AppContext {
    id: Arc<str>,
    client: AppClient,
    settings: Settings,
    attention: Arc<watch::Sender<Attention>>,
    window: crate::requests::Window,
    /// When this app's last report was taken, shared by every clone.
    reported: Arc<std::sync::Mutex<Option<std::time::Instant>>>,
    shell: Option<Arc<dyn Shell>>,
    sidebar: Arc<watch::Sender<Sidebar>>,
    user_actions: crate::user_action::Source,
}

impl AppContext {
    /// Made by the window for one app. The receiver is the window's side
    /// of the attention signal.
    pub fn new(
        id: &str,
        client: AppClient,
        store: Arc<dyn SettingsStore>,
    ) -> (Self, watch::Receiver<Attention>) {
        let (attention, watched) = watch::channel(Attention::None);
        let id: Arc<str> = Arc::from(id);
        let settings = Settings {
            app: Arc::clone(&id),
            store,
        };
        let cx = Self {
            id,
            client,
            settings,
            attention: Arc::new(attention),
            window: None,
            reported: Arc::default(),
            shell: None,
            sidebar: Arc::new(watch::channel(Sidebar::Expanded).0),
            user_actions: None,
        };
        (cx, watched)
    }

    /// The window's handler for [`AppContext::request`]. Without one, every
    /// request answers `false`.
    pub fn with_window(mut self, window: Arc<dyn crate::WindowRequests>) -> Self {
        self.window = Some(window);
        self
    }

    /// The window's source of user-action tokens for
    /// [`user_action`](Self::user_action). Without one, every ask answers
    /// [`UserActionError::Unavailable`](crate::UserActionError::Unavailable).
    pub fn with_user_actions(mut self, source: Arc<dyn crate::UserActionSource>) -> Self {
        self.user_actions = Some(source);
        self
    }

    /// The window's side of the shell header (see [`crate::shell`]). Without
    /// one, [`shell_header`](Self::shell_header) draws nothing.
    pub fn with_shell(mut self, shell: Arc<dyn Shell>) -> Self {
        self.shell = Some(shell);
        self
    }

    /// The window's element for the top of the app's sidebar, beside its
    /// toggle: the wordmark or the app switcher when expanded, the app's
    /// icon when collapsed. Draw it on every render of the sidebar, for
    /// the state last given to [`set_sidebar`](Self::set_sidebar). An app
    /// that places it draws no wordmark of its own, and says so with
    /// [`App::hosts_shell_header`](crate::App::hosts_shell_header).
    pub fn shell_header(&self, window: &mut gpui::Window, cx: &mut gpui::App) -> gpui::AnyElement {
        use gpui::IntoElement as _;
        match &self.shell {
            Some(shell) => shell.header(&self.id, self.sidebar(), window, cx),
            None => gpui::Empty.into_any_element(),
        }
    }

    /// The room to leave for the window's controls (the traffic lights) in
    /// the sidebar's current state: at the left of the top row when
    /// expanded, above the header when collapsed.
    pub fn shell_inset(&self) -> gpui::Pixels {
        match &self.shell {
            Some(shell) => shell.inset(self.sidebar()),
            None => gpui::px(0.),
        }
    }

    /// Tell the window whether the app's sidebar is collapsed, so it can
    /// draw the collapsed header and keep its controls clear.
    pub fn set_sidebar(&self, sidebar: Sidebar) {
        self.sidebar.send_if_modified(|current| {
            let changed = *current != sidebar;
            *current = sidebar;
            changed
        });
    }

    /// The sidebar's state as last set. `Expanded` until the app says.
    pub fn sidebar(&self) -> Sidebar {
        *self.sidebar.borrow()
    }

    /// The window's subscription to [`set_sidebar`](Self::set_sidebar).
    pub fn sidebar_changes(&self) -> watch::Receiver<Sidebar> {
        self.sidebar.subscribe()
    }

    /// Report a handled problem: the window adds the app's id and version,
    /// scrubs it and shows the person the problem-report notice. `true` when
    /// the window took it. At most one a [`REPORT_INTERVAL`](crate::REPORT_INTERVAL):
    /// a second within it answers `false` and reaches nothing. One the
    /// window refused does not count.
    pub fn report(&self, problem: crate::Problem) -> bool {
        self.request(crate::WindowRequest::Report(problem))
    }

    /// Ask the window to do something only it may, such as installing a
    /// model. `true` when the window took it on. The outcome shows where it
    /// always does: a model's state in `models.info`, say. A request
    /// [`WindowRequest::allowed`](crate::WindowRequest::allowed) refuses
    /// (a link that is not `isonomic://`, a save over
    /// [`MAX_OPENED_FILE`](crate::MAX_OPENED_FILE)) never reaches the
    /// window and answers `false`. Reports share the limit in
    /// [`report`](Self::report), including across clones. A report while
    /// the window is deciding on another also answers `false`.
    pub fn request(&self, request: crate::WindowRequest) -> bool {
        if !request.allowed() {
            return false;
        }
        let Some(window) = &self.window else {
            return false;
        };
        if !matches!(&request, crate::WindowRequest::Report(_)) {
            return window.request(&self.id, request);
        }
        // A window callback can make another request through a clone.
        // Never wait for that callback to return on its own thread.
        let mut last = match self.reported.try_lock() {
            Ok(last) => last,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
        };
        if last.is_some_and(|at| at.elapsed() < crate::REPORT_INTERVAL) {
            return false;
        }
        let taken = window.request(&self.id, request);
        if taken {
            *last = Some(std::time::Instant::now());
        }
        taken
    }

    /// The person's token for deciding `approval` in `session`, to pass to
    /// `agents().decide`. Call it from the handler of the person's click or
    /// key press on Allow or Deny, not later: the window answers only while
    /// this app's tab is focused and that input is being handled, and
    /// otherwise refuses with
    /// [`UserActionError::NoUserInput`](crate::UserActionError::NoUserInput).
    /// The window decides when this is called; the returned future only
    /// waits for the engine.
    pub fn user_action(
        &self,
        session: &isonomic_proto::agents::SessionId,
        approval: &isonomic_proto::agents::ApprovalId,
    ) -> crate::UserActionFuture {
        match &self.user_actions {
            Some(source) => source.user_action(&self.id, session, approval),
            None => Box::pin(async { Err(crate::UserActionError::Unavailable) }),
        }
    }

    /// The person's token for answering the ask card of `call`
    /// (`CallTarget::Result`, for `ClientToolResult::user_action`) or acting
    /// on the shown component of `call` (`CallTarget::Action`, for
    /// `agents().send_action`). As [`user_action`](Self::user_action): call
    /// it from the handler of the person's input on that card.
    pub fn call_user_action(
        &self,
        session: &isonomic_proto::agents::SessionId,
        call: &isonomic_proto::agents::CallId,
        target: isonomic_proto::agents::CallTarget,
    ) -> crate::UserActionFuture {
        match &self.user_actions {
            Some(source) => source.call_action(&self.id, session, call, target),
            None => Box::pin(async { Err(crate::UserActionError::Unavailable) }),
        }
    }

    /// The person's token for answering or skipping the open `question` of
    /// `session`, to pass in `AnswerQuestion::user_action` to
    /// `agents().answer`. The engine refuses an answer without one, a skip
    /// included. As [`user_action`](Self::user_action): call it from the
    /// handler of the person's input on that question.
    pub fn question_user_action(
        &self,
        session: &isonomic_proto::agents::SessionId,
        question: &isonomic_proto::agents::QuestionId,
    ) -> crate::UserActionFuture {
        match &self.user_actions {
            Some(source) => source.question_action(&self.id, session, question),
            None => Box::pin(async { Err(crate::UserActionError::Unavailable) }),
        }
    }

    /// The app's id, from its manifest.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The engine, under this app's token. Every call is checked against
    /// the app's manifest.
    pub fn client(&self) -> &AppClient {
        &self.client
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Ask for (or stop asking for) the user's attention.
    pub fn set_attention(&self, attention: Attention) {
        self.attention.send_replace(attention);
    }

    pub fn attention(&self) -> Attention {
        *self.attention.borrow()
    }
}
