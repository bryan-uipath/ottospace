//! The Factories section in the shell (`factories` flag): `<home>/factories` and each listed repository's
//! own read on a thread of its own while the section is open, and its rows. The rules are the core's (`factories`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};
use ottospace_core::agents::Saved;
use ottospace_core::factories::{Decision, Factory, Known};
use ottospace_core::factory_log::{Entry, Event, Finding};
use ottospace_core::features::Feature;
use ottospace_core::list::ListGroup;
use ottospace_core::model::factory_run::{Given, Power};
use ottospace_core::pr_links::Link;
use ottospace_core::routines::{Routine, Routines};
use ottospace_core::{Action, Axis, Origin, Section, projects, theme};

use crate::factory_store::Log;
use crate::look::rgb;
use crate::{Mark, Workspace, config, cut_text, now_ms, progress, rect, row_meta, sidebar_row, well};

pub(crate) const BAD_PR: &str = "pr: a GitHub pull request's URL, owner/repo#12 or 12";

/// What is read: the factories folder and the listed repositories' paths.
#[derive(Clone, PartialEq)]
struct Of {
    dir: PathBuf,
    repos: Vec<String>,
    machines: Vec<String>,
}

/// A factory's file, its log and what it says.
type Opened = (String, Result<(Log, Vec<Entry>), String>);

/// The reader thread, and when it was last asked.
pub struct Reader {
    asks: Sender<Of>,
    reads: Receiver<(Of, Vec<Factory>)>,
    opened: Receiver<Opened>,
    /// Each factory's log, by its file, open for as long as the app runs.
    logs: BTreeMap<String, Log>,
    of: Option<Of>,
    /// What the list now in the model was read of.
    read: Option<Of>,
    last: Option<u64>,
    open: bool,
    /// The factory files on show, as each was last read.
    files: Vec<(ottospace_core::PaneId, crate::viewer::Stamp)>,
}

/// The routines and saved agents a factory may name: those their own lists take, so a repository's routine
/// that is refused there, or a file named as a runner's model (`codex-reviewer`), is none here.
fn known(Of { repos, machines, .. }: &Of) -> Known {
    let mut routines = Routines::default();
    if let Some(dir) = config::routine_files() {
        let (listed, broken) = ottospace_routines::read(&dir, repos, now_ms());
        routines.set(listed, broken);
    }
    // Listed as `/code/app/ci`: a factory says `ci`.
    let named = |routine: Routine| {
        let repo = routine.repo.as_deref().map(|repo| format!("{}/", repo.trim_end_matches('/')));
        let name = repo.and_then(|repo| routine.name.strip_prefix(&repo).map(str::to_string));
        (routine.repo, name.unwrap_or(routine.name))
    };
    let agents = crate::tags::agents_dir().map(|dir| ottospace_routines::agents::read(&dir));
    let saved = |agent: &Saved| ottospace_core::agents::kind(&agent.name) == "saved agent";
    Known {
        routines: routines.listed.into_iter().map(named).collect(),
        machines: machines.clone(),
        agents: agents.into_iter().flatten().filter(saved).map(|agent| (agent.name, agent.runner)).collect(),
    }
}

impl Reader {
    pub fn new() -> Self {
        let (asks, inbox) = channel::<Of>();
        let (done, reads) = channel();
        let (open, opened) = channel();
        std::thread::spawn(move || {
            let mut have = BTreeSet::new();
            while let Ok(mut of) = inbox.recv() {
                // Only the latest ask: a slow folder is not read once per tick behind.
                while let Ok(newer) = inbox.try_recv() {
                    of = newer;
                }
                let read = ottospace_routines::factories::read(&of.dir, &of.repos, &known(&of));
                // One that does not open is tried again at the next read.
                for factory in read.iter().filter(|factory| !have.contains(&factory.file)).collect::<Vec<_>>() {
                    let Some(dir) = config::factory_runs_dir() else { break };
                    let log = Log::open(&dir, &factory.file);
                    if log.is_ok() {
                        have.insert(factory.file.clone());
                    }
                    let _ = open.send((factory.file.clone(), log));
                }
                if done.send((of, read)).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        Self {
            asks,
            reads,
            opened,
            logs: BTreeMap::new(),
            of: None,
            read: None,
            last: None,
            open: false,
            files: Vec::new(),
        }
    }
}

/// A factory's hover: its file, then its stations and where each leads, or what is wrong with it.
struct Card(Factory, String, &'static str);

impl Render for Card {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Self(factory, file, power) = self;
        let (color, state) = match factory.problems.len() {
            0 => (theme::BORDER_STRONG, "Factory".to_string()),
            _ => (theme::ERROR, said(factory)),
        };
        let line = |text: String| div().text_xs().child(text);
        let stations = factory.stations.iter().filter(|_| factory.problems.is_empty()).map(|station| {
            let leads = station.leads().map(|leads| div().text_color(rgb(theme::MUTED)).child(leads));
            let what = div().flex_1().min_w(px(0.)).flex().flex_col().child(station.said()).children(leads);
            div().flex().gap_2().text_xs().child(div().w(px(72.)).flex_none().child(station.id.clone())).child(what)
        });
        progress::frame_with(factory.name.clone(), Some(file.clone()), color, state)
            .children(factory.problems.iter().cloned().map(line))
            .children((factory.more > 0).then(|| line(format!("and {} more", factory.more))))
            .children(stations)
            .child(line(power.to_string()).text_color(rgb(theme::MUTED)))
    }
}

/// A row's fact: `5 stations`, or `2 problems`.
pub(crate) fn said(factory: &Factory) -> String {
    let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    match factory.problems.len() {
        0 => count(factory.stations.len(), "station"),
        n => count(n + factory.more, "problem"),
    }
}

impl Workspace {
    /// The folders to the core, read while the section is open: on its opening, as the listed
    /// repositories change, then every 10 s (`projects::due`).
    pub(crate) fn tick_factories(&mut self, window: &Window, cx: &mut Context<Self>) {
        let dir = config::factories_dir().filter(|_| self.model.features.on(Feature::Factories));
        let workers = self.model.features.on(Feature::Workers);
        let of = dir.map(|dir| Of {
            dir,
            repos: self.model.repos.iter().map(|repo| repo.path.clone()).collect(),
            machines: self.model.workers.iter().filter(|_| workers).map(|worker| worker.name.clone()).collect(),
        });
        if of.is_some() != self.model.factories.on {
            let set = Action::SetFactories { on: of.is_some(), listed: Vec::new() };
            self.dispatch(set, Origin::System, window, cx);
        }
        // A factory's file on show is its city: read at once when it changes, not at the next look.
        let files = if of.is_some() { self.factory_files() } else { Vec::new() };
        let changed = !files.is_empty() && files != self.factories.files;
        // A try from before a restart: its agent may answer though no factory is on show.
        let owed = self
            .model
            .tasks
            .list
            .iter()
            .filter(|task| !self.model.put_away(task.id))
            .filter_map(|task| task.packet.as_ref());
        let finds = |task: &ottospace_core::tasks::Task| {
            task.routine.is_some() && task.shown() == ottospace_core::tasks::State::Running
        };
        let owed = of.is_some() && owed.into_iter().any(|of| !self.model.factories.logs.contains_key(&of.factory));
        // A routine's run is told where its findings go, and hands them over, with none on show: read once at start
        // (again if the repositories or machines come after), then while one runs.
        let feeds = of.is_some() && (self.factories.read != of || self.model.tasks.list.iter().any(finds));
        // One that sends by itself goes by its file as it is, whatever is on show.
        let sends = of.is_some() && self.model.factories.listed.iter().any(|one| self.model.factory_sends(one));
        let open = self.model.sidebar() == Some(Section::Factories) || !files.is_empty() || owed || feeds || sends;
        self.factories.files = files;
        let opened = open && (changed || !self.factories.open || self.factories.of != of);
        self.factories.open = open;
        self.factories.of = of.clone();
        let now = now_ms();
        if let Some(of) = of.clone().filter(|_| projects::due(open, opened, self.factories.last, now)) {
            self.factories.last = Some(now);
            let _ = self.factories.asks.send(of);
        }
        for (file, log) in self.factories.opened.try_iter().collect::<Vec<_>>() {
            let log = log.map(|(log, entries)| {
                self.factories.logs.insert(file.clone(), log);
                entries
            });
            self.dispatch(Action::SetFactoryLog { file, log }, Origin::System, window, cx);
            cx.notify();
        }
        // Read of other repositories, or before the flag went off: dropped.
        if let Some((_, listed)) = self.factories.reads.try_iter().last().filter(|(read, _)| Some(read) == of.as_ref())
        {
            self.factories.read = of;
            self.dispatch(Action::SetFactories { on: true, listed }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// `file` and the saved agents are on disk as they were turned on: looked at right before a packet goes by itself,
    /// since the last read is up to 10 s old. Else they are read again, and none goes.
    fn factory_fresh(&mut self, file: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        let saved = crate::tags::saved_agents();
        if saved != self.model.saved_agents {
            let dir = crate::tags::agents_dir().map(|dir| dir.to_string_lossy().into_owned());
            self.dispatch(Action::SetSavedAgents { saved, dir }, Origin::System, window, cx);
        }
        let hash = std::fs::read_to_string(file).ok().map(|text| ottospace_routines::hash(&text));
        let Some(factory) = self.model.factories.listed.iter().find(|factory| factory.file == file) else {
            return false;
        };
        let same = hash.as_ref() == Some(&factory.hash);
        if !same {
            self.factories.last = None;
        }
        same && self.model.factory_power(factory) == Power::On
    }

    /// `entry` at the end of `file`'s log: it is so once it is on disk, else nothing changed.
    pub(crate) fn factory_append(&mut self, file: &str, entry: &Entry, window: &Window, cx: &mut Context<Self>) {
        if matches!(entry.event, Event::Started { auto: true, .. }) && !self.factory_fresh(file, window, cx) {
            return;
        }
        // A review is of the commit there now.
        let mut entry = entry.clone();
        if let Some(dir) = self.model.packet_reads(file, &entry) {
            let dir = std::path::Path::new(&dir);
            if crate::child::git_dirty(dir) {
                return self.broke("The review did not start: something in its worktree is not committed".into());
            }
            let head = crate::child::git_head(dir);
            let (Event::Started { commit, .. }, Some(head)) = (&mut entry.event, head) else {
                return self.broke("The factory's work did not change: git can't say what to review".into());
            };
            *commit = Some(head);
        }
        let log = self.factories.logs.get_mut(file).ok_or_else(|| "its log is not open".to_string());
        match log.and_then(|log| log.append(&entry)) {
            Ok(()) => {
                self.floor_rides(file, &entry);
                let logged = Action::FactoryLogged { file: file.into(), entry };
                self.dispatch(logged, Origin::System, window, cx);
            }
            Err(why) => self.broke(format!("The factory's work did not change: {why}")),
        }
    }

    /// What agent `id` says of its work packet, or its routine's run found: the reply, once it is in the log.
    pub(crate) fn factory_result(
        &mut self,
        id: ottospace_core::tasks::TaskId,
        (done, said, pr, output, packets): (
            bool,
            String,
            Option<String>,
            serde_json::Map<String, serde_json::Value>,
            Option<Vec<Finding>>,
        ),
        (decision, findings): (Option<String>, Vec<String>),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<serde_json::Value, String> {
        let link = pr.map(|pr| Link::parse(&pr).ok_or(BAD_PR)).transpose()?.map(|link| Link { own: true, ..link });
        // With its repository, if its task knows that.
        let named = |link: &Link| {
            let known = self.model.tasks.get(id).and_then(|task| task.prs.iter().find(|had| had.own && had.same(link)));
            let repo = link.repo.as_ref().or_else(|| known?.repo.as_ref());
            format!("{}#{}", repo.map_or("", String::as_str), link.number)
        };
        let output = output.into_iter().map(|(field, value)| (field, value.to_string())).collect();
        let named_so = |word: String| Decision::named(&word).ok_or("decision: approve, changes or escalate");
        let decision = decision.map(named_so).transpose()?;
        // Its worktree as it says so: a review is of a commit.
        let tree = self.model.tasks.get(id).filter(|task| task.packet.is_some()).and_then(|task| task.dir());
        let (head, dirty) = tree.map_or((None, false), |dir| {
            let dir = std::path::Path::new(dir);
            (crate::child::git_head(dir), crate::child::git_dirty(dir))
        });
        let pr = link.as_ref().map(named);
        let given = Given { done, said, pr, output, packets, decision, findings, head, dirty };
        let (file, entry) = self.model.factory_answer(id, &given)?;
        self.dispatch(Action::FactoryResult { task: id, given: given.clone() }, Origin::Socket, window, cx);
        if let Some(found) = self.model.found_logged(&file, &entry) {
            return Ok(serde_json::json!({ "ok": true, "new": found.new, "known": found.known, "over": found.over }));
        }
        if !self.model.packet_answered(id, &given) {
            return Err(
                "it is not in the factory's log: its time ran out, or it could not be written. Try again".into()
            );
        }
        if let Some(link) = link {
            self.dispatch(Action::TaskPrs { id, links: vec![link], read: false }, Origin::Socket, window, cx);
        }
        Ok(serde_json::json!({ "ok": true }))
    }

    /// The panes on show whose file is in a `factories` folder.
    fn factory_files(&self) -> Vec<(ottospace_core::PaneId, crate::viewer::Stamp)> {
        let at = |id: ottospace_core::PaneId| {
            let ottospace_core::Kind::File { path } = &self.model.pane(id)?.kind else { return None };
            let folder = std::path::Path::new(path).parent()?.file_name()?;
            (folder == "factories").then(|| (id, self.viewer_stamp(id)))
        };
        self.model.drawn_panes().into_iter().filter_map(at).collect()
    }

    /// A click on row `at`: its file, in a pane beside.
    pub(crate) fn factory_open(&self, at: usize) -> Option<Action> {
        let (path, axis) = (self.model.factories.listed.get(at)?.file.clone(), Axis::Right);
        Some(Action::OpenFile { path, axis, beside: None, reuse: false, at: None, owner: None, tab: false })
    }

    /// The Factories section: the user's, then each repository's own under its name; a row each, its
    /// hover its stations or its problems. A click opens its file.
    pub(crate) fn render_factories_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let listed = &self.model.factories.listed;
        let home = config::user_home();
        let empty = listed.is_empty().then(|| {
            let dir = config::factories_dir().unwrap_or_default();
            let hint = format!(
                "No factories yet. Each is a .yml file in {}.",
                crate::routines::short(&dir.to_string_lossy(), &home)
            );
            div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(hint)
        });
        // `at`: its place among the factories; `listed`: among the list's rows.
        let row = |at: usize, listed: usize, cx: &mut Context<Self>| {
            let home = home.clone();
            self.virtual_row(Some(listed), Some(Mark::Factory(at)), crate::ROW, cx, move |this, cx| {
                let factory = this.model.factories.listed[at].clone();
                let name = cut_text(factory.name.clone()).flex_1();
                let broken = !factory.problems.is_empty();
                let file = crate::routines::short(&factory.file, &home);
                // ● on, ◐ changed since (starts nothing), ○ off: as a routine's.
                let (dot, color, power) = match this.model.factory_power(&factory) {
                    Power::On => ("●", theme::RUNNING, "On"),
                    Power::Changed => ("◐", theme::WARNING, "Changed since you turned it on: starts nothing"),
                    Power::Off => ("○", theme::MUTED, "Off"),
                };
                sidebar_row(("factory", at), this.model.list == Some(listed))
                    .child(div().flex_none().text_xs().text_color(rgb(color)).child(dot))
                    .child(if broken { name.text_color(rgb(theme::ERROR)) } else { name })
                    .child(row_meta(said(&factory)))
                    .child(this.controls.mark(format!("factory:{at}")))
                    .tooltip(move |_, cx| AnyView::from(cx.new(|_| Card(factory.clone(), file.clone(), power))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(open) = this.factory_open(at) {
                            this.dispatch(open, this.input, window, cx);
                        }
                    }))
            })
        };
        // Each group's heading, then its rows in a well unless it is folded.
        let (mut groups, mut from, mut at) = (Vec::new(), 0, 0);
        for of in listed.chunk_by(|a, b| a.group() == b.group()) {
            let repo = of[0].group();
            let name = repo.map_or_else(|| "Global".into(), ottospace_core::repos::name_of);
            let folder = match repo {
                Some(repo) => format!("{repo}/{}", ottospace_core::factories::IN_REPO),
                None => "~/.ottospace/factories".into(),
            };
            let control = format!("factory-group:{}", repo.unwrap_or_default());
            let group = ListGroup::Factories(repo.map(str::to_string));
            let open = !self.model.is_folded(&group);
            let (tip, fold) = (crate::routines::short(&folder, &home), Action::GroupFold { group });
            let heading = self.group_heading(control, (open, at), (name, of.len()), Some(tip), fold, cx);
            groups.push(heading.into_any_element());
            at += 1;
            if open {
                groups.extend(well((0..of.len()).map(|n| row(from + n, at + n, cx)).collect(), 0.));
                at += of.len();
            }
            from += of.len();
        }
        let list = div().id("factories").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(empty).children(groups);
        self.bars.tracked("factories", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// The section as the state gives it: never a name or path, only each row's stations and problems
    /// by count, and where it was drawn.
    pub(crate) fn factories_bar(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let row = |(at, factory): (usize, &Factory)| {
            let row = marks.get(&Mark::Factory(at)).copied().map(rect);
            let (stations, problems) = (factory.stations.len(), factory.problems.len() + factory.more);
            serde_json::json!({ "stations": stations, "problems": problems, "own": factory.own, "row": row })
        };
        let rows: Vec<serde_json::Value> = self.model.factories.listed.iter().enumerate().map(row).collect();
        serde_json::json!({ "on": self.model.factories.on, "rows": rows })
    }
}
