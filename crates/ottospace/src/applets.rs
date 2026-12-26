//! The Apps section in the shell (`apps` flag): `<home>/apps` read on a thread of its own while the
//! section is open, its rows, and what an app's page asks (`otto.js`), answered from its own data
//! folder. The rules are the core's (`applets`). `apps.rs` is the Mac's installed apps.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};
use ottospace_core::applets::{self, App, Ask, Call, MAX_STORE, Refused, Start, Store};
use ottospace_core::features::Feature;
use ottospace_core::list::ListRow;
use ottospace_core::marks::MarkInput;
use ottospace_core::model::web::Page;
use ottospace_core::row_menu::MenuOf;
use ottospace_core::{Action, Kind, Origin, PaneId, Section, projects, theme};

use crate::look::rgb;
use crate::{Mark, Tooltip, Workspace, config, cut_text, now_ms, progress, rect, row_meta, sidebar_row, web, well};

mod design;

/// What an app keeps, in its data folder.
const STORE: &str = "store.json";
/// A new app's page, until its first change drew.
const STARTER: &str = include_str!("../assets/applet/starter.html");

/// The reader thread, the one that answers pages, and which pages said they drew.
pub struct Reader {
    asks: Sender<PathBuf>,
    reads: Receiver<Vec<App>>,
    last: Option<u64>,
    open: bool,
    calls: Sender<(PaneId, PathBuf, Ask)>,
    answers: Receiver<(PaneId, String)>,
    ready: BTreeSet<PaneId>,
    designs: design::Designs,
}

impl Reader {
    pub fn new() -> Self {
        let (asks, inbox) = channel::<PathBuf>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            while let Ok(mut dir) = inbox.recv() {
                // Only the latest ask: a slow folder is not read once per tick behind.
                while let Ok(newer) = inbox.try_recv() {
                    dir = newer;
                }
                let mut read = ottospace_routines::applets::read(&dir);
                read.iter_mut().for_each(|app| about(&dir, app));
                if done.send(read).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        let (calls, called) = channel::<(PaneId, PathBuf, Ask)>();
        let (answer, answers) = channel();
        // One at a time, in the order asked: a get after a set reads it.
        std::thread::spawn(move || {
            while let Ok((pane, dir, ask)) = called.recv() {
                let script = script(&ask, ask.call.clone().and_then(|call| answered(&dir, call)));
                if answer.send((pane, script)).is_err() {
                    return;
                }
                web::PAINTED.ring();
            }
        });
        Self {
            asks,
            reads,
            last: None,
            open: false,
            calls,
            answers,
            ready: BTreeSet::new(),
            designs: design::Designs::new(),
        }
    }
}

/// The rest of what `app`'s hover says: what it keeps, and whether its draft is another than its page.
fn about(apps: &Path, app: &mut App) {
    let size = |file: PathBuf| file.symlink_metadata().ok().filter(|meta| meta.is_file()).map(|meta| meta.len());
    app.about.data = config::applet_data(&app.id).and_then(|dir| size(dir.join(STORE))).unwrap_or(0);
    let bytes = |file: PathBuf| crate::collect::read_plain(&file, web::MAX_PAGE);
    let draft = config::applet_draft(&app.id).and_then(|dir| bytes(dir.join("index.html")));
    app.about.draft =
        draft.is_some_and(|draft| bytes(apps.join(&app.id).join("index.html")).is_some_and(|p| p != draft));
}

/// Bytes as the hover says them: `812 B`, `12 KB`, `1.2 MB`.
fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// Discuss on app `id`'s row: where its files are.
pub(crate) fn discuss(id: &str) -> Option<Action> {
    let text = |path: PathBuf| path.to_str().map(str::to_string);
    let dir = config::applets_dir()?.join(id);
    let (page, data) = (text(dir.join("index.html"))?, text(config::applet_data(id)?.join(STORE))?);
    Some(Action::AppletDiscuss { id: id.into(), dir: text(dir)?, page, data })
}

/// An app's hover: its file, when it changed, how big it is, what it keeps, a draft not kept.
struct Card(App, String);

impl Render for Card {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Self(app, file) = self;
        let about = &app.about;
        let (color, state) = match (&app.why, about.draft) {
            (Some(why), _) => (theme::ERROR, format!("Can't open: {why}")),
            (None, true) => (theme::WARNING, "A draft you have not kept".into()),
            (None, false) => (theme::BORDER_STRONG, "App".into()),
        };
        progress::frame_with(app.name.clone(), Some(file.clone()), color, state)
            .children(about.changed.map(|at| progress::fact("Changed", ottospace_core::activity::ago(at, now_ms()))))
            .children((about.page > 0).then(|| progress::fact("Size", size(about.page))))
            .child(progress::fact("Keeps", if about.data > 0 { size(about.data) } else { "nothing yet".into() }))
    }
}

/// `call` carried out in data folder `dir`: its value as JSON text. A set is on disk before it is answered.
fn answered(dir: &Path, call: Call) -> Result<String, Refused> {
    match call {
        Call::Ready | Call::Broke { .. } | Call::Parts { .. } => Ok("null".into()),
        Call::Get { key } => Ok(kept(dir)?.get(&key).to_string()),
        Call::Set { key, value } => {
            if let Some(store) = kept(dir)?.with(key, value)? {
                config::write_private(dir, STORE, store.text().as_bytes()).map_err(|_| Refused::Unavailable)?;
            }
            Ok("null".into())
        }
    }
}

/// What is kept in `dir`: nothing with no file. One that does not read is never written over.
fn kept(dir: &Path) -> Result<Store, Refused> {
    let file = dir.join(STORE);
    match file.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store::default()),
        _ => {}
    }
    let bytes = crate::collect::read_plain(&file, MAX_STORE as u64).ok_or(Refused::Unavailable)?;
    Store::read(std::str::from_utf8(&bytes).map_err(|_| Refused::Unavailable)?)
}

/// The script that answers `ask`. Its value goes as a string the page parses: a `__proto__` key in
/// an object literal would set a prototype.
fn script(ask: &Ask, answer: Result<String, Refused>) -> String {
    let (value, code) = match answer {
        Ok(value) => (Some(value), None),
        Err(refused) => (None, Some(refused.code())),
    };
    format!(
        "window.__otto({}, {}, {}, {})",
        serde_json::json!(ask.token),
        ask.id,
        serde_json::json!(value),
        serde_json::json!(code)
    )
}

/// A folder of its own in `apps` for a new app from `start`, its page in it. The user's file is copied, never
/// changed. `taken`: whether an id is an app's of before, whose data or draft is still there.
fn make(apps: &Path, start: &Start, taken: impl Fn(&str) -> bool) -> Result<App, String> {
    let (page, called) = match start {
        Start::Words { words } => (applets::starter(STARTER, words), words.clone()),
        Start::File { path } => {
            let path = Path::new(path);
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm")) {
                return Err("only an HTML file can be one".into());
            }
            let real = path.canonicalize().map_err(|_| "the file is not there")?;
            let bytes = crate::collect::read_plain(&real, web::MAX_PAGE).ok_or("the file can't be read")?;
            let page = String::from_utf8(bytes).map_err(|_| "the file is not UTF-8 text")?;
            (page, path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_string())
        }
    };
    let title = applets::title(&page);
    // No name with a title: that is it, also once it is another.
    let about = serde_json::json!({ "name": title.is_none().then_some(&called) }).to_string();
    let name = title.unwrap_or(called);
    let base = applets::id_for(&name);
    let failed = |why: std::io::Error| format!("its folder was not made: {why}");
    std::fs::create_dir_all(apps).map_err(failed)?;
    for n in 1..1000 {
        let id = if n == 1 { base.clone() } else { format!("{base}-{n}") };
        let dir = apps.join(&id);
        if taken(&id) {
            continue;
        }
        match std::fs::create_dir(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            made => made.map_err(failed)?,
        }
        // `app.json` last: until then the folder is no app.
        let written = config::write_private(&dir, "index.html", page.as_bytes())
            .and_then(|()| config::write_private(&dir, "app.json", about.as_bytes()));
        if let Err(why) = written {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(failed(why));
        }
        return Ok(App { id, name, why: None, about: Default::default() });
    }
    Err("there are too many of that name".into())
}

impl Workspace {
    /// `Effect::AppletMake`: off the main thread, a disk may be slow.
    pub(crate) fn applet_make(&mut self, start: Start, window: &gpui::Window, cx: &mut Context<Self>) {
        let Some(apps) = config::applets_dir() else { return };
        let made = cx.background_executor().spawn(async move {
            // A link counts, wherever it goes: its volume may be away.
            let gone = |dir: PathBuf| dir.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
            let there = |dir: Option<PathBuf>| dir.is_some_and(|dir| !gone(dir));
            let taken = |id: &str| there(config::applet_data(id)) || there(config::applet_draft(id));
            (make(&apps, &start, taken), start)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (made, start) = made.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match made {
                    Ok(app) => {
                        this.dispatch(Action::AppletMade { app, start }, Origin::System, window, cx);
                        // A read begun before it was there may answer after.
                        this.applets_read();
                    }
                    Err(why) => this.broke(format!("No app was made: {why}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The apps folder is read again now.
    fn applets_read(&self) {
        if let Some(dir) = config::applets_dir() {
            let _ = self.applets.asks.send(dir);
        }
    }

    /// From an HTML file…: the system's file picker. Only for the user; a test run counts it, as `pick_repo`.
    pub(crate) fn pick_applet(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        if self.input != Origin::User {
            self.error = Some(applets::MAKERS_ALONE.into());
            return;
        }
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            self.folder_picks += 1;
            return;
        }
        let options =
            gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Copy".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let _ = this.update_in(cx, |this, window, cx| this.bring_applet(paths.first(), Origin::User, window, cx));
        })
        .detach();
    }

    fn bring_applet(&mut self, path: Option<&PathBuf>, by: Origin, window: &gpui::Window, cx: &mut Context<Self>) {
        if let Some(path) = path.and_then(|path| path.to_str()) {
            self.dispatch(Action::AppletBring { path: path.into() }, by, window, cx);
            cx.notify();
        }
    }

    /// The apps folder to the core, read while the section is open: on its opening, then every 10 s
    /// (`projects::due`).
    pub(crate) fn tick_applets(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let dir = config::applets_dir().filter(|_| self.model.features.on(Feature::Apps));
        if dir.is_some() != self.model.applets.on {
            self.dispatch(Action::SetApplets { on: dir.is_some(), listed: Vec::new() }, Origin::System, window, cx);
        }
        let open = self.model.sidebar() == Some(Section::Apps);
        let opened = open && !self.applets.open;
        self.applets.open = open;
        let now = now_ms();
        if let Some(dir) = dir.clone().filter(|_| projects::due(open, opened, self.applets.last, now)) {
            self.applets.last = Some(now);
            let _ = self.applets.asks.send(dir);
        }
        // Read before the flag went off: dropped.
        if let Some(listed) = self.applets.reads.try_iter().last().filter(|_| dir.is_some()) {
            self.dispatch(Action::SetApplets { on: true, listed }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// What apps' pages asked since the last look, to the thread that answers, and its answers back.
    pub(crate) fn applets_heard(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        self.design_heard(window, cx);
        let app = |this: &Self, pane| match this.model.pane(pane).map(|p| &p.kind) {
            Some(Kind::Page { page: Page::App { id } }) => Some(id.clone()),
            _ => None,
        };
        for (pane, line) in self.web.applet_take() {
            let Some((ask, id)) = applets::ask(&line).zip(app(self, pane)) else { continue };
            if ask.call == Ok(Call::Ready) {
                self.applets.ready.insert(pane);
                // The theme may have changed as it loaded.
                self.web.applet_run(pane, &web::theme_script());
            }
            // A version loaded in Design: it drew, or why not.
            match (&ask.call, ask.load) {
                (Ok(Call::Ready), Some(n)) => self.design_loaded(pane, n, None, window, cx),
                (Ok(Call::Broke { why }), Some(n)) => {
                    self.design_loaded(pane, n, Some((why.clone(), false)), window, cx)
                }
                (Ok(Call::Parts { parts }), _) => self.comment_parts(pane, parts, window, cx),
                _ => {}
            }
            if let Some(dir) = config::applet_data(&id) {
                let _ = self.applets.calls.send((pane, dir, ask));
            }
        }
        for (pane, script) in self.applets.answers.try_iter() {
            self.web.applet_run(pane, &script);
        }
    }

    /// Pane `pane`'s page is opened anew: what it said is another document's.
    pub(crate) fn applet_reopened(&mut self, pane: PaneId) {
        self.applets.ready.remove(&pane);
    }

    /// App `id`'s page, if it is there.
    pub(crate) fn applet_page(&self, id: &str) -> Option<PathBuf> {
        let file = config::applets_dir()?.join(id).join("index.html");
        file.is_file().then_some(file)
    }

    /// The Apps section: a row each in a well, its hover its file and state (a broken one's, why), Discuss in its ⋯.
    pub(crate) fn render_applets_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let apps = &self.model.applets.listed;
        let empty = apps.is_empty().then(|| {
            let hint = "No apps yet. + makes one from a sentence.";
            div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(hint)
        });
        let row = |at: usize| {
            self.virtual_row(Some(at), Some(Mark::Applet(at)), crate::ROW, cx, move |this, cx| {
                let app = &this.model.applets.listed[at];
                let name = cut_text(app.name.clone()).flex_1();
                let dir = config::applets_dir().unwrap_or_default().join(&app.id).join("index.html");
                let home = std::env::var("HOME").unwrap_or_default();
                let (app_of, file) = (app.clone(), crate::routines::short(&dir.to_string_lossy(), &home));
                // ⋯ on hover (always while sneak labels, or its menu open): Discuss.
                let menu = MenuOf::Row(ListRow::Applet(app.id.clone()));
                let menu_open = this.model.row_menu_of() == Some(&menu);
                let dots = this.row_dots(("applet-menu", at), format!("applet-menu:{at}"), menu, cx);
                let dots = crate::words::words("applet-row", this.model.sneak.is_some() || menu_open)
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .px_1()
                    .child(dots);
                let page = Page::App { id: app.id.clone() };
                sidebar_row(("applet", at), this.model.list == Some(at))
                    .group("applet-row")
                    .child(if app.why.is_some() { name.text_color(rgb(theme::ERROR)) } else { name })
                    .children(app.why.as_ref().map(|_| row_meta("can't open")))
                    .child(dots)
                    // None while its menu is open: it would cover the menu.
                    .when(!menu_open, |row| {
                        row.tooltip(move |_, cx| AnyView::from(cx.new(|_| Card(app_of.clone(), file.clone()))))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.dispatch(Action::PageOpen { page: page.clone() }, this.input, window, cx);
                    }))
            })
        };
        let rows = (0..apps.len()).map(row).collect();
        let list = div().id("applets").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let typing = matches!(self.model.mark_input, Some(MarkInput::Applet { .. })).then(|| {
            let field = self.render_field_of("applet", "What should it do?", cx);
            let line =
                div().flex_none().mt_2().mx_2().px_2().py_0p5().rounded_md().border_1().border_color(rgb(theme::MARK));
            line.text_size(px(13.)).child(field)
        });
        let bring = sidebar_row("applets-bring", false)
            .mt_1()
            .text_color(rgb(theme::MUTED))
            .child("From an HTML file…")
            .child(self.controls.mark("applets:bring"))
            .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("A copy of it becomes an app · or drop it here".into()))))
            .on_click(cx.listener(|this, _, window, cx| this.pick_applet(window, cx)));
        let list = list.drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::SELECTED))).on_drop(
            cx.listener(|this, dropped: &gpui::ExternalPaths, window, cx| {
                this.bring_applet(dropped.paths().first(), this.input, window, cx);
            }),
        );
        let list = list.track_scroll(&self.list_scroll).children(empty).children(well(rows, 0.));
        let list = list.child(bring);
        let list = self.bars.tracked("applets", list, &self.list_scroll, theme::RAISED).min_h(px(0.));
        // The line stays over the rows, however far they are scrolled.
        div().flex_1().min_h_0().flex().flex_col().children(typing).child(list)
    }

    /// The section as the state gives it: never a name, only whether each row is broken and where it
    /// was drawn, and the panes whose app said it drew (`otto.ready`).
    pub(crate) fn apps_bar(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let row = |(at, app): (usize, &App)| {
            let row = marks.get(&Mark::Applet(at)).copied().map(rect);
            serde_json::json!({ "broken": app.why.is_some(), "row": row })
        };
        let rows: Vec<serde_json::Value> = self.model.applets.listed.iter().enumerate().map(row).collect();
        let ready: Vec<PaneId> =
            self.applets.ready.iter().copied().filter(|pane| self.model.pane(*pane).is_some()).collect();
        serde_json::json!({ "on": self.model.applets.on, "rows": rows, "ready": ready, "design": self.design_json() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own, removed on drop.
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_set_is_kept_on_disk_and_a_file_not_ours_is_never_written_over() {
        let temp = Temp(std::env::temp_dir().join(format!("ottospace-applets-{}", std::process::id())));
        let set = |value: &str| answered(&temp.0, Call::Set { key: "names".into(), value: value.into() });
        let get = || answered(&temp.0, Call::Get { key: "names".into() });
        assert_eq!(get(), Ok("null".into()));
        assert_eq!(set(r#"["Ana"]"#), Ok("null".into()));
        assert_eq!(get(), Ok(r#"["Ana"]"#.into()));
        std::fs::write(temp.0.join(STORE), "not ours").unwrap();
        assert_eq!((get(), set("1")), (Err(Refused::Unavailable), Err(Refused::Unavailable)));
        assert_eq!(std::fs::read_to_string(temp.0.join(STORE)).unwrap(), "not ours");
    }

    #[test]
    fn a_new_app_has_a_folder_of_its_own_and_a_brought_file_stays_as_it_was() {
        let temp = Temp(std::env::temp_dir().join(format!("ottospace-applets-new-{}", std::process::id())));
        let apps = temp.0.join("apps");
        let make = |start: &Start| make(&apps, start, |id| id == "tea-timer-2");
        let words = Start::Words { words: "a tea timer".into() };
        assert_eq!(
            make(&words).unwrap(),
            App { id: "tea-timer".into(), name: "a tea timer".into(), why: None, about: Default::default() }
        );
        assert_eq!(make(&words).unwrap().id, "tea-timer-3", "one is there, the next one's data is another's");
        let file = temp.0.join("My wheel.html");
        std::fs::write(&file, "<p>hi").unwrap();
        let bring = |file: &Path| make(&Start::File { path: file.to_str().unwrap().into() });
        assert_eq!(
            bring(&file).unwrap(),
            App { id: "my-wheel".into(), name: "My wheel".into(), why: None, about: Default::default() }
        );
        assert_eq!(std::fs::read_to_string(apps.join("my-wheel/index.html")).unwrap(), "<p>hi");
        let listed = ottospace_routines::applets::read(&apps);
        let names: Vec<_> = listed.iter().map(|app| (app.name.as_str(), app.why.is_none())).collect();
        assert_eq!(names, [("My wheel", true), ("a tea timer", true), ("a tea timer", true)]);
        std::fs::write(temp.0.join("notes.txt"), "hi").unwrap();
        assert!(bring(&temp.0.join("notes.txt")).is_err() && bring(&temp.0.join("none.html")).is_err());
        assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 3);
    }

    #[test]
    fn an_answer_is_a_string_the_page_parses() {
        let ask = Ask { token: "0123456789abcdef".into(), id: 7, load: None, call: Ok(Call::Ready) };
        let value = r#"{"__proto__":"a"}"#;
        assert_eq!(
            script(&ask, Ok(value.into())),
            r#"window.__otto("0123456789abcdef", 7, "{\"__proto__\":\"a\"}", null)"#
        );
        assert_eq!(script(&ask, Err(Refused::TooBig)), r#"window.__otto("0123456789abcdef", 7, null, "too_big")"#);
    }
}
