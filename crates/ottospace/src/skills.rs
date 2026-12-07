//! The Skills section in the shell (`skills` flag): the user's home and the workspace's folder
//! read on a thread of its own while the section is open (`ottospace_routines::skills`), and its
//! rows drawn under a heading per runner. Read-only: a row opens its `SKILL.md` in a viewer.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, div, prelude::*, px, rgb, svg};
use ottospace_core::features::Feature;
use ottospace_core::skills::{Group, Scope, Skill};
use ottospace_core::{Action, Axis, Origin, Section, projects, theme};
use ottospace_routines::skills::Globals;

use crate::{Mark, Tooltip, Workspace, config, cut_text, mark, now_ms, rect, row_meta, sidebar_row};

/// What to read: the global folders, and the workspace's folder.
type Ask = (Globals, Option<PathBuf>);

/// What one read found.
pub struct Read {
    ask: Ask,
    listed: Vec<Skill>,
}

/// The reader thread, and when it was last asked.
pub struct Reader {
    asks: Sender<Ask>,
    reads: Receiver<Read>,
    last: Option<u64>,
    open: bool,
    /// What the list is of: another home or workspace empties it.
    of: Option<Ask>,
}

impl Reader {
    pub fn new() -> Self {
        let (asks, inbox) = channel::<Ask>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            while let Ok(mut ask) = inbox.recv() {
                // Only the latest ask: a slow folder is not read once per tick behind.
                while let Ok(newer) = inbox.try_recv() {
                    ask = newer;
                }
                let listed = ottospace_routines::skills::read(&ask.0, ask.1.as_deref());
                if done.send(Read { ask, listed }).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        Self { asks, reads, last: None, open: false, of: None }
    }
}

impl Workspace {
    /// The home and workspace folder to the core, and a read while the section is open: on its
    /// opening, when the workspace changes, then every 10 s (`projects::due`).
    pub(crate) fn tick_skills(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let of = config::skills_globals().map(|home| (home, self.model.workspace_folder().map(PathBuf::from)));
        let named = |dir: &PathBuf| dir.to_string_lossy().into_owned();
        if of != self.skills.of || of.is_some() != self.model.skills.on {
            let dir = of.as_ref().and_then(|(_, dir)| dir.as_ref().map(named));
            // Another workspace, the same home: its global skills stay while the read runs.
            let home = |of: &Option<Ask>| of.as_ref().map(|(home, _)| home.clone());
            let kept = match home(&of).is_some() && home(&of) == home(&self.skills.of) {
                true => self.model.skills.listed.iter().filter(|s| s.scope == Scope::Global).cloned().collect(),
                false => Vec::new(),
            };
            let set = Action::SetSkills { on: of.is_some(), dir, listed: kept };
            self.dispatch(set, Origin::System, window, cx);
            (self.skills.last, self.skills.of) = (None, of.clone());
        }
        let open = self.model.sidebar == Some(Section::Skills);
        let opened = open && !self.skills.open;
        self.skills.open = open;
        let now = now_ms();
        if let Some(ask) = of.clone().filter(|_| projects::due(open, opened, self.skills.last, now)) {
            self.skills.last = Some(now);
            let _ = self.skills.asks.send(ask);
        }
        let reads: Vec<Read> = self.skills.reads.try_iter().collect();
        // A read of a home or workspace no longer on show is dropped.
        for read in reads.into_iter().filter(|read| Some(&read.ask) == of.as_ref()) {
            let set = Action::SetSkills { on: true, dir: read.ask.1.as_ref().map(named), listed: read.listed };
            self.dispatch(set, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The Skills section: a heading per runner, the workspace's skills before the global ones.
    /// A skill listed through a link is dimmed, a link icon on it; its hover says where it is.
    pub(crate) fn render_skills_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let skills = &self.model.skills.listed;
        let empty = skills.is_empty().then(|| {
            let hint = "No skills yet: each folder with a SKILL.md in ~/.claude/skills, ~/.codex/skills or ~/.agents/skills is one.";
            div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(hint)
        });
        let home = config::user_home();
        let mut children = Vec::new();
        for (at, skill) in skills.iter().enumerate() {
            if skills.get(at.wrapping_sub(1)).is_none_or(|before| before.runner != skill.runner) {
                let count = skills.iter().filter(|s| s.runner == skill.runner).count();
                children.push(heading(skill.runner, count).into_any_element());
            }
            let row = sidebar_row(("skill", at), self.model.list == Some(at));
            let name = match skill.why {
                Some(_) => cut_text(skill.name.clone()).flex_1().text_color(rgb(theme::ERROR)),
                None => cut_text(skill.name.clone()).flex_1(),
            };
            let link = skill.source.as_ref().map(|_| {
                let icon = "icons/codicons/file-symlink-file.svg";
                svg().path(icon).flex_none().size(px(theme::ICON_SM)).text_color(rgb(theme::MUTED))
            });
            let meta = match (&skill.why, skill.scope) {
                (Some(_), _) => Some(row_meta("can't read")),
                (None, Scope::Workspace) => Some(row_meta("workspace")),
                (None, Scope::Global) => None,
            };
            let (file, tip) = (skill.file.clone(), tip(skill, &home));
            let row = row
                .when(skill.source.is_some(), |row| row.opacity(0.55))
                .child(name)
                .children(link)
                .children(meta)
                .child(mark(&self.marks, Mark::Skill(at)))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let open = Action::OpenFile {
                        path: file.clone(),
                        axis: Axis::Right,
                        beside: None,
                        reuse: false,
                        at: None,
                    };
                    this.dispatch(open, this.input, window, cx);
                }));
            children.push(row.into_any_element());
        }
        let list = div().id("skills").flex_1().flex().flex_col().gap_1().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(empty).children(children);
        self.bars.tracked("skills", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// The section as the state gives it: no name, description or path, only each row's runner,
    /// scope, whether it is linked or broken, and where it was drawn (`row`).
    pub(crate) fn skills_bar(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let row = |(at, row): (usize, ottospace_core::skills::Row)| {
            let mut row = serde_json::json!(row);
            row["row"] = serde_json::json!(marks.get(&Mark::Skill(at)).copied().map(rect));
            row
        };
        let on = self.on(Feature::Skills) && self.model.skills.on;
        let rows: Vec<serde_json::Value> =
            self.model.skills.rows().into_iter().enumerate().filter(|_| on).map(row).collect();
        let workspace = on && self.model.skills.dir.is_some();
        serde_json::json!({ "on": on, "workspace": workspace, "rows": rows })
    }
}

/// A runner's heading: its name and how many skills it has.
fn heading(runner: Group, count: usize) -> impl IntoElement {
    let muted = |text: String| div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(text);
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .pt_1()
        .child(div().text_xs().text_color(rgb(theme::TEXT)).child(runner.label()))
        .child(muted(format!("· {count}")))
}

/// A skill's hover: its description, where it really is when linked, why it did not read, its file.
fn tip(skill: &Skill, home: &str) -> String {
    // Only at a `/`: home `/Users/ann` does not shorten `/Users/anna/x`.
    let short = |path: &str| match path.strip_prefix(home).filter(|rest| !home.is_empty() && rest.starts_with('/')) {
        Some(rest) => format!("~{rest}"),
        None => path.to_string(),
    };
    let description = Some(skill.description.clone()).filter(|d| !d.is_empty());
    let linked = skill.source.as_deref().map(|source| format!("Linked from {}", short(source)));
    let why = skill.why.as_ref().map(|why| format!("Can't read: {why}"));
    [description, linked, why, Some(short(&skill.file))].into_iter().flatten().collect::<Vec<_>>().join("\n")
}
