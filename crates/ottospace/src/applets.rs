//! The Apps section in the shell (`apps` flag): `<home>/apps` read on a thread of its own while the
//! section is open, its rows, and what an app's page asks (`otto.js`), answered from its own data
//! folder. The rules are the core's (`applets`). `apps.rs` is the Mac's installed apps.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, div, prelude::*, px};
use ottospace_core::applets::{self, App, Ask, Call, MAX_STORE, Refused, Store};
use ottospace_core::features::Feature;
use ottospace_core::model::design::DesignNews;
use ottospace_core::model::web::Page;
use ottospace_core::{Action, Kind, Origin, PaneId, Section, projects, theme};

use crate::look::rgb;
use crate::{Mark, Tooltip, Workspace, config, cut_text, now_ms, rect, row_meta, sidebar_row, web, well};

mod design;

/// What an app keeps, in its data folder.
const STORE: &str = "store.json";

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
                if done.send(ottospace_routines::applets::read(&dir)).is_err() {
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

/// `call` carried out in data folder `dir`: its value as JSON text. A set is on disk before it is answered.
fn answered(dir: &Path, call: Call) -> Result<String, Refused> {
    match call {
        Call::Ready | Call::Broke { .. } | Call::Picked { .. } => Ok("null".into()),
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

impl Workspace {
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
                self.design_told(pane, DesignNews::Drew, window, cx);
            }
            // A version loaded in Design: it drew, or why not.
            match (&ask.call, ask.load) {
                (Ok(Call::Ready), Some(n)) => self.design_loaded(pane, n, None, window, cx),
                (Ok(Call::Broke { why }), Some(n)) => {
                    self.design_loaded(pane, n, Some((why.clone(), false)), window, cx)
                }
                (Ok(Call::Picked { n, spot }), _) => {
                    self.design_told(pane, DesignNews::Picked { n: *n, spot: spot.clone() }, window, cx)
                }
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

    /// The Apps section: a row each in a well, a broken one saying why in its hover.
    pub(crate) fn render_applets_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let apps = &self.model.applets.listed;
        let empty = apps.is_empty().then(|| {
            let hint = "No apps yet: each folder of ~/.ottospace/apps with an app.json and an index.html is one.";
            div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(hint)
        });
        let row = |at: usize| {
            self.virtual_row(Some(at), Some(Mark::Applet(at)), crate::ROW, cx, move |this, cx| {
                let app = &this.model.applets.listed[at];
                let name = cut_text(app.name.clone()).flex_1();
                let tip = app.why.as_ref().map(|why| format!("Can't open: {why}"));
                let page = Page::App { id: app.id.clone() };
                sidebar_row(("applet", at), this.model.list == Some(at))
                    .child(if app.why.is_some() { name.text_color(rgb(theme::ERROR)) } else { name })
                    .children(app.why.as_ref().map(|_| row_meta("can't open")))
                    .when_some(tip, |row, tip| {
                        row.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.dispatch(Action::PageOpen { page: page.clone() }, this.input, window, cx);
                    }))
            })
        };
        let rows = (0..apps.len()).map(row).collect();
        let list = div().id("applets").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(empty).children(well(rows, 0.));
        self.bars.tracked("applets", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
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
