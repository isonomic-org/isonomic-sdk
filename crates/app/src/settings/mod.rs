// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! App settings: one constant per setting, one live slot per setting, and
//! the page an app hands the window's Settings.
//!
//! A setting is a `const` [`Setting<T>`]: its key, default, check, row
//! text and search words, all in one place. Reading it while drawing
//! ([`Setting::get`]) redraws that view when the value changes, and no
//! other view. A change shows in the same frame and is kept after
//! ([`Setting::set`]); a refused one puts the old value back and says why
//! ([`Setting::failed`]).
//!
//! ```ignore
//! use isonomic_app::settings::{choices, AnySetting, Setting};
//!
//! pub const SCOPE: &str = "com.isonomic.notes";
//!
//! choices!(Wrap { Off = "off" "Off", Window = "window" "At the window edge" });
//! pub const WRAP: Setting<Wrap> = Setting::new("notes.wrap", "Wrap lines", || Wrap::Window)
//!     .scope(SCOPE)
//!     .words(&["soft wrap"]);
//! pub const ALL: &[&dyn AnySetting] = &[&WRAP];
//!
//! if WRAP.get(cx) == Wrap::Off { /* ... */ }
//! WRAP.set(Wrap::Off, cx)?;
//! ```
//!
//! Who keeps the values is a [`Keeper`]: [`LocalKeeper`] over today's
//! [`SettingsStore`](crate::SettingsStore), or [`ScriptedKeeper`] in
//! tests. The window starts the slots with [`init`] and [`add`]s each
//! owner's list; [`changed`] passes on a change made elsewhere.
//!
//! An app hands the window its settings page as plain data, a [`Page`] of
//! rows over these constants, from [`App::settings`](crate::App::settings).
//! See `docs/guide/app-settings.md`.

mod check;
mod data;
mod named;
mod page;
mod slots;
mod value;

pub use check::{check, PageProblem, DRAWN_BY_THE_WINDOW, RESERVED_WORDS};
pub use named::{named, Named};
pub use page::{Ask, Choice, ChoiceStyle, Group, ModelKind, Page, Row, Shared};
pub use slots::{add, changed, init, started, Answer, Keeper, LocalKeeper, ScriptedKeeper};
pub use value::{Control, Time, Value};

/// JSON, as values are kept. Re-exported for [`choices!`](crate::choices).
pub use serde_json::Value as Json;

pub use crate::choices;

use isonomic_ui::{self as gpui, Subscription};

/// The scope of the window's own settings: a setting with no
/// [`scope`](Setting::scope).
pub const WINDOW: &str = "";

/// Everything there is to say about one setting, in one constant. Made
/// with [`Setting::new`] and the builders, so a field added later breaks
/// no app.
#[non_exhaustive]
pub struct Setting<T: Value> {
    /// The key it is kept under, unique in its scope.
    pub key: &'static str,
    /// Whose it is: an app's manifest id, or [`WINDOW`].
    pub scope: &'static str,
    /// A function, never stored: a key with no value shows the default.
    pub default: fn() -> T,
    /// The row's title.
    pub title: &'static str,
    /// The row's second line, if any.
    pub help: &'static str,
    /// More words search finds the row by.
    pub words: &'static [&'static str],
    /// Old keys read when the key holds nothing.
    pub was: &'static [&'static str],
    /// Refuses a value before anything is sent, and a kept one on read.
    pub check: fn(&T) -> Result<(), &'static str>,
    /// For a number: the lowest, the highest, and the step of its control.
    pub range: Option<(f64, f64, f64)>,
    /// Whether [`check`](Self::check) was set: a page can't carry a
    /// function, so `check_page` refuses such a setting on a page.
    pub checked: bool,
}

impl<T: Value> Clone for Setting<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Value> Copy for Setting<T> {}

impl<T: Value> std::fmt::Debug for Setting<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Setting({:?}, {:?})", self.scope, self.key)
    }
}

impl<T: Value> Setting<T> {
    pub const fn new(key: &'static str, title: &'static str, default: fn() -> T) -> Self {
        Self {
            key,
            scope: WINDOW,
            default,
            title,
            help: "",
            words: &[],
            was: &[],
            check: |_| Ok(()),
            range: None,
            checked: false,
        }
    }
    /// Whose setting this is: the app's manifest id.
    pub const fn scope(mut self, scope: &'static str) -> Self {
        self.scope = scope;
        self
    }
    pub const fn help(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }
    pub const fn words(mut self, words: &'static [&'static str]) -> Self {
        self.words = words;
        self
    }
    pub const fn was(mut self, was: &'static [&'static str]) -> Self {
        self.was = was;
        self
    }
    /// A check of the setting's own. Only for the window's settings: one
    /// on an app's page can't be carried as data, so `check_page` refuses
    /// it there; use a range, choices or a text limit instead.
    pub const fn check(mut self, check: fn(&T) -> Result<(), &'static str>) -> Self {
        self.check = check;
        self.checked = true;
        self
    }

    /// Whether `value` may be kept: its own check, then the range.
    pub fn allows(&self, value: &T) -> Result<(), &'static str> {
        (self.check)(value)?;
        if value.number().is_some_and(|n| !n.is_finite()) {
            return Err("That is not a number.");
        }
        match (self.range, value.number()) {
            (Some((low, high, _)), Some(n)) if !(low..=high).contains(&n) => {
                Err("That is out of range.")
            }
            _ => Ok(()),
        }
    }

    /// The value shown now: the person's latest choice, else what the
    /// keeper last said, else the default. Read while drawing, the view
    /// draws again when it changes.
    pub fn get(&self, cx: &gpui::App) -> T {
        match slots::slot::<T>(self, cx) {
            Some(slot) => slot.read(cx).shown().clone(),
            None => (self.default)(),
        }
    }

    /// Why the last change was not kept, until the next change.
    pub fn failed<'a>(&self, cx: &'a gpui::App) -> Option<&'a str> {
        let slot = slots::slot::<T>(self, cx)?;
        slot.read(cx).failed()
    }

    /// Change it: shown at once, kept after. A value the check refuses
    /// changes nothing and gives the reason.
    pub fn set(&self, value: T, cx: &mut gpui::App) -> Result<(), &'static str> {
        self.allows(&value)?;
        slots::want(self, Some(value), cx);
        Ok(())
    }

    /// Back to the default: the key is removed.
    pub fn reset(&self, cx: &mut gpui::App) {
        slots::want(self, None, cx)
    }

    /// Run `f` each time the shown value changes, for code that does not
    /// draw it.
    pub fn observe(
        &self,
        cx: &mut gpui::App,
        f: impl FnMut(&T, &mut gpui::App) + 'static,
    ) -> Subscription {
        slots::observe(self, cx, f)
    }
}

impl Setting<f64> {
    /// The lowest and highest value, and the control's step.
    pub const fn range(mut self, low: f64, high: f64, step: f64) -> Self {
        self.range = Some((low, high, step));
        self
    }
}

/// One setting of any type: what pages, search, the window and the checks
/// walk.
pub trait AnySetting: Sync {
    fn key(&self) -> &'static str;
    fn scope(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn help(&self) -> &'static str;
    fn words(&self) -> &'static [&'static str];
    /// Old keys read while the key holds nothing.
    fn was(&self) -> &'static [&'static str];
    /// Whether the setting has a check of its own ([`Setting::check`]).
    fn checked(&self) -> bool;
    /// Whether `sought` (lower case) is in the title, help or words.
    fn matches(&self, sought: &str) -> bool;
    fn control(&self) -> Control;
    fn default_json(&self) -> Json;
    /// Whether a kept value reads as a value the setting allows.
    fn accepts(&self, kept: &Json) -> bool;
    /// The shown value as JSON; `None` while it is the default.
    fn get_json(&self, cx: &gpui::App) -> Option<Json>;
    /// Change it from JSON, as a row of any type does; `null` is a reset.
    fn set_json(&self, value: &Json, cx: &mut gpui::App) -> Result<(), &'static str>;
    fn reset(&self, cx: &mut gpui::App);
    fn failed<'a>(&self, cx: &'a gpui::App) -> Option<&'a str>;
    #[doc(hidden)]
    fn add_slot(&self, cx: &mut gpui::App);
}

impl<T: Value> AnySetting for Setting<T> {
    fn key(&self) -> &'static str {
        self.key
    }
    fn scope(&self) -> &'static str {
        self.scope
    }
    fn title(&self) -> &'static str {
        self.title
    }
    fn help(&self) -> &'static str {
        self.help
    }
    fn words(&self) -> &'static [&'static str] {
        self.words
    }
    fn was(&self) -> &'static [&'static str] {
        self.was
    }
    fn checked(&self) -> bool {
        self.checked
    }
    fn matches(&self, sought: &str) -> bool {
        let has = |t: &str| t.to_lowercase().contains(sought);
        has(self.title) || has(self.help) || self.words.iter().any(|w| has(w))
    }
    fn control(&self) -> Control {
        match (T::control(), self.range) {
            (Control::Number { .. }, Some((min, max, step))) => Control::Number { min, max, step },
            (control, _) => control,
        }
    }
    fn default_json(&self) -> Json {
        (self.default)().write()
    }
    fn accepts(&self, kept: &Json) -> bool {
        T::read(kept).is_some_and(|v| self.allows(&v).is_ok())
    }
    fn get_json(&self, cx: &gpui::App) -> Option<Json> {
        let shown = self.get(cx);
        (shown != (self.default)()).then(|| shown.write())
    }
    fn set_json(&self, value: &Json, cx: &mut gpui::App) -> Result<(), &'static str> {
        if value.is_null() {
            Setting::reset(self, cx);
            return Ok(());
        }
        let value = T::read(value).ok_or("That is not a value this setting takes.")?;
        self.set(value, cx)
    }
    fn reset(&self, cx: &mut gpui::App) {
        Setting::reset(self, cx)
    }
    fn failed<'a>(&self, cx: &'a gpui::App) -> Option<&'a str> {
        Setting::failed(self, cx)
    }
    fn add_slot(&self, cx: &mut gpui::App) {
        slots::add_one(self, cx)
    }
}

impl std::fmt::Debug for dyn AnySetting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Setting({:?}, {:?})", self.scope(), self.key())
    }
}

/// A list of choices with a stored word and a label each, as a type a
/// [`Setting`] can hold.
///
/// ```ignore
/// choices!(Reasoning { Collapsed = "collapsed" "Collapsed", Expanded = "expanded" "Expanded" });
/// ```
#[macro_export]
macro_rules! choices {
    ($(#[$m:meta])* $name:ident { $($v:ident = $key:literal $label:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($v),+ }
        impl $crate::settings::Value for $name {
            fn read(kept: &$crate::settings::Json) -> Option<Self> {
                match kept.as_str()? { $($key => Some(Self::$v),)+ _ => None }
            }
            fn write(&self) -> $crate::settings::Json {
                match self { $(Self::$v => $crate::settings::Json::from($key)),+ }
            }
            fn control() -> $crate::settings::Control {
                $crate::settings::Control::Choice(&[$(($key, $label)),+])
            }
        }
    };
}
