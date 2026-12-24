# Your app's settings

An app's preferences live on its own page in the window's Settings, under Apps, beside the general pages. The app hands that page over as plain data: a list of rows over its setting constants. The window draws it with Isonomic UI, keeps the values, searches it, and shows it even before the app's tab was ever opened. The app never draws a settings screen of its own.

Everything here is in `isonomic_app::settings`.

## The rule

If only your app would notice a change, the setting is on your page. If anything else would notice, it is general and the window keeps it (models, connectors, shortcuts, the save folder). **Show only what works:** a row that does nothing yet is left out, not greyed out.

## One setting, one constant

```rust
use isonomic_app::settings::{choices, AnySetting, Setting};

pub const ID: &str = "com.isonomic.notes";

choices!(Wrap { Off = "off" "Off", Window = "window" "At the window edge" });

pub const SPELL: Setting<bool> = Setting::new("notes.spell", "Check spelling", || true)
    .scope(ID)
    .help("Underlines words it does not know.")
    .words(&["typos"]);
pub const WRAP: Setting<Wrap> = Setting::new("notes.wrap", "Wrap lines", || Wrap::Window).scope(ID);
pub const SIZE: Setting<f64> = Setting::new("notes.size", "Text size", || 14.0)
    .scope(ID)
    .range(10.0, 32.0, 1.0);

pub const ALL: &[&dyn AnySetting] = &[&SPELL, &WRAP, &SIZE];
```

| Part | What it gives |
| --- | --- |
| key | Where the value is kept, in your app's scope. Dotted, lower case, as `proto::settings::check_key` allows. Never `workspace`, `account` or `device` in it |
| `scope` | Your manifest id. Every constant of an app has it; `check_page` fails on one that does not |
| default | A function, never stored. A key with no value shows the default, so a new default reaches everyone who never chose |
| title, `help`, `words` | The row and what search finds it by |
| `range` | Refused before anything is kept, and applied to kept values: junk or out of range reads as the default. A setting on a page may not use `.check(..)`: page data cannot carry a function, so say it with a range, choices or a text limit (the window's own settings may) |
| `was` | Old keys read while the key holds nothing. A reset removes them too (except one that another setting has as its key or old key), so an old value never comes back |

Types: `bool`, `f64`, `String`, `Option<String>` (a pick; none removes the key), `Time` (kept as `"07:30"`) and any `choices!` type.

## Reading and changing

```rust
if SPELL.get(cx) { check(text) }       // while drawing: redraws when it changes
WRAP.set(Wrap::Off, cx)?;              // shows now, kept after
SIZE.reset(cx);                        // back to the default
WRAP.observe(cx, |wrap, cx| relayout(*wrap, cx)).detach();
```

The value shown is the person's latest choice, else what the keeper last said, else the default. A change shows in the same frame in every view that reads it, yours and the Settings page, and no other view draws again. One write per key is in flight; a drag of a slider writes the last value, not every step. A refused write puts the old value back, and `failed(cx)` gives the reason until the next change.

`Page`, `Group` and `Setting` are made with their constructors and builders, so a field added later breaks no app.

The window starts the slots (`settings::init` with its keeper, before any app is registered or built; calling it again only swaps the keeper and keeps every slot, then `settings::add` for each app's list, which `Registration::add_settings` does) and passes on changes made elsewhere with `settings::changed`. Today's keeper is `LocalKeeper` over the window's settings store; tests use `ScriptedKeeper`, which can hold or refuse a write.

## The page

```rust
use isonomic_app::settings::{ChoiceStyle, Group, ModelKind, Page, Row, Shared};

fn settings() -> Option<Page> {
    Some(
        Page::new("Notes you write and keep.")
            .group(Group::new(
                "Writing",
                vec![
                    Row::switch(&SPELL),
                    Row::choice(&WRAP, ChoiceStyle::Segmented),
                    Row::amount(&SIZE),
                ],
            ))
            .shares(&[Shared::Models])
            .last(Group::new(
                "Your notes",
                vec![Row::act("delete-all", "Delete all notes", "Delete all")
                    .ask("Delete all notes?", "Every note is removed.", "Delete all")],
            )),
    )
}
```

| Row | Drawn as |
| --- | --- |
| `Row::switch(&S)` | A switch |
| `Row::choice(&S, style)` | A `choices!` setting, segmented or a dropdown |
| `Row::time(&S)`, `Row::amount(&S)` | A time of day; a number within the setting's range |
| `Row::text(&S, limit)` | Text of at most `limit` characters; the window refuses more |
| `Row::model(&S, kind, empty)` | A model the window lists, of `kind`; none reads `empty` ("Recommended"). The setting's default is none |
| `Row::list(&S, options)` | One of the items `App::options(options)` gives |
| `Row::with(&switch, rows)` | A switch, and `rows` shown only while it is on |
| `Row::link(title, link)` | A deep link into your app |
| `Row::act(id, title, button)` | A button that calls `App::run_act(id)`; `App::row_note(id)` gives a live second line ("42 chats") |

`.note(line)` adds a second line to a link or an act. `.ask(title, body, button)` gives an act the question the window asks before it runs it; `App::row_note("<id>/ask")` may give a live body ("All 42 chats will be removed."). Your app draws no dialog of its own over Settings: it may run outside the window. `Row` and its kinds are non-exhaustive, so a field or a kind added later breaks no app.

`shares` lists the general pages your app uses; the window shows them under "Set once for every app" with their values. `last` is drawn after the window's own blocks.

What an app can reach (linked folders, web access, remembered approvals) is drawn by the window from your manifest. Your page never has a row for it, and `check_page` fails on a row with one of those titles.

## The page as data

The window does not draw your `Page` itself: it draws `Page::data()`, a `PageData` (`isonomic_proto::settings_page`) with owned text, which reads from and writes to JSON. `Registration::page_data()` gives it. An app installed later brings the same thing as a file, so the window draws both one way. Each row carries its `kind`, key, title, help, words, default, old keys, and what its kind needs (choices with stored word and label, range, text limit, the model capability).

```json
{"format":1,"line":"Notes you write and keep.","groups":[{"title":"Writing","rows":[
  {"kind":"switch","key":"notes.spell","title":"Check spelling","default":true},
  {"kind":"choice","key":"notes.wrap","title":"Wrap lines","default":"window","style":"segmented",
   "choices":[{"value":"off","label":"Off"},{"value":"window","label":"At the window edge"}]}]}],
 "shares":["models"]}
```

A kind this build does not know, or a row it can't read, reads as `RowData::Unknown` and is left out; an unknown field is read past. A page of a newer `format` is refused (`PageError::Format`) rather than drawn wrong.

The window's rows reach values by name, not through your constants: `settings::named(scope, key, cx)` gives a `Named` with `get_json`, `set_json` (`null` is a reset), `reset`, `failed` and `observe`. It is the same slot your constant reads, so each sees the other's change in the same frame.

## On the `App` trait

| Item | Default |
| --- | --- |
| `fn settings() -> Option<Page>` | `None`: no page |
| `fn all_settings() -> &'static [&'static dyn AnySetting]` | Empty. Return your `ALL` |
| `fn options(&mut self, id, cx) -> Vec<Choice>` | Empty |
| `fn run_act(&mut self, id, window, cx)` | Does nothing |
| `fn row_note(&self, id, cx) -> Option<String>` | `None` |

`register` reads `settings()` and `all_settings()` once, so the window draws and searches your page while your app is not built. Lists, acts and notes need your app: the window builds it first. `Registration::settings()` gives the page; `LoadedApp::options`, `run_act` and `row_note` reach the built app.

To open your page from inside the app, ask `cx.request(WindowRequest::open_own_settings())` (`OpenSettings { page: "app" }`). An app cannot name another app's page: a page key with `/` or `.` in it is refused.

## Testing

Call `isonomic_app::testing::check_page::<YourApp>()` in your tests. It fails on two rows with one key, a constant in `ALL` on no row (or on a row and not in `ALL`), an empty title, a key with `workspace`, `account` or `device` in it, a title the window draws itself, a constant of another scope, two constants with one key, a choice row over a setting that is not a `choices!` type, a model or list row whose default is not none, an amount row with no range or a range that is not finite, runs backwards or steps by 0, a text row with a limit of 0, a shared page listed twice, a setting with a `.check(..)` of its own, an old key that is another constant's key or that two constants list, an act id with a `/`, and two acts with one id. `settings::check` gives the same list without failing.

`TestHost::open` starts the slots over the host's `settings()` store and adds your `ALL`, so a value set in the store before opening is what your app reads.
