// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A headless host for app tests: the in-memory engine, a token granted
//! from the app's own manifest, and a GPUI test window.
//!
//! The testkit enforces the token, so an app cannot pass its tests while
//! calling something its manifest does not allow.
//!
//! ```ignore
//! use isonomic_app::ui;
//!
//! #[ui::test]
//! fn shows_the_models(cx: &mut TestAppContext) {
//!     let host = TestHost::new();
//!     let open = host.open::<Hello>(cx);
//!     let hello = open.root::<Hello>(cx);
//!     wait_until(cx, &hello, |hello| !hello.models().is_empty());
//! }
//! ```

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use isonomic_client::Client;
use isonomic_testkit::TestEngine;
use isonomic_ui::{self as gpui, AnyElement, Entity, TestAppContext, Window, WindowHandle};
use tokio::sync::watch;

use crate::shell::{ProductWordmark, Shell, Sidebar};
use crate::{
    register, App, AppContext, Attention, MemorySettings, RecordedRequests, Tab, UserActionError,
    UserActionFuture, UserActionSource, WindowRequest,
};

/// How long [`wait_until`] waits before failing the test.
pub const WAIT: Duration = Duration::from_secs(10);

/// An engine, a shell client on its own Tokio runtime, and app settings in
/// memory. The UI side runs on GPUI's test executor, as in the window.
pub struct TestHost {
    engine: TestEngine,
    client: Client,
    settings: Arc<MemorySettings>,
    requests: Arc<RecordedRequests>,
    headers: Arc<Mutex<Vec<(String, Sidebar)>>>,
    user_actions: Arc<TestUserActions>,
    runtime: tokio::runtime::Runtime,
}

/// The test host's token source, with the window's policy: the testkit
/// mints a token only for the focused app ([`TestHost::focus`]), and only
/// while the person is acting there: once per input event inside
/// [`TestHost::user_input`], or for each ask while
/// [`TestHost::set_user_input`] holds it on. Otherwise it refuses with
/// `no_user_input`, as the window does.
struct TestUserActions {
    engine: TestEngine,
    input: Mutex<Input>,
    asked: Mutex<Vec<String>>,
}

/// Who the person is acting in, and whether they are acting now.
#[derive(Default)]
struct Input {
    /// The app whose tab has focus: the one opened last, or the one named
    /// to [`TestHost::focus`].
    focused: Option<String>,
    /// Inside [`TestHost::user_input`]: `Some(false)` until that input
    /// event's one token is given, then `Some(true)`.
    event: Option<bool>,
    /// [`TestHost::set_user_input`]: every ask counts as a fresh input.
    held: bool,
}

impl Input {
    /// Whether `app` may have a token now; an input event's one token is
    /// spent by saying yes.
    fn take(&mut self, app: &str) -> bool {
        if self.focused.as_deref() != Some(app) {
            return false;
        }
        match self.event {
            Some(false) => {
                self.event = Some(true);
                true
            }
            Some(true) => false,
            None => self.held,
        }
    }
}

impl UserActionSource for TestUserActions {
    fn user_action(
        &self,
        app: &str,
        session: &isonomic_proto::agents::SessionId,
        approval: &isonomic_proto::agents::ApprovalId,
    ) -> UserActionFuture {
        self.asked.lock().unwrap().push(app.to_string());
        if !self.input.lock().unwrap().take(app) {
            return Box::pin(async { Err(UserActionError::NoUserInput) });
        }
        let token = self
            .engine
            .agents()
            .user_action(Some(app), session, approval);
        Box::pin(async move { Ok(token) })
    }

    fn question_action(
        &self,
        app: &str,
        session: &isonomic_proto::agents::SessionId,
        question: &isonomic_proto::agents::QuestionId,
    ) -> UserActionFuture {
        self.asked.lock().unwrap().push(app.to_string());
        if !self.input.lock().unwrap().take(app) {
            return Box::pin(async { Err(UserActionError::NoUserInput) });
        }
        let token = self
            .engine
            .agents()
            .answer_action(Some(app), session, question);
        Box::pin(async move { Ok(token) })
    }
}

/// The test host's shell: the window's one-app header
/// ([`ProductWordmark`]), with every draw recorded.
struct TestShell {
    header: ProductWordmark,
    drawn: Arc<Mutex<Vec<(String, Sidebar)>>>,
}

impl Shell for TestShell {
    fn header(
        &self,
        app: &str,
        sidebar: Sidebar,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> AnyElement {
        self.drawn.lock().unwrap().push((app.to_string(), sidebar));
        self.header.header(app, sidebar, window, cx)
    }
}

impl Default for TestHost {
    fn default() -> Self {
        Self::new()
    }
}

impl TestHost {
    pub fn new() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a Tokio runtime for the client");
        let engine = runtime.block_on(async { TestEngine::new() });
        let client = engine.client_on(runtime.handle());
        let user_actions = Arc::new(TestUserActions {
            engine: engine.clone(),
            input: Mutex::default(),
            asked: Mutex::default(),
        });
        Self {
            engine,
            user_actions,
            client,
            settings: Arc::new(MemorySettings::default()),
            requests: Arc::new(RecordedRequests::default()),
            headers: Arc::default(),
            runtime,
        }
    }

    /// Script the engine through this.
    pub fn engine(&self) -> &TestEngine {
        &self.engine
    }

    pub fn runtime(&self) -> &tokio::runtime::Handle {
        self.runtime.handle()
    }

    pub fn settings(&self) -> &Arc<MemorySettings> {
        &self.settings
    }

    /// Every request apps made of the window, with the app that made it.
    /// The test host takes each one on.
    pub fn requests(&self) -> Vec<(String, WindowRequest)> {
        self.requests.all()
    }

    /// Every problem apps reported, with the app that reported it.
    pub fn reports(&self) -> Vec<(String, crate::Problem)> {
        self.requests.reports()
    }

    /// Run `act` as the window runs the focused app's handler for one
    /// click or key press: the first user-action token the focused app
    /// asks for inside it is given. A second ask in the same input, an ask
    /// from another app, and one made anywhere else, including inside a
    /// future that `act` starts but that runs later, are refused with
    /// `no_user_input`. A `user_input` inside another is part of the same
    /// input, so it gives no second token; the input ends when the
    /// outermost one returns or unwinds.
    pub fn user_input<T>(&self, act: impl FnOnce() -> T) -> T {
        /// Ends the input event when the outermost `user_input` is left.
        struct End<'a>(&'a Mutex<Input>);
        impl Drop for End<'_> {
            fn drop(&mut self) {
                let mut input = self
                    .0
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                input.event = None;
            }
        }
        let outermost = {
            let mut input = self.user_actions.input.lock().unwrap();
            let outermost = input.event.is_none();
            if outermost {
                input.event = Some(false);
            }
            outermost
        };
        let _end = outermost.then(|| End(&self.user_actions.input));
        act()
    }

    /// Count the person as acting in the focused app (`true`) or not
    /// (`false`, the default) until changed, for tests that do not model
    /// the click: each ask the focused app makes meanwhile counts as its
    /// own input.
    pub fn set_user_input(&self, acting: bool) {
        self.user_actions.input.lock().unwrap().held = acting;
    }

    /// Give `app`'s tab the focus, as the person does by clicking into it.
    /// The app opened last ([`TestHost::context`], [`TestHost::open`]) has
    /// it until then. Only the focused app gets user-action tokens.
    pub fn focus(&self, app: &str) {
        self.user_actions.input.lock().unwrap().focused = Some(app.to_string());
    }

    /// Every app that asked for a user-action token, oldest first, whether
    /// or not it got one.
    pub fn user_actions_asked(&self) -> Vec<String> {
        self.user_actions.asked.lock().unwrap().clone()
    }

    /// Every time an app drew the shell header, oldest first: the app and
    /// the sidebar state it was drawn for.
    pub fn shell_headers(&self) -> Vec<(String, Sidebar)> {
        self.headers.lock().unwrap().clone()
    }

    /// The context the window would give `A`: a token granted from
    /// `A::manifest()`, its settings, and the window's side of its
    /// attention signal, with the one-app shell header. `A`'s tab takes
    /// the focus, as a tab the window opens does.
    pub fn context<A: App>(&self) -> (AppContext, watch::Receiver<Attention>) {
        let manifest = A::manifest();
        let token = self.engine.grant(&manifest);
        self.focus(&manifest.id);
        let (cx, attention) = AppContext::new(
            &manifest.id,
            self.client.scoped(token),
            self.settings.clone(),
        );
        let shell = TestShell {
            header: ProductWordmark::of(&manifest),
            drawn: self.headers.clone(),
        };
        let cx = cx
            .with_window(self.requests.clone())
            .with_shell(Arc::new(shell))
            .with_user_actions(self.user_actions.clone());
        (cx, attention)
    }

    /// Open `A` in a headless window, as the window would open its tab,
    /// with Isonomic UI initialised as the window does.
    pub fn open<A: App>(&self, cx: &mut TestAppContext) -> OpenApp {
        // Isonomic UI as the window sets it up: theme, bundled fonts and the
        // components' state, once per test.
        cx.update(|app| {
            if !app.has_global::<isonomic_ui::component::Theme>() {
                isonomic_ui::init(app);
            }
        });
        let (context, attention) = self.context::<A>();
        let sidebar = context.sidebar_changes();
        let registration = register::<A>();
        // The app's settings over this host's store, as the window keeps
        // them: one set of slots for every app.
        cx.update(|app| {
            if !crate::settings::started(app) {
                let store: Arc<dyn crate::SettingsStore> = self.settings.clone();
                crate::settings::init(Rc::new(crate::settings::LocalKeeper::new(store)), app);
            }
            registration.add_settings(app);
        });
        let hosts_shell_header = registration.hosts_shell_header();
        let window = cx.add_window(|window, tab| Tab::open(&registration, context, window, tab));
        OpenApp {
            window,
            attention,
            sidebar,
            hosts_shell_header,
        }
    }
}

/// An app open in a test window.
pub struct OpenApp {
    pub window: WindowHandle<Tab>,
    /// What the rail would show for the app.
    pub attention: watch::Receiver<Attention>,
    /// The app's sidebar as the window sees it.
    pub sidebar: watch::Receiver<Sidebar>,
    /// Whether the window would leave out its rail for the app.
    pub hosts_shell_header: bool,
}

impl OpenApp {
    /// The tab that hosts the app.
    pub fn tab(&self, cx: &mut TestAppContext) -> Entity<Tab> {
        self.window.root(cx).expect("the test window is open")
    }

    /// The app's root view as its own type.
    pub fn root<A: 'static>(&self, cx: &mut TestAppContext) -> Entity<A> {
        let view = self.tab(cx).read_with(cx, |tab, _| tab.app().view());
        view.downcast::<A>()
            .unwrap_or_else(|_| panic!("the app's root view is not the type asked for"))
    }
}

/// Run GPUI and the engine until `done` holds for `entity`. Event-driven:
/// it wakes on the entity's notifications. Fails the test after [`WAIT`].
pub fn wait_until<V: 'static>(
    cx: &mut TestAppContext,
    entity: &Entity<V>,
    mut done: impl FnMut(&V) -> bool,
) {
    let (wake, mut woken) = tokio::sync::mpsc::unbounded_channel::<bool>();
    let notified = wake.clone();
    let _observer = cx.update(|app| {
        app.observe(entity, move |_, _| {
            let _ = notified.send(true);
        })
    });
    std::thread::spawn(move || {
        std::thread::sleep(WAIT);
        let _ = wake.send(false);
    });
    cx.executor().allow_parking();
    loop {
        cx.run_until_parked();
        if entity.read_with(cx, |view, _| done(view)) {
            return;
        }
        let executor = cx.foreground_executor().clone();
        match executor.block_test(woken.recv()) {
            Some(true) => continue,
            _ => panic!("the view did not reach the expected state within {WAIT:?}"),
        }
    }
}

/// Fail the test when `A`'s settings page breaks a rule: two rows with one
/// key, a setting in [`App::all_settings`] and on no row (or the other way
/// round), an empty title, a key with a reserved word
/// ([`RESERVED_WORDS`](crate::settings::RESERVED_WORDS)), a title the
/// window draws itself ([`DRAWN_BY_THE_WINDOW`](crate::settings::DRAWN_BY_THE_WINDOW)),
/// and the rest of [`settings::check`](crate::settings::check). Call it in
/// each app's tests.
pub fn check_page<A: App>() {
    let empty = crate::settings::Page {
        line: "",
        groups: vec![],
        shares: vec![],
        last: None,
    };
    let page = A::settings().unwrap_or(empty);
    let id = A::manifest().id;
    let problems = crate::settings::check(&id, &page, A::all_settings());
    assert!(
        problems.is_empty(),
        "the settings page of {id} breaks the rules: {problems:#?}"
    );
}
