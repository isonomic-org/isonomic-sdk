# Asking the window

Some things only the window may do. An app asks with `cx.request(request)`, which returns `true` when the window took it on and `false` when it cannot (it does not handle that kind, or the person is mid-way through something else). The outcome shows where it always does, never in the return value. The window supplies the handler (`AppContext::with_window(impl WindowRequests)`); in tests, `TestHost::requests()` lists every request made, each taken on. `WindowRequest::allowed()` refuses an `OpenLink` that is not `isonomic://` and a save over `MAX_OPENED_FILE` before the window sees it, in tests and in the window alike.

| `WindowRequest` | What the window does |
| --- | --- |
| `InstallModel { model }` | Runs its download step with the person. The model's state in `models.info` shows the outcome. |
| `Report(Problem)` | Scrubs and shows the problem-report notice. Use `cx.report(problem)`, which keeps to one a minute. |
| `OpenLink { url }` | Routes a deep link, usually another app's (`isonomic://chat/threads/t-1`), to the app it names and opens its tab, as for a global search hit. Only `isonomic://` links: `false` for any other scheme and when no app takes it, so an app cannot send anything out this way. |
| `OpenSettings { page }` | Opens a page of its Settings by key (`voice`, `models`, `account`). `false` for a page it does not have. `app` (`WindowRequest::open_own_settings()`) is the asking app's own page; a key with `/` or `.` (another app's page) is refused. See `app-settings.md`. |
| `SaveFile(SaveFile { name, content_type, data })` | Asks the person where, with `name` filled in, and writes the bytes. The window shows the outcome; a cancel writes nothing. The app never learns the path. |
| `OpenFiles(OpenFiles { tag, types, multiple })` | Shows its open dialog for `types` (media types or extensions, empty for any) and hands what the person picked to `App::files_opened(tag, files, cx)`, an empty list when they cancel, at most one file when `multiple` is `false`. The app never learns the paths. |

An app never opens a file itself: saving and opening go through the window, so Export and Import work the same inside Desktop and in tests. `SaveFile` and `OpenedFile` print their name, type and size, never their bytes. Neither side handles a file over `MAX_OPENED_FILE` (256 MiB): the window leaves it out of a pick and refuses such a save.

```rust
// Export: the person pressed Export.
cx.request(WindowRequest::SaveFile(SaveFile {
    name: "Poster.png".into(),
    content_type: "image/png".into(),
    data: png,
}));

// Import: ask, then take the files in the hook.
cx.request(WindowRequest::OpenFiles(OpenFiles {
    tag: "import".into(),
    types: vec!["image/png".into(), ".svg".into()],
    multiple: true,
}));

impl App for Design {
    fn files_opened(&mut self, tag: &str, files: Vec<OpenedFile>, cx: &mut Context<Self>) {
        if tag == "import" {
            self.import(files, cx); // then cx.notify()
        }
    }
}
```

**The window's side.** Route `files_opened` with `LoadedApp::files_opened(tag, files, cx)`, as for `open_link`. If the tab was unloaded while the dialog showed, build it again first. Leave out a file it cannot read rather than failing the whole pick.
