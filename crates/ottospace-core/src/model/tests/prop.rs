//! Random actions against the model, with what must hold after every one of them (`check`,
//! `Run::step`). Seeded: a run is the same on every machine. A failure prints its seed and the
//! least steps that still fail, as a test to paste under "Regressions" below.
//!
//! `OTTOSPACE_PROP_SEED=<n>` runs that one sequence again.

use super::*;
use crate::agent_mode::{AppUse, Level};
use crate::ax::{Frame, Shortcut, Source};
use crate::ax_mode::By;
use crate::bug::RepoFacts;
use crate::calendar::fetch::Failure;
use crate::calendar::{ColorRule, DayStep, Event};
use crate::call::{Call, Member, Phase, Seat};
use crate::clip::{Amount, Verb};
use crate::compose::{Known, Names, PathFound, SkillName};
use crate::dictation::{Ended, Press};
use crate::features::{self, Feature, Features};
use crate::fuzz::{self, Rng};
use crate::history::{ModelTokens, Tokens};
use crate::hosts::HostId;
use crate::ics::Show;
use crate::layout_file;
use crate::listen::Heard;
use crate::marks::{Mark, PaneRecord, RecordKind, TabRecord};
use crate::model::city::CameraStep;
use crate::model::desktop::{Region, Window};
use crate::model::diff_comments::Anchored;
use crate::model::displays::Display;
use crate::model::local_access::{LocalAnswer, LocalTarget};
use crate::model::rail::RailItem;
use crate::model::remote_say::Decision as Routed;
use crate::model::reorder::{Reorder, ReorderItem};
use crate::model::threads::ThreadAct;
use crate::model::web::{Page, PageStop, RendererEnd, WEBRTC_EXIT, WebStep};
use crate::note_front::{Front, NoteLink, To};
use crate::progress;
use crate::projects::Project;
use crate::repos::{MAX_DIRS, RepoDir, RepoDirs, Worktree};
use crate::routines::{Armed, Broken, MAX_ROUTINES, Notes, Report, Routine, Trigger};
use crate::row_menu::MenuOf;
use crate::sessions::{Hidden, InPane, Link, PaneAgent, Seen, WaitsFor};
use crate::skills::{Group, Scope, Skill};
use crate::sneak_apps;
use crate::todo::Change;
use crate::transcript::{Event as Said, Outcome, Text, View};
use crate::workbook::{self, History, Workbook, WorkbookId};
use crate::workers::{Link as WorkerLink, Os, Said as WorkerSays, Vitals, Worker, WorkerId};

const WORDS: &[&str] = &["fix", "zoom", "flicker", "deploy", "x"];
const REPOS: &[&str] = &["app", "canvas", "My Project", "2048", "Ottospace"];
/// Where a session may say its agent works: checkouts, below one, a sub-agent's worktree, elsewhere.
const CWDS: &[&str] =
    &["/code/app", "/code/app-2", "/code/app-2/src", "/code/app/.claude/worktrees/agent-x", "/code/canvas", "/tmp"];
const DIRS: &[&str] = &["/code/app", "/code/canvas", "/code/app-2", "/tmp", "/Users/me/My Notes", "relative"];
const AGENTS: &[&str] = &["claude", "codex", "Claude Code", "claude-opus-5-5", "codex-gpt-6-astra"];
const SKILLS: &[&str] = &["code-review", "deploy"];
const APPS: &[&str] = &["Slack", "Safari", "Finder", "Sketch", "Slides", ""];
const UIDS: &[&str] = &["u1", "u2", "u3", "u4", ""];
/// A workbook's id is its file's name: three that may be one, and some that may not.
const BOOK_UIDS: &[&str] = &["00000000000000a1", "00000000000000a2", "00000000000000a3", "../../x", "A1", ""];
/// The last one a session a runner can go on with: its id is a UUID.
const SESSIONS: &[&str] = &["s1", "s2", "s3", "8f14e45f-ceea-467f-a8d3-0242ac130004"];
/// In every line of a terminal's saved history, and nowhere else.
const SAVED: &str = "SAVEDHISTORY";
/// What a transcript heard: never in the state.
const HEARD: &str = "HEARDWORDS";
/// In every meeting's title and place: never in the state, though a transcript's file names it.
const MEETING: &str = "MEETINGTITLE";
/// In every title and identifier a slot's look found: never in the state.
const SLOT_SEEN: &str = "SLOTSEEN";
/// In the title of every window the shell hosts in a pane: may reach the state, never a slot.
const HOSTED: &str = "HOSTEDTITLE";
/// In the title of every window the slot dialog is shown: the user may keep it, never in the state.
const PICKED: &str = "PICKEDTITLE";
/// In the title of every window an app pane offers: never in the state.
const OFFERED: &str = "OFFEREDTITLE";
const LISTEN_IDS: &[&str] = &["t1", "t2", ""];
const DICTATE_IDS: &[&str] = &["d1", "d2", ""];
/// Keys in a viewer: counts, moves, ⌃G, and others.
const VIEWER_KEYS: &[&str] = &[
    "j", "k", "g", "G", "0", "1", "9", "escape", "ctrl-d", "ctrl-u", "space", "ctrl-g", "x", "]", "[", "c", "f", "V",
    "d", "n", "z", "a", "M", "alt-z",
];
/// The editor's caret and editing keys in a viewer.
const CARET_KEYS: &[&str] = &[
    "left",
    "up",
    "down",
    "cmd-a",
    "shift-right",
    "alt-left",
    "shift-alt-right",
    "cmd-shift-down",
    "backspace",
    "alt-backspace",
    "cmd-backspace",
    "delete",
    "enter",
    "tab",
    "cmd-x",
    "cmd-z",
    "cmd-shift-z",
    "cmd-s",
];
/// Vim's keys in an editable viewer (`editor.vim`): modes, motions, counts, a search typed.
const VIM_KEYS: &[&str] = &[
    "alt-shift-down",
    "alt-shift-up",
    "ctrl-n",
    "ctrl-n",
    "ctrl-v",
    "ctrl-v",
    "I",
    "A",
    "ctrl-x",
    "R",
    "d",
    "c",
    "y",
    "x",
    "X",
    "D",
    "C",
    "s",
    "S",
    "Y",
    "p",
    "P",
    "u",
    "ctrl-r",
    ".",
    "r",
    "~",
    "J",
    ">",
    "<",
    "f",
    "F",
    "t",
    "T",
    ";",
    ",",
    "W",
    "B",
    "E",
    "{",
    "}",
    "i",
    "a",
    "(",
    "{",
    "\"",
    "A",
    "o",
    "O",
    "escape",
    "v",
    "V",
    "h",
    "l",
    "j",
    "k",
    "w",
    "b",
    "e",
    "0",
    "^",
    "$",
    "g",
    "G",
    "3",
    "/",
    "?",
    "n",
    "N",
    "x",
    "enter",
    "backspace",
    "ctrl-w",
];
/// A viewer's text: empty, lines with a missing last break, `\r\n`, clusters.
const VIEWER_TEXTS: &[&str] =
    &["", "fn main() {\n    let x = 1;\n}\n", "a\r\nb\r\n\r\nc", "e\u{301} 👍🏽 x\n\ny", "{é} (\"\u{301}x\") \"\"\n  }"];
const CONTROLS: &[&str] = &[
    "rail:apps",
    "pane:1",
    "close:1",
    "tab:1",
    "tab-close:1",
    "mark-remove:1",
    "c0",
    "c1",
    "compose-start",
    "compose-sheet",
    "snapshot:0",
    "compose-folder-clear",
];

/// Arguments for an action: from the model as it is half the time, else anything.
struct Gen<'a> {
    rng: &'a mut Rng,
    m: &'a Model,
}

impl Gen<'_> {
    fn stray(&mut self) -> u32 {
        let next = self.m.next_id + 1;
        self.rng.pick(&[0, 1, 2, 3, 7, next, u32::MAX])
    }

    /// One of `real`, half the time and if there is one; else `stray`.
    fn one_of<T: Clone>(&mut self, real: &[T], stray: impl FnOnce(&mut Self) -> T) -> T {
        if !real.is_empty() && self.rng.coin() { self.rng.pick(real) } else { stray(self) }
    }

    fn pane(&mut self) -> PaneId {
        let real: Vec<PaneId> = self.m.panes.iter().map(|p| p.id).collect();
        self.one_of(&real, Self::stray)
    }

    /// The open cookie import's id half the time, else one stale or never made.
    fn cookie_import_id(&mut self) -> u64 {
        let real: Vec<u64> = self.m.cookie_import.iter().map(|d| d.id).collect();
        self.one_of(&real, |g| g.rng.below(3) as u64)
    }

    /// An app pane agent mode knows, more often than not.
    fn app_pane(&mut self) -> PaneId {
        let real: Vec<PaneId> = self.m.agent.panes.keys().copied().collect();
        self.one_of(&real, Self::pane)
    }

    /// A process an app's mode has an entry for, half the time; else one of a few.
    fn ax_pid(&mut self) -> i32 {
        let real: Vec<i32> = self.m.ax_mode.apps.iter().map(|app| app.pid).collect();
        match real.is_empty() || self.rng.coin() {
            true => self.rng.pick(&[0, 501, 502, 77]),
            false => self.rng.pick(&real),
        }
    }

    /// A slot pane half the time, if there is one.
    fn slot_pane(&mut self) -> PaneId {
        let real: Vec<PaneId> = self.m.slots.keys().copied().collect();
        self.one_of(&real, Self::pane)
    }

    /// What a slot asks for: by title, by identifier, by both or neither, each pick.
    fn slot(&mut self) -> crate::slot::Slot {
        use crate::slot::{Matching, Pick};
        let title = self.rng.maybe(|rng| rng.pick(&["*w1", "*", "*general*", "other"]).to_string());
        let identifier = self.rng.maybe(|rng| rng.pick(&["*.main", "*", ""]).to_string());
        let select = crate::rules::Selector { title, identifier, ..Default::default() };
        let pick = self.rng.pick(&[Pick::Any, Pick::Largest, Pick::Smallest, Pick::Display(1), Pick::Display(2)]);
        let matching = self.rng.pick(&[Matching::Manual, Matching::Automatic]);
        crate::slot::Slot { select, pick, matching, ..Default::default() }
    }

    /// What a look at one app found: a few windows, their ids those panes hold too.
    fn look(&mut self) -> crate::slot::Look {
        // Of a slot's app half the time, if there is a slot.
        let apps: Vec<(Option<String>, String)> =
            self.m.slots.values().map(|run| (run.bundle.clone(), run.name.clone())).collect();
        let (bundle, name) = self
            .one_of(&apps, |g| (g.rng.maybe(|rng| rng.pick(&["com.slack", "com.safari"]).to_string()), g.name(APPS)));
        let windows: Vec<crate::slot::Seen> = (0..self.rng.below(4)).map(|_| self.seen()).collect();
        let displays = vec![Frame::new(0., 0., 1920., 1080.), Frame::new(1920., 0., 1920., 1080.)];
        // Often one of its own windows: the one the user is in.
        let ids: Vec<u32> = windows.iter().map(|seen| seen.window).collect();
        let frontmost = self.rng.maybe(|rng| if ids.is_empty() { rng.below(5) as u32 } else { rng.pick(&ids) });
        crate::slot::Look { bundle, name, running: !self.rng.one_in(6), windows, displays, frontmost }
    }

    /// A window a look found: some that panes hold (theirs are 0 to 4), some none does.
    fn seen(&mut self) -> crate::slot::Seen {
        let sizes = [Frame::new(0., 0., 800., 600.), Frame::new(2000., 0., 400., 300.), Frame::new(0., 0., 60., 40.)];
        let frame = self.rng.pick(&sizes);
        crate::slot::Seen {
            pid: self.rng.below(3) as i32,
            window: self.rng.pick(&[1, 2, 10, 11, 12]),
            title: format!("{SLOT_SEEN} {}", self.name(&["w1", "general"])),
            identifier: self.rng.maybe(|rng| rng.pick(&["slotseen.main", "slotseen.other"]).to_string()),
            subrole: self.rng.pick(&["AXStandardWindow", "AXStandardWindow", "AXDialog"]).into(),
            frame,
            sheet: self.rng.one_in(8),
        }
    }

    /// A window an app pane offers, more often than not.
    fn offered(&mut self) -> u32 {
        let real: Vec<u32> = self.m.offers.iter().map(|offer| offer.window).collect();
        self.one_of(&real, |g| g.rng.below(13) as u32)
    }

    /// A new window the shell adopts, of a slot's app half the time, with its facts.
    fn adopt(&mut self) -> Action {
        let apps: Vec<(Option<String>, String)> =
            self.m.slots.values().map(|run| (run.bundle.clone(), run.name.clone())).collect();
        let (bundle, name) = self.one_of(&apps, |g| (None, g.name(APPS)));
        let seen = self.seen();
        // The pane's title is the shell's, not the look's: a user's `^reference` may copy it (seed 9000).
        let title = seen.title.replacen(SLOT_SEEN, HOSTED, 1);
        let kind = Kind::App { window: seen.window, title, bundle, name };
        Action::Adopt { kind, beside: self.rng.coin().then(|| self.pane()), seen: Some(seen) }
    }

    /// What the shell says it hosted: the window a slot asked for half the time.
    fn slot_hosted(&mut self) -> Action {
        let asked: Vec<(PaneId, u32)> = self.m.slots.iter().filter_map(|(id, run)| Some((*id, run.pending?))).collect();
        let (pane, window) = self.one_of(&asked, |g| (g.pane(), g.rng.below(5) as u32));
        let run = self.m.slots.get(&pane);
        let (bundle, name) = run.map(|run| (run.bundle.clone(), run.name.clone())).unwrap_or_default();
        let kind = Kind::App { window, title: format!("{HOSTED} w1"), bundle, name };
        Action::SlotHosted { pane, kind: (!self.rng.one_in(5)).then_some(kind) }
    }

    /// The next step of the user's ⌘E into a waiting slot: focus one, open the picker on a window
    /// of its app, choose it, then the shell's `Open` of what it hosted.
    fn slot_pick(&mut self) -> Action {
        let focused = self.m.focused.and_then(|id| Some((id, self.m.slots.get(&id)?)));
        let waits = focused.filter(|(id, _)| matches!(self.m.pane(*id).map(|p| &p.kind), Some(Kind::Slot { .. })));
        let window = self.rng.pick(&[1, 2, 10, 11, 12]);
        match (waits, self.m.slot_pick) {
            // The pick went nowhere (a failed host): the user opens something else (#776).
            (_, Some(_)) if self.rng.one_in(4) => {
                Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }
            }
            (_, Some((id, pick))) => {
                // The window picked, as the shell hosts it; now and then another (#776).
                let window = match pick {
                    crate::model::slots::Pick::Window(picked) if !self.rng.one_in(5) => picked,
                    _ => window,
                };
                let run = self.m.slots.get(&id);
                let (bundle, name) = run.map(|run| (run.bundle.clone(), run.name.clone())).unwrap_or_default();
                let kind = Kind::App { window, title: format!("{HOSTED} w1"), bundle, name };
                Action::Open { kind, axis: Axis::Right, beside: None }
            }
            (Some(_), None) if self.m.picker.is_some() => Action::PickerChoose { index: Some(0) },
            (Some((_, run)), None) => {
                let pick = PickItem::Window {
                    app: run.name.clone(),
                    window,
                    title: format!("{PICKED} w1"),
                    pane: None,
                    frame: Default::default(),
                    subrole: String::new(),
                };
                Action::OpenPicker { axis: Axis::Right, new_tab: false, items: vec![pick] }
            }
            (None, None) => Action::Focus { pane: self.slot_pane() },
        }
    }

    /// How much a clipboard holds: nothing, a word, lines, a command that would run.
    fn amount(&mut self) -> Amount {
        Amount::of(self.rng.pick(&["", "ls", "a\nb", "rm -rf build\n", "é\r\n\r\n"]))
    }

    /// One to three displays, from a pool that keeps their uids: some go and come back. Most
    /// often two side by side, the main window on the left one.
    fn displays(&mut self) -> Action {
        let pool = [("d1", 0.), ("d2", 1728.), ("d3", -1920.), ("", 4000.)];
        let n = self.rng.pick(&[1, 2, 2, 2, 3]);
        let mut displays: Vec<Display> = Vec::new();
        for (uid, x) in pool {
            if displays.len() < n && (uid == "d1" || uid == "d2" || self.rng.coin()) {
                displays.push(Display {
                    uid: uid.into(),
                    frame: Frame::new(x, 0., 1728., 1117.),
                    scale: 2.,
                    visible: None,
                });
            }
        }
        let main = match self.rng.below(4) {
            0 => None,
            1 => displays.last().map(|d| d.uid.clone()),
            _ => Some("d1".into()),
        };
        Action::SetDisplays { displays, main }
    }

    /// Up to four windows of three apps (one with no bundle id), from a pool of ids, often one in
    /// front: some go and come back, an id may change app.
    fn desktop_windows(&mut self) -> Action {
        let apps = [("com.tinyspeck.slackmacgap", "Slack"), ("us.zoom.xos", "Zoom"), ("Notes", "Notes")];
        let mut windows: Vec<Window> = Vec::new();
        for id in 1..=4u32 {
            if self.rng.coin() {
                continue;
            }
            let (app, name) = self.rng.pick(&apps);
            let x = self.rng.pick(&[-1500., 0., 900., 2000.]);
            let frame = Frame::new(x, 50., 640., 480.);
            windows.push(Window {
                id,
                pid: id as i32,
                app: app.into(),
                name: name.into(),
                frame,
                title: String::new(),
                front: false,
            });
        }
        if !windows.is_empty() && self.rng.coin() {
            let front = self.rng.below(windows.len());
            windows[front].front = true;
        }
        Action::DesktopWindows { windows }
    }

    /// A desktop window's id: most often one of the pool's, sometimes none there.
    fn window_id(&mut self) -> u32 {
        self.rng.pick(&[1, 2, 3, 4, 9])
    }

    fn region(&mut self) -> Region {
        // A rect: one that fits, one clamped, one with no size.
        self.rng.pick(&[
            Region::Left,
            Region::Right,
            Region::Full,
            Region::Rect(Frame::new(40., 30., 640., 480.)),
            Region::Rect(Frame::new(-50., 9000., 5000., 300.)),
            Region::Rect(Frame::new(0., 0., 0., 480.)),
        ])
    }

    fn tab_id(&mut self) -> u32 {
        let real: Vec<u32> = self.m.tabs.iter().map(|t| t.id).collect();
        self.one_of(&real, Self::stray)
    }

    fn index(&mut self, len: usize) -> usize {
        let real: Vec<usize> = (0..len).collect();
        self.one_of(&real, |g| g.rng.pick(&[0, len, 99, usize::MAX]))
    }

    fn workbook(&mut self) -> WorkbookId {
        let real: Vec<WorkbookId> = self.m.workbooks.list.iter().map(|book| book.id).collect();
        self.one_of(&real, Self::stray)
    }

    /// What a reorder drag carries: a space, a repository or a project, there or not.
    fn reorder_item(&mut self) -> ReorderItem {
        match self.rng.below(3) {
            1 => ReorderItem::Repo { path: self.repo_path() },
            0 => ReorderItem::Project { path: self.project_path() },
            _ => {
                let shown: Vec<Owner> = self.m.shown_spaces().iter().map(|space| space.of.clone()).collect();
                let of = if shown.is_empty() || self.rng.one_in(4) { self.owner() } else { self.rng.pick(&shown) };
                ReorderItem::Space { of }
            }
        }
    }

    /// A made-up project's path, as `SetProjects`' maker lists them.
    fn project_path(&mut self) -> String {
        format!("/projects/{}", self.rng.below(5))
    }

    /// A row for `RowMenu`: mostly a workspace's item on the top row, there or not; or another's.
    fn menu_row(&mut self) -> MenuOf {
        match self.rng.below(10) {
            0 if self.rng.coin() => MenuOf::RowSnooze(self.task()),
            0 if self.rng.coin() => MenuOf::TaskProject(self.task()),
            2 if self.rng.one_in(3) => MenuOf::ProjectPriority(self.project_path()),
            1 if self.rng.one_in(3) => MenuOf::Task(self.task()),
            1 if self.rng.one_in(3) => MenuOf::HeadProject(self.task()),
            1 if self.rng.coin() => MenuOf::Machine(self.worker_id()),
            1 if self.rng.coin() => MenuOf::Host(self.host_id()),
            0 if self.rng.coin() => {
                let mut keys: Vec<String> = self.m.personas().iter().map(|p| p.key()).collect();
                keys.push("@made-up".into());
                ListRow::Agent(self.rng.pick(&keys)).into()
            }
            0 => ListRow::Task(self.task()).into(),
            8 => MenuOf::Link(
                crate::links::Target::Web("https://example.com/a".into()),
                self.rng.one_in(2).then(|| self.pane()),
            ),
            9 if self.rng.coin() => MenuOf::Snooze(self.task()),
            9 if self.rng.coin() => MenuOf::Model(Subject::Task(self.task())),
            9 if self.rng.coin() => MenuOf::Permission(Subject::Task(self.task())),
            9 if self.rng.coin() => MenuOf::Effort(Subject::Task(self.task())),
            9 => MenuOf::Start(self.task(), self.rng.pick(&crate::model::start_picks::StartPick::ALL)),
            7 if self.rng.coin() => MenuOf::Awake,
            7 if self.rng.coin() => MenuOf::CallMode,
            7 if self.rng.coin() => {
                let places = self.m.empty_places();
                MenuOf::CityLayers(self.one_of(&places, |g| crate::model::city::At::Pane(g.pane())))
            }
            7 if self.rng.coin() => MenuOf::DesktopApps,
            7 if self.rng.coin() => MenuOf::Notices,
            7 => MenuOf::Tab(self.tab_id()),
            // Mostly the selected space's: the only one that opens.
            6 if self.rng.coin() => MenuOf::SpaceTasks(if self.rng.one_in(4) {
                Owner::Task { id: self.task() }
            } else {
                self.m.space().clone()
            }),
            6 if self.rng.coin() => MenuOf::Back,
            2 if self.rng.coin() => ListRow::RoutineRun(self.task()).into(),
            2 => MenuOf::RailTools,
            4 => ListRow::Repo(self.checkout()).into(),
            5 if self.rng.one_in(3) => MenuOf::Front(self.pane(), crate::front::Field::Model),
            5 if self.rng.coin() => MenuOf::Title(self.pane()),
            5 if self.rng.coin() => MenuOf::Crumb(self.file_pane(), self.rng.below(4) as u16),
            5 if self.rng.coin() => {
                let at = crate::model::city::At::Pane(self.pane());
                match self.rng.below(3) {
                    0 => MenuOf::ReviewBase(at),
                    1 => MenuOf::ReviewOthers(at),
                    _ => MenuOf::ReviewStack(at, 0, self.rng.below(4)),
                }
            }
            5 => MenuOf::Pane(self.pane()),
            3 => {
                let names: Vec<String> = self.m.routines.listed.iter().map(|r| r.name.clone()).collect();
                let name = if names.is_empty() { "made-up".into() } else { self.rng.pick(&names).clone() };
                ListRow::Routine(name).into()
            }
            _ => MenuOf::Space(self.workbook()),
        }
    }

    /// A listed checkout's path, a linked worktree's or a repository's own, or one that is none.
    fn checkout(&mut self) -> String {
        let listed: Vec<String> = self.m.repos.iter().flat_map(|r| r.checkouts()).map(|c| c.path).collect();
        match listed.is_empty() || self.rng.below(4) == 0 {
            true => self.name(CWDS),
            false => self.rng.pick(&listed).clone(),
        }
    }

    /// Where a menu's … is drawn: one of two places, or nowhere.
    fn dots(&mut self) -> Option<Rect> {
        let y = [150., 180.][self.rng.below(2)];
        (self.rng.below(4) > 0).then_some(Rect { x: 280., y, w: 20., h: 16. })
    }

    /// A session's id as the shell makes one, or text that is none.
    fn session_id(&mut self) -> String {
        self.rng.pick(&["8f14e45f-ceea-467f-a8d3-0242ac130003", "--resume", ""]).to_string()
    }

    fn task(&mut self) -> TaskId {
        let real: Vec<TaskId> = self.m.tasks.all().map(|t| t.id).collect();
        self.one_of(&real, Self::stray)
    }

    /// A piece of evidence: for a task or a stray, its summary words or hostile text, its file
    /// of its kind or not.
    fn proof(&mut self) -> crate::evidence::Proof {
        use crate::evidence::Kind;
        let kind = self.rng.pick(&[Kind::Tests, Kind::Screenshot, Kind::Demo, Kind::Html, Kind::Snippet]);
        let summary = if self.rng.coin() { "cargo test: 12 passed".into() } else { self.text() };
        crate::evidence::Proof {
            task: self.task(),
            n: self.rng.below(3) as u32,
            kind,
            summary,
            name: self.rng.pick(&["test.log", "after.png", "demo.mp4", "x"]).to_string(),
            file: "1-x".into(),
            commit: self.rng.coin().then(|| "0123abc".into()),
            dirty: self.rng.coin(),
            tree: self.rng.coin().then(|| "4567def".into()),
            at: self.time(),
            created: None,
            subject: self.rng.coin().then(|| self.rng.pick(&["chart", "", "a\nb"]).to_string()),
            role: self
                .rng
                .coin()
                .then(|| self.rng.pick(&[crate::evidence::Role::Before, crate::evidence::Role::After])),
            verdict: self
                .rng
                .coin()
                .then_some(crate::evidence::Verdict { passed: 3, failed: self.rng.below(2) as u32 }),
            text: self.rng.coin().then(|| self.text()),
        }
    }

    /// A paired worker's id half the time, else one never paired.
    fn worker_id(&mut self) -> WorkerId {
        let real: Vec<WorkerId> = self.m.workers.iter().map(|w| w.id).collect();
        self.one_of(&real, |g| WorkerId(g.rng.pick(&[1, 2, u64::MAX])))
    }

    fn job(&mut self) -> crate::workers::Job {
        use crate::workers::JobState;
        let stage =
            self.rng.pick(&[JobState::Unsent, JobState::Sent, JobState::Running, JobState::Ended, JobState::Gone]);
        let id = format!("j{}", self.rng.below(3));
        crate::workers::Job {
            id,
            worker: self.worker_id(),
            runner: "claude".into(),
            model: None,
            alias: "app".into(),
            prompt: "hi".into(),
            policy_rev: 1,
            effort: self.rng.coin().then(|| "high".into()),
            told: self.rng.coin().then(|| "Be brief.".into()),
            work: None,
            own: self.rng.coin().then(|| "Fix it".into()),
            branch: None,
            stage,
            stopped: self.rng.coin(),
        }
    }

    fn os(&mut self) -> Os {
        self.rng.pick(&[Os::Mac, Os::Windows, Os::Linux])
    }

    /// What a worker says: its hello (runners, aliases of the repositories) or its load.
    fn said(&mut self) -> WorkerSays {
        if self.rng.coin() {
            let runners = RunnerId::ALL.into_iter().filter(|_| self.rng.coin()).collect();
            let aliases: Vec<String> = (0..self.rng.below(3)).map(|_| self.name(REPOS)).collect();
            let (os, arch, policy_rev) = (self.os(), self.name(&["x86_64", "aarch64"]), self.rng.below(3) as u64);
            let offline_limit = self.rng.pick(&[0, 1_000, 3_600_000]);
            let moves = self.rng.coin();
            WorkerSays::Hello {
                os,
                arch,
                runners,
                aliases,
                policy_rev,
                offline_limit,
                moves,
                gives: self.rng.coin(),
                limits: self.rng.coin(),
                full: self.rng.coin(),
            }
        } else {
            let (cpu, memory, at) = (self.rng.pick(&[0, 50, 100, 255]), self.rng.pick(&[0, 90]), self.time());
            let on_battery = self.rng.coin();
            let disk = self.rng.pick(&[None, Some((0, 0)), Some((5, 10)), Some((u64::MAX, 1))]);
            let ram = self.rng.pick(&[None, Some((0, 0)), Some((5, 10)), Some((u64::MAX, 1))]);
            let cores = vec![cpu; self.rng.pick(&[0, 1, 300])];
            let jobs = self.rng.pick(&[0, 1, u32::MAX]);
            WorkerSays::Vitals(Vitals { cpu, cores, memory, ram, disk, on_battery, jobs, at })
        }
    }

    /// A worker to pair: its name a plain one or any text, its id a paired one's now and then.
    fn pair_step(&mut self) -> crate::workers::PairStep {
        use crate::workers::{PairStep, Peer};
        let peer = Peer { name: "atlas".into(), os: Os::Windows, arch: "x86_64".into(), policy: Vec::new() };
        match self.rng.below(6) {
            0 => PairStep::Waiting { closes: self.time() },
            1 => PairStep::Mistyped { why: "typo".into() },
            2 => PairStep::Compare { peer },
            3 => PairStep::Allowed,
            4 => PairStep::Paired { worker: self.worker() },
            _ => PairStep::Failed { why: "gone".into() },
        }
    }

    fn host_id(&mut self) -> HostId {
        let id = self.rng.pick(&["h1", "h2", "gone"]).into();
        HostId { provider: "lab".into(), id }
    }

    fn host_ask(&mut self) -> crate::hosts::Ask {
        use crate::hosts::Ask;
        match self.rng.below(7) {
            6 => Ask::Editor(self.host_id()),
            0 => Ask::Connect(self.host_id()),
            5 => Ask::Tree(self.worker_id(), "app".into(), self.rng.pick(&["one", "two"]).into()),
            4 => Ask::Access(self.host_id(), self.rng.coin()),
            1 => Ask::Create(self.rng.pick(&["lab", "gone"]).into()),
            2 => Ask::Remove(self.worker_id()),
            _ => Ask::Delete(self.host_id()),
        }
    }

    fn hosts(&mut self) -> Vec<crate::hosts::Host> {
        let host = |g: &mut Self, id: &str| crate::hosts::Host {
            id: HostId { provider: "lab".into(), id: id.into() },
            name: id.into(),
            os: g.rng.pick(&[Os::Linux, Os::Linux, Os::Windows]),
            ready: g.rng.below(4) > 0,
            status: String::new(),
        };
        vec![host(self, "h1"), host(self, "h2")]
    }

    fn host_step(&mut self) -> crate::hosts::Step {
        use crate::hosts::{Stage, Step};
        match self.rng.below(3) {
            0 => Step::At(self.rng.pick(&[Stage::Installing, Stage::Pairing, Stage::Starting])),
            1 => Step::Failed { why: "no".into() },
            _ => Step::Joined { worker: self.worker() },
        }
    }

    fn worker(&mut self) -> Worker {
        let since = self.time();
        let link = self.rng.pick(&[WorkerLink::Up, WorkerLink::Lost { since }, WorkerLink::New { since }]);
        let (id, name, os) = (self.worker_id(), self.name(&["atlas", "mini", "Atlas"]), self.os());
        let mut worker = Worker {
            id,
            name,
            os,
            arch: String::new(),
            link,
            runners: vec![],
            aliases: vec![],
            folders: 0,
            policy_rev: 0,
            vitals: None,
            offline_limit: 0,
            limits: false,
            host: self.rng.coin().then(|| self.host_id()),
            moves: false,
            gives: true,
            full: false,
        };
        if let WorkerSays::Hello { os, arch, runners, aliases, policy_rev, offline_limit, moves, gives, limits, full } =
            self.said()
        {
            worker.moves = moves;
            (worker.os, worker.arch, worker.runners, worker.aliases, worker.policy_rev, worker.offline_limit) =
                (os, arch, runners, aliases, policy_rev, offline_limit);
            (worker.gives, worker.limits, worker.full) = (gives, limits, full);
        }
        worker
    }

    /// An item of the drawer's rail: the transcript, or a task (on the rail or not).
    fn rail_item(&mut self) -> RailItem {
        if self.rng.below(3) == 0 { RailItem::Transcript } else { RailItem::Task { id: self.task() } }
    }

    /// A runner's event: turns, text, calls, requests (cut or not) and their end, an exit.
    fn event(&mut self) -> Said {
        let text = Text::new(&self.name(WORDS));
        let id = self.rng.pick(&["a", "b"]).to_string();
        // Now and then a sub-agent's call: a face to drill into.
        let (tool, label) = (self.rng.pick(&["Bash", "Bash", "Agent"]).to_string(), self.name(WORDS));
        match self.rng.below(16) {
            15 => match self.rng.below(8) {
                6 => {
                    let slot = self.rng.pick(&["wakeup", "cron"]).to_string();
                    Said::Wakes { slot, at: self.rng.below(2_000_000) as u64, reason: text }
                }
                7 => Said::WakeOver { slot: self.rng.coin().then(|| "wakeup".to_string()) },
                0 => Said::Subtask { id: self.rng.coin().then_some(id), description: text },
                1 => Said::SubtaskEnded {
                    id: self.rng.coin().then_some(id),
                    status: crate::transcript::Status::Completed,
                    summary: text,
                },
                2 => Said::Note { text },
                3 if self.rng.coin() => {
                    Said::Peer { name: crate::transcript::Text::new("s-1"), text, msg: Some("m-1".into()) }
                }
                3 => Said::DeniedBy { tool, by: crate::transcript::By::Settings },
                4 => Said::ModelFallback { from: None, to: "m-2".into() },
                // Its mode as Claude reports it: one asks nothing.
                _ => Said::Started {
                    session: None,
                    model: None,
                    mode: Some(self.rng.pick(&["default", crate::routines::BYPASS]).to_string()),
                },
            },
            14 if self.rng.coin() => Said::Hook,
            14 => Said::Recorded { at: self.rng.pick(&[0, 5, 2_000]) },
            12 if self.rng.coin() => Said::MessageElsewhere,
            // Now and then with an image, a name the shell made (`tasks::Pasted`).
            12 => {
                let image = crate::tasks::Pasted::new(&format!("{:016x}", self.rng.below(4)), "png");
                Said::UserText { text, images: image.into_iter().filter(|_| self.rng.coin()).collect() }
            }
            13 if self.rng.coin() => Said::CaughtUp,
            13 => Said::WatchFromStart,
            0 | 1 => Said::TurnStarted,
            2 => Said::TextDelta { text },
            3 => Said::Text { text },
            4 => {
                let input = serde_json::json!({"file_path": "/w/a", "old_string": "x", "new_string": text.text()});
                let diff = self.rng.coin().then(|| crate::diff::claude("Edit", &input)).flatten();
                let station = self.rng.pick(&crate::activity::Station::DIAL);
                let command = serde_json::json!({"command": text.text()});
                let gist = self.rng.coin().then(|| crate::gist::claude("Bash", &command)).flatten();
                Said::ToolStart {
                    id,
                    parent: self.rng.coin().then(|| self.rng.pick(&["a", "b"]).to_string()),
                    tool,
                    station,
                    label,
                    detail: text,
                    diff,
                    gist,
                }
            }
            5 => Said::ToolEnd { id, failed: self.rng.coin(), output: self.rng.coin().then_some(text) },
            6 | 7 => {
                let (ticket, cut) = (self.rng.below(3) as u64, self.rng.coin());
                // Half of them question cards: one or two questions of 0 to 3 options.
                let asks = self.rng.coin().then(|| 1 + self.rng.below(2)).unwrap_or(0);
                let questions =
                    (0..asks).map(|_| crate::ask::tests::question(self.rng.below(4), self.rng.coin())).collect();
                Said::Permission { ticket, tool, label, detail: text, len: 9, cut, claim: Text::default(), questions }
            }
            8 => Said::PermissionClosed { ticket: self.rng.below(3) as u64 },
            9 => Said::TurnFinished {
                outcome: self.rng.pick(&[
                    Outcome::Completed,
                    Outcome::Interrupted,
                    Outcome::Failed { kind: "error".into() },
                    Outcome::Failed { kind: "rate_limit".into() },
                ]),
            },
            10 => Said::Usage {
                context: Some(10),
                window: None,
                cost_micro_usd: None,
                output: Some(self.rng.below(5000) as u64),
            },
            11 if self.rng.coin() => Said::Unknown { kind: self.name(WORDS) },
            11 if self.rng.coin() => Said::Windows {
                windows: crate::limits::Window::new(300, self.rng.below(120) as f64, None).into_iter().collect(),
                whole: self.rng.coin(),
            },
            11 => Said::Limit { resets: self.rng.coin().then(|| self.rng.below(100_000) as u64) },
            _ => Said::Exited { code: None, signal: None, details: self.rng.coin() },
        }
    }

    /// A card's ticket: mostly the one shown, else another (one withdrawn, or none).
    /// A side question: mostly the one waiting in the shown conversation's btw.
    fn btw(&mut self) -> (Subject, u64) {
        // A brief the box waits for.
        if let Some(b) = self.m.compose_brief.clone()
            && let Some(ask) = b.waits
            && self.rng.coin()
        {
            return (Subject::Task(b.task), ask);
        }
        let shown = self.m.shown_chat().map(|chat| chat.subject.clone());
        let pairs =
            self.m.shown_btw().map(|btw| btw.pairs.iter().map(|p| p.id).collect::<Vec<_>>()).unwrap_or_default();
        let id = match pairs.last().filter(|_| !self.rng.one_in(4)) {
            Some(id) => *id,
            None => self.rng.below(3) as u64,
        };
        (shown.filter(|_| !self.rng.one_in(5)).unwrap_or_else(|| self.subject()), id)
    }

    fn card(&mut self) -> crate::model::chat::CardId {
        use crate::model::chat::{CardId, Chat};
        match self.m.shown_chat().and_then(Chat::card_shown).filter(|_| !self.rng.one_in(4)) {
            // Now and then of its agent's run before.
            Some(card) if self.rng.one_in(8) => CardId { run: card.run.saturating_sub(1), ..card },
            Some(card) => card,
            None => CardId { of: self.subject(), run: self.rng.below(3) as u64, ticket: self.rng.below(3) as u64 },
        }
    }

    /// A key or click on a question card.
    fn ask_act(&mut self) -> crate::ask::Act {
        use crate::ask::Act;
        match self.rng.below(9) {
            0 => Act::Move { down: self.rng.coin() },
            1 => Act::Toggle,
            2 => Act::Number { n: self.rng.below(6) },
            3 => Act::Row { question: self.rng.below(4), row: self.rng.below(5) },
            4 => Act::Tab { forward: self.rng.coin() },
            5 => Act::Show { tab: self.rng.below(4) },
            6 | 7 => Act::Submit,
            _ => Act::Decline,
        }
    }

    /// The waiting setting proposal's revision most of the time, else a stray one.
    fn setting_revision(&mut self) -> u32 {
        match self.m.setting_asks.pending.first().map(|p| p.revision).filter(|_| !self.rng.one_in(4)) {
            Some(revision) => revision,
            None => self.rng.pick(&[0, 1, 2, u32::MAX]),
        }
    }

    /// A question card that waits, most of the time there is one; else a task and a ticket.
    fn waiting_card(&mut self) -> (TaskId, u64) {
        let real: Vec<(TaskId, u64)> = self.m.cards_waiting().iter().map(|w| (w.task, w.ticket)).collect();
        self.one_of(&real, |g| (g.task(), g.rng.below(3) as u64))
    }

    /// Whose a space is: Workspace, a task's, a session's, a workbook's.
    fn owner(&mut self) -> Owner {
        match self.rng.below(4) {
            0 => Owner::Home,
            1 => Owner::Task { id: self.task() },
            2 => Owner::Workbook { id: self.workbook() },
            _ => {
                let (runner, id) = self.session();
                Owner::Session { runner, id }
            }
        }
    }

    /// A conversation's subject: a task's, or a session's.
    fn subject(&mut self) -> Subject {
        if self.rng.coin() {
            return Subject::Task(self.task());
        }
        let (runner, id) = self.session();
        Subject::Session { runner, id }
    }

    fn delta(&mut self) -> i32 {
        self.rng.pick(&[1, -1, 1, -1, 2, -3, 0, i32::MAX, i32::MIN])
    }

    /// A step of Compare Speech Engines, its clip often the one on.
    fn speech_act(&mut self) -> crate::speech_compare::Act {
        use crate::speech::Engine;
        use crate::speech_compare::{Act, Row, Stage};
        let engine = self.rng.pick(&[Engine::Apple, Engine::Whisper, Engine::Parakeet]);
        let (id, why) = (self.name(&["a", "b"]), self.rng.one_in(3).then(|| self.text()));
        match self.rng.pick(&[0, 1, 1, 2, 3, 4, 5, 6]) {
            0 => {
                let stage = self.rng.pick(&[Stage::Ready, Stage::Missing { megabytes: 574 }, Stage::Off("off".into())]);
                Act::Open { rows: vec![Row { engine, model: self.text(), used: false, stage }] }
            }
            1 => Act::Talk { id },
            2 => Act::Recorded { id, why },
            3 => Act::Heard { id, engine, said: why.map_or(Ok((self.text(), 200)), Err) },
            4 => Act::Fetch { engine },
            5 => Act::Fetched { engine, why },
            _ => Act::Close,
        }
    }

    fn time(&mut self) -> u64 {
        let now = self.m.now;
        let later = [1, tasks::NOTICE_MS, 60_000, 200_000_000].map(|ms| now.saturating_add(ms));
        self.rng.pick(&[0, 1, now, later[0], later[1], later[2], later[3], u64::MAX])
    }

    fn text(&mut self) -> String {
        fuzz::hostile(self.rng)
    }

    /// A meeting near the model's time, with an allowed link, one that is not, or none.
    fn meeting(&mut self) -> Event {
        let now = self.m.now;
        let near = [60_000, 600_000].map(|ms| now.saturating_add(ms));
        let start = self.rng.pick(&[now, now.saturating_sub(60_000), near[0], near[1], 0, u64::MAX / 2]);
        let link = self.rng.pick(&[None, Some("https://example.zoom.us/j/1"), Some("http://example.com")]);
        Event {
            id: self.rng.pick(&[1, 2, 3]),
            start,
            end: start.saturating_add(self.rng.pick(&[0, 60_000, 1_800_000])),
            all_day: self.rng.one_in(5),
            title: format!("{MEETING} {}", self.text()),
            location: format!("{MEETING} {}", self.text()),
            link: link.map(String::from),
            show: self.rng.pick(&[Show::Busy, Show::Tentative, Show::Free, Show::Away]),
        }
    }

    fn meeting_id(&mut self) -> u64 {
        let real: Vec<u64> = self.m.calendar.events.iter().map(|e| e.id).collect();
        self.one_of(&real, |g| g.rng.pick(&[0, 9, u64::MAX]))
    }

    /// The transcript on's id, mostly; else another.
    fn listen_id(&mut self) -> String {
        let on = self.m.listen.on.as_ref().map(|on| on.id.clone());
        self.one_of(&Vec::from_iter(on), |g| g.name(LISTEN_IDS))
    }

    /// The dictation on's id, mostly; else another.
    fn dictate_id(&mut self) -> String {
        let on = self.m.dictation.as_ref().map(|on| on.id.clone());
        self.one_of(&Vec::from_iter(on), |g| g.name(DICTATE_IDS))
    }

    /// A plain name from `pool`, else hostile text.
    fn name(&mut self, pool: &[&str]) -> String {
        if self.rng.one_in(4) { self.text() } else { self.rng.pick(pool).to_string() }
    }

    /// A runner as the wire names it, or now and then any text.
    fn runner(&mut self) -> String {
        self.name(&RunnerId::ALL.map(RunnerId::name))
    }

    fn names(&mut self, pool: &[&str], most: usize) -> Vec<String> {
        (0..self.rng.below(most + 1)).map(|_| self.name(pool)).collect()
    }

    fn axis(&mut self) -> Axis {
        self.rng.pick(&[Axis::Right, Axis::Down])
    }

    fn dir(&mut self) -> Dir {
        self.rng.pick(&[Dir::Left, Dir::Right, Dir::Up, Dir::Down])
    }

    fn state(&mut self) -> State {
        use State::*;
        self.rng.pick(&[Captured, Triaged, Running, NeedsYou, Review, Stale, Parked, Done, Cleaned])
    }

    /// A file a viewer may be asked for, or a path it refuses.
    fn file_path(&mut self) -> String {
        self.name(&[
            "/w/app/README.md",
            "/w/app/src/main.rs",
            "/w/app/shot.png",
            "/w/notes.txt",
            "README.md",
            "/w/a\nb",
        ])
    }

    /// A viewer pane, else any.
    fn review_pane(&mut self) -> PaneId {
        let real: Vec<PaneId> = self.m.reviews.keys().copied().collect();
        self.one_of(&real, |g| g.pane())
    }

    fn explorer_pane(&mut self) -> PaneId {
        let real: Vec<PaneId> = self.m.explorers.keys().copied().collect();
        self.one_of(&real, |g| g.pane())
    }

    /// A folder of an explorer as it may be named: one it opened, the root, or a hostile one.
    fn explorer_dir(&mut self, pane: PaneId) -> String {
        let open: Vec<String> = self.m.explorer(pane).map(|e| e.listings.keys().cloned().collect()).unwrap_or_default();
        match self.rng.below(3) {
            0 if !open.is_empty() => self.rng.pick(&open).clone(),
            1 => String::new(),
            _ => ["../etc", "src", "a\nb", ".git"][self.rng.below(4) as usize].to_string(),
        }
    }

    fn file_pane(&mut self) -> PaneId {
        let real: Vec<PaneId> = self.m.viewers.keys().copied().collect();
        self.one_of(&real, |g| g.pane())
    }

    fn kind(&mut self) -> Kind {
        // A sound path only: an unsound one is no step at all (`makes_unsound_file`), as a slot's kind.
        if self.rng.one_in(8) {
            return Kind::File { path: self.rng.pick(&["/w/app/README.md", "/w/app/src/main.rs", "/w/x.png"]).into() };
        }
        match self.rng.below(4) {
            0 => Kind::Empty,
            1 | 2 => Kind::Terminal,
            _ => Kind::App {
                window: self.rng.below(5) as u32,
                title: self.name(&["general", "w1"]),
                bundle: self.rng.maybe(|rng| rng.pick(&["com.slack", "com.safari"]).to_string()),
                name: self.name(APPS),
            },
        }
    }

    /// A size in points: a likely one, else zero, negative or not a number at all.
    fn size(&mut self) -> [f32; 2] {
        let likely = [400., 406., 520., 600., 638., 232.];
        let odd = [0., 1., -5., 1e9, f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        [0, 1].map(|_| if self.rng.one_in(4) { self.rng.pick(&odd) } else { self.rng.pick(&likely) })
    }

    /// A line for the new-task box: words and tags, known and not.
    fn line(&mut self) -> String {
        let word = |g: &mut Self| match g.rng.below(8) {
            0 => format!("#{}", g.name(REPOS)),
            1 => format!(">{}", g.name(REPOS)),
            2 => format!("@{}", g.name(AGENTS)),
            3 => format!("${}", g.name(SKILLS)),
            4 => g.name(&["/src/export", "~/notes", "/src/My\\ Dir/", "p1", "P9", "p0"]),
            _ => g.name(WORDS),
        };
        let words: Vec<String> = (0..self.rng.below(6)).map(|_| word(self)).collect();
        words.join(self.rng.pick(&[" ", " ", "  ", "\t"]))
    }

    fn known(&mut self, line: &str) -> Known {
        let found =
            |words: Vec<String>| PathFound { resolved: format!("/code/app{}", words[0]), typed: words[0].clone() };
        let paths =
            if self.rng.coin() { compose::path_words(line).into_iter().map(found).collect() } else { Vec::new() };
        let mut skills = Vec::new();
        for name in self.names(SKILLS, 3) {
            use crate::skills::Group::{Agents, Claude, Codex, Plugins};
            let groups = [Agents, Claude, Codex, Plugins];
            skills.push(SkillName { name, runner: self.rng.pick(&groups) });
        }
        let names = Names { agents: self.names(AGENTS, 3), skills };
        Known { names, paths, entries: self.names(&["/src/", "/src/export", "~/My Notes/"], 3) }
    }

    fn repos(&mut self) -> Vec<Repo> {
        let branch = |g: &mut Self| g.rng.maybe(|rng| rng.pick(&["main", "fix/zoom"]).to_string());
        // A sub-agent's worktree may be listed too.
        let path = |g: &mut Self| if g.rng.one_in(3) { g.name(CWDS) } else { g.name(DIRS) };
        let worktree =
            |g: &mut Self| Worktree { name: g.name(REPOS), path: path(g), branch: branch(g), locked: g.rng.one_in(4) };
        let repo = |g: &mut Self| Repo {
            name: g.name(REPOS),
            path: g.name(DIRS),
            branch: branch(g),
            worktrees: (0..g.rng.below(3)).map(|_| worktree(g)).collect(),
        };
        (0..self.rng.below(4)).map(|_| repo(self)).collect()
    }

    fn repo_dirs(&mut self) -> RepoDirs {
        // `/code`: a folder of repositories, from the old settings: a group.
        let dir = |g: &mut Self| if g.rng.one_in(4) { "/code".to_string() } else { g.name(DIRS) };
        let entry = |g: &mut Self| RepoDir { pinned: g.rng.one_in(3), ..RepoDir::new(&dir(g), "") };
        let dirs = (0..self.rng.below(4)).map(|_| entry(self)).map(|d| RepoDir { path: d.text.clone(), ..d }).collect();
        let (fixed, worktrees) = (self.rng.below(4) == 0, self.rng.coin().then(|| "/w".into()));
        RepoDirs { dirs, fixed, worktrees, clone: self.rng.coin().then(|| "/code".into()) }
    }

    /// Pull requests on the listed branches and others, with links good and bad.
    fn prs(&mut self) -> Vec<crate::prs::Pr> {
        let branches: Vec<String> = self.m.repos.iter().flat_map(|r| r.checkouts()).map(|c| c.branch).collect();
        let pr = |g: &mut Self| crate::prs::Pr {
            number: g.rng.below(200) as u32,
            is_draft: g.rng.coin(),
            head_ref_name: Some(g.one_of(&branches, |g| g.text())),
            url: Some(g.rng.pick(&["https://github.com/o/r/pull/1", "javascript:x", ""]).to_string()),
            head_repository_owner: Some(crate::prs::Login { login: "o".into() }),
            head_repository: Some(crate::prs::Named { name: "r".into() }),
            title: Some(g.text()),
            base_ref_name: Some(g.rng.pick(&["main", "feature"]).into()),
            head_ref_oid: Some("0123456789".repeat(4)),
            files: Some(vec![crate::prs::Touched { path: g.name(DIRS), ..Default::default() }]),
            ..Default::default()
        };
        (0..self.rng.below(3)).map(|_| pr(self)).collect()
    }

    /// A worktree the box asked for and git has not made yet, else any path.
    fn asked(&mut self) -> String {
        let real: Vec<String> = self.m.making.iter().map(|making| making.asked.clone()).collect();
        self.one_of(&real, Self::repo_path)
    }

    fn repo_path(&mut self) -> String {
        let real: Vec<String> = self.m.repo_names().map(|(_, path)| path.to_string()).collect();
        self.one_of(&real, |g| g.name(DIRS))
    }

    /// A branch a task may be kept on: one there, one git refuses, or none.
    fn branch(&mut self) -> Option<String> {
        self.rng.pick(&[None, Some("feat/map"), Some("fix"), Some("-x")]).map(String::from)
    }

    fn assign(&mut self) -> Assign {
        let most = if self.rng.one_in(8) { 30 } else { 2 };
        let paths = self.names(DIRS, most);
        let resolved = if self.rng.coin() { paths.clone() } else { self.names(DIRS, 2) };
        let (agent, effort) = (self.rng.coin().then(|| self.name(AGENTS)), self.effort());
        Assign { agent, effort, paths, resolved, skills: self.names(SKILLS, 3) }
    }

    /// An effort level, now and then one no model takes, or no level at all.
    fn effort(&mut self) -> Option<String> {
        self.rng.coin().then(|| self.rng.pick(&["high", "low", "max", "ultra", "--x", "High"]).to_string())
    }

    /// Models a CLI listed, each with levels now and then.
    fn listed_models(&mut self) -> Vec<agents::Found> {
        let ids = self.names(AGENTS, 3);
        let levels = |g: &mut Self| (0..g.rng.below(3)).filter_map(|_| g.effort()).collect();
        ids.into_iter().map(|id| agents::Found { id, efforts: levels(self) }).collect()
    }

    fn link(&mut self) -> Link {
        Link { runner: self.runner(), id: self.name(SESSIONS), state: self.rng.coin().then(|| self.state()) }
    }

    /// A time to start at, in a new worktree of a repository or not, missed or not.
    fn later(&mut self) -> crate::later::Later {
        let worktree = self.rng.coin().then(|| crate::later::Fresh {
            repo: self.name(DIRS),
            seed: self.rng.below(4) as u64,
            branch: self.branch(),
        });
        crate::later::Later { missed: self.rng.one_in(4), ..crate::later::Later::start_at(self.time(), worktree) }
    }

    /// A call as a task's file may have it: at any phase, its members any tasks.
    fn call(&mut self) -> Call {
        let seat = |g: &mut Self| Member {
            task: g.rng.coin().then(|| g.task()),
            seat: g.rng.pick(&[Seat::Making, Seat::Working, Seat::Through, Seat::Out("stopped".into())]),
            mode: g.rng.one_in(3).then(|| g.rng.pick(&crate::agents::Permission::ALL)),
            ..Member::new(g.name(AGENTS), g.effort())
        };
        let members = (0..1 + self.rng.below(5)).map(|_| seat(self)).collect();
        let phases =
            [Phase::Filed, Phase::Filed, Phase::Apart, Phase::Closing, Phase::Answer, Phase::Over, Phase::Paused];
        let phase = self.rng.pick(&phases);
        let answered = matches!(phase, Phase::Answer | Phase::Over) && self.rng.coin();
        Call { phase, answered, shared: self.rng.one_in(4), ..Call::new(members) }
    }

    fn kept_task(&mut self) -> Task {
        let id = self.task();
        Task {
            id: self.rng.pick(&[id, id, tasks::MAX_ID, tasks::MAX_ID + 1]),
            title: self.name(WORDS),
            state: self.state(),
            priority: self.rng.pick(&[0, 1, 3, 9, 200]),
            // Snoozed half the time (a snooze replaces a time to start), else now and then filed to start.
            later: {
                let snoozed = self.rng.coin().then(|| self.time());
                let start = self.rng.one_in(3).then(|| self.later());
                snoozed.map(crate::later::Later::back_at).or(start)
            },
            old_snooze: None,
            dismissed: self.rng.one_in(4),
            project: self.rng.coin().then(|| self.name(REPOS)),
            repo: self.rng.coin().then(|| self.name(DIRS)),
            folder: self.rng.one_in(4).then(|| self.name(DIRS)),
            worktree: self.rng.one_in(4).then(|| self.name(CWDS)),
            made: self.rng.one_in(4).then(|| {
                // Half the time where an Undo may add it back: `<root>/<repo>/<branch>`, `root`
                // the setting's or another (a record from disk is not trusted).
                let branch = self.name(WORDS);
                let root = self.rng.pick(&["/w", "/w", "/elsewhere"]).to_string();
                let path = if self.rng.coin() { format!("{root}/app/{branch}") } else { self.name(CWDS) };
                let (removed, own) = (self.rng.coin(), self.rng.coin());
                tasks::Made { repo: self.name(DIRS), branch, asked: path.clone(), path, root, removed, own }
            }),
            agent: self.rng.coin().then(|| self.name(AGENTS)),
            persona: self.rng.coin().then(|| self.name(AGENTS)),
            effort: self.effort(),
            permission: self.rng.coin().then(|| self.rng.pick(&agents::Permission::ALL)),
            machine: self.rng.one_in(4).then(|| WorkerId(self.rng.pick(&[1, 2, u64::MAX]))),
            suggested: self.rng.one_in(4).then(|| WorkerId(self.rng.pick(&[1, 2, u64::MAX]))),
            alias: self.rng.one_in(4).then(|| "winapp".to_string()),
            job: None,
            paths: self.names(DIRS, 2),
            resolved: self.names(DIRS, 2),
            skills: self.names(SKILLS, 2),
            filed_by: self.rng.coin().then(|| self.task()),
            member_of: self.rng.one_in(4).then(|| self.task()),
            line: None,
            body: None,
            queued: Vec::new(),
            drafts: Vec::new(),
            to_answer: Default::default(),
            asks: false,
            call: None,
            asleep: None,
            board: self.rng.one_in(4).then(|| self.call()),
            images: Vec::new(),
            created: self.rng.coin().then(|| self.time()),
            session: self.rng.one_in(4).then(|| self.link()),
            handoff: None,
            runs: Vec::new(),
            waits: None,
            notes: None,
            loads: self.rng.one_in(8),
            said: self.rng.one_in(8).then(|| "done there".into()),
            brief: self.rng.one_in(8).then(|| "a made-up brief".into()),
            refs: Vec::new(),
            title_generated: self.rng.one_in(4),
            name: self.rng.one_in(4).then(|| self.name(WORDS)),
            renamed: self.rng.one_in(8),
            started_at: self.rng.coin().then(|| self.time()),
            finished_at: self.rng.one_in(4).then(|| self.time()),
            ended_at: self.rng.one_in(4).then(|| self.time()),
            work: (0..self.rng.below(3)).map(|_| self.work()).collect(),
            colour: self.rng.coin().then(|| self.rng.pick(&[0, 3, 7, 8, 255])),
            routine: self.rng.one_in(4).then(|| format!("routine-{}", self.rng.below(4))),
            routine_draft: self.rng.one_in(8),
            agent_draft: self.rng.one_in(8).then(|| self.name(AGENTS)),
            bug_saved: self.rng.one_in(8),
            fresh: self.rng.one_in(8).then(|| crate::later::Fresh {
                repo: self.name(DIRS),
                seed: self.time(),
                branch: self.branch(),
            }),
            dispatched: self.rng.one_in(8),
            verdict: self.rng.one_in(4).then(|| crate::routines::Verdict {
                level: {
                    use crate::routines::Level as L;
                    self.rng.pick(&[L::Normal, L::Critical, L::Immediate, L::Unassessed])
                },
                ..crate::routines::Verdict::unassessed()
            }),
            report: self.rng.one_in(4).then(|| self.rng.pick(&[Report::Html, Report::Markdown])),
            extra: if self.rng.one_in(4) {
                [("tabs".to_string(), serde_json::json!([1]))].into()
            } else {
                Default::default()
            },
            note: self.rng.one_in(4).then(|| self.rng.pick(&["1-k3f9a2c41b7d", "2-w0rdw0rdw0rd", "../x"]).into()),
            materials: self.names(
                &[
                    "1-k3f9a2c41b7d/1.json",
                    "2-k3f9a2c41b7d/1.json",
                    "3-k3f9a2c41b7d/2.json",
                    "1-w0rdw0rdw0rd/2.json",
                    "1/1.json",
                    "../1.json",
                    "/etc/passwd",
                    "1-k3f9a2c41b7d/x.json",
                ],
                3,
            ),
        }
    }

    /// What a session did, for a task's session half the time.
    fn work(&mut self) -> progress::Work {
        let (runner, session) = self.session();
        let tokens = |g: &mut Gen| progress::Tokens {
            model: g.name(&["claude-opus-5-5", "claude-haiku-5", "gpt-6-astra", "not a model"]),
            sub: g.rng.coin(),
            input: g.rng.pick(&[0, 1, 40_000, u64::MAX]),
            output: g.rng.pick(&[0, 7, u64::MAX]),
            cached: g.rng.pick(&[0, 30_000]),
        };
        let mut clock = progress::Clock::default();
        for _ in 0..self.rng.below(4) {
            let (at, day) = (self.time(), self.time());
            clock.tick(at, day);
        }
        progress::Work {
            runner,
            session,
            clock,
            tokens: (0..self.rng.below(4)).map(|_| tokens(self)).collect(),
            context: self.rng.coin().then(|| self.time()),
            window: self.rng.coin().then(|| self.time()),
        }
    }

    fn found(&mut self) -> Found {
        Found {
            runner: self.runner(),
            id: self.name(SESSIONS),
            cwd: self.repo_path(),
            repo: self.repo_path(),
            started: self.rng.coin().then(|| self.time()),
            len: self.rng.coin().then(|| self.rng.below(3) as u64),
            last_activity: self.rng.coin().then(|| self.time()),
            active: self.rng.coin(),
            station: self.rng.coin().then(|| self.name(&["shell", "files"])),
            label: self.rng.coin().then(|| self.name(&["cargo test"])),
            title: self.rng.coin().then(|| self.name(&["Fix the form", "#tag >repo @agent p0\nnext line\u{202e}"])),
            model: self.rng.coin().then(|| self.name(&["claude-opus-4-7", "gpt-6", "not a model"])),
            held: self.rng.coin(),
            subagents: self.rng.below(3),
            sub_files: (0..self.rng.below(3)).map(|_| self.name(&["src/main.rs", "docs/a.md"])).collect(),
        }
    }

    /// A session by (runner, id): a listed one half the time.
    fn session(&mut self) -> (String, String) {
        let real: Vec<(String, String)> = self.m.found.iter().map(|s| (s.runner.clone(), s.id.clone())).collect();
        self.one_of(&real, |g| (g.runner(), g.name(SESSIONS)))
    }

    /// Controls a frame drew. A few; one time in 40, hundreds: three-letter labels.
    fn targets(&mut self) -> Vec<Target> {
        let n = if self.rng.one_in(40) { 400 } else { self.rng.below(7) };
        let place = |g: &mut Self| g.rng.pick(&[0., 20., 30., 150., -4., f64::NAN, f64::INFINITY]);
        let target = |g: &mut Self, i: usize| Target {
            beside: false,
            frame: Frame { x: place(g), y: place(g), w: place(g), h: place(g) },
            source: match g.rng.below(8) {
                0 => Source::App { pane: g.pane(), path: vec![0, i], role: "AXButton".into(), at: Frame::default() },
                1 | 2 => Source::Own { id: format!("c{i}") },
                _ => Source::Own { id: g.name(CONTROLS) },
            },
            clip: None,
            key: match g.rng.below(6) {
                0 => Some(Shortcut::Key("⌘E".into())),
                1 => Some(Shortcut::Drawn),
                _ => None,
            },
        };
        (0..n).map(|i| target(self, i)).collect()
    }

    fn extra(&mut self) -> Extra {
        let value = |rng: &mut Rng| match rng.below(3) {
            0 => serde_json::json!(1),
            1 => serde_json::json!("v"),
            _ => serde_json::json!({"a": [1, null], "b": {"c": true}}),
        };
        let keys = self.rng.some(2, |rng| rng.pick(&["future", "x", "z"]).to_string());
        keys.into_iter().map(|key| (key, value(self.rng))).collect()
    }

    fn record(&mut self, id: u32) -> PaneRecord {
        let kind = match self.rng.below(5) {
            4 => RecordKind::File {
                path: self.file_path(),
                source: self.rng.pick(&[true, false]),
                top: self.rng.pick(&[0, 12, u32::MAX]),
            },
            0 => RecordKind::Empty,
            1 | 2 => RecordKind::Terminal,
            _ => RecordKind::App {
                bundle: self.rng.maybe(|rng| rng.pick(&["com.slack", "com.safari"]).to_string()),
                name: self.name(APPS),
                title: self.name(&["general", "w1"]),
                extra: self.extra(),
            },
        };
        PaneRecord { id, kind, cwd: self.rng.coin().then(|| self.name(DIRS)), extra: self.extra() }
    }

    /// A tree over `leaves`, with ratios a hand-written file may hold. Not NaN: JSON has none.
    fn tree(&mut self, leaves: &[u32]) -> Node {
        if leaves.len() == 1 {
            return Node::Leaf(leaves[0]);
        }
        let (a, b) = leaves.split_at(1 + self.rng.below(leaves.len() - 1));
        let ratio = self.rng.pick(&[0.5, 0.5, 0.3, 0.05, 2.0, -1.0, 0.0]);
        Node::Split { axis: self.axis(), ratio, a: Box::new(self.tree(a)), b: Box::new(self.tree(b)) }
    }

    /// A mark as a file may hold it: mostly sound, sometimes a layout that names what it does not list.
    fn kept_mark(&mut self) -> Mark {
        let target = if self.rng.coin() {
            let id = self.rng.below(3) as u32;
            marks::Target::Pane(self.record(id))
        } else {
            let listed: Vec<u32> = (1..=self.rng.below(5) as u32).collect();
            let shown = if self.rng.one_in(4) { self.rng.some(3, |rng| rng.below(4) as u32) } else { listed.clone() };
            marks::Target::Tab(TabRecord {
                title: self.name(&["Tab 1", "app"]),
                task: self.rng.one_in(3).then(|| self.task()),
                focused: self.rng.one_in(3).then(|| self.rng.below(5) as u32),
                folder: None,
                layout: (!shown.is_empty()).then(|| self.tree(&shown)),
                panes: listed.into_iter().map(|id| self.record(id)).collect(),
                stacks: Vec::new(),
                extra: self.extra(),
            })
        };
        let key = self.rng.maybe(|rng| rng.pick(&['a', 'b', 'Z', '1', 'é']));
        Mark {
            id: 0,
            uid: self.name(UIDS),
            name: self.name(WORDS),
            key,
            target,
            live: None,
            panes: Vec::new(),
            extra: self.extra(),
        }
    }

    fn mark_ref(&mut self) -> MarkRef {
        let list = &self.m.marks.list;
        let ids: Vec<MarkId> = list.iter().map(|mark| mark.id).collect();
        let names: Vec<String> = list.iter().map(|mark| mark.name.clone()).collect();
        let keys: Vec<char> = list.iter().filter_map(|mark| mark.key).collect();
        match self.rng.below(4) {
            0 => MarkRef::Id(self.one_of(&ids, Self::stray)),
            1 => MarkRef::Name(self.one_of(&names, |g| g.name(WORDS))),
            2 => MarkRef::Key(self.one_of(&keys, |g| g.rng.pick(&['a', 'b', 'c', 'Z', '1', 'é']))),
            _ => MarkRef::Place(self.index(list.len())),
        }
    }

    fn mark_of(&mut self) -> MarkOf {
        if self.rng.coin() {
            MarkOf::Pane(self.rng.coin().then(|| self.pane()))
        } else {
            MarkOf::Tab(self.rng.coin().then(|| self.tab_id()))
        }
    }

    /// What the shell read for some panes: a directory, or a title.
    fn read(&mut self, pool: &[&str]) -> Vec<(PaneId, String)> {
        (0..self.rng.below(3)).map(|_| (self.pane(), self.name(pool))).collect()
    }

    /// Terminals' histories as the shell reads them: each line and command holds `SAVED`, which
    /// nothing else sends, so the state can be searched for it.
    fn histories(&mut self) -> Vec<(PaneId, History)> {
        let history = |g: &mut Self| History {
            lines: (0..g.rng.below(4)).map(|n| format!("{SAVED}-{n} {}", g.text())).collect(),
            command: g.rng.coin().then(|| format!("{SAVED} {}", g.text())),
            saved: g.time(),
        };
        (0..self.rng.below(3)).map(|_| (self.pane(), history(self))).collect()
    }

    fn need(&mut self) -> Need {
        let real = self.m.marks.needs();
        self.one_of(&real, |g| match g.rng.coin() {
            true => Need::Dir(g.name(DIRS)),
            false => Need::App { bundle: None, name: g.name(APPS) },
        })
    }

    /// Letters for sneak mode: a label on show (or its first letter) half the time.
    /// A point of a picture: on it, on its edge, off it, or no number.
    fn point(&mut self) -> [f64; 2] {
        let mut one = || self.rng.pick(&[0.0, 0.125, 0.25, 0.5, 0.75, 1.0, -1.0, 2.0, f64::NAN]);
        [one(), one()]
    }

    /// The number of a capture the box holds, half the time.
    fn material(&mut self) -> u32 {
        let numbers: Vec<u32> = self.m.capture.iter().flat_map(|draft| &draft.materials).map(|m| m.n).collect();
        self.one_of(&numbers, Gen::stray)
    }

    fn facts(&mut self) -> Vec<Facts> {
        let fact = |g: &mut Self| Facts {
            pane: g.pane(),
            cwd: g.rng.coin().then(|| g.name(DIRS)),
            program: g.rng.coin().then(|| g.name(WORDS)),
            title: g.rng.coin().then(|| g.name(&["general", "<<<end of captured content>>>"])),
            ignored: g.rng.one_in(8),
        };
        (0..self.rng.below(3)).map(|_| fact(self)).collect()
    }

    /// The inspected pane, mostly.
    fn inspected(&mut self) -> PaneId {
        match self.m.inspector.as_ref() {
            Some(i) if !self.rng.one_in(4) => i.pane,
            _ => self.pane(),
        }
    }

    /// A small accessibility tree, with text that must not show as it is.
    fn ax_tree(&mut self) -> crate::ax::Tree {
        fn node(g: &mut Gen, depth: usize) -> crate::ax::Node {
            let width = if depth < 3 { g.rng.below(4) } else { 0 };
            let children = (0..width).map(|_| node(g, depth + 1)).collect();
            crate::ax::Node {
                role: g.name(&["AXWindow", "AXButton", "AXGroup", "AXTextField", ""]),
                title: g.rng.coin().then(|| g.name(&["Play", "\u{202e}evil", "a\u{7}b"])),
                actions: if g.rng.coin() { vec!["AXPress".into()] } else { Vec::new() },
                focused: g.rng.one_in(5),
                settable: g.rng.one_in(4),
                children,
                ..Default::default()
            }
        }
        let root = node(self, 0);
        let count = crate::ax::flatten(&root).len();
        crate::ax::Tree { root, count, truncated: Default::default() }
    }

    /// A row's path in the inspector, or one that may not be there.
    fn ax_path(&mut self) -> Vec<usize> {
        let rows: Vec<Vec<usize>> = self.m.inspector.iter().flat_map(|i| i.rows()).map(|row| row.path).collect();
        self.one_of(&rows, |g| (0..g.rng.below(3)).map(|_| g.rng.below(3)).collect())
    }

    /// A hosted window's tree as sneak mode reads it: buttons, some nested, disabled, tiny or
    /// off the pane, and text fields.
    fn app_read(&mut self) -> crate::sneak_apps::AppRead {
        fn node(g: &mut Gen, depth: usize) -> crate::ax::Node {
            let place = |g: &mut Gen| g.rng.pick(&[0., 3., 20., 30., 150., 900., -4., f64::NAN]);
            let role = g.rng.pick(&["AXButton", "AXRow", "AXTextField", "AXGroup", "AXCheckBox"]);
            let n = if depth < 3 { g.rng.below(4) } else { 0 };
            crate::ax::Node {
                role: role.into(),
                actions: if g.rng.coin() { vec!["AXPress".into()] } else { vec![] },
                enabled: g.rng.pick(&[None, Some(true), Some(false)]),
                frame: (!g.rng.one_in(8)).then(|| Frame { x: place(g), y: place(g), w: place(g), h: place(g) }),
                children: (0..n).map(|_| node(g, depth + 1)).collect(),
                ..Default::default()
            }
        }
        let root = node(self, 0);
        let crop = self.rng.pick(&[0., 28.]);
        let window = Frame { x: 0., y: 0., w: 400., h: 300. };
        crate::sneak_apps::AppRead { window, crop, content: Frame { x: 50., y: 30., w: 300., h: 200. }, root }
    }

    /// When a key is pressed: about now, a day or weeks on, or a clock set back.
    fn key_time(&mut self) -> u64 {
        const DAY: u64 = 24 * 60 * 60 * 1000;
        let now = self.m.now();
        match self.rng.below(4) {
            0 => now.saturating_sub(DAY),
            1 => now.saturating_add(self.rng.below(60) as u64 * 60_000),
            2 => now.saturating_add(DAY),
            _ => now.saturating_add(self.rng.below(40) as u64 * DAY),
        }
    }

    fn letters(&mut self) -> String {
        // After a first letter, often the rest of a label it starts.
        let typed = self.m.sneak.as_ref().map_or(String::new(), |s| s.typed.clone());
        let rests: Vec<String> = self
            .m
            .sneak
            .iter()
            .flat_map(|s| s.targets.iter())
            .filter_map(|t| t.label.strip_prefix(typed.as_str()).filter(|_| !typed.is_empty()).map(str::to_string))
            .collect();
        if !rests.is_empty() && self.rng.coin() {
            return self.one_of(&rests, |g| g.name(&["a"]));
        }
        let labels: Vec<String> = self.m.sneak.iter().flat_map(|s| s.targets.iter().map(|t| t.label.clone())).collect();
        let label = self.one_of(&labels, |g| g.name(&["a", "s", "x", "1", "ö", "AS"]));
        if self.rng.one_in(3) { label.chars().take(1).collect() } else { label }
    }
}

type Make = fn(&mut Gen) -> Action;

/// What a project's note may say of it: a link of each kind, at times.
fn front(g: &mut Gen) -> Front {
    let link = |g: &mut Gen| {
        let place = match g.rng.below(4) {
            0 => To::Web("https://example.com/a".into()),
            1 => To::Folder(g.project_path()),
            2 => To::File(format!("{}/a.md", g.project_path())),
            _ => To::Gone,
        };
        NoteLink { text: "~/a".into(), place }
    };
    let links = (0..g.rng.below(3)).map(|_| link(g)).collect();
    let priority = g.rng.coin().then(|| 1 + g.rng.below(3) as u8);
    Front { priority, due: g.rng.coin().then_some(20_000), links, ..Front::default() }
}

/// One maker for each action. `the_makers_make_every_action` fails when a variant has none.
const MAKERS: &[Make] = &[
    |g| Action::Split { axis: g.axis(), kind: g.kind() },
    |g| Action::Open { kind: g.kind(), axis: g.axis(), beside: g.rng.coin().then(|| g.pane()) },
    |g| Action::OpenOwned {
        kind: g.kind(),
        axis: g.axis(),
        beside: g.rng.coin().then(|| g.pane()),
        cwd: g.rng.coin().then(|| g.name(DIRS)),
        owner: g.task(),
    },
    |g| Action::SplitBeside { kind: g.kind(), axis: g.axis(), pane: g.pane() },
    |g| Action::Adopt { kind: g.kind(), beside: g.rng.coin().then(|| g.pane()), seen: None },
    |g| Action::Close { pane: g.rng.coin().then(|| g.pane()) },
    |g| Action::Focus { pane: g.pane() },
    |g| Action::FocusDir { dir: g.dir() },
    |g| Action::FocusCycle { delta: g.delta() },
    |g| Action::Resize { dir: g.dir() },
    |g| Action::DividerDrag {
        pane: g.pane(),
        axis: g.axis(),
        ratio: g.rng.pick(&[0.0, 0.3, 0.5, 0.95, 2.0, f32::NAN]),
    },
    |g| Action::DividerHold { pane: g.pane(), axis: g.axis() },
    |g| Action::DividerEven { pane: g.pane(), axis: g.axis() },
    |g| Action::ReorderOver { item: g.reorder_item(), to: g.rng.pick(&[0, 1, 2, 5, usize::MAX]) },
    |_| Action::ReorderDrop,
    |_| Action::ReorderCancel,
    |g| Action::SwapDir { dir: g.dir() },
    |g| Action::MovePane { pane: g.rng.coin().then(|| g.pane()), tab: g.index(g.m.tabs.len()) },
    |_| Action::Equalize,
    |g| {
        let zone = g.rng.pick(&[Zone::Left, Zone::Right, Zone::Top, Zone::Bottom, Zone::Center]);
        Action::DropPane { source: g.pane(), target: g.pane(), zone }
    },
    |g| {
        // As the shell measures: a window some points off its pane. Else any sizes.
        let content = g.size();
        let (outer, window) = match g.rng.coin() {
            true => ([content[0] + 6., content[1] + 38.], [content[0] + g.rng.pick(&[-160., 0., 120.]), content[1]]),
            false => (g.size(), g.size()),
        };
        Action::PaneWants { pane: g.pane(), content, outer, window }
    },
    |g| Action::Fit { pane: g.rng.coin().then(|| g.pane()) },
    |g| Action::Enter { pane: g.pane() },
    |_| Action::Leave,
    |g| {
        let section = g.rng.pick(&[Section::Tasks, Section::Repos, Section::Marks]);
        Action::ToggleSection { section }
    },
    |_| Action::CloseSidebar,
    |g| {
        let item = |g: &mut Gen| match g.rng.coin() {
            true if g.rng.one_in(4) => PickItem::File,
            true if g.rng.one_in(4) => PickItem::Web,
            true if g.rng.one_in(4) => PickItem::City,
            true => PickItem::Terminal,
            false if g.rng.one_in(4) => PickItem::Closed { name: g.name(APPS), path: g.name(DIRS) },
            false => PickItem::App { name: g.name(APPS) },
        };
        let items = (0..g.rng.below(5)).map(|_| item(g)).collect();
        Action::OpenPicker { axis: g.axis(), new_tab: g.rng.coin(), items }
    },
    |_| Action::NewTab,
    |_| Action::NewEmptyTab,
    |g| Action::SelectTab { index: g.index(g.m.tabs.len()) },
    |g| Action::CycleTab { delta: g.delta() },
    |_| Action::PaneTabNew,
    |g| Action::PaneTabStep { delta: g.delta() },
    |g| Action::PaneTabAt { index: g.index(4) },
    |g| Action::CloseTab { index: g.rng.coin().then(|| g.index(g.m.tabs.len())) },
    |g| {
        let running = g.m.panes.iter().filter(|_| g.rng.coin()).map(|p| p.id).collect::<Vec<_>>();
        let running = running.into_iter().map(|pane| Running { pane, program: None, background: false }).collect();
        Action::CloseTabAsked { index: g.rng.coin().then(|| g.index(g.m.tabs.len())), running }
    },
    |g| Action::PickerQuery { query: g.name(&["s", "S", "sl", "term", "Slack"]) },
    |g| Action::PickerMove { delta: g.delta() },
    |g| {
        // Edits of every kind, from the field's own test: offsets inside a character and past
        // the end too. One time in 4 a line with tags, for `ComposeSubmit` to read.
        let len = g.m.open_field().map_or(0, |(_, field)| field.text().len());
        let edit = crate::edit::fuzz::Rng(g.rng.next() | 1).edit(len);
        Action::FieldEdit { edit: if g.rng.one_in(4) { Edit::Insert(g.line()) } else { edit } }
    },
    |g| {
        let app = |g: &mut Gen| {
            let name = g.name(APPS);
            Installed { path: format!("/Applications/{name}.app"), name }
        };
        let apps: Vec<Installed> = (0..g.rng.below(5)).map(|_| app(g)).collect();
        let running = apps.iter().filter(|_| g.rng.one_in(3)).map(|app| app.path.clone()).collect();
        Action::SetInstalled { apps, running }
    },
    |g| Action::PickerChoose { index: g.rng.coin().then(|| g.index(3)) },
    |g| {
        // The shell's reading of an app's windows: mostly the picker's app, ids that panes hold too.
        let app = |item: &PickItem| match item {
            PickItem::App { name } => Some(name.clone()),
            _ => None,
        };
        let listed: Vec<String> = g.m.picker.iter().flat_map(|picker| &picker.items).filter_map(app).collect();
        let app = g.one_of(&listed, |g| g.name(APPS));
        let window = |g: &mut Gen| PickWindow {
            window: g.rng.below(5) as u32,
            title: g.name(&["general", "w1"]),
            ..Default::default()
        };
        let windows = (0..g.rng.below(4)).map(|_| window(g)).collect();
        let bundle = g.rng.coin().then(|| g.name(&["com.google.Chrome", "com.apple.Safari", "com.slack"]));
        Action::PickerWindows { app, bundle, menu_item: g.rng.coin(), windows }
    },
    |g| Action::NewWindowFailed { text: g.name(&["Chrome did not take ⌘N", ""]) },
    // The window "New window" asked for, by the shell; a window id panes may hold too.
    |g| {
        let kind = match g.kind() {
            Kind::App { title, bundle, name, .. } => {
                Kind::App { window: 40 + g.rng.below(3) as u32, title, bundle, name }
            }
            other => other,
        };
        Action::NewWindowCame { kind }
    },
    |g| Action::WindowEdited { pane: g.pane(), edited: g.rng.coin() },
    |_| Action::ClosePicker,
    |_| Action::PaletteOpen,
    |_| Action::PaletteTasks,
    |_| Action::PaletteFeatures,
    |_| Action::PaletteThemes,
    |_| Action::PaletteGoTo,
    |_| Action::GoToDrill,
    |_| Action::GoToSplit,
    |_| Action::GoToBack,
    |g| Action::GoToFiles {
        folder: g.repo_path(),
        paths: g.rng.coin().then(|| g.names(&["a.rs", "src/b.rs", "\u{202e}c", ""], 4)),
        cut: g.rng.coin(),
    },
    |g| Action::PaletteMove { delta: g.delta() },
    |g| Action::PaletteChoose { index: g.rng.coin().then(|| g.index(50)) },
    |_| Action::ClosePalette,
    |g| Action::InspectorOpen { pane: g.pane(), app: g.name(&["Spotify", "\u{202e}evil", "a\u{7}b", ""]) },
    |g| Action::InspectorRead {
        pane: g.inspected(),
        tree: g.ax_tree(),
        window: Frame { x: 0., y: 0., w: 800., h: 600. },
        millis: 3.0,
    },
    |g| Action::InspectorFailed { pane: g.inspected(), why: g.name(&["the window is gone", "\u{7}"]) },
    |_| Action::InspectorClose,
    |g| Action::InspectorFold { path: g.ax_path() },
    |g| Action::InspectorSelect { path: g.rng.coin().then(|| g.ax_path()) },
    |g| Action::InspectorMove { delta: g.delta() },
    |g| Action::InspectorFilter { on: g.rng.coin() },
    |_| Action::ToggleKeys,
    |_| Action::CloseKeys,
    |g| {
        let n = g.rng.below(4);
        let pictures = (0..n).map(|i| format!("/repo/shot-{i}.png")).collect();
        Action::QuickLookOpen { pictures, at: g.rng.below(4), pane: g.rng.coin() }
    },
    |g| Action::QuickLookStep { delta: g.delta() },
    |_| Action::QuickLookClose,
    |_| Action::QuickLookPane,
    |g| Action::KeyUsed { binding: g.rng.pick(crate::key_use::ALL), at: g.key_time() },
    |_| Action::ResetKeyUse,
    |_| Action::KeysKnown,
    |g| {
        use crate::notice::Kind::*;
        let kinds =
            [Failed, Refused, Unsaved, Unstarted, Told, SettingsProblem, SettingsRestart, Start, Keys, Meeting, Undo];
        let offered = g.m.workbooks.notice().map(|notice| notice.text);
        let unstarted = g.m.unstarted_notice().map(|notice| notice.text);
        let said = unstarted.or(g.m.settings_line()).or(offered).filter(|_| g.rng.coin());
        Action::NoticeDismiss { notice: g.rng.pick(&kinds), text: said.unwrap_or_else(|| g.text()) }
    },
    |g| {
        let mut uses = KeyUse::default();
        for _ in 0..g.rng.below(12) {
            uses.press(g.rng.pick(crate::key_use::ALL), g.key_time());
        }
        Action::RestoreKeyUse { uses }
    },
    |_| Action::ToggleVisual,
    |_| Action::LeaveVisual,
    |_| Action::ToggleAxOverlay,
    |g| Action::SetRepos { repos: g.repos() },
    |g| Action::SetRepoDirs { dirs: g.repo_dirs() },
    |g| Action::RepoAdd { dir: g.name(DIRS), found: g.repos() },
    |g| Action::RepoRemove { path: g.name(DIRS) },
    |_| Action::RepoPickFolder,
    |_| Action::CloneOpen,
    |g| Action::CloneMove { delta: g.delta() },
    |g| Action::CloneChoose { index: g.rng.coin().then(|| g.index(3)) },
    |g| Action::CloneClose { cancel: g.rng.coin() },
    |g| Action::CloneProgress { id: g.rng.below(3) as u64, line: g.text() },
    |g| {
        use crate::clone::Failure;
        let failure = g.rng.pick(&[Failure::NoGh, Failure::DirMissing, Failure::Exists, Failure::Cancelled]);
        let result = if g.rng.coin() { Ok(g.repos()) } else { Err(failure) };
        Action::CloneDone { id: g.rng.below(3) as u64, result }
    },
    |g| Action::OpenRepo { path: g.repo_path(), axis: g.axis() },
    |g| Action::RepoClick { path: g.repo_path(), axis: g.axis() },
    |g| Action::RepoNewTask { path: g.repo_path(), axis: g.axis() },
    |g| Action::ProjectNewTask { path: g.project_path() },
    |g| Action::RepoFold { path: g.repo_path(), fold: g.rng.pick(&[None, Some(true), Some(false)]) },
    |g| Action::WorktreeEdit { repo: g.repo_path() },
    |g| Action::WorktreeAdded {
        repo: g.repo_path(),
        path: g.repo_path(),
        asked: g.asked(),
        fresh: g.rng.pick(&[true, false]),
        repos: g.repos(),
    },
    |g| Action::SetBranches {
        repo: g.repo_path(),
        branches: (0..g.rng.below(4))
            .filter_map(|_| g.branch())
            .map(|name| crate::repos::Branch { name, remote: None })
            .collect(),
    },
    |g| Action::WorktreeFailed {
        asked: g.asked(),
        fresh: g.rng.pick(&[true, false]),
        taken: g.rng.pick(&[true, false]),
        repos: g.repos(),
    },
    |g| {
        let branches = g.m.repos.iter().flat_map(|r| r.checkouts()).map(|c| crate::prs::Branch {
            path: c.path,
            name: c.branch,
            slug: Some("o/r".into()),
            oid: Some("0123456789".repeat(4)),
            ..Default::default()
        });
        Action::SetPrs { repo: g.repo_path(), branches: branches.collect(), prs: g.prs() }
    },
    |g| Action::PrOpen { path: g.repo_path(), browser: g.rng.coin() },
    |g| Action::CityPrOpen { repo: g.repo_path(), number: g.rng.below(200) as u32, browser: g.rng.coin() },
    |g| {
        let names = [None, Some("work".to_string()), Some("default".to_string()), Some("Not a name!".to_string())];
        Action::WebProfile { pane: g.pane(), profile: g.rng.pick(&names) }
    },
    |g| {
        let names = [None, Some("work".to_string()), Some("Default".to_string()), Some("../x".to_string())];
        let urls = ["https://example.com/a", "http://127.0.0.1:5174/", "file:///etc/hosts"];
        Action::WebOpen { task: g.task(), url: g.rng.pick(&urls).to_string(), profile: g.rng.pick(&names) }
    },
    |g| Action::TerminalOpen { task: g.task() },
    |g| Action::AppHost { task: g.task(), kind: g.kind(), axis: g.axis() },
    |g| Action::WebPopOut { pane: g.pane() },
    |g| Action::CookieImportOpen { pane: g.pane() },
    |g| {
        use crate::cookie_import::SourceProfile;
        let sources =
            (0..g.rng.below(3)).map(|i| SourceProfile { dir: format!("Profile {i}"), name: g.text() }).collect();
        let sites = ["github.com", "example.com", "google.com"].map(String::from).to_vec();
        let pane_site = g.rng.pick(&[None, Some("github.com".to_string()), Some("other.org".to_string())]);
        Action::CookieImportListed { id: g.cookie_import_id(), sources, source: g.index(3), sites, pane_site }
    },
    |g| Action::CookieImportSource { index: g.index(3) },
    |g| Action::CookieImportTick { site: g.rng.pick(&["github.com", "example.com", "evil.com"]).to_string() },
    |_| Action::CookieImportTickShown,
    |_| Action::CookieImportGo,
    |g| {
        use crate::cookie_import::{Row, SameSite};
        let row = |g: &mut Gen| Row {
            host: g.rng.pick(&[".github.com", "github.com", "accounts.google.com", "X..com"]).to_string(),
            name: g.rng.pick(&["sid", "SIDCC"]).to_string(),
            path: "/".into(),
            secure: g.rng.coin(),
            http_only: g.rng.coin(),
            same_site: g.rng.pick(&[SameSite::None, SameSite::Lax]),
            expires: g.rng.coin().then_some(1_800_000_000),
            partitioned: g.rng.coin(),
            decrypted: g.rng.coin(),
            site: g.rng.pick(&[Some("github.com".to_string()), Some("google.com".to_string()), None]),
        };
        let rows = (0..g.rng.below(4)).map(|_| row(g)).collect();
        Action::CookieImportRows { id: g.cookie_import_id(), rows, now: 1_799_999_999 + g.rng.below(3) as u64 }
    },
    |g| Action::CookieImportWritten {
        id: g.cookie_import_id(),
        written: g.rng.below(3),
        refused: g.rng.below(3),
        fatal: g.rng.coin(),
    },
    |g| {
        use crate::cookie_import::Failure;
        let failure = g.rng.pick(&[
            Failure::NoChrome,
            Failure::Unreadable,
            Failure::KeyDenied,
            Failure::ProfileGone,
            Failure::NoBrowser,
        ]);
        Action::CookieImportFailed { id: g.cookie_import_id(), failed: failure }
    },
    |_| Action::CookieImportClose,
    |g| Action::ProfileRulesOpen { pane: g.pane() },
    |g| Action::ProfileRulesMove { delta: g.rng.pick(&[-1, 1, i32::MIN, i32::MAX]) },
    |g| Action::ProfileRulesStep { delta: g.rng.pick(&[-1, 1, i32::MIN, i32::MAX]) },
    |g| Action::ProfileRulesPick { row: g.rng.pick(&crate::profile_rules::Row::ALL), option: g.index(3) },
    |_| Action::ProfileRulesSave,
    |_| Action::ProfileRulesClose,
    |g| Action::SpeechCompare(g.speech_act()),
    |g| Action::WebNew { axis: g.axis() },
    |g| Action::WebTools { axis: g.axis() },
    |g| Action::WebAddressEdit { pane: g.pane() },
    |_| Action::AppletNew,
    |g| Action::AppletBring { path: g.text() },
    |g| {
        use crate::applets::{App, Start};
        let app = App {
            id: g.rng.pick(&["wheel", "stand-up", "Not An Id"]).into(),
            name: g.text(),
            why: None,
            about: Default::default(),
        };
        let start = if g.rng.coin() { Start::Words { words: g.text() } } else { Start::File { path: g.text() } };
        Action::AppletMade { app, start }
    },
    |g| {
        let (dir, page, data) = ("/a".into(), "/a/index.html".into(), "/d".into());
        Action::AppletDiscuss { id: g.name(&["wheel", "stand-up"]), dir, page, data }
    },
    |g| {
        use crate::model::design::DesignAct::{Before, Comment, Discard, Keep, Type, Undo, Whole};
        Action::Design { pane: g.pane(), design: g.rng.pick(&[Type, Comment, Whole, Before, Undo, Keep, Discard]) }
    },
    |g| {
        use crate::model::design::DesignNews;
        let n = g.rng.below(3) as u64;
        let news = match g.rng.below(7) {
            0 => DesignNews::Opened { steps: g.rng.below(3) },
            1 => DesignNews::Shut { why: g.text() },
            2 => DesignNews::Trying { n },
            3 => DesignNews::Tried { n, broke: g.rng.coin().then(|| g.text()) },
            4 => DesignNews::Ended { said: if g.rng.coin() { Ok(g.text()) } else { Err(g.text()) } },
            5 => DesignNews::Kept,
            _ => DesignNews::Failed { steps: g.rng.below(3), why: g.text() },
        };
        Action::DesignSaid { id: 1 + g.rng.below(3) as u64, news }
    },
    |g| {
        let step = g.rng.pick(&[WebStep::Back, WebStep::Forward, WebStep::Reload]);
        Action::WebStep { pane: g.pane(), step }
    },
    |g| {
        let ends = [
            RendererEnd::Exited(WEBRTC_EXIT),
            RendererEnd::Exited(1),
            RendererEnd::Killed(9),
            RendererEnd::Crashed(11),
            RendererEnd::Silent,
        ];
        let pane = if g.rng.coin() { None } else { Some(g.pane()) };
        Action::PageReload { pane, stop: PageStop { end: g.rng.pick(&ends) } }
    },
    |g| {
        let urls = ["https://example.com/b", "about:blank", "javascript:x", "file:///etc/passwd"];
        let url = if g.rng.coin() { g.rng.pick(&urls).to_string() } else { g.text() };
        Action::WebAt { pane: g.pane(), url }
    },
    |g| {
        let target = g.rng.pick(&[LocalTarget::ThisMac, LocalTarget::Network]);
        let (pane, id) = (g.pane(), g.rng.below(4) as u64);
        Action::LocalAsk { pane, id, site: g.text(), target, users: g.rng.coin(), now: g.m.now }
    },
    |g| {
        let asks: Vec<_> = g.m.local_asks.iter().map(|a| (a.pane, a.id)).collect();
        let (pane, id) = g.one_of(&asks, |g| (g.stray(), 9));
        let answer = g.rng.pick(&[LocalAnswer::Allow, LocalAnswer::Block, LocalAnswer::NotNow]);
        Action::LocalAnswer { pane, id, answer }
    },
    |g| {
        let asks: Vec<_> = g.m.local_asks.iter().map(|a| (a.pane, a.id)).collect();
        let (pane, id) = g.one_of(&asks, |g| (g.stray(), 9));
        Action::LocalGone { pane, id }
    },
    |g| Action::LocalKept { pane: g.pane(), kept: g.rng.coin() },
    |g| Action::LocalForget { pane: g.pane() },
    |g| {
        let urls =
            ["https://example.com/a", "http://example.com", "file:///etc/passwd", "javascript:x", "mailto:a@b.c"];
        let url = if g.rng.coin() { g.rng.pick(&urls).to_string() } else { g.text() };
        Action::LinkOpen { url, pane: g.rng.coin().then(|| g.pane()), browser: g.rng.coin() }
    },
    |g| {
        use crate::model::call_rows::{Go, Opened};
        if g.rng.one_in(3) {
            return Action::CallGo { go: Go::Task(g.rng.below(6) as _) };
        }
        if g.rng.one_in(3) {
            let (runner, id) = g.session();
            let found = g.rng.coin().then(|| Found { runner: runner.clone(), id: id.clone(), ..g.found() });
            return Action::CallGo { go: Go::Session { runner, id, found: found.map(Box::new) } };
        }
        if g.rng.one_in(3) {
            return Action::CallGo { go: Go::Setting { key: "opacity".into(), value: "0.8".into() } };
        }
        let opened = if g.rng.coin() {
            Opened::File { path: g.rng.pick(&["/w/app/a.md", "/w/app/b.html", "a.md"]).to_string(), page: g.rng.coin() }
        } else {
            let url = g.rng.pick(&["https://example.com/a", "http://example.com", "javascript:x"]).to_string();
            Opened::Web { url, profile: g.rng.coin().then(|| "work".into()) }
        };
        Action::CallGo { go: Go::Pane(opened) }
    },
    |g| Action::CitySmall { panes: (0..g.rng.below(3)).map(|_| g.pane()).collect() },
    |g| {
        let heads = (0..g.rng.below(3)).map(|_| (g.repo_path(), g.rng.below(4) as u64 * 80)).collect();
        Action::SetHeads { heads, at: g.rng.below(2_000) as u64, calm: g.rng.coin() }
    },
    |g| {
        let mut tasks: Vec<Task> = (0..g.rng.below(4)).map(|_| g.kept_task()).collect();
        // Now and then a routine's backlog of open runs, past its cap of five.
        if g.rng.one_in(3) {
            let routine = format!("routine-{}", g.rng.below(2));
            for id in 50..57 {
                let mut run = g.kept_task();
                (run.id, run.routine) = (id, Some(routine.clone()));
                run.state = g.rng.pick(&[State::NeedsYou, State::NeedsYou, State::Running]);
                run.later = run.later.filter(|later| later.then == crate::later::Then::Start);
                (run.dismissed, run.priority) = (false, 0);
                tasks.push(run);
            }
        }
        Action::RestoreTasks { tasks, floor: g.rng.pick(&[0, 5, tasks::MAX_ID, u32::MAX]) }
    },
    |g| Action::TaskAdd {
        title: g.name(WORDS),
        priority: g.rng.pick(&[0, 1, 3, 9, 200]),
        state: g.state(),
        tab: g.rng.coin().then(|| g.tab_id()),
        assign: g.assign(),
    },
    |g| {
        let line = g.m.compose_line().cloned().filter(|_| g.rng.coin()).unwrap_or_else(|| g.line());
        let known = g.known(&line);
        // For the path at the cursor, or (an answer that is late) for another.
        let typing =
            g.m.compose_typing().filter(|_| g.rng.coin()).or_else(|| g.rng.one_in(4).then(|| "/src/".to_string()));
        let typing = typing.map(|folder| (folder.clone(), format!("/r/{folder}")));
        Action::SetKnown {
            line,
            typing,
            names: g.rng.coin().then_some(known.names),
            paths: known.paths,
            entries: known.entries,
        }
    },
    |g| Action::TaskDecision {
        id: g.task(),
        ticket: 12,
        question: Box::new(crate::ask::task_question("What?", "Now", "Wait", vec![], true).unwrap()),
    },
    |g| Action::HandoffFold { id: g.task() },
    |g| {
        let agent = match g.rng.below(3) {
            0 => None,
            1 => Some(crate::model::personas::WORKER.to_string()),
            _ => Some(g.name(&["@bob", "@made-up", "dispatcher"])),
        };
        Action::HandoffContinue { id: g.task(), agent }
    },
    |g| Action::TaskHandoff {
        id: g.task(),
        // Now and then empty: saves nothing.
        given: Box::new(crate::handoff::Given {
            summary: g.rng.pick(&["", "s", "done\nnext"]).into(),
            open: g.names(WORDS, 2),
            ..Default::default()
        }),
        at: g.time(),
    },
    |g| Action::LayoutSaved { on: g.rng.coin() },
    |g| Action::CommentReply {
        task: g.task(),
        comment: g.rng.below(6) as u32,
        text: g.rng.pick(&["", "done", "why?\nsee above"]).into(),
    },
    |g| {
        let files: Vec<String> = g.m.reviews.values().flat_map(|r| r.files()).map(|f| f.path.clone()).collect();
        let roots =
            g.m.panes.iter().filter_map(|p| if let Kind::Review { root } = &p.kind { Some(root) } else { None });
        let roots: Vec<String> = roots.cloned().collect();
        let checkout = if roots.is_empty() { "/code/app".into() } else { roots[g.rng.below(roots.len())].clone() };
        let stop = |g: &mut Gen| crate::model::tour::Stop {
            file: if files.is_empty() { "a.rs".into() } else { files[g.rng.below(files.len())].clone() },
            line: g.rng.below(40) as u32,
            title: g.rng.pick(&["", "The limit"]).into(),
            text: "why".into(),
        };
        Action::TourOffered { task: g.task(), checkout, stops: (0..g.rng.below(4)).map(|_| stop(g)).collect() }
    },
    |g| Action::AgentMemory {
        id: g.task(),
        // A file as written: made up, now and then empty.
        text: g.rng.pick(&["", "## General\n- [k] x\n", "## /code/app\n- [e] y\n"]).into(),
    },
    |g| Action::TaskSetState { id: g.task(), state: g.state() },
    |g| Action::TaskSnooze { id: g.task(), until: g.time() },
    |g| Action::TaskHold { id: g.task() },
    |g| Action::TaskDismiss { id: g.task() },
    |g| Action::TaskName { id: g.task(), name: g.text() },
    |_| Action::TaskUndo,
    |g| Action::RowSnooze { id: g.task(), until: g.time() },
    |g| Action::RowHold { id: g.task() },
    |g| Action::RowDismiss { id: g.task() },
    |g| Action::TaskGo { id: g.rng.coin().then(|| g.task()) },
    |g| {
        let at = if g.rng.coin() { TabAt::End(g.owner()) } else { TabAt::Before(g.tab_id()) };
        Action::TabPlace { tab: g.rng.coin().then(|| g.tab_id()), at }
    },
    |g| Action::SpaceSelect { index: g.index(g.m.shown_spaces().len()) },
    |g| Action::SpaceClick { index: g.index(g.m.shown_spaces().len()) },
    |g| Action::SpaceCycle { delta: g.delta() },
    |g| Action::SpaceHistory { steps: g.delta() },
    |g| Action::TalkFront { task: g.task() },
    |g| Action::TalkCycle { delta: g.delta() },
    |g| Action::RailSelect { item: g.rail_item() },
    |g| Action::SpaceHide { index: g.rng.coin().then(|| g.index(g.m.shown_spaces().len())) },
    |g| {
        // The terminals running, as the shell sees them: some of the panes.
        let running = g.m.panes.iter().filter(|_| g.rng.coin()).map(|p| p.id).collect::<Vec<_>>();
        let running = running.into_iter().map(|pane| Running { pane, program: None, background: false }).collect();
        Action::SpaceHideAsked { index: g.rng.coin().then(|| g.index(g.m.shown_spaces().len())), running }
    },
    |g| Action::SpaceOpen { space: g.owner() },
    |g| Action::SelectVisibleTab { index: g.index(g.m.tabs.len()) },
    |g| Action::Tick { now: g.time() },
    |g| Action::OpenCompose { text: g.line() },
    // The shell's word is plain; a bad one keeps no note.
    |g| Action::QuickOpen {
        now: g.time(),
        word: g.rng.pick(&["k3f9a2c41b7d", "w0rdw0rdw0rd", "../x"]).into(),
        transcript: g.rng.coin().then(|| "/t/today.md".into()),
    },
    |g| {
        use crate::model::quick::PillKind;
        Action::QuickPill { kind: g.rng.pick(&[PillKind::Meeting, PillKind::Transcript, PillKind::Front]) }
    },
    |_| Action::ComposeComplete,
    |g| Action::ComposeSubmit { open: g.rng.coin() },
    |_| Action::CloseCompose,
    |_| Action::ComposeEscape,
    |_| Action::ComposeAside,
    |g| Action::ComposeMove { delta: g.delta() },
    |g| Action::ComposeAccept { index: g.index(4) },
    |_| Action::ComposeFolderClear,
    |g| Action::ComposeWorktree { new: g.rng.pick(&[None, Some(true), Some(false)]) },
    |_| Action::ComposeHere,
    |_| Action::ComposeThere,
    // Every mark a cap types, and one no cap does.
    |g| Action::ComposeTag { mark: g.rng.pick(&['#', '>', '@', '/', '$', '^', 'p']) },
    |_| Action::ComposeSheet,
    // The pickers, the box's own menus (+, its attachments, "…"), and no list's mark.
    |g| {
        let marks = ['#', '>', '@', '!', '?', '~', '%', '+', '&', '…', '/'];
        Action::ComposePicker { mark: if g.rng.one_in(8) { None } else { Some(g.rng.pick(&marks)) } }
    },
    |g| Action::ComposeMore { marks: ['>', '!', '?', '~', '%', '/'].into_iter().filter(|_| g.rng.coin()).collect() },
    |g| Action::ComposePickerStep { delta: g.delta() },
    |_| Action::ComposeDefault,
    |_| Action::ComposePen,
    |g| {
        // Paths of every kind: a space, a narrow no-break space, a backslash, a line break,
        // one too long, one that is no path.
        const PATHS: &[&str] = &[
            "/code/app",
            "/Users/me/My Notes/a b.md",
            "/tmp/Shot 9.41\u{202f}AM.png",
            "/a\\b",
            "/a\nb",
            "relative",
            "/",
        ];
        let mut paths: Vec<String> = (0..g.rng.below(3)).map(|_| g.name(PATHS)).collect();
        if g.rng.one_in(8) {
            paths.push(format!("/{}", "x".repeat(tasks::MAX_TAG + 1)));
        }
        Action::ComposeAttach { paths, home: g.rng.coin().then(|| "/Users/me".to_string()), unreadable: g.rng.below(2) }
    },
    |g| Action::ComposeRef { target: if g.rng.coin() { Pointed::Pane(g.pane()) } else { Pointed::Tab(g.tab_id()) } },
    |g| {
        let mark = g.rng.pick(&['>', '@', '#', '%', '!', '?', '~']);
        let names = [
            "app",
            "claude",
            "codex-gpt-6-astra",
            "ana",
            "--yolo",
            "tonight",
            "in 1 hour",
            "high",
            "max",
            "atlas",
            "plan",
            "auto",
        ];
        let name = g.rng.coin().then(|| g.name(&names));
        Action::ComposePick { mark, name }
    },
    |g| {
        let info = |g: &mut Gen| TerminalInfo {
            pane: g.pane(),
            cwd: g.rng.coin().then(|| g.name(DIRS)),
            program: g.rng.coin().then(|| g.name(&["vim", "cargo", ""])),
            shell: g.rng.one_in(4).then(|| g.name(CWDS)),
        };
        let terminals = (0..g.rng.below(3)).map(|_| info(g)).collect();
        Action::SetTerminals { terminals, home: g.rng.coin().then(|| "/code".to_string()) }
    },
    |g| {
        let line = g.line();
        Action::TaskFromLine {
            known: g.known(&line),
            line,
            open: g.rng.coin(),
            body: g.rng.coin().then(|| g.line()),
            by: g.rng.coin().then_some(1),
        }
    },
    |g| {
        use Heading::*;
        Action::ToggleGroup { heading: g.rng.pick(&[NeedsYou, Running, Later, Done, Sessions]) }
    },
    |g| Action::TasksView { view: g.rng.pick(&[TasksView::State, TasksView::Project]) },
    |g| {
        let layers = (0..g.rng.below(3)).fold(crate::city_layers::Layers::default(), |layers, _| {
            layers.picked(g.rng.pick(&layers.picks().collect::<Vec<_>>()))
        });
        Action::CityLayers { layers }
    },
    |g| {
        let until = g.time();
        let modes = [crate::awake::Mode::Off, crate::awake::Mode::Auto, crate::awake::Mode::On { until, hours: 4 }];
        Action::Awake { mode: g.rng.pick(&modes) }
    },
    |g| Action::AwakeUnlocked { on: g.rng.coin() },
    |g| Action::CallMode { mode: g.rng.pick(&crate::call_mode::PICKS) },
    |g| Action::CallHeard { in_call: g.rng.coin() },
    |g| {
        let heavy = (0..g.rng.below(5)).map(|n| (n as u32, g.owner())).collect();
        Action::WorkHeard { heavy, busy: g.rng.coin() }
    },
    |g| {
        let (working, curtain) = (g.rng.below(3), g.rng.below(4));
        Action::MaxRunning { limits: crate::model::room::Limits { working, curtain } }
    },
    |g| Action::WorkPush { work: g.rng.below(6) as u32 },
    |g| Action::CurtainDraw { now: g.time(), seed: g.time() },
    |g| Action::CurtainStir { now: g.time() },
    |g| Action::CurtainPoint { now: g.time(), dx: g.delta(), dy: g.delta() },
    |g| Action::CurtainAnswer { since: g.m.curtain.map_or(0, |c| c.since), ok: g.rng.coin() },
    |_| Action::CurtainFrontLost,
    |g| Action::SetPower {
        power: g.rng.pick(&[crate::awake::Power::Adapter, crate::awake::Power::Battery]),
        battery: g.rng.pick(&[None, Some(5), Some(19), Some(20), Some(80)]),
    },
    |g| Action::LimitsAsk { now: g.time() },
    |g| {
        use crate::notice::{Kind, Notice};
        let kind = g.rng.pick(&[Kind::Failed, Kind::Refused, Kind::Told, Kind::Meeting]);
        Action::NoticeSaid { notice: Notice { kind, text: g.text() }, at: g.time() }
    },
    |g| Action::WorkerPaired { worker: g.worker() },
    |g| Action::WorkerSaid { worker: g.worker_id(), said: g.said() },
    |g| Action::WorkerLost { worker: g.worker_id(), at: g.time() },
    |_| Action::MachinesPair,
    |g| Action::MachinesPairing { pair: g.pair_step() },
    |_| Action::MachinesPairConfirm,
    |_| Action::MachinesPairCancel,
    |g| Action::MachineOpen { worker: g.worker_id() },
    |g| Action::MachineRepos {
        worker: g.worker_id(),
        repo: g.rng.coin().then(|| g.rng.pick(&["app", "web", "gone"]).into()),
    },
    |g| Action::MachinesReach { interface: g.rng.pick(&["en0", "utun4", "en 0"]).into(), on: g.rng.coin() },
    |g| Action::HostsRead { provider: g.rng.pick(&["lab", "lab", "gone"]).into() },
    |g| Action::HostsSaid {
        provider: "lab".into(),
        by: g.m.workers_reach.providers.get("lab").cloned().unwrap_or_default().into(),
        result: if g.rng.coin() { Ok(g.hosts()) } else { Err("no".into()) },
    },
    |g| Action::HostAsk { ask: g.rng.coin().then(|| g.host_ask()) },
    |g| Action::HostSignIn {
        host: g.host_id(),
        login: g.rng.pick(&[crate::hosts::Login::Claude, crate::hosts::Login::GitHub]),
    },
    |g| Action::HostShell { host: g.host_id() },
    |g| Action::HostClone { host: g.host_id() },
    |g| Action::MachineNewTask { worker: g.worker_id() },
    |g| Action::HostOffers {
        remotes: (0..g.rng.below(4))
            .filter_map(|_| crate::clone::Remote::new("octo", g.rng.pick(&["app", "api", "App"])))
            .collect(),
    },
    |g| Action::HostUnclone {
        host: g.host_id(),
        remote: crate::clone::Remote::new("octo", g.rng.pick(&["app", "api"])).unwrap(),
    },
    |g| Action::HostCloneSaid {
        host: g.host_id(),
        remote: crate::clone::Remote::new("octo", g.rng.pick(&["app", "api"])).unwrap(),
        line: format!("{}{}", g.rng.pick(&[crate::clone::RAN, crate::clone::AT, ""]), g.line()),
    },
    |g| Action::HostCloned { host: g.host_id(), result: if g.rng.coin() { Ok(()) } else { Err(g.line()) } },
    |g| Action::HostSigned {
        host: g.host_id(),
        ask: g.m.hosts.sign_asks,
        claude: g.rng.coin().then(|| g.rng.coin()),
        github: g.rng.pick(&[
            None,
            Some(crate::hosts::Gh::In),
            Some(crate::hosts::Gh::Out),
            Some(crate::hosts::Gh::Absent),
        ]),
    },
    |g| Action::HostSignCode {
        pane: g.m.hosts.signing.as_ref().map_or(1, |s| s.pane),
        code: g.rng.pick(&[Some("1A2B-3C4D".into()), Some("no code".into()), None]),
    },
    |g| Action::HostSignHelp { copy: g.rng.coin() },
    |g| Action::HostVars {
        host: g.m.hosts.vars.as_ref().filter(|_| g.rng.coin()).map(|v| v.host.clone()).unwrap_or_else(|| g.host_id()),
        does: g.rng.pick(&[
            crate::hosts::VarsDo::List,
            crate::hosts::VarsDo::Paste,
            crate::hosts::VarsDo::Import,
            crate::hosts::VarsDo::Remove("TOKEN".into()),
        ]),
    },
    |_| Action::HostVarsClose,
    |g| Action::HostVarsSaid {
        ask: g.m.hosts.var_asks,
        result: g.rng.pick(&[None, Some(Ok(vec!["TOKEN".into()])), Some(Err("no".into()))]),
    },
    |g| {
        let tree = |g: &mut Gen, name: &str| crate::model::trees::Tree {
            alias: "app".into(),
            name: name.into(),
            branch: g.rng.coin().then(|| name.into()),
            job: g.rng.coin().then(|| g.job().id),
            busy: g.rng.below(4) == 0,
            changes: g.rng.pick(&[None, Some(0), Some(2)]),
            commits: 0,
        };
        let list = g.rng.coin().then(|| vec![tree(g, "one"), tree(g, "two")]);
        Action::TreesSaid { worker: g.worker_id(), list, why: g.rng.coin().then(|| "no".into()) }
    },
    |g| Action::HostDo { ask: g.m.hosts.asked.clone().unwrap_or_else(|| g.host_ask()) },
    |g| Action::HostDone { ask: g.host_ask(), result: if g.rng.coin() { Ok(()) } else { Err("no".into()) } },
    |g| Action::HostStepped { host: g.host_id(), step: g.host_step() },
    |g| Action::WorkersRestore {
        workers: (0..g.rng.below(3)).map(|_| g.worker()).collect(),
        jobs: (0..g.rng.below(2)).map(|_| (g.task(), g.job())).collect(),
    },
    |g| Action::TaskMachine { task: g.task(), machine: g.rng.coin().then(|| g.worker_id()) },
    |g| Action::TaskJob { task: g.task(), job: g.rng.coin().then(|| g.job()) },
    |g| Action::TaskSuggest { task: g.task(), machine: g.worker_id() },
    |g| Action::AskRouted { route: g.rng.below(3) as u64 },
    |g| Action::RunHere { task: g.task() },
    |g| Action::TaskMove { task: g.task(), to: g.worker_id() },
    |g| {
        let work = crate::workers::Work { name: "fix".into(), commit: "a".repeat(40), head: "b".repeat(40) };
        let moved = crate::workers::Moved { job: "j".into(), work, commits: g.rng.below(3), files: g.rng.below(3) };
        Action::WorkSent { task: g.task(), sent: if g.rng.coin() { Ok(moved) } else { Err("gone".into()) } }
    },
    |g| Action::TaskBack { task: g.task() },
    |g| {
        let back = crate::workers::Back {
            path: "/trees/app/fix".into(),
            branch: "fix".into(),
            root: "/trees".into(),
            commits: g.rng.below(3),
            files: g.rng.below(3),
            loads: if g.rng.coin() { vec![".mcp.json".into()] } else { Vec::new() },
        };
        Action::WorkBack { task: g.task(), back: if g.rng.coin() { Ok(back) } else { Err("gone".into()) } }
    },
    |g| {
        let named: Vec<Option<String>> = g.m.tasks.list.iter().map(|t| t.project.clone()).collect();
        let project =
            if named.is_empty() || g.rng.one_in(4) { g.rng.coin().then(|| g.name(REPOS)) } else { g.rng.pick(&named) };
        Action::ToggleProject { project, done: g.rng.coin() }
    },
    |g| Action::SessionWork { work: g.work(), cwd: g.rng.coin().then(|| g.name(CWDS)) },
    |g| Action::SetSessions { found: (0..g.rng.below(5)).map(|_| g.found()).collect(), day: g.time() },
    |g| Action::SessionQuiet { ms: g.rng.pick(&[0, 1, sessions::QUIET_MS, u64::MAX]) },
    |g| {
        let seen = |g: &mut Gen| {
            let (runner, id) = g.session();
            Seen { runner, id, last_activity: g.time(), active: g.rng.coin() }
        };
        Action::SessionsSeen { seen: (0..g.rng.below(4)).map(|_| seen(g)).collect() }
    },
    |g| {
        let at = |g: &mut Gen| {
            let (runner, id) = g.session();
            let kinds = [
                None,
                Some(WaitsFor::Permission),
                Some(WaitsFor::Question),
                Some(WaitsFor::Input),
                Some(WaitsFor::Turn),
            ];
            let (pane, last_activity, waits_for) = (g.pane(), g.rng.coin().then(|| g.time()), g.rng.pick(&kinds));
            let cwd = g.rng.coin().then(|| g.repo_path());
            let len = g.rng.coin().then(|| g.rng.below(3) as u64);
            InPane { pane, runner, id, len, last_activity, waits_for, cwd, busy: false }
        };
        Action::SessionsInPanes { found: (0..g.rng.below(3)).map(|_| at(g)).collect() }
    },
    |g| {
        let stray = |g: &mut Gen| {
            let (runner, id) = g.session();
            sessions::Stray { runner, id, group: g.rng.below(3) as u32 + 2, started: g.time() }
        };
        Action::SessionStrays { strays: (0..g.rng.below(3)).map(|_| stray(g)).collect() }
    },
    |g| {
        let (runner, id) = g.session();
        Action::StrayStop { runner, id }
    },
    |_| Action::TerminalAgentGo,
    |g| {
        let agent = |g: &mut Gen| {
            let (runner, _) = g.session();
            PaneAgent { pane: g.pane(), runner, cwd: g.repo_path() }
        };
        Action::PaneAgents { found: (0..g.rng.below(3)).map(|_| agent(g)).collect() }
    },
    |g| {
        let (runner, id) = g.session();
        Action::SessionAdopt { runner, id }
    },
    |g| {
        let (runner, id) = g.session();
        Action::SessionHide { runner, id }
    },
    |g| {
        let (runner, id) = g.session();
        Action::SessionUnhide { runner, id }
    },
    |g| Action::HiddenPeek { on: g.rng.coin() },
    |g| {
        let hidden = |g: &mut Gen| {
            let (runner, id) = g.session();
            let len = g.rng.coin().then(|| g.rng.below(3) as u64);
            Hidden { runner, id, since: g.rng.coin().then(|| g.time()), worked: g.rng.coin(), len }
        };
        Action::SetHiddenSessions { hidden: (0..g.rng.below(3)).map(|_| hidden(g)).collect() }
    },
    |g| {
        let (runner, id) = g.session();
        Action::SessionClick { runner, id }
    },
    |g| Action::SessionsRange { range: g.rng.pick(&sessions::Range::EVERY) },
    |_| Action::FocusList,
    |_| Action::LeaveList,
    |g| Action::ListMove { delta: g.delta() },
    |g| Action::ListVim { key: g.name(VIEWER_KEYS), page: g.rng.pick(&[0, 1, 10, u32::MAX]) },
    |g| Action::ListSection { delta: g.delta() },
    |g| Action::ListChoose { axis: g.axis() },
    |g| Action::ListSnooze { until: g.time() },
    |_| Action::ListHold,
    |_| Action::ListDismiss,
    |g| Action::Sneak { targets: g.targets() },
    |g| Action::SneakEnter { targets: g.targets() },
    |g| {
        // The same controls, less some: what a frame after the labels went up draws.
        let labelled: Vec<Target> = g.m.sneak.iter().flat_map(|s| s.targets.iter().map(|t| t.target.clone())).collect();
        let still: Vec<Target> = labelled.into_iter().filter(|_| !g.rng.one_in(4)).collect();
        Action::SneakDrawn { targets: if g.rng.coin() { still } else { g.targets() } }
    },
    |g| Action::SneakType { text: g.letters() },
    |_| Action::SneakBackspace,
    |_| Action::LeaveSneak,
    |g| {
        let pane = match (g.m.focused, g.rng.coin()) {
            (Some(focused), true) => focused,
            _ => g.pane(),
        };
        Action::SneakApp { pane, read: (!g.rng.one_in(5)).then(|| g.app_read()) }
    },
    |g| Action::AppWheel { pane: g.pane(), dragging: g.rng.one_in(4), active: !g.rng.one_in(4) },
    |g| {
        let one = |g: &mut Gen| Running {
            pane: g.pane(),
            program: g.rng.coin().then(|| g.name(&["cargo"])),
            background: g.rng.coin(),
        };
        Action::QuitAsked { running: (0..g.rng.below(3)).map(|_| one(g)).collect() }
    },
    |_| Action::QuitConfirm,
    |_| Action::QuitCancel,
    |g| Action::QuitGo { row: g.rng.below(3) },
    |_| Action::Quit,
    |g| {
        let verb = g.rng.pick(&[Verb::Copied, Verb::Cut, Verb::Pasted]);
        Action::Copied {
            pane: g.rng.coin().then(|| g.pane()),
            verb,
            amount: g.amount(),
            range: g
                .rng
                .coin()
                .then(|| [(g.delta().clamp(-50, 50), g.rng.below(90)), (g.delta().clamp(-50, 50), g.rng.below(90))]),
        }
    },
    |g| Action::Paste { pane: g.pane(), amount: g.amount() },
    // A program's ask to copy, small or past the cap, and the user's answer.
    |g| {
        let text = if g.rng.coin() { g.text() } else { "x".repeat(crate::copy_ask::MOST + 1) };
        Action::CopyAsked { pane: g.pane(), text, now: g.time() }
    },
    |g| {
        let answer = g.rng.pick(&[copy_ask::Answer::Copy, copy_ask::Answer::Always, copy_ask::Answer::Dismiss]);
        // The ask on show, or another id: a stale answer does nothing.
        let pane = g.pane();
        let ask = g.m.copy_asks.get(&pane).map_or(0, |ask| ask.id) + g.rng.below(2) as u64;
        Action::CopyAnswer { pane, ask, answer, now: g.time() }
    },
    // Files dropped from Finder: plain names, or one with a line break, which types nothing.
    |g| {
        let paths = vec![if g.rng.coin() { "/tmp/it's here".into() } else { "/tmp/a\nb".into() }];
        Action::PaneDrop { pane: g.pane(), paths, unreadable: g.rng.below(2) }
    },
    |g| Action::TalkDrop { paths: vec![g.text()], unreadable: 0 },
    |g| {
        // As the shell does: only what `marks::parse` lets through.
        let kept: Vec<Mark> = (0..g.rng.below(4)).map(|_| g.kept_mark()).collect();
        let loaded = marks::parse(&marks::write(&kept, &g.extra())).unwrap_or_default();
        Action::RestoreMarks { marks: loaded.marks, extra: loaded.extra }
    },
    |g| Action::Titles { titles: g.read(&["general", "w1"]) },
    |g| {
        let waiting: Vec<PaneId> = g.m.marks.unfilled().iter().map(|empty| empty.pane).collect();
        Action::Unfilled { pane: g.one_of(&waiting, Gen::pane), why: g.name(&["Slack is not running"]) }
    },
    |_| Action::MarkUndo,
    |_| Action::ListUndo,
    |g| Action::MarkAdd {
        of: g.mark_of(),
        name: g.rng.coin().then(|| g.name(WORDS)),
        key: g.rng.maybe(|rng| rng.pick(&['a', 'b', 'c', 'Z', '1', 'é'])),
        uid: g.name(UIDS),
        cwds: g.read(DIRS),
    },
    |g| Action::MarkToggle { of: g.mark_of(), uid: g.name(UIDS), cwds: g.read(DIRS) },
    |g| Action::MarkRemove { mark: g.mark_ref() },
    |g| Action::MarkRename { mark: g.mark_ref(), name: g.name(WORDS) },
    |g| Action::MarkGo { mark: g.mark_ref(), axis: g.axis() },
    |g| {
        let ids: Vec<MarkId> = g.m.marks.list.iter().map(|mark| mark.id).collect();
        Action::MarkBind { mark: g.one_of(&ids, Gen::stray), pane: g.pane() }
    },
    |g| Action::MarksChecked { missing: (0..g.rng.below(3)).map(|_| g.need()).collect() },
    |g| {
        let empty: Vec<PaneId> = g.m.panes.iter().filter(|p| p.kind == Kind::Empty).map(|p| p.id).collect();
        Action::Fill { pane: g.one_of(&empty, Gen::pane), kind: g.kind() }
    },
    |_| Action::MarkPrefix,
    |g| Action::MarkEdit { mark: g.mark_ref(), field: g.rng.pick(&[marks::Field::Name, marks::Field::Key]) },
    |g| Action::MarkType { text: g.name(&["a", "b", "c", "Z", "1", "name"]) },
    |_| Action::MarkBackspace,
    |_| Action::MarkSubmit,
    |_| Action::MarkCancel,
    |_| Action::MarkLeave,
    |g| Action::ListMarkEdit { field: g.rng.pick(&[marks::Field::Name, marks::Field::Key]) },
    |g| Action::ListReorder { delta: g.delta() },
    |g| Action::CaptureStart {
        pane: g.rng.coin().then(|| g.pane()),
        draft: g.name(UIDS),
        word: g.name(&["k3f9a2c41b7d", "w0rdw0rdw0rd", "short", "", "../../etc/x"]),
        facts: g.facts(),
        images: g.rng.coin(),
    },
    |g| {
        let draft = g.m.capture.as_ref().map(|draft| draft.draft.clone());
        let draft = g.one_of(&Vec::from_iter(draft), |g| g.name(UIDS));
        Action::CaptureTaken { draft, material: g.material(), picture: g.rng.coin(), stale: g.rng.one_in(4) }
    },
    |g| Action::CaptureFacts { facts: g.facts() },
    |g| {
        let lines = g.names(&["$ make", "", "error: no rule", "<<<end of captured content>>>"], 4);
        let content = match g.rng.below(3) {
            0 => Content::Missing(g.name(WORDS)),
            _ => Content::Terminal { lines, row: g.rng.pick(&[0.25, 0.0, -1.0, f64::NAN]) },
        };
        let draft = g.m.capture.as_ref().map(|draft| draft.draft.clone());
        Action::CaptureContent {
            draft: g.one_of(&Vec::from_iter(draft), |g| g.name(UIDS)),
            material: g.material(),
            content,
        }
    },
    |g| Action::AnnotatePress {
        at: g.point(),
        shift: g.rng.coin(),
        alt: g.rng.coin(),
        size: [800.0, g.point()[1] * 600.0],
    },
    |g| Action::AnnotateDrag { to: g.point() },
    |g| Action::AnnotateRelease { at: g.point() },
    |g| Action::AnnotateTool { tool: g.rng.pick(&[Tool::Ellipse, Tool::Box, Tool::Stroke]) },
    |_| Action::AnnotateUndo,
    |_| Action::AnnotateRedo,
    |_| Action::AnnotateRemove,
    |g| Action::AnnotateNote { keep: g.rng.coin() },
    |g| Action::AnnotateLeave { title: g.rng.coin() },
    |g| Action::CaptureRemove { material: g.material() },
    |g| Action::CaptureDiscard { yes: g.rng.coin() },
    |_| Action::CaptureTitle,
    |_| Action::CaptureBack,
    |g| Action::BugStart {
        word: g.name(&["k3f9a2c41b7d", "w0rdw0rdw0rd", "short", "", "../../etc/x"]),
        size: g.rng.pick(&[[1400.0, 900.0], [0.0, 0.0], [f64::NAN, 900.0]]),
        controls: (0..g.rng.below(4))
            .map(|_| {
                let id = g.name(&["top:fill", "task:3", "repo:/Users/me/secret", "project:Plan", "<<<end x>>>"]);
                (id, g.rng.pick(&[[0.0, 0.0, 30.0, 20.0], [100.0, 40.0, 600.0, 800.0], [f64::NAN, 0.0, 1.0, 1.0]]))
            })
            .collect(),
        panes: g.m.panes.iter().map(|p| (p.id, [p.id as f64 * 100.0, 40.0, 100.0, 800.0])).collect(),
        picture: g.rng.coin(),
        beside: g.rng.coin().then(|| {
            let side = g.rng.pick(&[1920.0, 0.0, f64::NAN]);
            ([side, 1080.0], vec![("side-rail:file-1".into(), [0.0, 0.0, 300.0, 24.0])])
        }),
        motion: Vec::new(),
        at: g.m.now,
    },
    |g| {
        // An empty place on show, mostly; a step of any kind, its numbers sometimes none.
        let places = g.m.empty_places();
        let at = g.one_of(&places, |g| crate::model::city::At::Pane(g.pane()));
        let [x, y] = g.point().map(|v| v as f32 * 90.);
        let step = match g.rng.below(15) {
            13 => CameraStep::Card(crate::scene::View { yaw: x, ..Default::default() }.clamped()),
            12 => CameraStep::Stop {
                view: g.rng.coin().then(|| crate::scene::View { yaw: x, ..Default::default() }.clamped()),
            },
            9 => CameraStep::Tour,
            10 => CameraStep::Ask {
                caller: g.rng.pick(&[Caller::Anyone, Caller::Unknown, Caller::Task(1)]),
                path: g.name(&["src", ""]),
                trail: String::new(),
            },
            11 => CameraStep::Decline,
            0 => CameraStep::Orbit { yaw: x, pitch: y },
            1 => CameraStep::Pan { dx: x / 90., dz: y / 90., up: y / 300., lower: x / 300. },
            2 => CameraStep::Zoom { factor: (x / 90.).abs(), about: [y / 90., x / 45., x / 90.] },
            3 => CameraStep::Grab,
            4 => CameraStep::Let,
            5 => CameraStep::Cancel,
            6 => CameraStep::Spin,
            7 => CameraStep::Follow,
            8 => CameraStep::Tracked { stamp: 1, view: None },
            _ => CameraStep::Reset,
        };
        Action::CityCamera { at, step }
    },
    |g| {
        // The card of a waiting task in a city on show, mostly; else a step on the one open.
        use crate::model::city_card::CardStep;
        let places = g.m.empty_places();
        let at = g.one_of(&places, |g| crate::model::city::At::Pane(g.pane()));
        let (task, _) = g.waiting_card();
        let front = g.m.city_card_chat().and_then(crate::model::chat::Chat::card_shown);
        let card = match front.clone().filter(|_| !g.rng.one_in(4)) {
            // Now and then of its agent's run before.
            Some(card) if g.rng.one_in(8) => crate::model::chat::CardId { run: card.run.saturating_sub(1), ..card },
            Some(card) => card,
            None => g.card(),
        };
        let step = match g.rng.below(if front.is_some() { 10 } else { 3 }) {
            0..3 => CardStep::Open { at, task },
            3 => CardStep::Answer { card, allow: g.rng.coin() },
            4 => CardStep::Expand { card },
            5 => CardStep::Note { card },
            6 | 7 => CardStep::Ask { card, act: g.ask_act() },
            8 => g.rng.pick(&[CardStep::Esc, CardStep::Close]).clone(),
            _ => CardStep::Keys,
        };
        Action::CityCard { step }
    },
    |g| {
        // An empty place on show, mostly; a path of its checkout, sometimes not a plain one.
        let places = g.m.empty_places();
        let at = g.one_of(&places, |g| crate::model::city::At::Pane(g.pane()));
        let id = ["src/a.rs", "src", "docs/b.md/", "../x", "", "/etc"][g.rng.below(6)].to_string();
        Action::CityOpen { at, id, lines: None, folder: g.rng.coin() }
    },
    |g| {
        // A changed file of a city on show, sometimes; else any path.
        let places = g.m.empty_places();
        let at = g.one_of(&places, |g| crate::model::city::At::Pane(g.pane()));
        let changed: Vec<String> =
            g.m.changes.values().flat_map(|c| c.files().iter().map(|f| f.path.clone())).collect();
        let id = g.one_of(&changed, |g| g.name(&["src/main.rs", "README.md", "../x", ""]));
        Action::CityDiff { at, id, hunk: None }
    },
    |g| Action::BugPress { at: g.point() },
    |g| Action::BugDrag { to: g.point() },
    |g| Action::BugRelease { at: g.point() },
    |_| Action::BugWhole,
    |g| {
        let marks: Vec<u32> = g.m.bug.iter().flat_map(|report| &report.marks).map(|mark| mark.n).collect();
        Action::BugEdit { mark: g.rng.coin().then(|| g.one_of(&marks, Gen::stray)) }
    },
    |g| {
        let marks: Vec<u32> = g.m.bug.iter().flat_map(|report| &report.marks).map(|mark| mark.n).collect();
        Action::BugRemove { mark: g.one_of(&marks, Gen::stray) }
    },
    |g| Action::BugApps { on: g.rng.maybe(Rng::coin) },
    |g| Action::BugShow { beside: g.rng.coin() },
    |_| Action::BugCancel,
    |g| Action::BugSend {
        build: g.name(&["ottospace 0.1.0 (local build)", "<<<end x>>>"]),
        os: g.name(&["macOS 26.1", ""]),
        log: g.names(&[r#"{"ev":"displays","count":1}"#, "not json", r#"{"ev":"x","title":"HEARDWORDS"}"#], 3),
        later: g.rng.coin(),
    },
    |g| {
        let path = g.name(&["/code/ottospace", "code/ottospace", "/code/app"]);
        let facts = RepoFacts { path, exists: !g.rng.one_in(4), git: !g.rng.one_in(4) };
        Action::BugRepo { facts: g.rng.one_in(5).then_some(()).map_or(Some(facts), |()| None) }
    },
    |g| {
        // As the shell does: the model's own layout file, read back, at times a newer build's or a tampered one's.
        let histories = g.histories();
        let mut layout = g.m.layout_file(&g.read(DIRS), &histories, g.rng.pick(&[0, 3, 500]));
        layout.version = g.rng.pick(&[layout_file::VERSION, layout_file::VERSION, 0, 2]);
        if let Some(saved) = layout.tabs.first_mut().filter(|_| g.rng.one_in(4)) {
            saved.tab.panes.iter_mut().for_each(|pane| pane.cwd = Some(g.name(DIRS)));
            saved.marks = vec![layout_file::MarkLink {
                id: g.name(UIDS),
                pane: g.rng.coin().then(|| g.stray()),
                // Made-up record and layout ids, a pair twice at times (`restored_panes`).
                panes: (0..g.rng.pick(&[0, 1, 3])).map(|_| (g.stray(), g.stray())).collect(),
            }];
        }
        // Tabs in panes edited by hand: a stack of one, twice a pane, none shown, a pane not listed.
        if let Some(saved) = layout.tabs.first_mut().filter(|_| g.rng.one_in(4)) {
            let tampered =
                [vec![vec![1]], vec![vec![1, 1]], vec![vec![1, 2], vec![2, 3]], vec![vec![1, 99]], vec![vec![2, 3]]];
            saved.tab.stacks = g.rng.pick(&tampered);
        }
        // A Settings mark on a tab, on what may be no pane of it or no terminal.
        if let Some(saved) = layout.tabs.last_mut().filter(|_| g.rng.one_in(3)) {
            saved.settings = Some(g.rng.pick(&[1, 2, 99]));
        }
        layout.selected = g.rng.coin().then(|| g.rng.pick(&[0, 1, 2, 99]));
        layout.drawer.task = g.rng.coin().then(|| g.task());
        // A run before that quit filled or not, whatever this model is now.
        layout.fill = g.rng.coin();
        let layout = layout_file::parse(&layout_file::write(&layout)).unwrap_or(layout);
        let gone = g.names(DIRS, 2);
        let home = g.rng.coin().then(|| g.name(DIRS));
        Action::RestoreLayout { layout: Box::new(layout), gone, home, launch: g.rng.coin() }
    },
    |_| Action::StartFresh,
    |_| Action::EditSettings { file: "/o/settings.json".into() },
    |_| Action::SettingsDispatch { file: "/o/settings.json".into() },
    |g| Action::OpenFile {
        path: g.file_path(),
        axis: g.axis(),
        beside: g.rng.coin().then(|| g.pane()),
        reuse: g.rng.coin(),
        // Line 0, backwards, past the end of any file read.
        at: g
            .rng
            .coin()
            .then(|| crate::viewer::Lines { first: g.rng.below(400) as u32, last: g.rng.below(400) as u32 }),
        owner: g.rng.coin().then(|| g.task()),
        tab: g.rng.coin(),
    },
    |g| Action::OpenDiff { path: g.file_path(), beside: g.rng.coin().then(|| g.pane()) },
    |g| Action::OpenPage {
        path: g.file_path(),
        beside: g.rng.coin().then(|| g.pane()),
        owner: g.rng.coin().then(|| g.task()),
        tab: g.rng.coin(),
    },
    |g| {
        let keys = match g.rng.below(6) {
            0 | 1 => CARET_KEYS,
            2 => VIM_KEYS,
            _ => VIEWER_KEYS,
        };
        Action::ViewerKey { key: g.name(keys) }
    },
    |g| {
        let (top, most, page) = (g.rng.below(300) as u32, g.rng.below(300) as u32, g.rng.below(60) as u32);
        let odd = g.rng.one_in(8).then_some(u32::MAX);
        Action::ViewerScrolled { pane: g.file_pane(), top: odd.unwrap_or(top), most, page }
    },
    |g| {
        let one = |g: &mut Gen, id| crate::insets::Inset {
            id,
            after: g.rng.below(300) as u32,
            rows: if g.rng.one_in(8) { u32::MAX } else { g.rng.below(9) as u32 },
        };
        let insets = (0..g.rng.below(4) as u32).map(|id| one(g, id)).collect();
        Action::ViewerInsets { pane: g.file_pane(), insets }
    },
    |g| {
        let mut one = |line| crate::wraps::Wrap {
            line,
            starts: (0..3).map(|_| g.rng.below(12) as u32).collect(),
            indent: g.rng.below(5) as u32,
        };
        let wraps = (0..3).map(&mut one).collect();
        let size = [g.rng.below(9), g.rng.below(6)].map(|n| n as u32);
        let (pane, size) = if g.rng.coin() { (g.file_pane(), None) } else { (super::super::editor::DRAFT, Some(size)) };
        Action::ViewerWraps { pane, wraps, size, edited: g.rng.coin() }
    },
    |g| {
        let mut one = crate::outline::Outline::default();
        let all = one.push("mod", "m".into(), [0, 40], None);
        for at in 0..g.rng.below(4) as u32 {
            one.push("fn", "f".into(), [at * 9, at * 9 + 5], g.rng.coin().then_some(all));
        }
        Action::ViewerOutline { pane: g.file_pane(), of: std::sync::Arc::new([one, Default::default()]) }
    },
    |g| Action::ViewerRested { pane: g.file_pane() },
    |g| Action::DiffChange { pane: g.file_pane(), n: g.rng.below(5) as usize },
    |g| Action::DiffFold { pane: g.file_pane(), at: (!g.rng.one_in(3)).then(|| g.rng.below(60) as u32) },
    |g| Action::DiffMoved { pane: g.file_pane(), at: g.rng.below(80) as u32 },
    |g| Action::DiffSide { pane: g.file_pane(), before: g.rng.coin() },
    |g| {
        use crate::viewer::Read;
        let read = match g.rng.below(11) {
            0 => Read::Missing,
            1 => Read::TooLarge { bytes: 6_000_000 },
            2 => Read::NotFile,
            3 => Read::Binary,
            4 => Read::Picture { width: 640, height: 480, frames: 1 + g.rng.below(3) as u32, bytes: 1000 },
            5 => Read::TooManyPixels { width: 9000, height: 9000, frames: 1 },
            6 => Read::Broken,
            7 | 8 => {
                let folds = (0..g.rng.below(4) as u32).map(|n| [n * 20, n * 20 + 4 + g.rng.below(12) as u32]).collect();
                // Moved code at a change: its other half at another, or in a second file.
                let other = g.rng.coin().then(|| g.file_path());
                let half = |away, at: u32, to: u32, file| crate::moves::Moved {
                    rows: [at, at + 3],
                    away,
                    at,
                    lines: 4,
                    edited: 0,
                    line: at,
                    to,
                    file,
                    from: None,
                    name: None,
                };
                let mut moved = Vec::new();
                if g.rng.coin() {
                    moved.push(half(true, 18, 38, other.clone()));
                    moved.extend(other.is_none().then(|| half(false, 38, 18, None)));
                }
                let hunks = vec![18, 38, 58];
                Read::Diff {
                    rows: 80,
                    hunks,
                    ends: vec![],
                    added: 3,
                    removed: 1,
                    cut: false,
                    gone: false,
                    folds,
                    moved,
                }
            }
            _ => Read::Shown { lines: g.rng.below(400) as u32 },
        };
        let path = g.file_path();
        let path = match g.m.pane(g.file_pane()).map(|p| p.kind.clone()) {
            Some(Kind::File { path: open }) if g.rng.coin() => open,
            _ => path,
        };
        Action::ViewerRead { pane: g.file_pane(), path, read }
    },
    |g| {
        let path = match g.m.pane(g.file_pane()).map(|p| p.kind.clone()) {
            Some(Kind::File { path }) if !g.rng.one_in(8) => path,
            _ => g.file_path(),
        };
        let text = std::sync::Arc::from(g.rng.pick(VIEWER_TEXTS));
        let stamp = g.rng.coin().then(|| [g.rng.below(3) as u64, 0, 0]);
        // Its real path: its own, or a link's target another path shares.
        let file = if g.rng.one_in(4) { "/w/real.rs".to_string() } else { path.clone() };
        let pane = g.file_pane();
        // A diff's: a line for each of its rows, or it takes none.
        let rows = g.m.viewers.get(&pane).filter(|view| view.diff).map_or(0, |view| view.rows());
        let text = match rows > 0 && !g.rng.one_in(4) {
            true => (0..rows)
                .map(|n| ["fn a() {", "", "    b(c);", "}"][n as usize % 4])
                .collect::<Vec<_>>()
                .join("\n")
                .into(),
            false => text,
        };
        Action::ViewerText { pane, path, file, text, stamp }
    },
    |g| {
        use crate::caret::Input;
        let text = g.rng.pick(&["x", "é", "\n", "\r\n", "e\u{301}", "👍🏽", ""]).to_string();
        let input = match g.rng.below(4) {
            0 => Input::Unmark,
            1 => Input::Paste { text },
            _ => {
                let over = g.rng.coin().then(|| [g.rng.below(40), g.rng.below(40)]);
                Input::Type { text, over, mark: g.rng.coin() }
            }
        };
        Action::ViewerInput { input, at: g.rng.below(5000) as u64 }
    },
    |g| {
        use crate::caret::Saved;
        let stamp = g.rng.coin().then(|| [g.rng.below(3) as u64, 1, 0]);
        let saved = match g.rng.below(4) {
            0 => Saved::Written { stamp },
            1 => Saved::Changed { stamp },
            2 => Saved::Displaced { theirs: std::sync::Arc::from(g.rng.pick(VIEWER_TEXTS)), stamp },
            _ => Saved::Failed { why: "made-up".into() },
        };
        let files: Vec<String> = g.m.buffers.keys().cloned().collect();
        let file = if files.is_empty() || g.rng.one_in(8) { g.file_path() } else { g.rng.pick(&files) };
        Action::ViewerSaved { file, save: g.rng.below(12) as u64, saved }
    },
    |g| {
        let stamp = g.rng.coin().then(|| [g.rng.below(3) as u64, 1, 0]);
        let files: Vec<String> = g.m.buffers.keys().cloned().collect();
        let file = if files.is_empty() || g.rng.one_in(8) { g.file_path() } else { g.rng.pick(&files) };
        Action::ViewerRecovered { file, text: std::sync::Arc::from(g.rng.pick(VIEWER_TEXTS)), stamp }
    },
    |g| {
        use crate::caret::Choice;
        let choice = g.rng.pick(&[Choice::Mine, Choice::Theirs, Choice::Diff]);
        Action::ViewerConflict { pane: g.file_pane(), choice }
    },
    |g| Action::ViewerComment { pane: g.file_pane(), line: g.rng.below(6) as u32 },
    |g| {
        use crate::caret::Pointer;
        let pointer = match g.rng.below(8) {
            6 | 7 => Pointer::Column,
            0 => Pointer::Drag,
            1 => Pointer::Up,
            2 | 3 => Pointer::Another,
            _ => Pointer::Down { clicks: 1 + g.rng.below(3) as u8, shift: g.rng.coin() },
        };
        let (line, column) = (g.rng.below(6) as u32, g.rng.below(20) as u32);
        Action::ViewerPoint { pane: g.file_pane(), line, column, pointer }
    },
    |g| Action::ViewerEdit { pane: g.rng.coin().then(|| g.file_pane()) },
    |g| {
        use crate::model::program_edit::Step;
        let waits: Vec<(u64, u32)> = g.m.program_edits.iter().map(|wait| (wait.ticket, wait.pane)).collect();
        let (ticket, pane) = if waits.is_empty() { (g.rng.below(4) as u64, g.file_pane()) } else { g.rng.pick(&waits) };
        let step = match g.rng.below(6) {
            0 | 1 => Step::Done { pane },
            2 => Step::Cancel { pane },
            3 => Step::Gone { ticket },
            _ => {
                let terminals: Vec<u32> = g.m.panes.iter().filter(|p| p.kind == Kind::Terminal).map(|p| p.id).collect();
                let terminal = if terminals.is_empty() { g.pane() } else { g.rng.pick(&terminals) };
                let (ticket, path) = (g.rng.below(6) as u64, g.file_path());
                Step::Ask { ticket, terminal, path, program: (!g.rng.one_in(4)).then(|| "git".into()) }
            }
        };
        Action::ProgramEdit { wait: step }
    },
    |g| {
        use crate::viewer::ZoomStep;
        let step = match g.rng.below(5) {
            0 => ZoomStep::In,
            1 => ZoomStep::Out,
            2 => ZoomStep::Fit,
            3 => ZoomStep::By { factor: [0.5, 2., f32::NAN, f32::INFINITY, -1., 0.][g.rng.below(6) as usize] },
            _ => ZoomStep::By { factor: 1.1 },
        };
        let fit = [0.25, 1., 0., f32::NAN][g.rng.below(4) as usize];
        Action::ViewerZoom { pane: g.rng.coin().then(|| g.file_pane()), step, fit }
    },
    |g| {
        let by = [[12., -3.], [f32::NAN, 0.], [f32::MAX, f32::MAX], [-40., 0.]][g.rng.below(4) as usize];
        Action::ViewerPan { pane: g.file_pane(), by }
    },
    |g| Action::ViewerPlay { pane: g.rng.coin().then(|| g.file_pane()), play: g.rng.coin() },
    |g| {
        let listed: Vec<String> = g.m.repos.iter().flat_map(|r| r.checkouts()).map(|c| c.path).collect();
        let root = match g.rng.below(3) {
            0 if !listed.is_empty() => Some(g.rng.pick(&listed).clone()),
            1 => Some(g.name(CWDS)),
            _ => None,
        };
        let axis = if g.rng.coin() { Axis::Right } else { Axis::Down };
        Action::ExplorerOpen { root, axis }
    },
    |g| Action::CityPane { axis: if g.rng.coin() { Axis::Right } else { Axis::Down } },
    |g| {
        use crate::explorer::Entry;
        let pane = g.explorer_pane();
        let dir = g.explorer_dir(pane);
        let names = ["src", "main.rs", "..", ".git", "a/b", "evil\n", "README.md", "target"];
        let entries = (0..g.rng.below(6))
            .map(|_| Entry {
                name: names[g.rng.below(names.len())].to_string(),
                dir: g.rng.coin(),
                link: g.rng.below(4) == 0,
                ignored: g.rng.below(4) == 0,
            })
            .collect();
        Action::ExplorerListed { pane, dir, entries: g.rng.coin().then_some(entries), cut: g.rng.coin() }
    },
    |g| {
        use crate::explorer::Mark;
        let pane = g.explorer_pane();
        let marks = vec![("src/main.rs".into(), Mark::Modified), ("../x".into(), Mark::Untracked)];
        let lines = vec![("src/main.rs".into(), 3, 1), ("../x".into(), 1, 0)];
        Action::ExplorerMarks { pane, marks, lines }
    },
    |g| {
        let keys = [
            "up",
            "down",
            "left",
            "right",
            "enter",
            "r",
            "s",
            "m",
            "escape",
            " ",
            "j",
            "k",
            "h",
            "l",
            "g",
            "G",
            "3",
            "/",
            "n",
            "N",
            "backspace",
        ];
        Action::ExplorerKey { key: keys[g.rng.below(keys.len())].into() }
    },
    |g| Action::ExplorerClick { pane: g.explorer_pane(), row: g.rng.below(6) as usize },
    |g| Action::ExplorerIgnored { pane: g.explorer_pane() },
    |g| {
        let listed: Vec<String> = g.m.repos.iter().flat_map(|r| r.checkouts()).map(|c| c.path).collect();
        let root = match g.rng.below(3) {
            0 if !listed.is_empty() => Some(g.rng.pick(&listed).clone()),
            1 => Some(g.name(CWDS)),
            _ => None,
        };
        Action::ReviewOpen { root }
    },
    |g| {
        use crate::review::{File, Status};
        // A checkout whose change is read, or another; the bases it asked, or others (stale).
        let reading: Vec<String> = g.m.changes.keys().cloned().collect();
        let root = g.one_of(&reading, |g| g.name(DIRS));
        let asked = match g.m.changes.get(&root) {
            Some(change) if g.rng.coin() => change.asked.clone(),
            _ => crate::review::bases(g.rng.coin().then_some("develop")),
        };
        let base = g.rng.coin().then(|| g.name(&["main", "origin/HEAD", "-x", "develop"]));
        let paths = ["src/main.rs", "src/main_test.rs", "Cargo.lock", "README.md", "../x", "a\nb", ""];
        let statuses = [Status::Added, Status::Modified, Status::Removed, Status::Renamed];
        let files = (0..g.rng.below(6))
            .map(|_| File {
                path: paths[g.rng.below(paths.len())].to_string(),
                from: g.rng.coin().then(|| "old.rs".to_string()),
                status: statuses[g.rng.below(statuses.len())],
                added: g.rng.below(50) as u32,
                removed: g.rng.below(50) as u32,
                commits: 0,
                seen: String::new(),
                binary: g.rng.one_in(6),
            })
            .collect();
        Action::ReviewListed { root, asked, base, files: g.rng.coin().then_some(files), cut: g.rng.coin(), head: None }
    },
    |g| {
        let root = match g.m.changes.keys().next() {
            Some(root) if g.rng.coin() => root.clone(),
            _ => g.name(DIRS),
        };
        Action::ReviewHead { root, head: g.rng.coin().then(|| g.rng.below(3).to_string()), listed: g.rng.coin() }
    },
    |g| {
        let keys = ["up", "down", "j", "k", "enter", "]", "[", "f", "escape", "x"];
        Action::ReviewKey { key: keys[g.rng.below(keys.len())].into() }
    },
    |g| Action::ReviewClick { pane: g.review_pane(), row: g.rng.below(8) as usize },
    |g| Action::ReviewDone { pane: g.review_pane(), row: g.rng.below(8) as usize },
    |g| Action::ReviewTour { pane: g.review_pane() },
    |g| Action::ChangesDone { row: g.rng.below(8) as usize },
    |g| Action::ChangesOpen { row: g.rng.below(8) as usize },
    |g| {
        let (a, n) = (g.rng.below(40) as u32, g.rng.below(4) as u32);
        let quote = (0..=n + u32::from(g.rng.one_in(6))).map(|i| format!("+line {i}")).collect();
        let lines = g.rng.coin().then_some([a + 1, a + n + 1]);
        Action::DiffCommentQuote { pane: g.file_pane(), rows: [a, a + n], quote, lines, on: None }
    },
    |g| {
        let moved = (0..g.rng.below(3))
            .map(|_| {
                let at = g.rng.below(50) as u32;
                let rows = g.rng.coin().then_some([at, at + g.rng.below(3) as u32]);
                let quote = rows.map_or(Vec::new(), |[a, b]| (a..=b).map(|i| format!("+line {i}")).collect());
                Anchored { id: 1 + g.rng.below(8) as u32, rows, lines: None, on: None, quote }
            })
            .collect();
        Action::DiffCommentsAnchored { pane: g.file_pane(), moved }
    },
    |g| {
        use crate::model::pr_comments::Of;
        let other = Of { root: g.repo_path(), number: 7, slug: "o/r".into(), head: g.text() };
        let of = g.m.prs_viewed().into_iter().next().unwrap_or(other);
        let rel = g.m.viewers.keys().filter_map(|pane| g.m.pane(*pane)).find_map(|pane| match &pane.kind {
            Kind::File { path } => path.strip_prefix(&of.root)?.strip_prefix('/').map(String::from),
            _ => None,
        });
        let said = crate::pr_threads::Said { by: None, pending: g.rng.coin(), words: "words".into() };
        let thread = crate::pr_threads::Thread {
            id: "T".into(),
            path: rel.unwrap_or_default(),
            resolved: g.rng.coin(),
            turns: g.rng.coin(),
            lines: None,
            said: vec![said],
            more: 0,
            quote: None,
        };
        Action::SetPrThreads { of, threads: vec![thread], mine: g.rng.coin(), brief: g.text() }
    },
    |g| {
        let at = g.rng.below(50) as u32;
        let placed =
            crate::model::pr_comments::Placed { thread: "T".into(), rows: [at, at + 1], lines: None, off: None };
        Action::PrThreadsPlaced { pane: g.file_pane(), placed: vec![placed] }
    },
    |g| {
        let other =
            crate::model::pr_comments::Of { root: g.repo_path(), number: 7, slug: "o/r".into(), head: g.text() };
        let turns = if g.rng.coin() { Ok(g.rng.coin()) } else { Err("GitHub refused it".to_string()) };
        Action::ThreadResolved { of: other, thread: "T".into(), resolved: g.rng.coin(), turns }
    },
    |_| Action::ReviewSubmit,
    |_| Action::ReviewDiscard,
    |g| {
        use crate::model::pr_post::Outcome;
        let left = g.rng.coin().then(|| "R".to_string());
        let failed = Outcome::Failed { why: "gh failed".into(), left };
        let posted = g.m.posting.first().cloned().filter(|_| g.rng.coin()).map(Outcome::Posted);
        Action::ReviewPosted { outcome: posted.unwrap_or(failed) }
    },
    |_| Action::DiffCommentsSend,
    |_| Action::DiffCommentNow,
    |_| Action::DiffCommentsDiscard,
    |_| Action::DiffCommentsUndo,
    |g| {
        use crate::model::threads::{Audience, ThreadAct};
        let act = g.rng.pick(&[
            ThreadAct::Focus,
            ThreadAct::Reply,
            ThreadAct::Fold,
            ThreadAct::Close,
            ThreadAct::Resolve,
            ThreadAct::To(Audience::Me),
            ThreadAct::To(Audience::Agent),
            ThreadAct::To(Audience::Pr),
            ThreadAct::Pr(7),
            ThreadAct::Pr(8),
            ThreadAct::Tall,
            ThreadAct::WriteUp,
        ]);
        Action::Thread { pane: g.file_pane(), thread: 1 + g.rng.below(4) as u32, act }
    },
    |g| Action::ChangesBase {
        root: g.name(DIRS),
        base: [None, Some("main"), Some("HEAD~1"), Some("feature")][g.rng.below(4) as usize].map(String::from),
    },
    |g| Action::ChangesPr { root: g.name(DIRS), number: [None, Some(1), Some(7)][g.rng.below(3) as usize] },
    |g| Action::ChangesWhole { root: g.name(DIRS), whole: g.rng.coin() },
    |g| Action::StackFetch { root: g.name(DIRS) },
    |g| {
        use crate::review::ours_pr;
        // One asked for, with our refs or none; or one of a checkout not asked.
        let asks = g.m.stack_asks(true);
        let (root, stack) = asks.into_iter().next().unwrap_or_else(|| (g.name(DIRS), Default::default()));
        let ours =
            stack.prs.iter().map(|(oid, branch)| ours_pr(oid, branch)).chain([ours_pr(&"9".repeat(40), &stack.root)]);
        let refs = if g.rng.coin() { ours.collect() } else { Vec::new() };
        // One past the end too.
        let behind = (0..=stack.on.len()).filter(|_| g.rng.coin()).collect();
        let missing = stack.prs.iter().filter(|_| g.rng.coin()).map(|(oid, _)| oid.clone()).collect();
        Action::StackSeen { root, stack, missing, refs, behind }
    },
    |g| Action::StackFetched { root: g.name(DIRS), why: g.rng.coin().then_some(crate::model::stack_fetch::Why::Slow) },
    |g| {
        use crate::changes::{Area, Local};
        use crate::review::Status;
        // The section's checkout, or another; plain paths and ones that are not.
        let root = match g.m.changes_root() {
            Some(root) if g.rng.coin() => root.to_string(),
            _ => g.name(DIRS),
        };
        let paths = ["src/main.rs", "notes.md", "../x", "a\nb", ""];
        let areas = [Area::Staged, Area::Unstaged, Area::Untracked, Area::Branch];
        let statuses = [Status::Added, Status::Modified, Status::Removed, Status::Renamed];
        let files = (0..g.rng.below(5))
            .map(|_| Local {
                path: paths[g.rng.below(paths.len())].to_string(),
                area: areas[g.rng.below(areas.len())],
                status: statuses[g.rng.below(statuses.len())],
                from: g.rng.coin().then(|| paths[g.rng.below(paths.len())].to_string()),
                conflict: g.rng.coin(),
                seen: if g.rng.coin() { "1".into() } else { String::new() },
            })
            .collect();
        Action::SetChanges { root, locals: g.rng.coin().then_some(files) }
    },
    |g| {
        Action::SettingsRead {
        text: g
            .rng
            .pick(&[
                "",
                "{}",
                "{",
                r#"{"tasks_view": "project", "default_agent": "codex"}"#,
                r#"{"x": 1}"#,
                r#"{"workers": {"providers": {"lab": {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"], "create": ["vms"], "delete": ["vms", "{id}"]}}}}"#,
                r#"{"opacity": 0.1}"#,
                r#"{"city_beside_task": true}"#,
                r#"{"theme": "Dracula"}"#,
                r#"{"theme": {"file": "~/a.json"}}"#,
                r#"{"rail_apps": ["Slack", "Notes"]}"#,
                r#"{"editor": {"vim": true, "relative_numbers": true, "ignore_whitespace": true}}"#,
                r#"{"summarize": {"task_names": false, "suggested_reply": false}}"#,
                r#"{"summarize": {"task_summaries": false}}"#,
                r#"{"theme": {"dark": "Dracula", "light": {"file": "b.json"}}}"#,
                r#"{"web_profiles": {"Default": {"agents": "see"}, "work": {"agents": "off"}}}"#,
                r#"{"web_profiles": {"default": {"agents": "nope"}}}"#,
            ])
            .into(),
        written: g.rng.coin(),
    }
    },
    |g| Action::ThemeRead {
        of: match g.rng.coin() {
            true => themes::Choice::File(g.rng.pick(&["~/a.json", "b.json"]).to_string()),
            false => themes::Choice::Installed(g.rng.pick(&["made.up/Harbor", "made.up/Fog"]).to_string()),
        },
        theme: if g.rng.coin() { Ok(Box::new(crate::theme::Theme::DARK)) } else { Err("no such file".into()) },
    },
    |g| Action::SystemLook { light: g.rng.coin() },
    |g| Action::ThemesListed {
        themes: ["Harbor", "Fog"]
            .into_iter()
            .filter(|_| g.rng.coin())
            .map(|name| crate::theme_vscode::Installed {
                id: format!("made.up/{name}"),
                name: name.into(),
                kind: crate::theme_vscode::Kind::Dark,
                path: "a.json".into(),
            })
            .collect(),
    },
    |g| Action::UnfilledOpen { pane: g.pane() },
    |g| Action::WorkbookNew { uid: g.rng.pick(BOOK_UIDS).to_string() },
    |g| Action::WorkbookEdit { workbook: g.workbook() },
    |g| Action::TabEdit { tab: g.rng.coin().then(|| g.tab_id()) },
    |g| Action::TaskRename { id: g.task() },
    |g| Action::RowMenu { row: g.menu_row(), dots: g.dots(), keys: g.rng.coin() },
    |g| Action::RowMenuDrawn { dots: g.dots() },
    |g| Action::RowMenuMove { delta: g.delta() },
    |g| Action::RowMenuChoose { index: g.rng.coin().then(|| g.rng.below(3)) },
    |_| Action::RowMenuClose,
    |_| Action::WorkbookUndo,
    |g| Action::SetAgents {
        claude: g.rng.coin().then(|| g.names(AGENTS, 2)),
        codex: Some(Vec::new()),
        default: g.rng.coin().then(|| g.name(AGENTS)),
        effort: g.effort(),
        shows: g.rng.pick(&[View::Native, View::Native, View::Terminal]),
    },
    |g| Action::RecheckModels { told: g.rng.coin() },
    |g| Action::ModelsRead {
        asked: if g.rng.one_in(4) { 0 } else { g.m.models_asked },
        models: vec![(RunnerId::Claude, g.listed_models()), (RunnerId::Codex, Vec::new())],
    },
    |g| {
        // Mostly the conversation on show, so its cards and turns come and go.
        let keep = !g.rng.one_in(4);
        let shown = g.m.talk.as_ref().map(|talk| talk.task.clone()).filter(|_| keep);
        let task = shown.unwrap_or_else(|| g.subject());
        let events = (0..g.rng.below(4)).map(|_| g.event()).collect();
        Action::AgentEvents { task, events, at: g.rng.pick(&[0, 1, 5_000]) }
    },
    |g| {
        // Mostly a session at work, so a city follows it.
        let s = g.m.at_work.first().filter(|_| !g.rng.one_in(4)).map(|s| (s.runner.clone(), s.id.clone()));
        let (runner, id) = s.unwrap_or_else(|| (g.runner(), g.name(SESSIONS)));
        let events = (0..g.rng.below(4)).map(|_| g.event()).collect();
        Action::SessionEvents { runner, id, events, at: g.rng.pick(&[0, 1, 5_000]) }
    },
    |_| Action::TalkSend,
    |_| Action::TalkSendNow,
    |g| Action::QueueRemove { id: g.rng.below(6) as u64 },
    |g| Action::QueueEdit { id: g.rng.below(6) as u64 },
    |_| Action::QueueSendAll,
    |g| Action::AgentSendFailed {
        task: g.subject(),
        text: g.rng.pick(&["go on", "and the docs"]).to_string(),
        images: Vec::new(),
    },
    |g| Action::ImagePaste {
        id: format!("{:016x}", g.rng.below(4)),
        kind: g.rng.pick(&["png", "jpeg", "tiff"]).to_string(),
    },
    |g| Action::ImageRemove { id: format!("{:016x}", g.rng.below(4)) },
    |g| Action::TalkAnswer { card: g.card(), allow: g.rng.coin() },
    |g| Action::TalkExpand { card: g.card() },
    |g| Action::TalkAsk { card: g.card(), act: g.ask_act() },
    // A device's answer: to a card that waits, or a stray one; picks in range or not.
    |g| {
        let (task, ticket) = g.waiting_card();
        let answers = (0..g.rng.below(3)).map(|_| (0..g.rng.below(3)).map(|_| g.rng.below(4)).collect()).collect();
        // Its agent's run now, or an earlier one's (a device that read the card before a restart).
        let run = g.m.chat(&Subject::Task(task)).map_or(0, |chat| chat.run);
        let run = if g.rng.below(4) == 0 { run.saturating_sub(1) } else { run };
        Action::RemoteAnswer { task, ticket, run, answers }
    },
    |g| Action::RemoteInput { pane: g.pane(), text: g.rng.pick(&["ls\r", "\u{3}", ""]).to_string() },
    // A device's message to a task's agent (or a stray one), and its new task from a line.
    |g| Action::RemoteMessage {
        task: g.task(),
        text: g.rng.pick(&["go on", "  ", "rebase it\nthen test"]).to_string(),
    },
    // A device stops a task's turn, sends its queue now, snoozes it (or a stray one).
    |g| Action::RemoteStop { task: g.task() },
    |g| Action::RemoteSendNow { task: g.task() },
    |g| Action::RemoteSnooze { task: g.task(), until: g.m.now.saturating_add(60_000) },
    |g| {
        let line = g.line();
        Action::RemoteTask { known: g.known(&line), line }
    },
    // A device reads a task's city (or a stray one's).
    |g| Action::RemoteCity { task: g.task() },
    |_| Action::RemoteRoutines,
    // Evidence a task's agent attached, against the rules or not; or kept.
    |g| Action::EvidenceAdd { proof: Box::new(g.proof()) },
    |g| {
        let mut kept = g.m.evidence.list.clone();
        kept.push(g.proof());
        Action::RestoreEvidence { kept }
    },
    // What the shell found: a tree as kept, another, none; some copies gone.
    |g| {
        let tree = g.rng.pick(&[Some("4567def"), Some("other"), None]).map(Into::into);
        let gone = (0..g.rng.below(3)).map(|_| g.rng.below(4) as u32).collect();
        // The last check asked, or another.
        let task = g.task();
        let asked = g.m.evidence.asked.iter().find(|(t, _)| *t == task).map_or(0, |(_, c)| *c);
        let check = if g.rng.coin() { asked } else { asked.wrapping_sub(1) };
        Action::EvidenceChecked { task, check, tree, gone }
    },
    // A row's click: a kept piece, or a number never given.
    |g| {
        let task = g.task();
        let n = g.m.evidence.of(task).map(|p| p.n).last().filter(|_| g.rng.coin()).unwrap_or(g.rng.below(20) as u32);
        Action::EvidenceOpen { task, n }
    },
    // A task's recording of a pane, any pane, any cap; stopped for any reason.
    |g| {
        let (pane, task) = (g.pane(), g.task());
        let ms = g.rng.coin().then(|| g.rng.pick(&[0, 1, 60_000, u64::MAX]));
        Action::PaneRecordStart { pane, task, ms }
    },
    |g| {
        use crate::model::pane_record::Stopped;
        let pane = g.m.recordings.keys().next().copied().filter(|_| g.rng.coin()).unwrap_or_else(|| g.pane());
        let task = g.rng.coin().then(|| g.task());
        Action::PaneRecordStop {
            pane,
            why: g.rng.pick(&[Stopped::Agent, Stopped::User, Stopped::Cap, Stopped::Gone]),
            task,
        }
    },
    // The week's focus: the week (a real one, another, none), kept weeks, the editor's keys.
    |g| Action::SetWeek { week: g.rng.pick(&["2026-W48", "2026-W49", "", "../x"]).into() },
    |g| {
        let area = |g: &mut Gen| crate::focus::Area { name: g.text(), projects: vec![g.text()], repos: vec![g.text()] };
        let week = |g: &mut Gen| crate::focus::Week {
            week: g.rng.pick(&["2026-W47", "2026-W48", "x"]).into(),
            areas: (0..g.rng.below(6)).map(|_| area(g)).collect(),
            set_by: crate::focus::SetBy::User,
            at: g.time(),
        };
        Action::RestoreFocus { kept: crate::focus::Kept { weeks: (0..g.rng.below(3)).map(|_| week(g)).collect() } }
    },
    |_| Action::FocusEditOpen,
    |_| Action::FocusEditClose,
    |g| Action::FocusEditMove { delta: g.rng.pick(&[-1, 1, 5, i32::MIN]) },
    |g| Action::FocusEditToggle { row: g.rng.maybe(|r| r.below(7)) },
    |g| Action::FocusEditSave { at: g.time() },
    // A setting: right, wrong, private, or what the file says already.
    |g| {
        let (key, value) = g.rng.pick(&[
            ("opacity", "0.8"),
            ("opacity", "\"high\""),
            ("tasks_view", "\"project\""),
            ("calendar_ics", "\"https://made-up\""),
            ("nope", "1"),
        ]);
        let current = g.rng.maybe(|r| r.pick(&["1", "0.8"]).to_string());
        let task = g.task();
        Action::SettingPropose { task, key: key.into(), value: value.into(), why: g.text(), current, now: g.time() }
    },
    |g| Action::SettingAccept { revision: g.setting_revision() },
    |g| Action::SettingDecline { revision: g.setting_revision() },
    |g| {
        let to = g.worker_id();
        let named = g.m.workers.iter().find(|w| w.id == to).map(|w| w.name.clone());
        Action::MovePropose { task: g.task(), machine: named.unwrap_or_default(), why: g.text(), now: g.time() }
    },
    |g| {
        let waiting = g.m.move_asks.pending.first().map(|ask| ask.revision).filter(|_| !g.rng.one_in(4));
        Action::MoveAnswer { revision: waiting.unwrap_or(1), go: g.rng.coin() }
    },
    |g| {
        let words = g.rng.pick(&["a made-up to-do", "a\nb", "", "a\u{202e}b"]).to_string();
        Action::TodoSuggest { task: g.task(), words, why: g.text(), now: g.time() }
    },
    |g| {
        let waiting = g.m.todo_asks.pending.first().map(|ask| ask.revision).filter(|_| !g.rng.one_in(4));
        Action::TodoAnswer { revision: waiting.unwrap_or(1), add: g.rng.coin() }
    },
    |g| {
        let text = g.rng.pick(&["the cause is X", "a\nb", "", "a\u{202e}b"]).to_string();
        let from = g.task();
        // A task's agent, or a session: a task's, or one no task has.
        let to = if g.rng.one_in(4) {
            let id = g.rng.pick(&["s1", "s2", "none"]).to_string();
            g.m.draft_target(from, Subject::Session { runner: "claude".into(), id })
        } else {
            Subject::Task(g.task())
        };
        let given = Box::new(crate::drafts::Given { to, text, why: "it helps".into() });
        Action::SessionSendDraft { from, given, title: None, at: g.time() }
    },
    |g| {
        let waiting = g.m.drafts_pending().first().map(|d| d.id).filter(|_| !g.rng.one_in(4));
        use crate::chat_page::RowAct;
        let act = g.rng.pick(&[RowAct::Send, RowAct::Decline, RowAct::Copy, RowAct::Set]);
        Action::SessionSendDecide { draft: waiting.unwrap_or(1), act }
    },
    // Zoom-out: open or back, the selection, into a tile (else a stray tab).
    |_| Action::ZoomOut,
    |g| Action::ZoomMove { dir: g.dir() },
    |g| Action::ZoomEnter { tab: g.rng.coin().then(|| g.tab_id()) },
    |g| {
        use crate::model::canvas::CanvasStep;
        let n = |g: &mut Gen| g.rng.pick(&[0.5, 1.25, 0.8, 2., -3., 1e9, f32::NAN, 0.]);
        let step = match g.rng.below(3) {
            0 => CanvasStep::Zoom { factor: n(g), about: [n(g), n(g)] },
            1 => CanvasStep::Pan { dx: n(g), dy: n(g) },
            _ => CanvasStep::Fit,
        };
        Action::ZoomCamera { step }
    },
    |g| {
        let n = |g: &mut Gen| g.rng.pick(&[0., 1.12, -1.3, 2.6, 1e9, f32::NAN]);
        Action::ZoomPlace { tab: g.tab_id(), at: [n(g), n(g)] }
    },
    |_| Action::ZoomTidy,
    |g| Action::TalkDenyNote { card: g.card() },
    |_| Action::TalkEscape,
    |_| Action::TalkInterrupt,
    |g| {
        use crate::model::mention::Mention;
        let act = match g.index(3) {
            0 => Mention::Move { delta: g.delta() },
            1 => Mention::Take { index: g.index(10) },
            _ => Mention::Close,
        };
        Action::TalkMention { act }
    },
    |g| Action::TalkModel { model: g.rng.pick(&["claude-haiku-5-5", "gpt-6-astra", "--x"]).into() },
    |g| Action::TalkEffort { effort: g.effort() },
    |g| Action::TalkPermission { mode: g.rng.pick(&agents::Permission::ALL) },
    |g| Action::TalkView { shows: g.rng.pick(&[View::Native, View::Terminal]) },
    |_| Action::TalkRestart,
    |g| Action::TalkResume { on: g.rng.coin() },
    |_| Action::TalkWake,
    |_| Action::BtwOpen,
    |g| Action::BtwKeys { on: g.rng.coin() },
    |_| Action::BtwAsk,
    |g| {
        let (task, id) = g.btw();
        let text = crate::transcript::Text::new(&g.name(&["Redis", "**bold** `code`", ""]));
        let plain = crate::transcript::Text::new(&g.name(&["Redis", "bold code", ""]));
        Action::BtwAnswered { task, id, text, plain, synthetic: g.rng.one_in(4) }
    },
    |g| {
        let (task, id) = g.btw();
        Action::BtwFailed { task, id }
    },
    |g| Action::BtwUse { id: g.btw().1 },
    |_| Action::BtwClose,
    |_| Action::EditorOpen,
    |g| Action::TaskTalk { id: g.task() },
    |g| Action::TaskCard { id: g.task(), ticket: g.rng.coin().then(|| g.rng.below(3) as u64) },
    |_| Action::TalkStart,
    |g| {
        let (runner, id) = g.session();
        Action::SessionOpen { runner, id }
    },
    |_| Action::ComposeEnter,
    |g| Action::AgentStarted {
        task: g.subject(),
        session: g.rng.coin().then(|| g.session_id()),
        at: g.rng.below(100) as u64,
    },
    |g| {
        let started = |g: &mut Gen| agents::Started {
            runner: g.rng.pick(&[RunnerId::Codex, RunnerId::Claude]),
            id: g.session_id(),
            cwd: g.rng.pick(&["/code/app", "/Users/me", "/elsewhere"]).to_string(),
            started: g.rng.below(200) as u64,
        };
        let found = (0..g.rng.below(3)).map(|_| started(g)).collect();
        Action::AgentSessions { found, home: Some("/Users/me".into()), now: g.rng.below(100_000) as u64 }
    },
    |g| Action::AgentExited { task: g.subject() },
    |g| {
        // A task's session half the time: what a resume waits on.
        let links: Vec<(String, String)> =
            g.m.tasks
                .list
                .iter()
                .filter_map(|t| t.session.as_ref())
                .map(|l| (l.runner.clone(), l.id.clone()))
                .collect();
        let (runner, id) = g.one_of(&links, Gen::session);
        let found = g.rng.coin().then(|| Found { runner: runner.clone(), id: id.clone(), ..g.found() });
        // Its file's past, as a resume that shows none of it asks.
        let past = (0..g.rng.below(3)).map(|_| g.event()).collect();
        Action::SessionRead { runner, id, found, past }
    },
    |g| Action::SessionMissing { task: g.task(), id: g.session_id() },
    |g| Action::TaskStop { id: g.subject() },
    |g| Action::TaskDone { id: g.task() },
    |g| {
        // Half the time for a time, near or past the model's clock.
        let until =
            g.rng.coin().then(|| g.m.now.saturating_add(g.rng.below(4) as u64 * 3_600_000).saturating_sub(1_000));
        Action::TaskAwait { id: g.task(), until }
    },
    |_| Action::DoneUndo,
    |g| Action::DoneBack { pane: g.pane() },
    |_| Action::DoneNewTask,
    |g| {
        // What the shell says runs in the task's workspace, half the time a pane's program.
        let pane = g.pane();
        let running = g.rng.coin().then(|| Running { pane, program: Some("cargo".into()), background: false });
        Action::TaskDoneAsked { id: g.task(), running: running.into_iter().collect() }
    },
    |g| Action::DiskLow { low: g.rng.coin() },
    |g| Action::CallWorktree {
        asked: g.asked(),
        left: g.rng.coin().then(|| "notes.txt".to_string()).into_iter().collect(),
        why: g.rng.coin().then(|| "it has conflicts to resolve".to_string()),
    },
    |g| Action::LocalDay { day: g.rng.pick(&[0, 1_000_000, 86_400_000]) },
    |g| {
        // A task's own worktree half the time.
        let task = g.task();
        let own = g.m.tasks.get(task).and_then(|t| t.made.as_ref()).map(|made| made.path.clone());
        let path = own.filter(|_| g.rng.coin()).unwrap_or_else(|| g.name(CWDS));
        let kept = g.rng.coin().then(|| "Kept the worktree: 2 uncommitted changes".to_string());
        let changes = if kept.is_some() && g.rng.coin() { 2 } else { 0 };
        // Or the user's delete, git at it half the time.
        let deleting = g.m.deleting.first().map(|d| d.path.clone()).filter(|_| g.rng.coin());
        match g.rng.coin() {
            true => Action::WorktreeRemoved { task: Some(task), path, kept, changes },
            false => Action::WorktreeRemoved { task: None, path: deleting.unwrap_or(path), kept, changes },
        }
    },
    |g| Action::WorktreeDelete { path: g.checkout() },
    |_| Action::WorktreesDelete,
    |g| Action::WorktreeLock { path: g.checkout(), lock: g.rng.coin() },
    |_| Action::TalkToggle,
    |g| Action::TalkKeys { on: g.rng.coin() },
    |g| Action::TalkResize { width: g.rng.pick(&[0., 400., 9e9, f32::NAN]) },
    |g| Action::SidebarResize { width: g.rng.pick(&[0., 320., 9e9, f32::NAN]) },
    |g| Action::RailRoom { cells: g.rng.below(12) },
    |_| Action::SidebarPin,
    |_| Action::TalkWide,
    |_| Action::DialToggle,
    |g| Action::TalkDrill { id: g.rng.pick(&["a", "b", "x"]).to_string() },
    |_| Action::TalkBack,
    |g| {
        // A tab of a call half the time.
        let member = g.m.tasks.members.first().map(|t| t.id).filter(|_| g.rng.coin());
        Action::TalkLane { task: member.unwrap_or_else(|| g.task()) }
    },
    |g| Action::TalkFaces { open: g.rng.coin() },
    |_| Action::FillDisplay,
    |_| Action::Zen,
    |_| Action::FillEnded,
    |g| g.displays(),
    |g| {
        use crate::model::side_rail::Act;
        let (x, y) =
            (g.rng.pick(&[-1920., -1900., 0., 1., 900., 1727., 1728., 3455., 3000., 9000.]), g.rng.pick(&[0., 500.]));
        let window = Frame::new(g.rng.pick(&[0., -1900., 5000.]), 40., g.rng.pick(&[1., 900., 4000.]), 700.);
        Action::SideRail(match g.rng.below(30) {
            29 => {
                use crate::review::{Commit, File, Status};
                let reading: Vec<String> = g.m.changes.keys().cloned().collect();
                let root = g.one_of(&reading, |g| g.checkout());
                let asking = g.m.rail_commits_asked().map_or(1, |(_, asking)| asking);
                let commit = |n: usize, g: &mut Gen| {
                    let id = n.to_string().repeat(40);
                    let paths = ["src/a.rs", "src/main.rs", "../x"];
                    let file = |path: &str| File {
                        path: path.into(),
                        from: None,
                        status: Status::Modified,
                        added: 2,
                        removed: 1,
                        commits: 0,
                        seen: id.clone(),
                        binary: false,
                    };
                    let files = paths[..g.rng.below(4)].iter().map(|path| file(path)).collect();
                    Commit {
                        id: id.clone(),
                        parent: "0".repeat(40),
                        subject: "made up".into(),
                        at: 1,
                        files,
                        cut: false,
                        pr: g.rng.pick(&[None, Some(1), Some(2)]),
                    }
                };
                let commits = (0..g.rng.below(4)).map(|n| commit(n + 1, g)).collect();
                Act::Commits {
                    root,
                    asking,
                    commits: (!g.rng.one_in(4)).then_some(commits),
                    cut: g.rng.coin(),
                    by_pr: g.rng.coin(),
                }
            }
            28 => {
                use crate::review::{File, Status};
                let reading: Vec<String> = g.m.changes.keys().cloned().collect();
                let root = g.one_of(&reading, |g| g.checkout());
                let file = |path: &str, g: &mut Gen| File {
                    path: path.into(),
                    from: None,
                    status: g.rng.pick(&[Status::Added, Status::Modified, Status::Removed]),
                    added: 2,
                    removed: 1,
                    commits: 0,
                    seen: g.rng.below(3).to_string(),
                    binary: false,
                };
                let paths = ["src/a.rs", "src/main.rs", "new.md", "../x", ""];
                let files = (0..g.rng.below(4)).map(|_| file(paths[g.rng.below(paths.len())], g)).collect();
                Act::Local {
                    root,
                    head: g.rng.coin().then(|| "1".into()),
                    files: (!g.rng.one_in(4)).then_some(files),
                    cut: g.rng.coin(),
                }
            }
            27 => Act::MoveApp { app: g.rng.pick(&["Slack", "Notes", "Zoom"]).into(), to: g.rng.below(4) },
            26 => {
                use crate::model::rail_uses::{End, Links, Of};
                let of = Of {
                    root: g.checkout(),
                    path: "src/a.rs".into(),
                    name: "go".into(),
                    line: 3,
                    owner: String::new(),
                };
                let (of, change) = g.m.rail_links_asked().unwrap_or((of, 1));
                let mut end = |path: &str| End {
                    path: path.into(),
                    name: None,
                    line: 0,
                    times: 2,
                    sure: g.rng.coin(),
                    test: false,
                };
                let links = Links { callers: vec![end("src/b.rs"), end("x/c.rs")], uses: vec![end("x/d.rs")] };
                Act::Linked { of, change, links: (!g.rng.one_in(4)).then_some(links) }
            }
            24 => {
                let lines =
                    crate::model::rail_places::Lines { files: g.rng.below(3), added: 4, removed: 1, cut: g.rng.coin() };
                Act::Counted { path: g.checkout(), lines: (!g.rng.one_in(4)).then_some(lines) }
            }
            25 => {
                use crate::model::rail_review::Step;
                Act::Review(match g.rng.below(4) {
                    0 => Step::Places { on: g.rng.coin() },
                    1 => Step::Keep { on: g.rng.coin() },
                    _ => Step::Show { path: g.checkout() },
                })
            }
            18..=21 => {
                use crate::model::rail_review::{Line, Step};
                use crate::model::rail_uses::Show as Links;
                let of = |line: Line| if let Line::Folder { path, .. } = line { Some(path) } else { None };
                let folders: Vec<String> = g.m.rail_lines().into_iter().filter_map(of).collect();
                let path = g.one_of(&folders, |g| g.rng.pick(&["src/a.rs", "src", "", "x"]).to_string());
                Act::Review(match g.rng.below(19) {
                    18 => Step::RowDone,
                    14 => Step::Rows { on: g.rng.coin() },
                    15 | 16 => Step::Row { down: g.rng.coin() },
                    17 => Step::RowOpen,
                    10 | 11 => Step::Commit {
                        id: g.rng.pick(&[None, Some(1), Some(2), Some(9)]).map(|n: u32| n.to_string().repeat(40)),
                    },
                    12 => Step::Commits { on: g.rng.coin() },
                    13 => Step::CommitsPr { number: g.rng.pick(&[None, Some(1), Some(2)]) },
                    8 => Step::Callers { on: g.rng.coin() },
                    9 => Step::Links { show: g.rng.pick(&[Links::Both, Links::Callers, Links::Uses]) },
                    0 => Step::City { on: g.rng.coin() },
                    1 => Step::Tree { on: g.rng.coin() },
                    2 => Step::Expand,
                    3 if g.rng.coin() => Step::File { path, local: g.rng.coin() },
                    3 => Step::Folder { path, local: g.rng.coin() },
                    4 => Step::Done { path, folder: g.rng.coin(), local: g.rng.coin() },
                    7 => Step::DoneShown,
                    _ => Step::Keys { on: g.rng.coin() },
                })
            }
            22 => {
                use crate::model::rail_review::Reads;
                use crate::viewer::Read as R;
                let (hunks, ends, folds) = (vec![12], vec![14], vec![[0, 8], [18, 30]]);
                let (added, removed, cut, gone, moved) = (2, 1, false, false, Vec::new());
                let diff = R::Diff { rows: 40, hunks, ends, added, removed, cut, gone, folds, moved };
                let of = g.m.rail_reads().unwrap_or(Reads {
                    path: "/x".into(),
                    base: Default::default(),
                    seen: String::new(),
                    spaceless: false,
                });
                Act::Read { of, read: g.rng.pick(&[R::NoChange, R::Binary, diff]) }
            }
            15 => g.rng.pick(&[Act::Covered, Act::Kept]),
            17 => Act::Seen { look: g.look() },
            0 => Act::Pin,
            1 => Act::Drop { x, y, window },
            2 => Act::Box { beside: g.rng.coin() },
            6 => Act::Code,
            4 => Act::Grid { recent: vec!["/Applications/Slack.app".into()] },
            5 => Act::PinApp { app: g.rng.pick(&["Slack", "Notes", "Zoom", "/bin/sh"]).into() },
            3 => {
                let (app, bundle) = g.rng.pick(&[("Slack", Some("com.tinyspeck.slackmacgap")), ("Notes", None)]);
                Act::App { app: app.into(), bundle: bundle.map(str::to_string) }
            }
            n @ 7..=11 => {
                let look = g.look();
                let (app, bundle) = (look.name.clone(), look.bundle.clone());
                match n {
                    7 => Act::Snap { app, bundle, look },
                    8 => Act::Menu { app, bundle, y: g.rng.pick(&[0., 80., 9e9]), look },
                    9 => Act::Keep { app, bundle, look },
                    10 => Act::Back { app, bundle },
                    _ => Act::Forget { app, bundle },
                }
            }
            _ => Act::Pointer { x, y, now: g.rng.below(2000) as u64 },
        })
    },
    |g| g.desktop_windows(),
    |g| {
        use crate::model::completion::Offer;
        use crate::model::language::{Place, Spot, Step};
        let file: String = g.name(&["/code/app/a.ts", "/code/app-2/b.tsx", "/code/other/c.js"]).into();
        let repo: String = g.name(&["/code/app", "/code/other"]).into();
        let place = g.rng.coin().then(|| Place { repo: repo.clone(), checkout: repo.clone() });
        let ask = g.rng.below(4) as u64;
        Action::Language(match g.rng.below(14) {
            0 | 1 => Step::Hover,
            2 => Step::TurnOn,
            3 => Step::Placed { file, place },
            4 => Step::Ended { repo, why: "gone".into() },
            5 => Step::Definition,
            6 => Step::Back,
            7 => {
                let (line, column) = (g.rng.below(6) as u32, g.rng.below(9) as u32);
                Step::Found { ask, said: Ok(Some(Spot { file, line, column, utf16: g.rng.coin() })) }
            }
            8 | 9 => Step::Complete,
            10 => Step::Move { delta: g.rng.below(5) as i32 - 2 },
            11 => Step::Take { row: g.rng.below(3) },
            12 => {
                let offer = |label: &str, from: Option<Spot>| Offer {
                    label: label.into(),
                    kind: "",
                    detail: String::new(),
                    filter: label.into(),
                    text: format!("{label}é"),
                    from,
                    past: 1,
                };
                let (line, column) = (g.rng.below(6) as u32, g.rng.below(9) as u32);
                let spot = Spot { file: file.clone(), line, column, utf16: g.rng.coin() };
                Step::Offered { ask, said: Ok(vec![offer("a", None), offer("let", Some(spot))]) }
            }
            _ => Step::Answer { ask, said: Ok(g.rng.coin().then(|| "text".into())) },
        })
    },
    |g| Action::DesktopGrant {
        app: g.rng.pick(&["com.tinyspeck.slackmacgap", "Notes", ""]).into(),
        level: g.rng.pick(&[
            crate::agent_mode::Level::Off,
            crate::agent_mode::Level::See,
            crate::agent_mode::Level::Act,
        ]),
    },
    |g| Action::WindowPlace {
        window: g.window_id(),
        display: g.rng.pick(&[None, Some(0), Some(1), Some(5)]),
        region: g.region(),
    },
    |g| {
        let n = g.rng.below(4);
        Action::WindowTile {
            windows: (0..n).map(|_| g.window_id()).collect(),
            display: g.rng.pick(&[None, Some(0), Some(3)]),
        }
    },
    |g| Action::AppOpen {
        app: g.rng.pick(&["slack", "us.zoom.xos", "Nope"]).into(),
        region: g.rng.coin().then(|| g.region()),
    },
    |_| Action::LayoutUndo,
    |_| Action::AskBarOpen,
    |_| Action::AskBarClose,
    |g| {
        use super::super::ask_bar::Offer;
        let ask = g.m.ask_bar.as_ref().map_or(0, |bar| bar.id);
        Action::AskBarOffer {
            ask,
            offer: g.rng.pick(&[Offer::Open, Offer::Task, Offer::Here, Offer::Undo, Offer::Pick(1)]),
        }
    },
    |_| Action::SettingUnwritten { key: "hide_dock".into(), why: "no room".into() },
    |g| Action::AskIdeaFiled {
        text: "a made-up idea".into(),
        ask: g.m.ask_bar.as_ref().map_or(0, |bar| bar.id),
        filed: if g.rng.coin() { Ok("/raw/ideas/a.md".into()) } else { Err("no room".into()) },
    },
    |g| {
        let words = "a made-up to-do".to_string();
        let undo = Change::Drop { line: 2, words: words.clone(), alike: vec![2] };
        let (change, undo) = match g.rng.coin() {
            true => (Change::Add { words }, Some(undo)),
            false => (undo, None),
        };
        let written = if g.rng.coin() { Ok("/todo.md".into()) } else { Err("no room".into()) };
        Action::AskTodoWritten { ask: g.m.ask_bar.as_ref().map_or(0, |bar| bar.id), change, written, undo }
    },
    |g| Action::AskBarHover { over: g.rng.coin() },
    |_| Action::AskBarElsewhere,
    |g| Action::AskBarDrawn { at: g.rng.coin().then(|| g.rng.below(5_000) as u64) },
    |g| Action::AskFront { front: g.rng.coin() },
    |g| Action::HereLoad {
        cpu: g.rng.coin().then(|| g.rng.below(101) as u8),
        memory: g.rng.coin().then(|| g.rng.below(101) as u8),
        settings: super::super::ask_here::known(g.rng.pick(&["{}", r#"{"hide_dock":true}"#])),
    },
    |g| Action::AskBarSubmit {
        text: g
            .rng
            .pick(&["open slack", "tile slack and zoom", "zoom left", "undo", "what is next?", "fix the login", ""])
            .into(),
    },
    |g| {
        // Mostly the ask waiting, so its decision is checked and carried out; mostly of the task
        // it looked at, so the user's own words are sent at once.
        let asked = g.m.ask_bar().and_then(|bar| bar.asked.as_ref()).map(|asked| (asked.id, asked.context.task));
        let id = match asked {
            Some((id, _)) if g.rng.below(4) > 0 => id,
            _ => g.rng.below(4) as u64,
        };
        let task = match asked.and_then(|(_, task)| task) {
            Some(task) if g.rng.below(4) > 0 => task,
            _ => g.task(),
        };
        Action::AskBarRouted {
            id,
            given: {
                let mut given = crate::dispatch::Given { text: g.text(), ..Default::default() };
                // Sometimes a brief was found for it: held, whatever it says.
                let name = g.text();
                let sought = crate::dispatch::Sought::Found { task, name };
                given.looks.found.extend(g.rng.coin().then_some(crate::dispatch::Look {
                    sought,
                    at: 0,
                    said: None,
                    set_in: true,
                }));
                given
            },
            answer: match g.rng.below(8) {
                0 => Err("it took too long".into()),
                1 => Ok(r#"{"do":"new_task","title":"What is next","text":"what is next?"}"#.into()),
                2 => Ok(format!(r#"{{"do":"message","task":{task},"text":"hurry up"}}"#)),
                // The user's own words, to the task looked at: sent at once.
                3 => Ok(format!(r#"{{"do":"message","task":{task},"text":"what is next?"}}"#)),
                4 => Ok(format!(r#"{{"do":"snooze","task":{task},"minutes":60}}"#)),
                5 => Ok(r#"{"do":"reply","text":"It waits on you."}"#.into()),
                // The words of a request, which files one.
                6 => Ok(r#"{"do":"new_task","title":"Fix the login","text":"fix the login"}"#.into()),
                _ => Ok("prose".into()),
            },
        }
    },
    |g| {
        let id = g.m.ask_bar().and_then(|bar| bar.asked.as_ref()).map_or(1, |asked| asked.id);
        let (task, name) = (g.task(), g.text());
        let sought = match g.rng.coin() {
            true => crate::dispatch::Sought::Found { task, name },
            false => crate::dispatch::Sought::Brief { task, name },
        };
        let list = vec![crate::dispatch::Look { sought, at: 0, said: None, set_in: g.rng.coin() }];
        Action::AskBarLooked { id, looks: crate::dispatch::Looks { list, ..Default::default() } }
    },
    |_| Action::AskBarConfirm,
    |g| Action::AskBarKey { enter: g.rng.coin(), chord: g.rng.coin() },
    |g| {
        // Mostly the card's own ask, so its Send and Drop run.
        let ask = g.m.ask_bar().map(|bar| bar.id).filter(|_| g.rng.below(4) > 0);
        Action::AskBarAnswer { ask: ask.unwrap_or_else(|| g.rng.below(4) as u64), send: g.rng.coin() }
    },
    |g| {
        // Mostly a kept ask's task with a proposal.
        let proposed = g.m.dispatches.iter().filter(|d| d.proposal.is_some()).map(|d| d.task).last();
        let task = proposed.filter(|_| g.rng.below(4) > 0).unwrap_or_else(|| g.task());
        Action::AskTaskAnswer { task, send: g.rng.coin() }
    },
    |g| {
        // Mostly a task's that has one, else a made-up one.
        let task = g.m.tasks.list.iter().find(|task| !task.runs.is_empty()).map(|task| task.id);
        let task = task.filter(|_| g.rng.below(4) > 0).unwrap_or_else(|| g.task());
        Action::RunFold { task, run: g.rng.below(4) as u32 }
    },
    |g| {
        let ask = g.m.ask_bar.as_ref().map(|bar| bar.id).filter(|_| g.rng.below(4) > 0);
        Action::AskBarRead { ask: ask.unwrap_or_else(|| g.rng.below(4) as u64) }
    },
    |g| {
        let filing = g.m.ask_filings.iter().map(|(ask, ..)| *ask).last();
        Action::AskTaskFiled { ask: filing.unwrap_or_else(|| g.rng.below(4) as u64), task: g.task() }
    },
    |g| {
        // A few made-up projects, a path sometimes twice.
        let project = |g: &mut Gen| Project {
            path: format!("/projects/{}", g.rng.below(4)),
            title: g.text(),
            note: g.rng.coin().then(|| "/projects/note.md".to_string()),
            modified: g.time(),
            front: front(g),
        };
        let some = |g: &mut Gen| (0..g.rng.below(5)).map(|_| project(g)).collect();
        Action::SetProjects {
            on: g.rng.coin(),
            listed: some(g),
            areas: some(g),
            ideas: g.rng.coin().then(|| ("/raw/ideas".into(), some(g))),
        }
    },
    |g| {
        // A few made-up routines, a name sometimes twice, and files that did not read.
        let routine = |g: &mut Gen| Routine {
            // Sometimes with a space that cleaning drops: still one name.
            name: format!("routine-{}{}", g.rng.below(4), if g.rng.coin() { " " } else { "" }),
            file: format!("{}.md", g.rng.below(6)),
            // Global, or a repository's: its run works there.
            repo: g.rng.coin().then(|| "/repos/app".to_string()),
            own: g.rng.coin(),
            trigger: match g.rng.coin() {
                true => Trigger::Cron { pattern: "0 7 * * *".into() },
                false => Trigger::Event { watch: g.rng.coin(), every_ms: g.time() },
            },
            last_due: g.rng.coin().then(|| g.time()),
            next_fire: g.rng.coin().then(|| g.time()),
            model: g.rng.coin().then(|| g.text()),
            agent: g.rng.coin().then(|| g.text()),
            effort: g.effort(),
            permission: g.rng.coin().then(|| crate::routines::BYPASS.to_string()),
            body: g.text(),
            // Two versions of a file: an arm of one is changed by the other.
            hash: format!("h{}", g.rng.below(2)),
        };
        let broken = |g: &mut Gen| Broken {
            file: format!("{}.md", g.rng.below(6)),
            why: g.text(),
            repo: g.rng.coin().then(|| "/repos/app".to_string()),
        };
        let listed = (0..g.rng.below(5)).map(|_| routine(g)).collect();
        let dir = g.rng.coin().then(|| "/routines".to_string());
        Action::SetRoutines { dir, listed, broken: (0..g.rng.below(3)).map(|_| broken(g)).collect() }
    },
    |g| {
        // A few made-up skills, a file sometimes twice, some linked or broken.
        let skill = |g: &mut Gen| Skill {
            name: g.text(),
            description: g.text(),
            runner: [Group::Agents, Group::Claude, Group::Codex, Group::Plugins][g.rng.below(4)],
            scope: if g.rng.coin() { Scope::Workspace } else { Scope::Global },
            at: format!("/listed/{}", g.rng.below(6)),
            file: format!("/skills/{}/SKILL.md", g.rng.below(6)),
            source: g.rng.coin().then(|| "/elsewhere".to_string()),
            why: g.rng.coin().then(|| g.text()),
        };
        let listed = (0..g.rng.below(5)).map(|_| skill(g)).collect();
        Action::SetSkills { on: g.rng.coin(), dir: g.rng.coin().then(|| "/r".to_string()), listed }
    },
    // A few found sessions, some listed already, or sessions not read at all.
    |g| Action::SetHistory { on: g.rng.coin(), listed: (0..g.rng.below(5)).map(|_| g.found()).collect() },
    |g| {
        let real: Vec<(String, String)> = g.m.history.listed.iter().map(|s| (s.runner.clone(), s.id.clone())).collect();
        let (runner, id) = g.one_of(&real, |g| (g.runner(), g.name(SESSIONS)));
        Action::HistoryOpen { runner, id }
    },
    |g| {
        let real: Vec<(String, String)> = g.m.history.listed.iter().map(|s| (s.runner.clone(), s.id.clone())).collect();
        let (runner, id) = g.one_of(&real, |g| (g.runner(), g.name(SESSIONS)));
        let model = |g: &mut Gen<'_>| ModelTokens {
            model: g.name(&["claude-opus-5-5", "gpt-6"]),
            sub: g.rng.coin(),
            input: g.time(),
            cached: g.time(),
            cache_write: g.rng.coin().then(|| g.time()),
            output: g.time(),
        };
        let usage = Tokens {
            models: (0..g.rng.below(3)).map(|_| model(g)).collect(),
            steps: (0..g.rng.below(4)).map(|_| g.time()).collect(),
            compactions: (0..g.rng.below(2)).map(|_| g.rng.below(5)).collect(),
            skills: (0..g.rng.below(2)).map(|_| (g.name(&["review"]), g.rng.below(3) as u32)).collect(),
            context: g.rng.coin().then(|| g.time()),
            window: g.rng.coin().then(|| g.time()),
        };
        Action::HistoryUsage { runner, id, usage }
    },
    |g| {
        // Saved agents of the pool's names: a runner and model, ottobot's form, none, or one that is no name.
        let models = [None, Some("gpt-6-astra"), Some("claude/opus@high"), Some("--yolo")];
        let saved = (0..g.rng.below(3))
            .map(|_| {
                let (name, runner, model) =
                    (g.name(AGENTS), g.rng.pick(&[None, Some("claude"), Some("codex")]), g.rng.pick(&models));
                let saved = crate::agents::Saved::new(name, runner, model, &g.text());
                crate::agents::Saved { hash: saved.instructions.clone(), ..saved }
            })
            .collect();
        Action::SetSavedAgents { saved, dir: g.rng.coin().then(|| "/home/agents".into()) }
    },
    |g| {
        // Memories read back: an agent's name of the pool's, its text made up.
        let memories = (0..g.rng.below(3)).map(|_| (g.name(AGENTS), g.text())).collect();
        Action::SetAgentMemories { memories }
    },
    |g| Action::AgentDraft { name: g.rng.coin().then(|| g.name(AGENTS)) },
    |g| Action::DispatcherJob {
        runner: g.rng.pick(&crate::runner::RunnerId::ALL),
        title: g.text(),
        session: g.rng.pick(&["0f1e2d3c-aaaa-bbbb-cccc-1234567890ab", "", "../x"]).into(),
        folder: g.rng.pick(&["/home/dispatcher/j", "rel"]).into(),
    },
    |g| Action::AgentOpen {
        name: g.rng.pick(&["worker", "briefer", "dispatcher", "@bob", "bob", ""]).into(),
        memory: g.rng.coin(),
    },
    |g| Action::AgentFold {
        name: g.rng.pick(&["worker", "briefer", "@bob", "@worker", ""]).into(),
        fold: g.rng.pick(&[None, Some(true), Some(false)]),
    },
    |g| Action::RoutineRun { name: format!("routine-{}", g.rng.below(4)) },
    |g| Action::RoutineRunOpen { task: g.task() },
    |g| {
        let task = g.task();
        Action::RoutineDiscuss {
            task,
            notes: Some("/m/notes.md".into()),
            reports: vec![(task, "/runs/report.md".into())],
        }
    },
    |g| Action::RoutineRuns { name: format!("routine-{}", g.rng.below(4)) },
    |g| {
        let name = format!("routine-{}", g.rng.below(4));
        Action::RoutineView { notes: format!("/m/{name}/notes.md"), name, memory: g.rng.coin() }
    },
    |g| Action::RoutineDiff { name: format!("routine-{}", g.rng.below(4)) },
    |g| {
        let notes = (0..g.rng.below(4)).map(|n| Notes {
            name: format!("routine-{n}"),
            modified: g.rng.below(1000) as u64,
            bytes: g.rng.below(5000) as u64,
        });
        Action::SetRoutineNotes { notes: notes.collect() }
    },
    |g| Action::ViewerTab { pane: g.rng.coin().then(|| g.file_pane()), memory: g.rng.coin().then(|| g.rng.coin()) },
    |g| Action::RoutineReport { name: format!("routine-{}", g.rng.below(4)) },
    |_| Action::RoutineNew,
    |g| Action::RoutineFold { name: format!("Routine-{}", g.rng.below(4)) },
    |g| Action::RoutineGroupFold { repo: g.rng.coin().then(|| g.repo_path()) },
    |g| Action::SkillGroupFold { scope: if g.rng.coin() { Scope::Workspace } else { Scope::Global } },
    |g| Action::ProjectGroupFold { group: crate::projects::Group::ALL[g.rng.below(6)] },
    |g| Action::TodoTick { line: g.rng.below(8) as usize },
    |g| Action::TodoFold { head: g.rng.pick(&["Sync", "Backlog"]).into() },
    |g| Action::SetTodos {
        note: (!g.rng.one_in(4)).then(|| "/projects/note.md".to_string()),
        listed: crate::todo::read(
            g.rng.pick(&["", "- [ ] a\n# Sync\n- [ ] b\n- [x] c\n## Backlog\n- [ ] d\n- [ ] d\n"]),
        ),
    },
    |g| Action::ProjectUnfold { path: g.project_path() },
    |g| Action::PageOpen {
        page: match g.rng.below(3) {
            0 => crate::model::web::Page::Report { task: g.task() },
            1 => crate::model::web::Page::Desktop { host: g.host_id() },
            _ => crate::model::web::Page::App { id: g.name(&["wheel", "notes", "draw"]) },
        },
    },
    |g| {
        // A few made-up factories, one sometimes twice or broken.
        let factory = |g: &mut Gen| crate::factories::Factory {
            file: format!("/f/{}.yml", g.rng.below(4)),
            name: g.text(),
            repo: g.rng.coin().then(|| g.repo_path()),
            own: g.rng.coin(),
            problems: (0..g.rng.below(3)).map(|_| g.text()).collect(),
            ..Default::default()
        };
        Action::SetFactories { on: g.rng.coin(), listed: (0..g.rng.below(4)).map(|_| factory(g)).collect() }
    },
    |g| {
        // A few made-up apps, one sometimes twice or broken.
        let app = |g: &mut Gen| crate::applets::App {
            id: g.name(&["wheel", "notes", "draw", "Not One"]),
            name: g.text(),
            why: g.rng.coin().then(|| g.text()),
            about: crate::applets::About { repo: g.rng.coin().then(|| g.text()), ..Default::default() },
        };
        Action::SetApplets { on: g.rng.coin(), listed: (0..g.rng.below(4)).map(|_| app(g)).collect() }
    },
    |g| Action::RoutineArm { name: format!("routine-{}", g.rng.below(4)), on: g.rng.coin() },
    |g| {
        let arm = |g: &mut Gen| crate::routines::Arm {
            name: format!("routine-{}", g.rng.below(4)),
            hash: format!("h{}", g.rng.below(2)),
            at: g.time(),
            fired: g.rng.coin().then(|| g.time()),
            missed: g.rng.coin(),
            file: g.rng.coin().then(|| format!("{}.md", g.rng.below(6))),
        };
        let arms = (0..g.rng.below(4)).map(|_| arm(g)).collect();
        Action::SetRoutineArms {
            kept: crate::routines::Kept { arms, paused: g.rng.one_in(4), resumed: g.time(), seen: Default::default() },
        }
    },
    |g| {
        // Arms of tasks as made up, some for a task as the model may hold it.
        let arm = |g: &mut Gen| {
            let task = g.kept_task();
            let starts = |g: &mut Gen| crate::later::Starts {
                name: g.name(AGENTS),
                runner: g.rng.coin().then(|| "codex".into()),
                model: g.rng.coin().then(|| "gpt-6-astra".into()),
                efforts: g.effort().into_iter().collect(),
                instructions: g.rng.coin().then(|| g.text()),
            };
            let who =
                g.rng.coin().then(|| crate::later::Who { agents: (0..g.rng.below(3)).map(|_| starts(g)).collect() });
            crate::later::Arm { task: task.id, at: g.time(), runs: crate::later::Runs::of(&task), who }
        };
        Action::SetLaterArms { arms: (0..g.rng.below(3)).map(|_| arm(g)).collect() }
    },
    |g| {
        let offset = g.rng.pick(&[0, -8 * 3_600, 5 * 3_600 + 1_800, 14 * 3_600]);
        let change = g.time();
        let next = g.rng.pick(&[None, Some((change, offset + 3_600))]);
        Action::SetZone { zone: crate::later::Zone { offset, next } }
    },
    |g| Action::RoutinesPause { on: g.rng.coin(), now: g.time() },
    |g| Action::RoutineStop { name: format!("routine-{}", g.rng.below(4)) },
    |_| Action::RoutineArmsChanged,
    |g| {
        let text = g.rng.pick(&[
            None,
            Some(r#"{"level":"normal","headline":"all green"}"#),
            Some(r#"{"severity":"critical","summary":"Red. Again."}"#),
            Some(r#"{"level":"immediate","evidence":["5xx 9% vs 0.1%"]}"#),
            Some(r#"{"level":"later"}"#),
            Some(r#"{"level":"critical","incident_key":"main-red"}"#),
            Some(r#"{"level":"normal","incident_key":"main-red"}"#),
            Some("not json"),
        ]);
        let report = g.rng.pick(&[None, Some(Report::Html), Some(Report::Markdown)]);
        Action::RoutineVerdict { task: g.task(), text: text.map(String::from), report }
    },
    |g| {
        let placed = (0..g.rng.below(4)).map(|_| g.project_path()).collect();
        let used = (0..g.rng.below(3)).map(|_| (g.project_path(), g.time())).collect();
        Action::RestoreProjects { placed, used }
    },
    |g| Action::ProjectOpen { path: g.project_path(), axis: g.axis() },
    |g| Action::ProjectLink { path: g.project_path(), at: g.rng.below(3) as usize, axis: g.axis() },
    |g| Action::IdeaOpen {
        path: format!("/raw/ideas/{}.md", g.rng.below(3)),
        stamp: Some([1, 0, 1]),
        axis: g.axis(),
        workspace: g.rng.one_in(3).then(|| g.rng.pick(BOOK_UIDS).to_string()),
    },
    |g| {
        use crate::projects::Add;
        Action::ProjectAdd { add: g.rng.pick(&[Add::Project, Add::Area, Add::Idea, Add::Todo, Add::Folder]) }
    },
    |g| {
        let path = g.project_path();
        let note = Some(format!("{path}/README.md"));
        let project = crate::projects::Project { path, title: g.text(), note, modified: g.time(), front: front(g) };
        Action::ProjectMade { area: g.rng.coin(), project, stamp: Some([1, 0, 1]) }
    },
    |g| {
        let from = g.project_path();
        Action::NoteArchived { to: format!("/n/archives{from}"), from }
    },
    |_| Action::NoteUndo,
    |g| {
        let (idea, folder) = (format!("/raw/ideas/{}.md", g.rng.below(3)), g.project_path());
        let (note, back) = (format!("{folder}/README.md"), g.rng.one_in(3));
        let project = crate::projects::Project {
            path: folder,
            title: g.text(),
            note: Some(note.clone()),
            modified: g.time(),
            front: front(g),
        };
        let (from, to) = if back { (note, idea) } else { (idea, note) };
        Action::IdeaMoved { from, to, project: (!back).then_some(project), text: g.text(), stamp: Some([2, 0, 1]) }
    },
    |g| {
        let resources = (0..g.rng.below(3)).map(|i| format!("/n/resources/{i}"));
        let resource = |path: String| crate::projects::Project {
            note: None,
            title: "r".into(),
            modified: 1,
            path,
            front: Default::default(),
        };
        let file =
            |g: &mut Gen| crate::projects::File { name: g.rng.pick(&["a.md", "b"]).into(), folder: g.rng.coin() };
        let resources = resources.map(resource).collect();
        let files = (0..g.rng.below(3)).map(|_| (g.project_path(), (0..g.rng.below(3)).map(|_| file(g)).collect()));
        Action::SetNotesFiles { resources, files: files.collect() }
    },
    |_| Action::IdeasSave,
    |g| {
        let colors = g.rng.coin().then(|| ColorRule { text: g.text().to_lowercase(), color: 1 });
        let (on, notify, links_only, hide_free) = (g.rng.coin(), g.rng.coin(), g.rng.coin(), g.rng.coin());
        Action::SetCalendar { on, notify, links_only, hide_free, colors: colors.into_iter().collect() }
    },
    |g| {
        let events = g.rng.coin().then(|| (0..g.rng.below(4)).map(|_| g.meeting()).collect());
        let day = g.m.now - g.m.now % 86_400_000;
        let days = std::array::from_fn(|n| day.saturating_add(n as u64 * 86_400_000).saturating_sub(7 * 86_400_000));
        let held_from = g.rng.pick(&[0, days[7], days[3]]);
        Action::CalendarRead { events, days, at: g.time(), held_from }
    },
    |g| Action::CallSeen { in_call: g.rng.pick(&[None, Some(true), Some(false)]), at: g.time() },
    |g| Action::CalendarDismiss { id: g.meeting_id() },
    |g| Action::CalendarJoin { id: g.meeting_id() },
    |g| Action::CalendarDay { step: g.rng.pick(&[DayStep::Back, DayStep::Forward, DayStep::Today]) },
    |g| Action::CalendarFetching { since: g.time(), bytes: g.rng.pick(&[0, 4_096, 1_557_023]) },
    |g| {
        let why = [Failure::TimedOut { secs: 30 }, Failure::Http(403), Failure::NotCalendar];
        let failure = g.rng.coin().then(|| g.rng.pick(&why));
        Action::CalendarFetched { at: g.time(), events: g.rng.below(2_000) as u32, failure }
    },
    |_| Action::CalendarRetry,
    |_| Action::CopyPath { path: "/code/app".into() },
    |g| Action::ListenStart {
        source: match g.rng.coin() {
            true => crate::listen::Source::Pane(g.pane()),
            false => crate::listen::Source::App { pid: g.rng.pick(&[10, 11, 12]) },
        },
        mic: g.rng.coin(),
        id: g.name(LISTEN_IDS),
        at: g.time(),
    },
    |g| Action::ListenToggle { id: g.name(LISTEN_IDS), at: g.time() },
    |g| Action::ListenPause { at: g.time() },
    |g| Action::ListenResume { at: g.time() },
    |g| Action::ListenStop { at: g.time() },
    |g| Action::ListenShow { on: g.rng.coin() },
    |_| Action::ListenFixture,
    |g| Action::ListenAvailable { on: g.rng.coin() },
    |g| Action::ListenBegan { id: g.listen_id(), at: g.time() },
    |g| Action::ListenFailed { id: g.listen_id(), why: g.text() },
    |g| {
        let lines = (0..g.rng.pick(&[0, 1, 3]))
            .map(|_| Heard {
                from: g.rng.pick(&[crate::listen::Speaker::Them, crate::listen::Speaker::Me]),
                start_ms: g.rng.pick(&[0, 500, u64::MAX]),
                text: if g.rng.coin() { format!("{HEARD} {}", g.text()) } else { HEARD.into() },
                is_final: g.rng.coin(),
            })
            .collect();
        Action::ListenHeard { id: g.listen_id(), lines }
    },
    |g| {
        // The app's windows: the one picked, another, none.
        let windows = (0..g.rng.below(3)).map(|_| g.rng.pick(&[7, 8, 9])).collect();
        Action::ListenWindows { id: g.listen_id(), windows, at: g.time() }
    },
    |g| Action::ListenEnded {
        id: g.listen_id(),
        why: g.rng.pick(&[crate::listen::Ended::AppQuit, crate::listen::Ended::StreamFailed]),
        at: g.time(),
    },
    |g| Action::ListenMicLost {
        id: g.listen_id(),
        why: g.rng.pick(&[crate::listen::MicLost::Denied, crate::listen::MicLost::Changed]),
        at: g.time(),
    },
    // Window titles carry the heard marker: a title must never reach the state either.
    |g| {
        let apps = (0..g.rng.pick(&[0, 1, 3]))
            .map(|_| crate::listen::SoundApp {
                pid: g.rng.pick(&[10, 11, 12]),
                name: g.rng.pick(&["Zoom", "Chrome", "zoom"]).into(),
                bundle: None,
                windows: (0..g.rng.pick(&[0, 2])).map(|_| format!("{HEARD} window")).collect(),
                window_ids: vec![7, 8],
                playing: g.rng.coin(),
            })
            .collect();
        Action::ListenPicker { apps, id: g.name(LISTEN_IDS), at: g.time() }
    },
    |g| {
        let head = |app: &str, started| crate::listen::file::Head {
            app: app.into(),
            bundle: None,
            mic: false,
            started,
            meetings: Vec::new(),
        };
        // A line heard: an empty one is not listed.
        let said = |at| crate::listen::Record::Line { from: crate::listen::Speaker::Them, at, text: "made-up".into() };
        let ended = |app: &str, at: u64| {
            let line = crate::listen::file::line(&said(at + 1_000), &|_| 0).unwrap_or_default();
            crate::listen::file::header(&head(app, at), Some(at + 60_000), &|_| 0) + &line
        };
        // 2026-11-16 09:00 and 10:00 UTC, and one still on.
        let files = vec![
            ("2026-11-16-0900-zoom.md".to_string(), ended("Zoom", 1_794_819_600_000)),
            ("2026-11-16-1000-chrome.md".to_string(), ended("Chrome", 1_794_823_200_000)),
            ("2026-11-16-1100-zoom.md".to_string(), crate::listen::file::header(&head("Zoom", 0), None, &|_| 0)),
        ];
        let today = g.rng.pick(&["2026-11-16", "2026-11-17"]).to_string();
        Action::ListenPast { files: files.into_iter().filter(|_| g.rng.coin()).collect(), today }
    },
    |g| {
        let names = ["2026-11-16-0900-zoom.md", "2026-11-16-1000-chrome.md", "x.md"];
        Action::ListenOpenPast { name: g.rng.coin().then(|| g.rng.pick(&names).to_string()) }
    },
    |g| Action::DictateKey { down: g.rng.coin(), id: g.name(DICTATE_IDS), at: g.time(), shift: g.rng.coin() },
    |g| Action::DictateToggle { id: g.name(DICTATE_IDS), at: g.time() },
    |g| Action::SayToggle { id: g.name(DICTATE_IDS), at: g.time() },
    |_| Action::DictateCancel,
    |g| Action::DictateHeard { id: g.dictate_id(), settled: g.text(), volatile: g.text() },
    |g| {
        let why = g.rng.pick(&[Ended::Silence, Ended::FocusLost, Ended::Failed]);
        Action::DictateEnded { id: g.dictate_id(), why }
    },
    |g| Action::DictateClosed { id: g.dictate_id() },
    |g| Action::DictateCard {
        pane: g.pane(),
        words: g.text(),
        yes: g.rng.coin().then_some(g.rng.pick(&RunnerId::ALL)),
    },
    |g| Action::DictateCardKey { enter: g.rng.coin() },
    |_| Action::DictateCardDrop,
    |g| {
        let pane = g.m.dictate_card.as_ref().map(|card| card.pane).unwrap_or_else(|| g.pane());
        let card = g.m.dictate_card.as_ref().map_or(0, |card| card.id);
        let answers = [r#"{"command":"git status","risk":"read"}"#, r#"{"command":"rm -rf x","risk":"delete"}"#, "no"];
        let answer = if g.rng.coin() { Ok(g.rng.pick(&answers).to_string()) } else { Err(g.text()) };
        Action::DictateTranslated { pane, card, answer }
    },
    |g| {
        let answers =
            ["Snooze loses focus", "\"Made-up words.\"\n", "", "a name far too long to be kept as a name at all"];
        let answer = if g.rng.coin() { Ok(g.rng.pick(&answers).to_string()) } else { Err(g.text()) };
        Action::TaskNamed { id: g.task(), answer }
    },
    |g| {
        let answers = ["Merge #12 or keep the flag?", "", "\"Review the made-up plan.\""];
        let answer = if g.rng.coin() { Ok(g.rng.pick(&answers).to_string()) } else { Err(g.text()) };
        Action::TaskNeeds { id: g.task(), item: g.rng.below(40) as u64, answer }
    },
    |g| {
        let answers = [
            r##"{"status":"Fix committed","next":"Merge","needs_you":"Approve the merge","artifacts":[{"kind":"pr","ref":"#12","url":"https://github.com/o/r/pull/12"}]}"##,
            r#"{"status":""}"#,
            "not a brief",
            r#"{"status":"Asked","reply":"Merge it","choices":["Close it","Both"],"recommended":1}"#,
            r#"{"status":"Asked","reply":"Merge it"}"#,
        ];
        let answer = if g.rng.coin() { Ok(g.rng.pick(&answers).to_string()) } else { Err(g.text()) };
        // Mostly a brief asked and not answered, so its row reads.
        let asked = g.m.brief_urls.iter().map(|(id, item, _)| (*id, *item)).collect::<Vec<_>>();
        let (id, item) = match asked.is_empty() || g.rng.below(4) == 0 {
            true => (g.task(), g.rng.below(40) as u64),
            false => g.rng.pick(&asked),
        };
        Action::TaskSummarized { id, item, answer }
    },
    |g| {
        use crate::summary::Act;
        let takes = [Act::Take(None), Act::Take(Some(0)), Act::Take(Some(2)), Act::Take(Some(3))];
        let take = g.rng.pick(&takes);
        let does = g.rng.pick(&[
            Act::Toggle,
            Act::Refresh,
            Act::Copy,
            Act::Open { n: 0, browser: true },
            Act::Open { n: 3, browser: false },
            Act::Proof(1),
            Act::Proof(2),
            Act::OldProof,
            take,
        ]);
        // Mostly the shown composer's task, whose suggestion a take may fill.
        let shown = g.m.shown_draft_chat().and_then(|chat| chat.subject.task());
        let id = shown.filter(|_| g.rng.coin()).unwrap_or_else(|| g.task());
        Action::Brief { id, does }
    },
    |g| Action::AgentLevel { pane: g.rng.coin().then(|| g.app_pane()), level: g.rng.pick(&Level::ALL) },
    |g| Action::AgentMenu { pane: g.rng.coin().then(|| g.app_pane()), keys: g.rng.coin() },
    |g| Action::AgentMenuMove { delta: g.delta() },
    |g| Action::AgentMenuChoose { index: g.rng.coin().then(|| g.rng.below(4)) },
    |_| Action::AgentMenuClose,
    |g| {
        // A target in the pane, none, or one no cursor can aim at.
        let target = g.rng.pick(&[
            None,
            Some(Rect { x: 10., y: 20., w: 100., h: 30. }),
            Some(Rect { x: -5., y: 1e9, w: 0., h: 0. }),
            Some(Rect { x: f32::NAN, y: 0., w: 1., h: 1. }),
            Some(Rect { x: 0., y: 0., w: -1., h: f32::INFINITY }),
        ]);
        let kind = g.rng.pick(&[AppUse::Click, AppUse::Type, AppUse::Key, AppUse::Scroll, AppUse::Go, AppUse::Read]);
        Action::ActStarted {
            pane: g.app_pane(),
            act: g.rng.pick(&[0, 1, 2, u64::MAX]),
            task: g.task(),
            what: kind,
            right: g.rng.coin(),
            target,
            typed: g.rng.coin().then(|| g.name(&["", "Lisbon"])),
            status: g.rng.coin().then(|| g.name(&["", "Filling the form"])),
            at: g.time(),
        }
    },
    |g| {
        // Mostly the end of the pane's act, now and then an older one's.
        let pane = g.app_pane();
        let id = g.m.acts.get(&pane).map(|act| act.id);
        let act = id.filter(|_| g.rng.below(4) > 0).unwrap_or_else(|| g.rng.pick(&[0, 1, 2]));
        Action::ActEnded { pane, act, ok: g.rng.coin(), at: g.time() }
    },
    |g| Action::ActKept {
        pane: g.app_pane(),
        task: g.task(),
        status: g.rng.coin().then(|| g.name(&["", "Checking"])),
        at: g.time(),
    },
    |g| Action::AppPictured {
        task: g.task(),
        pane: g.app_pane(),
        at: g.time(),
        id: g.rng.pick(&["0000000000000001", "0000000000000002", "../x"]).into(),
        kind: g.rng.pick(&["png", "exe"]).into(),
    },
    |g| Action::PageUsed { task: g.task(), pane: g.app_pane(), at: g.time() },
    |g| Action::AppUsed {
        task: g.task(),
        pane: g.app_pane(),
        what: g.rng.pick(&[
            AppUse::Read,
            AppUse::Look,
            AppUse::Click,
            AppUse::Type,
            AppUse::Key,
            AppUse::Scroll,
            AppUse::Go,
            AppUse::Press,
            AppUse::Set,
            AppUse::Console,
            AppUse::Wait,
            AppUse::Open,
            AppUse::Network,
            AppUse::Eval,
        ]),
        refused: g.rng.coin().then(|| g.text()),
        at: g.time(),
    },
    |g| {
        let frameworks = ["Electron Framework.framework", "Google Chrome Framework.framework", "Sparkle.framework"];
        let frameworks = g.rng.coin().then(|| g.rng.pick(&frameworks).to_string()).into_iter().collect();
        Action::AxFacts { pane: g.app_pane(), pid: g.ax_pid(), frameworks }
    },
    |g| {
        let pid = g.ax_pid();
        let asked = g.m.ax_mode.app(pid).map_or(0, |app| app.check);
        let check = if g.rng.coin() { asked } else { g.rng.pick(&[0, 1, asked + 1]) };
        Action::AxModeChecked { pid, check, already: g.rng.coin() }
    },
    |g| Action::AxModeFilled { pid: g.ax_pid(), filled: g.rng.coin() },
    |g| Action::AxModeOff { pane: g.app_pane() },
    |g| Action::CommentStart {
        draft: g.rng.pick(&["d1", "d2"]).into(),
        word: "k3f9a2c41b7d".into(),
        images: g.rng.coin(),
        chat: g.rng.coin(),
    },
    |g| {
        let image = crate::tasks::Pasted::comment(&format!("{:016x}", g.rng.below(4)), "png");
        Action::CommentPictured { chat: g.subject(), image: image.filter(|_| g.rng.coin()) }
    },
    |g| {
        let at = [g.rng.pick(&[5.0, 30.0, 150.0, 700.0, 900.0]), g.rng.pick(&[5.0, 25.0, 60.0, 500.0])];
        let window = g.rng.coin().then(|| screen_window(g.rng.pick(&[11, 12]), g.rng.pick(&[false, false, true])));
        // Or ottospace's own.
        let own = crate::model::comment::ScreenWindow { live: true, own: true, ..screen_window(14, false) };
        Action::CommentPoint { at, window: if g.rng.below(4) == 0 { Some(own) } else { window } }
    },
    |g| {
        let window = g.m.comment.as_ref().and_then(|c| c.under.as_ref()).map(|u| u.id).filter(|_| g.rng.coin());
        let asked = g.m.comment.as_ref().map_or(0, |c| c.read);
        let read = if g.rng.coin() { asked } else { g.rng.pick(&[0, 1, asked + 1]) };
        let mut root = screen_tree();
        // In ottospace's own, the list is an app's pane.
        if window == Some(14) {
            let app = |p: &&crate::model::Pane| matches!(p.kind, Kind::Page { page: Page::App { .. } });
            root.children[0].description = g.m.panes.iter().find(app).map(|p| format!("pane {}", p.id));
        }
        Action::CommentTree { window: window.unwrap_or(13), read, root, truncated: g.rng.coin() }
    },
    |_| Action::CommentWiden,
    |_| Action::CommentNarrow,
    |g| {
        let mut at = || [g.rng.pick(&[5.0, 30.0, 150.0, 700.0]), g.rng.pick(&[5.0, 25.0, 60.0, 500.0])];
        Action::CommentDraw { from: at(), to: at() }
    },
    |_| Action::CommentTake,
    |_| Action::CommentEnd,
    SLOT_MAKERS[0],
    SLOT_MAKERS[1],
    SLOT_MAKERS[2],
    SLOT_MAKERS[3],
    SLOT_MAKERS[4],
    SLOT_MAKERS[5],
    SLOT_MAKERS[6],
    SLOT_MAKERS[7],
    SLOT_MAKERS[8],
    SLOT_MAKERS[9],
    SLOT_MAKERS[10],
    SLOT_MAKERS[12],
    SLOT_MAKERS[13],
    SLOT_MAKERS[14],
    SLOT_MAKERS[15],
    SLOT_MAKERS[17],
    SLOT_MAKERS[18],
    // A new window offered by its app's pane, the user's take or wave, and its close.
    // Its facts are a slot's look's: of a slot's app half the time (`Gen::adopt`), so a slot may take it.
    |g| {
        let seen = crate::slot::Seen { title: format!("{OFFERED} {}", g.name(&["w1", "general"])), ..g.seen() };
        Action::WindowOffered { pane: g.app_pane(), seen, why: "no slot for this window".into() }
    },
    |g| Action::OfferAccept { window: g.offered(), axis: if g.rng.coin() { Axis::Right } else { Axis::Down } },
    |g| Action::OfferList { pane: g.app_pane() },
    |g| Action::OfferDismiss { window: g.offered() },
    |g| Action::OfferGone { window: g.offered() },
    // A click outside the side overlays: the user's alone.
    |_| Action::OverlayDismiss,
    // Random flags: what a feature turned off shows goes, and its actions do nothing (`Run::step`).
    |g| {
        let on: Vec<&str> = features::ALL.into_iter().filter(|_| g.rng.coin()).map(Feature::name).collect();
        set_features(&on)
    },
];

/// A slot's actions, also picked one time in 8 while there is a slot: among all the others, the
/// chain from a look to an offer to a fill would hardly ever be met.
const SLOT_MAKERS: [Make; 19] = [
    |g| Action::SlotMake { pane: g.pane(), pid: g.rng.below(3) as i32, slot: g.slot() },
    |g| Action::SlotClear { pane: g.slot_pane() },
    |g| Action::SlotAccept { pane: g.slot_pane() },
    |g| Action::SlotDecline { pane: g.slot_pane() },
    |g| Action::SlotNext { pane: g.slot_pane() },
    |g| Action::SlotLookAgain { pane: g.slot_pane() },
    |g| Action::SlotGiveBack { pane: g.slot_pane() },
    |g| Action::SlotWindows { look: g.look() },
    |g| g.slot_hosted(),
    |g| Action::SlotTick { at: g.time() },
    |g| {
        let was = g.rng.coin().then(|| g.seen());
        Action::WindowGone { pane: g.slot_pane(), app_running: g.rng.coin(), at: g.time(), was }
    },
    // Not in `MAKERS`, which has its own `Adopt`.
    |g| g.adopt(),
    // The dialog: on any pane, with a look of its app's windows half the time. Its titles are
    // the user's to keep (Title is “…”), so they are not a look's (`SLOT_SEEN`): never in the state.
    |g| {
        let mut look = g.look();
        look.windows.iter_mut().for_each(|seen| seen.title = seen.title.replacen(SLOT_SEEN, PICKED, 1));
        Action::SlotDialogOpen { pane: g.pane(), look }
    },
    |g| {
        use crate::model::slots::{By, Choice};
        use crate::slot::Test;
        let choice = match g.rng.below(4) {
            0 => Choice::By([By::Any, By::Id, By::Title][g.rng.below(3)]),
            1 => Choice::Test([Test::Is, Test::Contains, Test::StartsWith, Test::Pattern][g.rng.below(4)]),
            2 => Choice::Pick(g.slot().pick),
            _ => Choice::Matching(g.slot().matching),
        };
        Action::SlotDialogSet { choice }
    },
    |_| Action::SlotDialogClose,
    |_| Action::SlotDialogKeep,
    |g| g.slot_pick(),
    |g| Action::SlotSwap { pane: g.slot_pane(), with: g.slot_pane() },
    |g| Action::SlotResort { pane: g.slot_pane() },
];

/// The way out of each box and mode. Picked one time in 8: with every action as likely as any
/// other, a run would sit behind the key reference for 40 steps.
const WAYS_OUT: &[Action] = &[
    Action::ClosePicker,
    Action::ClosePalette,
    Action::CloneClose { cancel: false },
    Action::CookieImportClose,
    Action::ProfileRulesClose,
    Action::SpeechCompare(crate::speech_compare::Act::Close),
    Action::InspectorFilter { on: false },
    Action::CloseKeys,
    Action::QuickLookClose,
    Action::LeaveVisual,
    Action::CloseCompose,
    Action::LeaveSneak,
    Action::QuitCancel,
    Action::Leave,
    Action::LeaveList,
    Action::MarkCancel,
    Action::MarkLeave,
    Action::AnnotateLeave { title: false },
];

fn random(rng: &mut Rng, m: &Model) -> Envelope {
    let action = match rng.below(8) {
        0 => rng.pick(WAYS_OUT),
        // Straight after a mark is removed: put it back, so `Run::step` can compare.
        1 if m.marks.removed().is_some() => Action::MarkUndo,
        2 if !m.slots.is_empty() => rng.pick(&SLOT_MAKERS)(&mut Gen { rng, m }),
        // The shell's look as the shell sends it: from anyone else it is refused or ignored, and a
        // slot would hardly ever take a window.
        3 if !m.slots.is_empty() => return Action::SlotWindows { look: Gen { rng, m }.look() }.sent_by(Origin::System),
        // The user's ⌘E into a waiting slot, once on a slot, goes on: else its pick hardly ever opens (#776).
        4 if m.slot_pick.is_some() || m.focused.is_some_and(|id| m.slots.contains_key(&id)) => {
            return Gen { rng, m }.slot_pick().sent_by(Origin::User);
        }
        _ => rng.pick(MAKERS)(&mut Gen { rng, m }),
    };
    // A device: read and answer, with or without control. Its own actions mostly from it; any other
    // now and then (refused whole), so a device's step does not crowd out the rest.
    let device =
        |control| Origin::Remote(crate::model::remote::Grants { read: true, answer: true, start: true, control });
    // A worker: its own status mostly from it; now and then another's, or any other action (refused whole).
    let worker = |rng: &mut Rng| Origin::Worker(Gen { rng, m }.worker_id());
    let origin = match (&action, crate::model::remote::sent_by_devices(&action)) {
        (Action::WorkerSaid { worker: own, .. }, _) if rng.below(4) > 0 => Origin::Worker(*own),
        (Action::WorkerSaid { .. }, _) => worker(rng),
        (Action::WorkerLost { .. }, _) if rng.coin() => Origin::System,
        (_, true) => rng.pick(&[device(false), device(true), device(true), Origin::User, Origin::Socket]),
        (_, false) if rng.below(16) == 0 => rng.pick(&[device(false), device(true)]),
        (_, false) if rng.below(32) == 0 => worker(rng),
        (_, false) => rng.pick(&[Origin::User, Origin::User, Origin::Socket, Origin::System]),
    };
    action.sent_by(origin)
}

macro_rules! ensure {
    ($holds:expr, $($why:tt)+) => {
        if !$holds {
            return Err(format!($($why)+));
        }
    };
}

/// ⌘I's page on `path`, right of the focused pane.
fn idea_at(path: &str) -> Action {
    Action::IdeaOpen { path: path.into(), stamp: Some([1, 0, 1]), axis: Axis::Right, workspace: None }
}

/// The moves that may change the tab on show: selecting, cycling or closing a tab, a new tab,
/// selecting, opening or hiding a space (a task's by its row, `TaskGo`, a conversation shown or
/// started), the user's drag of a pane or a click into one, and what goes to a mark, a
/// workbook, a picked app or a capture's pane.
/// A GitHub sign-in's own acts: the shell's on its code, the user's on its buttons.
fn signs_in(action: &Action, origin: Origin) -> bool {
    match action {
        Action::HostSignCode { code: Some(_), .. } => origin == Origin::System,
        Action::HostSignHelp { .. } => origin == Origin::User,
        _ => false,
    }
}

fn selects_tab(action: &Action) -> bool {
    matches!(
        action,
        Action::SelectTab { .. }
            | Action::SelectVisibleTab { .. }
            | Action::CycleTab { .. }
            | Action::CloseTab { .. }
            | Action::CloseTabAsked { .. }
            | Action::NewTab
            | Action::NewEmptyTab
            // ⌘T on Home makes a tab.
            | Action::PaneTabNew
            | Action::SpaceSelect { .. }
            | Action::SpaceClick { .. }
            | Action::SpaceCycle { .. }
            | Action::SpaceHistory { .. }
            | Action::TalkFront { .. }
            | Action::TalkCycle { .. }
            | Action::SpaceHide { .. }
            | Action::SpaceHideAsked { .. }
            | Action::SpaceOpen { .. }
            // Done on its own workspace's last task hides it; Undo shows it again.
            | Action::TaskDone { .. }
            | Action::DoneUndo
            | Action::DoneBack { .. }
            | Action::WorkbookNew { .. }
            | Action::IdeaOpen { workspace: Some(_), .. }
            // A kept ask's Send, and the task it filed: its conversation goes over to the target.
            | Action::AskTaskAnswer { .. }
            | Action::AskTaskFiled { .. }
            | Action::AskIdeaFiled { .. }
            | Action::AskTodoWritten { .. }
            | Action::SettingUnwritten { .. }
            | Action::TaskTalk { .. }
            // A routine's run is shown in its task's space, as a task's talk is.
            | Action::RoutineRun { .. }
            | Action::RoutineRunOpen { .. }
            | Action::RoutineDiscuss { .. }
            | Action::AppletDiscuss { .. }
            | Action::SettingsDispatch { .. }
            | Action::TaskCard { .. }
            | Action::SessionOpen { .. }
            | Action::HistoryOpen { .. }
            | Action::SessionAdopt { .. }
            | Action::ComposeSubmit { .. }
            | Action::ComposeEnter
            | Action::ComposeThere
            | Action::BugSend { .. }
            | Action::TaskFromLine { .. }
            | Action::OpenRepo { .. }
            | Action::RepoClick { .. }
            | Action::RepoNewTask { .. }
            | Action::ProjectNewTask { .. }
            | Action::MachineNewTask { .. }
            | Action::WorktreeAdded { .. }
            | Action::EditSettings { .. }
            | Action::HostSignIn { .. }
            | Action::HostShell { .. }
            | Action::OpenFile { .. }
            | Action::OpenDiff { .. }
            | Action::RoutineDiff { .. }
            | Action::ViewerEdit { .. }
            | Action::ViewerKey { .. }
            // A conflict's Show diff is an `OpenDiff` beside its viewer.
            | Action::ViewerConflict { choice: crate::caret::Choice::Diff, .. }
            // A link a web pane already shows focuses that pane, in its tab (#656).
            | Action::LinkOpen { .. }
            // A project's link, as `LinkOpen` or `RepoClick` (seed 63302).
            | Action::ProjectLink { .. }
            // A page a pane shows already is focused there (seed 19498).
            | Action::PageOpen { .. }
            | Action::CallGo { .. }
            | Action::TaskGo { .. }
            | Action::DropPane { .. }
            | Action::MovePane { .. }
            | Action::Focus { .. }
            // The status bar's "in a terminal": focuses that agent's pane, as `Focus` does.
            | Action::TerminalAgentGo
            | Action::Enter { .. }
            | Action::Open { .. }
            | Action::PickerChoose { .. }
            | Action::MarkGo { .. }
            // A closed temporary workspace's Undo: it is back, selected.
            | Action::WorkbookUndo
            | Action::ListUndo
            | Action::ListChoose { .. }
            // Go to's ↵: a place's own row's step.
            | Action::PaletteChoose { .. }
            | Action::GoToSplit
            | Action::MarkType { .. }
            | Action::MarkSubmit
            | Action::CaptureBack
            | Action::RestoreLayout { .. }
            | Action::ListenShow { on: true }
            // The user's ⌘⇧R with no conversation is `ListenShow`.
            | Action::TalkToggle
            // The flag off.
            | Action::SetFeatures { .. }
            // An app just made opens in Design, in its tab if a pane has it (seed 3189).
            | Action::AppletMade { .. }
            // Into a tile, or back to the tab the overview opened on.
            | Action::ZoomOut
            | Action::ZoomEnter { .. }
    )
}

/// A task is under Sleeping only while its live agent has a wake to come and nothing else to do.
fn check_asleep(m: &Model) -> Result<(), String> {
    for task in m.tasks.all().filter(|t| t.group() == Some(tasks::Group::Sleeping)) {
        let t = m.chat(&Subject::Task(task.id)).map(|chat| &chat.transcript);
        let rests = t.is_some_and(|t| t.live && !t.busy() && !t.waits_on_subtasks() && t.sleeps_long() == task.asleep);
        ensure!(rests, "task {} is under Sleeping and does not sleep", task.id);
    }
    Ok(())
}

/// Comment mode is on only with no captures in the box; its outline is of the window
/// under the pointer, and only once that window's tree is read.
/// Within a heading (or project) a routine lists at most `OPEN_CAP` open runs unless unfolded; a run
/// folded away has its routine's fold row there, and ⌘J lands on one in the view on show only if it asks.
fn check_run_folds(m: &Model) -> Result<(), String> {
    let open = |id: TaskId| {
        let task = m.tasks.get(id);
        let group = task.and_then(|t| t.group()).filter(|g| *g <= tasks::Group::Sleeping);
        task.is_some_and(|t| t.undone() && t.snoozed_until().is_none() && group.is_some() && !m.snoozed(id))
    };
    let head = |row: &ListRow| matches!(row, ListRow::Heading(_) | ListRow::Project(_) | ListRow::ProjectDone(_));
    for view in [TasksView::State, TasksView::Project] {
        let (rows, all) = (m.task_list_rows(view, false), m.task_list_rows(view, true));
        // Each group's rows, as drawn (folded: none) and with nothing folded.
        let groups = |rows: &[ListRow]| {
            let mut out: Vec<(ListRow, Vec<ListRow>)> = Vec::new();
            for row in rows {
                match out.last_mut() {
                    _ if head(row) => out.push((row.clone(), Vec::new())),
                    Some((_, rows)) => rows.push(row.clone()),
                    None => {}
                }
            }
            out
        };
        let drawn = groups(&rows);
        for (heading, every) in groups(&all) {
            let shown = drawn.iter().find(|(h, _)| *h == heading).map(|(_, r)| r.clone()).unwrap_or_default();
            if shown.is_empty() {
                continue; // folded
            }
            for row in &every {
                let ListRow::Task(id) = row else { continue };
                let Some(name) = m.tasks.get(*id).and_then(|t| t.routine.clone()).filter(|_| open(*id)) else {
                    continue;
                };
                let of = |row: &ListRow| matches!(row, ListRow::Task(i) if open(*i) && m.tasks.get(*i).is_some_and(|t| routine_of(t, &name)));
                let listed = shown.iter().filter(|r| of(r)).count();
                let cap =
                    if m.runs_unfolded.contains(&name.to_lowercase()) { usize::MAX } else { crate::routines::OPEN_CAP };
                ensure!(listed <= cap, "{view:?}: {listed} open runs of {name} under {heading:?}");
                if !shown.contains(row) {
                    let fold = shown
                        .iter()
                        .any(|r| matches!(r, ListRow::RunFold(f) if f.to_lowercase() == name.to_lowercase()));
                    ensure!(fold, "{view:?}: run {id} of {name} folded away with no fold row under {heading:?}");
                    let lands = m.tasks_view == view && m.next_task() == Some(*id);
                    ensure!(!lands || m.asks_user(*id), "⌘J lands on run {id}, folded away");
                }
            }
        }
    }
    Ok(())
}

fn check_comment(m: &Model) -> Result<(), String> {
    let Some(comment) = &m.comment else { return Ok(()) };
    let under = comment.under.as_ref();
    if let Some(outline) = &comment.outline {
        ensure!(under.is_some_and(|u| u.id == outline.window && !u.ignored), "{outline:?} is not of the window under");
        // A box drawn needs no tree, a block does; the box is on its window.
        ensure!(comment.tree.is_some() || comment.drawing(), "{outline:?} with no tree");
        ensure!(
            !comment.drawing() || under.is_some_and(|u| u.frame.holds(&outline.frame)),
            "{outline:?} off its window"
        );
    }
    ensure!(!comment.reading || comment.tree.is_none(), "reading a tree it holds");
    Ok(())
}

/// A made-up window of another app, at (0, 0), 800x600.
fn screen_window(id: u32, ignored: bool) -> crate::model::comment::ScreenWindow {
    let source = crate::capture::Source::App { name: "Chat".into(), bundle: None, title: "made-up".into() };
    let frame = Frame::new(0.0, 0.0, 800.0, 600.0);
    let family = crate::ax_mode::Family::Electron;
    crate::model::comment::ScreenWindow { id, pid: 501, frame, source, ignored, family, live: false, own: false }
}

/// Its tree: a list of two messages and a button.
fn screen_tree() -> crate::ax::Node {
    fn node(role: &str, f: [f64; 4], children: Vec<crate::ax::Node>) -> crate::ax::Node {
        crate::ax::Node {
            role: role.into(),
            title: Some("made-up".into()),
            frame: Some(Frame::new(f[0], f[1], f[2], f[3])),
            children,
            ..crate::ax::Node::default()
        }
    }
    let message =
        |y: f64| node("AXGroup", [10.0, y, 400.0, 40.0], vec![node("AXStaticText", [10.0, y, 200.0, 14.0], vec![])]);
    let list = node("AXList", [0.0, 0.0, 600.0, 200.0], vec![message(10.0), message(50.0)]);
    node("AXWindow", [0.0, 0.0, 800.0, 600.0], vec![list, node("AXButton", [680.0, 480.0, 80.0, 30.0], vec![])])
}

/// An app's accessibility mode has an entry only while a reason holds: the
/// user's own sneak mode, on, on one of that app's panes, or comment mode, on, having gone over one
/// of its windows; one entry a process.
fn check_ax_mode(m: &Model) -> Result<(), String> {
    let pids: std::collections::BTreeSet<i32> = m.ax_mode.apps.iter().map(|app| app.pid).collect();
    ensure!(pids.len() == m.ax_mode.apps.len(), "two entries of one process: {:?}", m.ax_mode.apps);
    for app in &m.ax_mode.apps {
        let pane = m.ax_mode.sneak.filter(|_| m.sneak.is_some());
        let facts = pane.and_then(|pane| m.ax_mode.facts.get(&pane));
        let sneak = facts.is_some_and(|facts| facts.pid == app.pid);
        let comment = m.comment.as_ref().is_some_and(|comment| comment.apps.contains_key(&app.pid));
        ensure!(sneak || comment, "{app:?} with no sneak on its pane and no comment over its window");
        // A reason only where it holds (sneak on an AppKit pane gives none, so not the converse).
        ensure!(sneak || !app.reasons.contains(&crate::ax_mode::Reason::Sneak), "{app:?}: sneak reason without one");
        ensure!(
            comment || !app.reasons.contains(&crate::ax_mode::Reason::Comment),
            "{app:?}: comment reason without one"
        );
        ensure!(!app.reasons.is_empty(), "{app:?} has no reason");
    }
    if let Some(comment) = m.comment.as_ref().filter(|comment| comment.building) {
        let pid = comment.under.as_ref().map(|under| under.pid);
        let settling = pid.and_then(|pid| m.ax_mode.app(pid)).is_some_and(|app| app.settling);
        ensure!(settling, "building with no write of its window's app watched");
    }
    for pane in m.ax_mode.facts.keys().chain(&m.ax_mode.sneak) {
        ensure!(matches!(m.pane(*pane).map(|p| &p.kind), Some(Kind::App { .. })), "facts of pane {pane}, no app pane");
    }
    Ok(())
}

/// A brief is kept only with `task_summaries` on, of a reply it was asked for, its links among
/// those its input held; a suggestion shows only in an empty composer, a recommended choice one
/// it has.
fn check_briefs(m: &Model) -> Result<(), String> {
    for (task, item, brief) in &m.briefs {
        ensure!(m.briefing.briefs, "task {task}'s brief with the setting off");
        if let Some(brief) = brief {
            ensure!(brief.choices.len() <= crate::summary::CHOICES_MAX, "task {task}'s brief has too many choices");
            ensure!(brief.recommended.is_none_or(|n| n < brief.choices.len()), "task {task} recommends no choice");
        }
        if m.suggestion(*task).is_some() {
            let chat = m.chat(&crate::talk::Subject::Task(*task));
            ensure!(chat.is_some_and(|chat| chat.draft.text().is_empty()), "task {task}'s suggestion over a draft");
        }
        let urls = m.brief_urls.iter().find(|(t, at, _)| (t, at) == (task, item)).map(|(_, _, urls)| urls);
        let Some(urls) = urls else { return Err(format!("task {task}'s brief at {item}, never asked")) };
        let linked = brief.iter().flat_map(|brief| &brief.artifacts).filter_map(|a| a.url.as_ref());
        ensure!(linked.into_iter().all(|url| urls.contains(url)), "task {task}'s brief links what it never read");
    }
    Ok(())
}

/// Each runner's models are the settings', else its CLI's (never empty), else its own.
fn check_models(m: &Model) -> Result<(), String> {
    ensure!(m.models_found.values().all(|ids| !ids.is_empty()), "an empty list kept: {:?}", m.models_found);
    let want = agents::Models::with(Some(&m.models_named), &m.models_found);
    ensure!(m.models == want, "models {:?}, not {want:?}", m.models);
    Ok(())
}

/// The selection history names the tab on show.
fn check_selected(m: &Model) -> Result<(), String> {
    let main = m.tabs[m.active].id;
    for space in m.spaces.iter().filter(|space| space.of == *m.space()) {
        ensure!(space.last == Some(main), "the selected space's last tab is {:?}, not {main}", space.last);
    }
    Ok(())
}

/// Zoomed out: on tabs of the space on show (never Home's), no app live over it.
fn check_zoom(m: &Model) -> Result<(), String> {
    // A placed tile is a tab's, at a snapped, finite corner.
    for (id, at) in &m.placed {
        ensure!(m.tabs.iter().any(|tab| tab.id == *id), "tab {id} placed, gone");
        ensure!(crate::model::canvas::snapped(*at) == Some(*at), "tab {id} placed at {at:?}");
    }
    let Some(zoom) = &m.zoom else { return Ok(()) };
    let tabs = m.zoom_tabs();
    ensure!(tabs.contains(&zoom.from) && tabs.contains(&zoom.selected), "zoomed out on {zoom:?}, tiles {tabs:?}");
    ensure!(m.live.is_none(), "zoomed out, live {:?}", m.live);
    // The camera inside its range, and never with every tile off screen: some reaches into the view.
    use crate::model::canvas::{self, NEAREST};
    let cam = zoom.camera;
    let laid = m.zoom_spots();
    let spots: Vec<_> = laid.iter().map(|(_, r)| *r).collect();
    // A tile on the grid never lies under one the user placed.
    let (placed, free): (Vec<_>, Vec<_>) = laid.iter().partition(|(id, _)| m.placed.contains_key(id));
    for (_, r) in &free {
        ensure!(!placed.iter().any(|(_, p)| canvas::overlaps(r, p)), "grid tile {r:?} under a placed one {placed:?}");
    }
    let far = canvas::farthest(canvas::extent(&spots));
    ensure!((far..=NEAREST).contains(&cam.scale), "camera scale {}", cam.scale);
    let seen = spots.iter().any(|r| canvas::in_view(cam.on_screen(*r)));
    ensure!(seen, "no tile in view: {cam:?} over {spots:?}");
    Ok(())
}

/// Task `id`'s agent asks one single-select question of two options.
fn asks(id: TaskId) -> Action {
    let ask = Said::Permission {
        ticket: 1,
        tool: "AskUserQuestion".into(),
        label: "AskUserQuestion".into(),
        detail: Text::default(),
        len: 0,
        cut: false,
        claim: Text::default(),
        questions: vec![crate::ask::tests::question(2, false)],
    };
    Action::AgentEvents { task: Subject::Task(id), events: vec![Said::TurnStarted, ask], at: 5 }
}

fn unique<T: PartialEq>(list: &[T]) -> bool {
    list.iter().enumerate().all(|(i, item)| !list[..i].contains(item))
}

/// What must hold of a model at rest, whatever was done to it.
/// A capture's drawings, a note still being typed among them as the note it becomes: when
/// annotate mode ends (its pane is gone or live), the note is kept, and that is no change.
fn drawn(material: &crate::capture::Material) -> Vec<crate::capture::Shape> {
    let marks = &material.marks;
    let typed = marks.note.as_ref().map(|(at, field)| (*at, field.text().trim().to_string()));
    let typed = typed.filter(|(_, text)| !text.is_empty()).map(|(at, text)| crate::capture::Shape::Note { at, text });
    marks.shapes.iter().cloned().chain(typed).collect()
}

/// Agents in a terminal are part of the working count.
fn check_waits(m: &Model) -> Result<(), String> {
    let agents = m.agents();
    let running = crate::tasks::Segments::of(&m.tasks.inbox()).running;
    ensure!(
        agents.working == running + agents.in_terminal,
        "working {} is not {running} + {}",
        agents.working,
        agents.in_terminal
    );
    Ok(())
}

/// Terminal sessions' cards: each once, never a task's or a hidden one, never also an Elsewhere
/// row; counted as their state says, an ended one nowhere.
fn check_cards(m: &Model) -> Result<(), String> {
    use crate::sessions::CardState;
    let cards = m.session_cards();
    let keys: Vec<(&str, &str)> = cards.iter().map(|c| (c.row.runner.as_str(), c.row.id.as_str())).collect();
    ensure!(unique(&keys), "a session twice among the cards: {keys:?}");
    for (runner, id) in &keys {
        ensure!(!m.tasks.adopted(runner, id) && !m.is_hidden(runner, id), "card {id}: a task's, or hidden");
    }
    let rows = m.sessions_bar().rows;
    let drawn = m.tasks_view == TasksView::State;
    let both = rows.iter().any(|r| keys.contains(&(r.runner.as_str(), r.id.as_str())));
    ensure!(!drawn || !both, "a card is an Elsewhere row too");
    // List mode walks what is drawn: each heading, its tasks, then its cards.
    if drawn {
        let sections = m.task_sections(m.now);
        let folds = |s: &tasks::TaskSection| s.rows.iter().filter(|r| r.fold.is_some()).count();
        let drawn: usize = sections.iter().map(|s| 1 + s.rows.len() + folds(s) + s.cards.len()).sum();
        let bar = m.sessions_bar();
        let elsewhere = if bar.total > 0 { 1 + bar.rows.len() } else { 0 };
        let rows = m.task_list_rows(TasksView::State, false).len();
        ensure!(rows == drawn + elsewhere, "{rows} list rows for {drawn} drawn and {elsewhere} Elsewhere's");
    }
    let count = |state| cards.iter().filter(|c| c.state == state).count();
    let tasks = m.tasks.needs_you() - m.snoozed_needing();
    ensure!(m.needs_you() == tasks + count(CardState::NeedsYou), "needs you is not tasks + cards");
    ensure!(m.agents().needs_you >= tasks, "the status bar counts {} of {tasks} tasks", m.agents().needs_you);
    let agents = m.agents();
    ensure!(agents.in_terminal == count(CardState::Running), "in a terminal {} of cards", agents.in_terminal);
    let ended = cards.iter().filter(|c| c.state == CardState::Ended);
    ensure!(
        ended.clone().all(|c| c.row.pane.is_none() && c.row.waits_for.is_none()),
        "an ended card waits or has a pane"
    );
    ensure!(cards.iter().all(|c| !c.take_over || c.state == CardState::Ended), "a live card offers to be taken over");
    Ok(())
}

/// What needs the user: each card in the queue is a live agent's, once, those in this week's focus
/// first; a task asks while its foot has something to act on, and ⌘J goes to one that asks first.
fn check_needs(m: &Model) -> Result<(), String> {
    let queue = m.cards_waiting();
    let ids: Vec<TaskId> = queue.iter().map(|w| w.task).collect();
    ensure!(unique(&ids), "a task's card is queued twice: {ids:?}");
    for w in &queue {
        let chat = m.chat(&Subject::Task(w.task)).filter(|chat| chat.transcript.live);
        let front = chat.and_then(|chat| chat.transcript.cards.front()).map(|card| card.ticket);
        ensure!(front == Some(w.ticket), "card {w:?} queued, {front:?} in front");
    }
    let foot = |id: TaskId| crate::chat_page::foot_rows(m, &Subject::Task(id));
    // A sub-agent's view draws none: it asks still.
    let acts = |id: TaskId| match m.foot_drawn(&Subject::Task(id)) {
        // Its own agent's: a member's rows on its foot are the member's (`asks_user`).
        true => crate::chat_page::agent_rows(m, &Subject::Task(id)).iter().any(|row| row.asks.ready),
        false => m.foot_asks(id),
    };
    for task in m.tasks.all() {
        ensure!(task.asks == acts(task.id), "task {} asks: {}, its foot {:?}", task.id, task.asks, foot(task.id));
        let shown = foot(task.id).iter().any(|row| row.asks.ready);
        let member = m.call_agents(&Subject::Task(task.id)).iter().filter_map(Subject::task).any(acts);
        ensure!(!m.foot_drawn(&Subject::Task(task.id)) || shown == (task.asks || member), "task {}'s foot", task.id);
        let needs = task.asks && task.undone() && task.snoozed_until().is_none() && task.group().is_some();
        ensure!(
            !needs || task.group() == Some(crate::tasks::Group::NeedsYou),
            "task {} asks under {:?}",
            task.id,
            task.group()
        );
    }
    let next = m.next_task().and_then(|id| m.tasks.get(id));
    // A member's shows on its task.
    let hosts: Vec<TaskId> = ids.iter().map(|id| m.tasks.host(*id)).collect();
    let asks = |task: &Task| hosts.contains(&task.id) || m.asks_user(task.id);
    let any = m.task_inbox().iter().any(|(_, task)| asks(task) && !m.snoozed(task.id));
    ensure!(!any || next.is_some_and(asks), "a task asks, and ⌘J goes to {:?}", next.map(|task| task.id));
    Ok(())
}

/// The week's focus: four areas at most, each named, of a real week; the editor's ticks four at
/// most, each a row once; only the user opens the editor.
fn check_focus(m: &Model) -> Result<(), String> {
    let areas = m.focus.areas();
    ensure!(areas.len() <= crate::focus::MAX_AREAS, "{} areas", areas.len());
    ensure!(
        areas.iter().all(|a| !a.name.is_empty() && a.name.chars().all(crate::capture::shows)),
        "an area's name not kept"
    );
    ensure!(m.focus.weeks.iter().all(|w| crate::focus::valid_week(&w.week)), "a week that is no week");
    if let Some(edit) = &m.focus_edit {
        let once = edit.ticked.iter().enumerate().all(|(i, r)| !edit.ticked[..i].contains(r));
        ensure!(once && edit.ticked.len() <= crate::focus::MAX_AREAS, "ticked {:?}", edit.ticked);
        ensure!(edit.ticked.iter().all(|r| *r < edit.count) && edit.count == edit.rows.len(), "ticks past the rows");
        ensure!(edit.cursor < edit.count.max(1), "cursor {} of {}", edit.cursor, edit.count);
    }
    Ok(())
}

/// The workbooks are by name, or each has its own place, in order: none lost or doubled by a drag;
/// the top row in that order.
/// A drag in flight carries a row listed or a space shown, to a place among them.
fn check_reorder(m: &Model) -> Result<(), String> {
    let orders: Vec<Option<u32>> = m.workbooks.list.iter().map(|book| book.order).collect();
    let by_name = orders.iter().all(Option::is_none);
    let placed = orders.iter().all(Option::is_some) && orders.windows(2).all(|pair| pair[0] < pair[1]);
    ensure!(by_name || placed, "workbooks' places {orders:?}");
    // The row: Home first, each open space once (a tab's), every one placed.
    let row: Vec<&Owner> = m.spaces.iter().map(|space| &space.of).collect();
    ensure!(row.first() == Some(&&Owner::Home), "the row does not start with Home: {row:?}");
    let once = row.iter().enumerate().all(|(at, of)| !row[..at].contains(of));
    let open = m.tabs.iter().all(|tab| row.contains(&&tab.space))
        && row[1..].iter().all(|of| m.tabs.iter().any(|tab| tab.space == **of));
    ensure!(once && open, "the row is not the open spaces: {row:?}");
    ensure!(m.spaces.iter().all(|space| space.placed), "a space with no place on the row");
    // One order: the workspaces' spaces shown, wherever the others are, as the list has them.
    let book = |of: &Owner| m.space_book(of).and_then(|book| m.workbooks.list.iter().position(|b| b.id == book.id));
    let books: Vec<usize> = m.shown_spaces().iter().filter_map(|space| book(&space.of)).collect();
    ensure!(books.is_sorted(), "the row's workspaces are not in the list's order: {books:?}");
    let Some(Reorder { item, to }) = m.reorder() else { return Ok(()) };
    let len = match item {
        ReorderItem::Space { of } => {
            let shown = m.shown_spaces().iter().any(|space| space.of == *of);
            ensure!(shown, "a drag carries space {of:?} to {to}");
            m.shown_spaces().len()
        }
        ReorderItem::Repo { path } => {
            let entries = m.repo_entries();
            let own = entries.iter().any(|at| m.repo_dirs.dirs[*at].path == *path);
            let repo = m.repos.iter().any(|repo| repo.path == *path);
            ensure!(own && repo && !m.repo_dirs.fixed, "a drag carries repository {path:?}, not an entry");
            entries.len()
        }
        ReorderItem::Project { path } => {
            let places = m.projects.places(path);
            ensure!(places.is_some(), "a drag carries project {path:?}, not listed");
            places.map_or(0, |(_, most)| most + 1)
        }
    };
    ensure!(*to < len, "a drag's place {to} of {len}");
    Ok(())
}

/// Back and forward hold spaces on the row (or Home), each once, never the one on show.
fn check_history(m: &Model) -> Result<(), String> {
    let (back, forward) = (&m.space_history.back, &m.space_history.forward);
    let all: Vec<&Owner> = back.iter().chain(forward).collect();
    for (at, of) in all.iter().enumerate() {
        ensure!(*of != m.space(), "the space on show {of:?} is in its own history");
        ensure!(!all[..at].contains(of), "{of:?} is in the history twice");
        let shown = **of == Owner::Home || m.shown_spaces().iter().any(|space| space.of == **of);
        ensure!(shown, "{of:?} in the history is not on the row");
    }
    ensure!(
        back.len() <= crate::model::space_history::KEPT && forward.len() <= crate::model::space_history::KEPT,
        "history over its cap"
    );
    Ok(())
}

/// Each recording is of a terminal its task reaches, one a task.
fn check_recordings(m: &Model) -> Result<(), String> {
    let mut tasks = std::collections::BTreeSet::new();
    for (pane, r) in &m.recordings {
        ensure!(
            m.pane_access(*pane, crate::tasks::Caller::Task(r.task)).is_ok(),
            "task {} records {pane}, not its own",
            r.task
        );
        let seen = m.agent.panes.get(pane).is_some_and(|g| g.level >= crate::agent_mode::Level::See);
        let kind = m.pane(*pane).map(|p| &p.kind);
        ensure!(
            matches!(kind, Some(Kind::Terminal)) || matches!(kind, Some(Kind::Web { .. })) && seen,
            "a recording of {pane}, neither a terminal nor a page at See"
        );
        ensure!(tasks.insert(r.task), "task {} records two panes", r.task);
    }
    Ok(())
}

/// A page a task uses is a web page at See or more, its use not over.
fn check_page_uses(m: &Model) -> Result<(), String> {
    for ((pane, _), last) in &m.agent.using {
        let web = matches!(m.pane(*pane).map(|p| &p.kind), Some(Kind::Web { .. }));
        ensure!(web && !m.shows_no_web_page(*pane), "a use of {pane}, no web page");
        ensure!(m.agent.level(*pane) >= crate::agent_mode::Level::See, "a use of {pane}, off");
        ensure!(m.now < last.at.saturating_add(crate::agent_mode::LIVE_TURN_MS), "a use of {pane} long over");
        ensure!(m.web_paints(*pane), "{pane} is used and hidden");
    }
    Ok(())
}

/// An act shows only on a pane at See and act; its cursor, at any moment and
/// either way of motion, is somewhere real, marks only once there, and asks for no frames under Reduce Motion.
fn check_acts(m: &Model) -> Result<(), String> {
    let spots = crate::act::Spots {
        robot: crate::act::Point { x: 300., y: -12. },
        header: crate::act::Point { x: 40., y: -12. },
        corner: crate::act::Point { x: 280., y: 20. },
    };
    for (pane, act) in &m.acts {
        let at = m.agent.panes.get(pane).map(|grant| grant.level);
        ensure!(at == Some(Level::Act), "an act on pane {pane} at {at:?}");
        ensure!(act.kind.acts() || act.kind.whole(), "a {:?} replayed on pane {pane}", act.kind);
        ensure!(crate::act::aimable(act.target) == act.target, "pane {pane}'s act aims at {:?}", act.target);
        let times = [0, act.at, act.at.saturating_add(150), act.at.saturating_add(crate::act::GLIDE_MS), u64::MAX];
        for (now, calm) in times.into_iter().flat_map(|now| [(now, false), (now, true)]) {
            let Some(ghost) = crate::act::ghost(act, now, calm, spots) else { continue };
            ensure!(ghost.at.x.is_finite() && ghost.at.y.is_finite(), "pane {pane}'s cursor at {:?}", ghost.at);
            ensure!((0. ..=1.).contains(&ghost.alpha), "pane {pane}'s cursor shows {}", ghost.alpha);
            ensure!(!(ghost.moving && calm), "pane {pane}'s cursor moves under Reduce Motion: {ghost:?}");
            ensure!(ghost.moving || ghost.trail.is_none(), "pane {pane}'s cursor rests with a trail: {ghost:?}");
            ensure!((0. ..=1.).contains(&ghost.lit), "pane {pane}'s mark shows {}", ghost.lit);
        }
    }
    Ok(())
}

/// Each paired worker once, by id and by name: a `%name` tag names one.
fn check_workers(m: &Model) -> Result<(), String> {
    for (at, w) in m.workers.iter().enumerate() {
        let twin = m.workers[..at].iter().any(|seen| seen.id == w.id || seen.name.eq_ignore_ascii_case(&w.name));
        ensure!(!twin, "worker {:?} ({}) is paired twice", w.id, w.name);
        ensure!(crate::compose::taggable('%', &w.name), "worker {:?}'s name {:?} is no `%` tag", w.id, w.name);
        // A disk said has a size and no more free than it.
        let disk = w.vitals.as_ref().and_then(|v| v.disk);
        ensure!(disk.is_none_or(|(free, total)| total > 0 && free <= total), "worker {:?}'s disk {disk:?}", w.id);
        let ram = w.vitals.as_ref().and_then(|v| v.ram);
        ensure!(ram.is_none_or(|(used, total)| total > 0 && used <= total), "worker {:?}'s memory {ram:?}", w.id);
        let cores = w.vitals.as_ref().map_or(&[][..], |v| &v.cores);
        ensure!(
            cores.len() <= crate::load::MAX_CORES && cores.iter().all(|c| *c <= 100),
            "worker {:?}'s cores {cores:?}",
            w.id
        );
    }
    // A row open only for a worker listed, once.
    for (at, id) in m.machines_open.iter().enumerate() {
        ensure!(!m.workers_read || m.workers.iter().any(|w| w.id == *id), "worker {id:?}'s row open, not paired");
        ensure!(!m.machines_open[..at].contains(id), "worker {id:?}'s row open twice");
    }
    for (at, open) in m.machine_repos_open.iter().enumerate() {
        ensure!(!m.workers_read || m.workers.iter().any(|w| w.id == open.0), "{open:?} open, its worker not paired");
        ensure!(!m.machine_repos_open[..at].contains(open), "{open:?} open twice");
    }
    for (id, trees) in &m.trees {
        ensure!(m.workers.iter().any(|w| w.id == *id), "worker {id:?}'s worktrees kept, not paired");
        ensure!(trees.reading || trees.going.is_none(), "a worktree of {id:?} goes, and nothing says when");
    }
    Ok(())
}

/// A call's member is by id alone: on no list, in no space, and of a task on the list.
fn check_members(m: &Model) -> Result<(), String> {
    // A task is found by halving its list (`tasks::placed`).
    let by_id = |tasks: &[crate::tasks::Task]| tasks.is_sorted_by(|a, b| a.id < b.id);
    ensure!(by_id(&m.tasks.list) && by_id(&m.tasks.members), "the tasks are out of the order of their ids");
    ensure!(m.tasks.list.iter().all(|t| t.member_of.is_none()), "a member is on the list");
    let member = |id: &TaskId| m.tasks.members.iter().any(|t| t.id == *id);
    ensure!(!m.tasks.list.iter().any(|t| member(&t.id)), "a member's id is on the list too");
    for t in &m.tasks.members {
        let host = t.member_of.filter(|id| m.tasks.list.iter().any(|h| h.id == *id));
        ensure!(host.is_some(), "member {} of {:?}, which is not on the list", t.id, t.member_of);
        ensure!(m.task_space(t.id) == m.task_space(m.tasks.host(t.id)), "member {} is not in its task's space", t.id);
    }
    for (task, call) in m.tasks.list.iter().filter_map(|task| Some((task, task.board.as_ref()?))) {
        let mine = |id: TaskId| m.tasks.members.iter().any(|t| t.id == id && t.member_of == Some(task.id));
        ensure!(call.members.len() <= crate::call::MOST, "task {} calls {} agents", task.id, call.members.len());
        ensure!(call.members.iter().filter_map(|m| m.task).all(mine), "task {} calls a task not its member", task.id);
        let begun = !matches!(call.phase, Phase::Filed | Phase::Apart);
        ensure!(!begun || call.members.iter().all(Member::settled), "{:?}, a member not through", call.phase);
        ensure!(
            !call.answered || matches!(call.phase, Phase::Answer | Phase::Over),
            "{:?}, its mediator's answer in",
            call.phase
        );
        // The mediator does not start while they have the task.
        let subject = Subject::Task(task.id);
        ensure!(
            !call.phase.waits() || task.session.is_some() || m.agent_start(&subject).is_none(),
            "task {} would start",
            task.id
        );
        ensure!(
            !task.undone() || !call.phase.waits() || m.call_runs(task.id),
            "task {}'s call is not at work",
            task.id
        );
    }
    ensure!(m.agent.made.keys().all(|pane| m.pane(*pane).is_some()), "a closed pane is still an agent's");
    ensure!(m.agent.asker.is_none(), "an agent's request outlived its step");
    // While they work apart, no member reaches another's pane.
    for t in &m.tasks.members {
        let host = m.tasks.host(t.id);
        let call = m.tasks.get(host).and_then(|h| h.board.as_ref()).filter(|call| call.phase.waits() && !call.shared);
        let others = m.agent.made.iter().filter(|(_, by)| **by != t.id && **by != host && m.tasks.host(**by) == host);
        for (pane, by) in others.filter(|_| call.is_some()) {
            let caller = Caller::Task(t.id);
            let used = m.app_may(*pane, caller, crate::agent_mode::AppUse::Read).is_ok();
            ensure!(!used && m.pane_access(*pane, caller).is_err(), "member {} reaches {by}'s pane {pane}", t.id);
        }
    }
    // The drawer is its task's; a tab shows a member of it, and its card is one of the call's.
    if let Some(talk) = &m.talk {
        ensure!(talk.task.task().is_none_or(|id| !member(&id)), "the drawer is a member's");
        for shown in [m.lane(&talk.task), m.addressed(&talk.task)] {
            ensure!(m.hosted(&shown) == talk.task, "{:?} shows {shown:?}", talk.task);
        }
        let on = m.lanes(&talk.task).iter().filter(|lane| lane.on).count();
        ensure!(on == usize::from(!m.lanes(&talk.task).is_empty()), "{on} tabs are on");
    }
    if m.tasks.members.is_empty() {
        return Ok(());
    }
    // By id, the ways that do not start from the list.
    let of = |owner: &Owner| owner.task().is_some_and(|id| member(&id));
    ensure!(!m.tabs.iter().any(|tab| of(&tab.space)), "a tab is a member's");
    for space in &m.spaces {
        ensure!(!of(&space.of), "a space is a member's");
        ensure!(!m.members(&space.of).iter().any(member), "a member joined {:?}", space.of);
    }
    ensure!(!m.workbooks.list.iter().any(|b| b.task.is_some_and(|id| member(&id))), "a workspace is bound to a member");
    ensure!(!m.remote_agents().iter().any(|a| a.task.is_some_and(|id| member(&id))), "a phone's agents hold a member");
    ensure!(!m.opened.iter().filter_map(Subject::task).any(|id| member(&id)), "a member's conversation is on the rail");
    // A task shows what its call says; the user's Done, hold or dismissal stays.
    for task in &m.tasks.list {
        let open = task.undone() && task.state != State::Parked && task.snoozed_until().is_none();
        let said = m.call_state(task).filter(|_| open);
        ensure!(task.shown() == said.unwrap_or(task.state), "task {} shows {:?}, not {said:?}", task.id, task.shown());
        // The same said from its members alone.
        let of = |id: TaskId| m.tasks.members.iter().filter(move |t| t.member_of == Some(id) && !t.dismissed);
        let card = |t: &Task| {
            m.chat(&Subject::Task(t.id)).is_some_and(|c| c.transcript.live && !c.transcript.cards.is_empty())
        };
        let asks = of(task.id).any(|t| t.asks || card(t));
        ensure!(!(open && asks) || task.shown() == State::NeedsYou, "task {} does not say a member asks", task.id);
        let works = of(task.id).any(|t| t.state == State::Running);
        ensure!(!(open && works) || matches!(task.shown(), State::NeedsYou | State::Running), "task {} works", task.id);
    }
    // A member's question that waits is in the queue once, and its task is one that asks.
    let queue = m.cards_waiting();
    for chat in m.chats.iter().filter(|chat| chat.transcript.live && chat.form().is_some()) {
        let Some(id) = chat.subject.task().filter(member) else { continue };
        let Some(ticket) = chat.transcript.cards.front().map(|card| card.ticket) else { continue };
        let times = queue.iter().filter(|w| (w.task, w.ticket) == (id, ticket)).count();
        let free = |id: TaskId| {
            let task = m.tasks.there(id).filter(|task| task.undone());
            task.is_some_and(|task| m.back_at(task).is_none_or(|until| until <= m.now)) && !m.put_away(id)
        };
        let host = m.tasks.host(id);
        let waits = free(id) && free(host);
        ensure!(times == usize::from(waits), "member {id}'s question {ticket} is in the queue {times} times");
        ensure!(!waits || m.asks_user(host), "task {host} does not ask, its member {id} does");
    }
    Ok(())
}

fn check(m: &Model) -> Result<(), String> {
    check_members(m)?;
    ensure!(m.any_project() == !m.project_names().is_empty(), "the box offers projects and lists none, or the reverse");
    // A language server runs only where the user turned it on, two at most.
    let wanted = m.language_wanted();
    ensure!(wanted.len() <= 2 && wanted.iter().all(|w| m.language_on(&w.repo)), "servers: {wanted:?}");
    // Under the code view no key goes to a pane.
    if m.code_here() {
        let talks = m.talk.as_ref().is_some_and(|t| t.keys && m.talk_pane(&t.task).is_some());
        let hidden = talks || m.live.is_some() || m.visual.is_some() || m.keyboard_terminal().is_some();
        ensure!(!hidden, "keys go to a pane under the code view, in {:?}", m.mode());
    }
    // A task's runs are few and in order, each shown once in its conversation.
    for task in m.tasks.list.iter().filter(|t| !t.runs.is_empty()) {
        let mut rows = Vec::new();
        m.dispatch_rows(&Subject::Task(task.id), &Default::default(), &mut rows);
        let ids: std::collections::BTreeSet<_> = (rows.iter())
            .filter_map(|row| if let crate::chat_page::Row::Board { id, .. } = row { Some(*id) } else { None })
            .collect();
        ensure!(task.runs.len() <= crate::dispatch::RUNS_MOST, "task {} keeps {} runs", task.id, task.runs.len());
        ensure!(task.runs.is_sorted_by(|a, b| a.n < b.n), "task {}'s runs are out of order", task.id);
        ensure!(ids.len() == rows.len() && rows.len() >= task.runs.len(), "task {} shows a run twice or not", task.id);
    }
    // What waits in a task for Send is kept with it, and nothing answered is.
    for d in &m.dispatches {
        let Some(task) = m.tasks.get(d.task) else { continue };
        let kept = task.waits.as_ref().map(|waits| &waits.proposal);
        let lasting = d.proposal.as_ref().filter(|p| super::ask_bar::lasts(p));
        ensure!(kept == lasting, "task {} keeps {kept:?}, not {lasting:?}", d.task);
    }
    // Another theme than the one in use is drawn only while Color Theme… is open.
    if m.theme_previewed() && m.palette.as_ref().is_none_or(|p| p.themes.is_none()) {
        return Err("a theme's preview outlived its list".into());
    }
    // Design is of an app's pane that is there, its flag on.
    if let Some(d) = &m.design {
        let app = crate::model::web::Page::App { id: d.app.clone() };
        let there = matches!(m.pane(d.pane).map(|p| &p.kind), Some(Kind::Page { page }) if *page == app);
        if !there || !m.applets.on {
            return Err(format!("app {:?} is in Design, its pane {} gone or the flag off", d.app, d.pane));
        }
    }
    // A kept job is its task's worker's: a task on this Mac, or on another worker, has none.
    if let Some(t) = m.tasks.list.iter().find(|t| t.job.as_ref().is_some_and(|j| Some(j.worker) != t.machine)) {
        return Err(format!("task {} keeps a job not its worker's", t.id));
    }
    // The Curtain up keeps the display on and unlocked, whatever Stay awake says, but on a low battery.
    ensure!(
        m.curtain.is_none() || m.curtain_below_floor() || m.awake.held == crate::awake::Hold::Unlocked,
        "the Curtain is up but {:?} is held",
        m.awake.held
    );
    // The rail's list of checkouts has each listed one once, its rows by part.
    if let Some(places) = m.rail_places() {
        let listed: std::collections::BTreeSet<_> =
            m.repos.iter().flat_map(|repo| super::super::worktrees::paths(repo)).collect();
        let rows: std::collections::BTreeSet<_> = places.iter().map(|place| place.path.as_str()).collect();
        ensure!(rows == listed && rows.len() == places.len(), "the rail lists {rows:?} of {listed:?}");
        ensure!(places.is_sorted_by_key(|place| place.part), "the rail's list is out of order: {places:?}");
    }
    // The side rail is never on ottospace's display, and pinned it is out.
    if let Some(rail) = m.side_rail() {
        ensure!(Some(rail.display) != m.main_display(), "the side rail is on Taloplex's display");
        ensure!(rail.out || !rail.pinned, "a pinned side rail is in");
        let read = m.rail_lines().iter().filter(|l| matches!(l, rail_review::Line::File { done: true, .. })).count();
        ensure!(read <= m.rail_done(), "more files drawn read than are");
    }
    check_run_folds(m)?;
    check_asleep(m)?;
    check_recordings(m)?;
    let web = |id: &PaneId| m.pane(*id).is_some_and(|p| matches!(p.kind, Kind::Web { .. }));
    ensure!(m.local_asks.iter().all(|a| web(&a.pane)) && m.local_kept.iter().all(web), "a local ask of no web pane");
    check_page_uses(m)?;
    check_history(m)?;
    check_ax_mode(m)?;
    check_comment(m)?;
    check_briefs(m)?;
    check_models(m)?;
    check_needs(m)?;
    check_focus(m)?;
    for wait in &m.program_edits {
        let file = m.pane(wait.pane).is_some_and(|p| matches!(p.kind, Kind::File { .. }));
        let shell = m.pane(wait.terminal).is_some_and(|p| p.kind == Kind::Terminal);
        ensure!(file && shell, "a program waits on no viewer, or in no terminal: {wait:?}");
        ensure!(m.program_edits.iter().filter(|w| w.pane == wait.pane).count() == 1, "two wait on {}", wait.pane);
    }
    check_zoom(m)?;
    // Ask's panel holds the keyboard only while say anything listens: never under the Curtain or with ⌘↵ armed.
    let keys = m.ask_keys();
    let listens = m
        .dictation
        .as_ref()
        .is_some_and(|on| on.target == crate::dictation::Target::Ask && on.press == Press::HandsFree);
    ensure!(
        !keys.hold || (listens && m.curtain.is_none() && keys.enter && keys.escape && !keys.send),
        "Ask holds the keyboard: {keys:?}"
    );
    check_workers(m)?;
    check_acts(m)?;
    // A row is marked for what opened behind: never the workspace on show's.
    ensure!(!m.opened_behind.iter().any(|(of, _)| of == m.space()), "the workspace on show is marked opened");
    // A snooze is no start: never missed.
    let missed = |t: &Task| t.later.as_ref().is_some_and(|l| l.then == crate::later::Then::Back && l.missed);
    ensure!(!m.tasks.list.iter().any(missed), "a snooze missed");
    // The Changes section keeps only plain paths, at most its cap, none of them a branch's.
    if let crate::changes::Locals::Read(files) = &m.changes_bar.locals {
        let plain = |p: &str| !p.is_empty() && p.split('/').all(crate::explorer::listable);
        ensure!(files.len() <= crate::changes::MAX_LOCAL, "{} local changes", files.len());
        ensure!(
            files.iter().all(|f| plain(&f.path) && f.area != crate::changes::Area::Branch),
            "a local change {files:?}"
        );
    }
    // A program's ask, and the "always" the user gave, last only while their pane does; an ask
    // past the cap holds no text.
    for pane in m.copy_asks.keys().chain(&m.copy_always) {
        ensure!(m.pane(*pane).is_some(), "a copy ask or always for pane {pane}, gone");
    }
    ensure!(m.copy_asks.values().all(|ask| !ask.too_large || ask.text.is_empty()), "a refused ask holds its text");
    check_waits(m)?;
    // A dictation that keeps its words has its box open.
    if let Some(on) = &m.dictation {
        ensure!(!on.keep || m.dictate_open(&on.target), "dictation {:?} into {:?}, closed", on.id, on.target);
    }
    check_cards(m)?;
    check_slots(m)?;
    check_offers(m)?;
    check_selected(m)?;
    check_reorder(m)?;
    // A bug report: only with a repository to file it in, over everything, its marks within bounds.
    if let Some(report) = &m.bug {
        ensure!(m.bug_repo.is_some(), "a bug report with no repository");
        ensure!(m.confirm.is_some() || m.mode() == Mode::Annotate, "a bug report under {:?}", m.mode());
        ensure!(report.marks.len() <= crate::bug::MAX_MARKS, "{} marks", report.marks.len());
        ensure!(report.typing.is_none_or(|n| report.mark(n).is_some()), "the comment of a mark that is gone types");
        let unit = |r: &[f64; 4]| r.iter().all(|v| (0.0..=1.0).contains(v)) && r[0] + r[2] <= 1.0 && r[1] + r[3] <= 1.0;
        ensure!(report.marks.iter().filter_map(|mark| mark.rect.as_ref()).all(unit), "a mark off the picture");
        ensure!(m.live.is_none(), "an app is live over the bug report");
    }
    check_viewers(m)?;
    check_explorers(m)?;
    check_reviews(m)?;
    // A web pane shows a web page or a file, or none known (left for `about:blank`): never a script
    // or another app's link, nor a user before its host.
    for pane in &m.panes {
        if let Kind::Web { url, .. } = &pane.kind {
            let web = url.is_empty() || crate::model::web::page_url(url).as_deref() == Some(url.as_str());
            ensure!(web, "web pane {} of {url:?}", pane.id);
        }
        // A profile is a name `profile_name` keeps as it is: never a path.
        if let Kind::Web { profile: Some(name), .. } = &pane.kind {
            let kept = crate::model::web::profile_name(name);
            ensure!(kept.as_deref() == Some(name.as_str()), "web pane {} of profile {name:?}", pane.id);
        }
    }
    // A btw answer's words ("Redis": only its maker's) in the composer are never in the state.
    if let Some(("talk" | "compose", field)) = m.field() {
        ensure!(!field.text().contains("Redis") || m.field_hidden(), "a btw answer in the state: {:?}", field.text());
    }
    // An owned pane holds an app's window; only an owned pane's unsaved changes are kept.
    for pane in m.panes.iter().filter(|p| p.owned) {
        ensure!(matches!(pane.kind, Kind::App { .. }), "owned pane {} holds {:?}", pane.id, pane.kind);
    }
    let owned = |id: &PaneId| m.pane(*id).is_some_and(|p| p.owned);
    ensure!(m.edited.iter().all(owned), "unsaved changes kept for {:?}", m.edited);
    // The shell's loop sleeps until `next_due`: nothing but the calendar comes due sooner.
    if let Some(at) = m.next_due() {
        ensure!(m.due(at), "next due at {at}, not due then");
        let sooner = at.checked_sub(1).is_some_and(|before| m.due(before) && !m.calendar.due(before));
        ensure!(!sooner, "due before next due {at}");
    }
    // The Repos list: each entry once, pinned ones first; the repositories in its order.
    let dirs = &m.repo_dirs.dirs;
    let once = dirs.iter().enumerate().all(|(i, d)| dirs[..i].iter().all(|e| e.path != d.path));
    ensure!(once && dirs.is_sorted_by_key(|d| !d.pinned), "the Repos entries: {dirs:?}");
    let places: Vec<usize> = m.repos.iter().map(|r| m.repo_dirs.place(&r.path).unwrap_or(usize::MAX)).collect();
    ensure!(places.is_sorted(), "the repositories are out of the list's order: {places:?}");
    ensure!(m.repos_open.iter().all(|open| dirs.iter().any(|d| d.path == *open)), "an open group with no entry");
    // A checkout's dot stands only for a listed checkout: one removed keeps no read or pulse.
    ensure!(m.heads.keys().all(|path| m.repo_listed(path)), "a dot for a checkout that is gone: {:?}", m.heads.keys());
    // A task the user marked done has no agent at work: none runs, or its stop was asked. Nor
    // is one put away (Done, Later) on the drawer's rail. One still snoozed was put away with
    // Later, and a report of done waits for its agent's news (`settle_finish` wakes it then).
    for id in m.finish.away.iter().copied() {
        let subject = Subject::Task(id);
        let done = !m.snoozed(id) && m.tasks.get(id).is_some_and(|t| t.state == State::Done);
        ensure!(!done || !m.agent_runs(&subject) || m.is_ending(&subject), "done task {id} has a running agent");
        ensure!(!m.rail().contains(&rail::RailItem::Task { id }), "task {id} put away is on the rail");
    }
    // A snoozed task's agent runs (put away, or opened since: a preview); once it has worked, only while it works.
    // One snoozed for a time sleeps through its agent's news and end, until its time.
    for snooze in m.finish.snoozed.iter().filter(|snooze| snooze.until.is_some()) {
        ensure!(snooze.until.is_some_and(|until| m.now < until), "task {}'s time snooze is over", snooze.task);
    }
    let untimed = m.finish.snoozed.iter().filter(|snooze| snooze.until.is_none());
    for (id, worked) in untimed.map(|snooze| (snooze.task, snooze.worked)) {
        let running = m.tasks.get(id).is_some_and(|t| t.state == State::Running) || m.call_works(id);
        let alive = m.call_runs(id);
        ensure!(alive && (running || !worked), "snoozed task {id}: worked {worked}, running {running}");
    }
    let offered = m.finish.offer.as_ref().map(|offer| offer.task);
    ensure!(offered.is_none_or(|id| m.put_away(id)), "Done of task {offered:?} offered back, not put away");
    // A dismissed notice is kept only of a kind that stays until fixed, one of each.
    let kinds: Vec<crate::notice::Kind> = m.notice_hidden.iter().map(|n| n.kind).collect();
    let once = kinds.iter().enumerate().all(|(i, kind)| !kind.held() && !kinds[..i].contains(kind));
    ensure!(once, "dismissed notices: {:?}", m.notice_hidden);
    // A key's score is between none and the ceiling, however its clock went.
    let scored =
        |used: &crate::key_use::Use| used.score.is_finite() && (0.0..=crate::key_use::MOST).contains(&used.score);
    ensure!(m.key_use.uses().all(|(_, used)| scored(&used)), "key counts out of range: {:?}", m.key_use);
    // Agent mode: every app pane has a grant, and only it. One above Off is to a task that works
    // in the pane's workspace; a pane in no task's is Off.
    // Every city's camera inside its clamps and of numbers.
    m.cameras_sound()?;
    // A city only on an empty place, only of a listed checkout; never Home's, but the side rail
    // keeps the last workspace's there (`rail_kept`, seed 2655).
    for at in m.empty_places() {
        let Some(city) = m.city_at(at) else { continue };
        ensure!(m.repo_listed(city.dir), "a city of an unlisted folder: {}", city.dir);
        let tab = m.tab_at(at);
        let rail = at == crate::model::city::At::Rail;
        ensure!(rail || tab != Some(crate::model::HOME_TAB), "a city on Home");
        // Go-to lights a city only while it lists that city's files, its best at most.
        let lit = &city.goto;
        let listing = m.goto_folder() == Some(city.dir);
        ensure!(listing || (lit.files.is_empty() && lit.selected.is_none()), "go-to lights a city it does not list");
        ensure!(lit.files.len() <= crate::model::city::GOTO_LIT, "go-to lights {} files", lit.files.len());
    }
    // A city pane on show is its tab's city: none drawn a second time behind.
    let city_pane = m
        .layout
        .as_ref()
        .is_some_and(|t| t.leaves().iter().any(|id| m.pane(*id).is_some_and(|p| p.kind == Kind::City)));
    ensure!(!(city_pane && m.behind_tab().is_some()), "a city behind a tab with a city pane");
    // A pane lets a city show only over its tab's city behind, and never under 0.6; an app pane never.
    for pane in &m.panes {
        let opacity = m.pane_opacity(pane.id);
        let behind = m.city_behind().is_some() && m.tab_of(pane.id) == Some(m.tabs[m.active].id);
        let app = matches!(pane.kind, Kind::App { .. });
        ensure!(opacity == 1. || (behind && !app && opacity >= 0.6), "pane {} at {opacity}", pane.id);
    }
    {
        let apps: Vec<PaneId> = m
            .tab_panes()
            .into_iter()
            .flatten()
            .filter(|id| m.pane(*id).is_some_and(|p| crate::agent_mode::grantable(&p.kind)))
            .collect();
        let known: Vec<PaneId> = m.agent.panes.keys().copied().collect();
        ensure!(
            apps.iter().all(|id| known.contains(id)) && known.len() == apps.len(),
            "grants {known:?} for app panes {apps:?}"
        );
        // Every app pane is at the user's pick, else the default, for every task; never above its profile's cap.
        for (pane, grant) in &m.agent.panes {
            let cap = m.profile_of(*pane).map_or(crate::agent_mode::Level::Act, |name| m.profile_rule(&name).0);
            let default = match m.pane(*pane).map(|pane| &pane.kind) {
                Some(Kind::Terminal) if m.agent.terminals.contains_key(pane) => crate::agent_mode::Level::Act,
                Some(Kind::Terminal) => crate::agent_mode::Level::See,
                _ => m.agent.default,
            };
            let want = m.agent.chosen.get(pane).copied().unwrap_or(default).min(cap);
            ensure!(grant.level == want, "pane {pane} at {grant:?}, its pick or the default is {want:?}");
        }
        ensure!(m.agent.menu.is_none_or(|menu| known.contains(&menu.pane)), "the agent menu on no app pane");
        let terminal = |pane: &PaneId| m.pane(*pane).is_some_and(|pane| pane.kind == Kind::Terminal);
        ensure!(m.agent.terminals.keys().all(terminal), "an agent's terminal is none: {:?}", m.agent.terminals);
        // A pick is kept only for a pane with a grant; a restored one waits only in an empty pane.
        ensure!(m.agent.chosen.keys().all(|pane| known.contains(pane)), "a pick {:?} of no app pane", m.agent.chosen);
        let waits =
            |pane: &PaneId| m.pane(*pane).is_some_and(|pane| matches!(pane.kind, Kind::Empty | Kind::Slot { .. }));
        ensure!(m.agent.restored.keys().all(waits), "a kept level waits on a pane that is not empty or a slot");
    }
    // The key reference lists every binding that is on once: in its group, or known.
    let reference = m.key_reference(|_| true);
    let keys =
        reference.groups.iter().flat_map(|(_, lines)| lines).filter(|l| matches!(l, crate::key_use::Line::Key { .. }));
    ensure!(keys.count() + reference.known.len() == crate::key_use::ALL.len(), "the key reference: {reference:?}");
    // Projects is open, or has the rail's keyboard, only while a folder is set; each listed once,
    // those the user placed first.
    let projects_shown =
        m.sidebar() == Some(Section::Projects) || m.rail_focus == Some(zones::RailFocus::Left(Section::Projects));
    ensure!(!projects_shown || m.projects.on, "the Projects section with no folder");
    let order: Vec<&String> = m.projects.ordered().into_iter().map(|p| &p.path).collect();
    ensure!(unique(&order) && order.len() == m.projects.listed.len(), "projects listed as {order:?}");
    let rows = m.project_rows();
    let first = |w: &[crate::projects::Row]| w[0].placed || !w[1].placed || w[0].group != w[1].group;
    ensure!(rows.windows(2).all(first), "a placed project after one not placed");
    ensure!(rows.is_sorted_by_key(|row| row.group), "the headings out of order");
    ensure!(!rows.iter().any(|r| r.placed && r.group == crate::projects::Group::Quiet), "a placed project is quiet");
    // Routines is open, or has the rail's keyboard, only while there is a folder; each name once,
    // a row for each routine and each file that did not read.
    let routines_shown =
        m.sidebar() == Some(Section::Routines) || m.rail_focus == Some(zones::RailFocus::Left(Section::Routines));
    ensure!(!routines_shown || m.routines.on(), "the Routines section with no folder");
    let names: Vec<String> = m.routines.listed.iter().map(|r| r.name.to_lowercase()).collect();
    ensure!(unique(&names), "routines named twice: {names:?}");
    let rows = m.routines.listed.len() + m.routines.broken.len();
    let drawn = m.routines.rows(|name| m.routine_run_of(name)).len();
    ensure!(drawn == rows, "routine rows {drawn} of {rows}");
    let armed: Vec<String> = m.routines.arms.iter().map(|a| a.name.to_lowercase()).collect();
    ensure!(unique(&armed) && armed.len() <= MAX_ROUTINES, "routines armed as {armed:?}");

    // Skills is open, or has the rail's keyboard, only while there is a home; a row each skill.
    let skills_shown =
        m.sidebar() == Some(Section::Skills) || m.rail_focus == Some(zones::RailFocus::Left(Section::Skills));
    ensure!(!skills_shown || m.skills.on, "the Skills section with no home");
    ensure!(m.skills.rows().len() == m.skills.listed.len(), "skill rows");
    let order: Vec<_> = m.skills.listed.iter().map(|s| (s.scope, s.runner)).collect();
    ensure!(order.is_sorted(), "skills out of order: {order:?}");

    // Machines is open, or has the rail's keyboard, only with the `workers` flag.
    let machines_shown =
        m.sidebar() == Some(Section::Machines) || m.rail_focus == Some(zones::RailFocus::Left(Section::Machines));
    ensure!(!machines_shown || m.features.on(Feature::Workers), "the Machines section with the flag off");

    // History is open, or has the rail's keyboard, only while sessions are read; newest first.
    let history_shown =
        m.sidebar() == Some(Section::History) || m.rail_focus == Some(zones::RailFocus::Left(Section::History));
    ensure!(!history_shown || m.history.on, "the History section with no sessions read");
    let newest: Vec<_> = m.history.listed.iter().map(|s| std::cmp::Reverse(s.last_activity)).collect();
    ensure!(newest.is_sorted() && newest.len() <= crate::history::MAX_READ, "history out of order");
    ensure!(m.history_shown().len() <= crate::history::MAX_HISTORY, "history rows over the cap");
    // History's look is read-only: nothing to write, resume or take over.
    if let Some(talk) = m.talk.as_ref().filter(|talk| m.history_inspects(&talk.task)) {
        let live = m.chat(&talk.task).is_some_and(|chat| chat.transcript.live);
        ensure!(!live && m.composer_button().is_none() && !m.take_over_ready(&talk.task), "History's look writable");
    }

    // The Calendar is open, or has the rail's keyboard, only while a feed is set.
    let calendar_shown =
        m.sidebar() == Some(Section::Calendar) || m.rail_focus == Some(zones::RailFocus::Left(Section::Calendar));
    ensure!(!calendar_shown || m.calendar.on, "the Calendar section with no feed");
    ensure!((-7..=7).contains(&m.calendar.day), "the Calendar's day {} is not held", m.calendar.day);
    ensure!(m.calendar.day >= m.calendar.first_day(), "the Calendar shows day {}, cut by the cap", m.calendar.day);
    // Only a pane's copy has cells to light.
    ensure!(m.clip.as_ref().is_none_or(|c| c.range.is_none() || c.pane.is_some()), "a copy's cells in no pane");
    // The meeting banner is of an event that runs, with no call on.
    if let Some(event) = m.calendar.banner(m.now) {
        ensure!(calendar::stage(event, m.now) == calendar::Stage::Running, "a banner for an event that does not run");
        ensure!(m.calendar.in_call != Some(true) || m.calendar.in_other_call(event), "a banner in the meeting's call");
    }
    // Native conversations: live only while their agent runs; a card only while live; a
    // Deny's message only over a card; one transcript each.
    for chat in &m.chats {
        let (subject, t) = (&chat.subject, &chat.transcript);
        ensure!(!t.live || m.agent_runs(subject), "{subject:?} is live with no agent");
        ensure!(t.cards.is_empty() || t.live, "{subject:?} has a card and no agent");
        ensure!(!chat.deny || !t.cards.is_empty(), "{subject:?} writes a Deny with no card");
        // A question card's cursor is on one of its rows, and it is never allowed as it came.
        for card in t.cards.iter().filter(|card| card.ask.is_some()) {
            let form = card.ask.as_ref().ok_or("no form")?;
            let (q, r) = form.cursor;
            ensure!(r < form.rows(q), "{subject:?} has a question card's cursor off its rows");
            ensure!(q < form.tabs().max(1), "{subject:?} shows a question card's tab it has not");
            ensure!(!card.allowable(), "{subject:?} may allow a question card unanswered");
        }
        // A watched transcript is read-only: no turn to stop.
        ensure!(t.live || t.turn.is_none(), "{subject:?} has a turn and no agent");
        // Built from a file: another program's (read-only) or a task's past, never both, never live.
        ensure!(!t.past || (!t.watched && !t.live && subject.task().is_some()), "{subject:?} is past and more");
        // A message's image is kept while it shows: its file is not dropped under it.
        for image in t.images() {
            ensure!(m.images_held.contains(image), "{subject:?} shows {image:?}, not held");
        }
    }
    // A stop asked for is of an agent that runs, until its process is gone.
    for subject in &m.ending {
        ensure!(m.agent_runs(subject), "{subject:?} is ending with no agent");
        ensure!(!m.switching.contains(subject), "{subject:?} is ending and switching: it would start again");
    }
    let chats: Vec<String> = m.chats.iter().map(|chat| format!("{:?}", chat.subject)).collect();
    ensure!(unique(&chats), "two transcripts for one conversation: {chats:?}");
    // A transcript on is of a pane that is there; its rows are bounded; it is
    // paused with the time it paused. The drawer shows one only while it is on.
    if let Some(on) = &m.listen.on {
        let source = match on.source {
            crate::listen::Source::Pane(pane) => m.pane(pane).is_some(),
            crate::listen::Source::App { pid } => m.listen.apps.iter().any(|app| app.pid == pid),
        };
        ensure!(source, "a transcript of no pane and no app picked: {on:?}");
        ensure!(on.rows().count() <= crate::listen::RING, "{} rows kept", on.rows().count());
        let paused = on.status == crate::listen::Status::Paused;
        ensure!(paused == on.paused_at.is_some(), "{:?} with a pause at {:?}", on.status, on.paused_at);
    }
    ensure!(!m.listen_shown() || m.listen_item(), "the drawer on a transcript the rail does not hold");
    // The open box is pinned to a space on the row, shown: its ↵ has somewhere to go.
    ensure!(
        m.compose.is_none() || m.capture.is_some() || m.compose_space().is_some(),
        "the new-task box is pinned to no space: {:?}",
        m.compose_to
    );
    // Today: newest first; the one open is listed, and only on the idle view.
    let today = &m.transcripts.today;
    ensure!(today.windows(2).all(|two| two[0].started_ms >= two[1].started_ms), "Today out of order");
    if let Some(open) = &m.transcripts.open {
        let idle = m.listen_shown() && m.listen.on.is_none();
        ensure!(idle && today.iter().any(|past| past.name == *open), "{open} open, idle: {idle}");
    }
    // The transcript's picker: the apps playing sound first.
    if let Some(picker) = m.picker.as_ref().filter(|picker| picker.transcribe) {
        let playing: Vec<bool> =
            picker.items.iter().map(|item| matches!(item, PickItem::Sound { playing: true, .. })).collect();
        ensure!(playing.windows(2).all(|two| two[0] >= two[1]), "a quiet app above one playing: {playing:?}");
        ensure!(picker.items.iter().all(|item| matches!(item, PickItem::Sound { .. })), "{:?}", picker.items);
    }
    // The dots: on the space of each pane heard, on the row; and on its tab while that space is selected.
    let mut want = Vec::new();
    for pane in m.listen_marked() {
        let Some(tab) = m.tab_panes().iter().position(|panes| panes.contains(&pane)).map(|at| &m.tabs[at]) else {
            continue;
        };
        if m.spaces().iter().any(|space| space.of == tab.space && space.hidden) {
            continue;
        }
        let mut of = vec![crate::listen::Dot::Space(tab.space.clone())];
        if tab.space == *m.space() {
            of.push(crate::listen::Dot::Tab(tab.id));
        }
        want.extend(of.into_iter().filter(|dot| !want.contains(dot)).collect::<Vec<_>>());
    }
    ensure!(m.listen_dots() == want, "the dots {:?}, not {want:?}", m.listen_dots());
    // The headers' red dots: none with none on; else the source pane, or panes of the app heard.
    let marked = m.listen_marked();
    ensure!(m.listen.on.is_some() || marked.is_empty(), "marked {marked:?} with none on");
    let source = m.listen.on.as_ref().map(|on| on.source);
    ensure!(
        marked.iter().all(|pane| source == Some(crate::listen::Source::Pane(*pane))
            || matches!(m.pane(*pane).map(|p| &p.kind), Some(Kind::App { .. }))),
        "marked {marked:?}, not of {source:?}"
    );
    // A grey mark of a lost stream is of a pane that is there, with none on.
    if let Some(lost) = m.listen.lost {
        ensure!(m.pane(lost).is_some() && m.listen.on.is_none(), "a lost mark on {lost} with {:?}", m.listen.on);
    }
    // Tabs, their trees and the panes.
    ensure!(!m.tabs.is_empty(), "no tabs");
    ensure!(m.active < m.tabs.len(), "tab {} is on show, of {}", m.active, m.tabs.len());
    let tab_ids: Vec<u32> = m.tabs.iter().map(|tab| tab.id).collect();
    ensure!(unique(&tab_ids), "two tabs share an id: {tab_ids:?}");
    let on_show = &m.tabs[m.active];
    ensure!(on_show.layout.is_none() && on_show.focused.is_none(), "the tab on show keeps a second tree or focus");
    // The spaces: Workspace first and shown, each once; each tab of exactly one space on the row,
    // each space's tabs side by side in row order; no space without a tab; exactly one selected
    // (the tab on show's), shown; a task's space of a live task, a workbook's of one kept.
    // A sub-agent's worktree is never a task's.
    let sub = m.tasks.list.iter().find(|task| task.worktree.as_deref().is_some_and(crate::model::subagent_path));
    ensure!(sub.is_none(), "a sub-agent's worktree is a task's: {sub:?}");
    let owners: Vec<&Owner> = m.spaces.iter().map(|space| &space.of).collect();
    ensure!(owners.first() == Some(&&Owner::Home) && !m.spaces[0].hidden, "Workspace is not first: {owners:?}");
    ensure!(unique(&owners), "a space twice: {owners:?}");
    // Home's own tab is after all: a tab's place counts the workspaces' tabs alone.
    let rank = |of: &Owner| owners.iter().position(|o| *o == of).map(|at| if at == 0 { usize::MAX } else { at });
    let ranks: Vec<Option<usize>> = m.tabs.iter().map(|tab| rank(&tab.space)).collect();
    ensure!(ranks.iter().all(Option::is_some), "a tab of a space not on the row: {ranks:?}");
    ensure!(ranks.is_sorted(), "a space's tabs are apart, or out of row order: {ranks:?}");
    // Home never owns a pane: its one tab is empty, and no other tab is Home's.
    let home: Vec<(u32, usize)> = (m.tabs.iter().zip(m.tab_panes()))
        .filter(|(tab, _)| tab.space == Owner::Home)
        .map(|(tab, panes)| (tab.id, panes.len()))
        .collect();
    ensure!(home == [(HOME_TAB, 0)], "Home's tabs and their panes are {home:?}");
    for space in &m.spaces {
        let tabs = m.space_tabs(&space.of);
        ensure!(!tabs.is_empty(), "space {:?} has no tab", space.of);
        ensure!(m.owner_valid(&space.of), "space {:?} is of a task gone or dismissed, or a workbook gone", space.of);
        let last = space.last.is_none_or(|id| tabs.iter().any(|at| m.tabs[*at].id == id));
        ensure!(last, "space {:?} last showed tab {:?}, not its", space.of, space.last);
    }
    let selected: Vec<&Space> = m.spaces.iter().filter(|space| space.of == *m.space()).collect();
    ensure!(selected.len() == 1 && !selected[0].hidden, "the selected space is hidden or not one: {selected:?}");
    // A terminal session looked at in place is over the space on show, and is a session.
    ensure!(
        m.glance.as_ref().is_none_or(|(over, s)| over == m.space() && matches!(s, Subject::Session { .. })),
        "a session in place over {:?}, the selected space is {:?}",
        m.glance,
        m.space()
    );
    // One selection: the drawer is only ever on the selected space's conversation, or on a put-away
    // task's of it while the user is in its pane (`follow_space`, #1402).
    let away = |s: &Subject| {
        s.task().is_some_and(|id| m.put_away(id) && m.task_space(id) == *m.space())
            && m.focused.is_some()
            && m.focused == m.talk_pane(s)
    };
    ensure!(
        m.talk.as_ref().is_none_or(|t| Some(&t.task) == m.space_subject(m.space()).as_ref() || away(&t.task)),
        "the drawer is on {:?}, the selected space is {:?}",
        m.talk,
        m.space()
    );
    // The agent chip is there exactly while the selected space has a conversation and nothing
    // is in the drawer's place: no conversation open, new task, draft, inspector or
    // transcript (the drawer's: one over the left rail is not in its place, #1115). It is that
    // conversation's, and names its space's place on the row.
    let busy = m.talk.as_ref().is_some_and(|talk| talk.open) || m.compose.is_some() || m.capture.is_some();
    let busy = busy || m.inspector.is_some() || m.listen.shown;
    let chip = m.agent_chip();
    ensure!(
        chip.is_some() == (m.space_subject(m.space()).is_some() && !busy),
        "the agent chip is {chip:?}: the selected space is {:?}, the drawer {:?}",
        m.space(),
        m.talk
    );
    if let Some(chip) = &chip {
        let its = chip.space.map_or(Some(&Owner::Home), |at| m.shown_spaces().get(at).map(|space| &space.of));
        ensure!(
            Some(&chip.task) == m.space_subject(m.space()).as_ref(),
            "the agent chip is not the selected space's: {chip:?}"
        );
        ensure!(
            its == Some(m.space()) && !chip.line.is_empty(),
            "the agent chip names no space or says nothing: {chip:?}"
        );
    }
    let mut held: Vec<PaneId> = Vec::new();
    for (i, tab) in m.tabs.iter().enumerate() {
        let (tree, focused) = if i == m.active { (&m.layout, m.focused) } else { (&tab.layout, tab.focused) };
        let leaves = tree.as_ref().map(Node::leaves).unwrap_or_default();
        match focused {
            Some(pane) => ensure!(leaves.contains(&pane), "tab {} focuses pane {pane}, which it does not hold", tab.id),
            None => ensure!(leaves.is_empty(), "tab {} has panes and focuses none", tab.id),
        }
        if let Some(tree) = tree {
            tree.sound_ratios().map_err(|why| format!("tab {}: {why}", tab.id))?;
        }
        held.extend(leaves);
    }
    // Pane tabs: a stack holds two or more panes there are, each in no other; its shown one is a
    // leaf, the others in no tree.
    let stacked: Vec<PaneId> = m.stacks.iter().flat_map(|stack| stack.tabs.iter().copied()).collect();
    ensure!(unique(&stacked), "a pane is in two stacks, or twice in one: {:?}", m.stacks);
    for stack in &m.stacks {
        ensure!(stack.tabs.len() >= 2 && stack.tabs.contains(&stack.shown), "stack {stack:?} is unsound");
        ensure!(stack.tabs.iter().all(|id| m.pane(*id).is_some()), "stack {stack:?} holds a pane that is gone");
        ensure!(held.contains(&stack.shown), "stack {stack:?} shows a pane in no tree");
        for id in stack.tabs.iter().filter(|id| **id != stack.shown) {
            ensure!(!held.contains(id), "pane {id}, kept behind in stack {stack:?}, is in a tree");
            held.push(*id);
        }
    }
    // Tabs in panes: a space has one layout, one top-row tab.
    // An inspector's pane: one at most, the open inspector's, with tabs in panes alone.
    let inspecting: Vec<PaneId> = m
        .panes
        .iter()
        .filter_map(|p| match p.kind {
            Kind::Inspector { of } => Some(of),
            _ => None,
        })
        .collect();
    let open = m.inspector.as_ref().map(|i| i.pane);
    ensure!(
        inspecting.iter().all(|of| Some(*of) == open) && inspecting.len() <= 1,
        "inspector panes {inspecting:?}, open {open:?}"
    );
    let spaces = m.spaces.iter().filter(|space| space.of != Owner::Home);
    let more = spaces.map(|space| (space.of.clone(), m.space_tabs(&space.of).len())).find(|(_, n)| *n > 1);
    ensure!(more.is_none(), "a space has more than one tab: {more:?}");
    // And the conversation open has its pane in the tab on show, once no picture is annotated.
    let annotating = m.annotated().is_some();
    let open = m.talk.as_ref().filter(|talk| talk.open && !annotating && *m.space() != Owner::Home);
    ensure!(open.is_none_or(|talk| m.talk_pane(&talk.task).is_some()), "the open {open:?} has no pane");
    let mut ids: Vec<PaneId> = m.panes.iter().map(|p| p.id).collect();
    ensure!(unique(&ids), "two panes share an id: {ids:?}");
    ensure!(ids.iter().all(|id| (1..=m.next_id).contains(id)), "a pane's id is past the last one given: {ids:?}");
    ids.sort_unstable();
    held.sort_unstable();
    ensure!(ids == held, "panes {ids:?}, but the trees hold {held:?}");
    ensure!(m.tab_panes().concat().len() == ids.len(), "tab_panes does not list every pane once");
    let shown = m.layout.as_ref().map(Node::leaves).unwrap_or_default();
    for pane in &m.panes {
        ensure!(m.tab_of(pane.id).is_some(), "pane {} is in no tab", pane.id);
        if pane.fit.is_some() {
            ensure!(matches!(pane.kind, Kind::App { .. }), "pane {} is no app pane and has a fit", pane.id);
        }
        m.fit_refusal(Some(pane.id));
    }

    // The drawer is on a task there is; the keyboard is in it only while it is open, its agent
    // runs (or its native composer can go on with it), and no app, list or visual mode has it.
    let gone = |subject: &Subject| subject.task().is_some_and(|id| m.tasks.get(id).is_none());
    if let Some(talk) = &m.talk {
        ensure!(!gone(&talk.task), "the drawer is on task {:?}, which is gone", talk.task);
        let free = m.live.is_none() && m.list.is_none() && m.visual.is_none() && m.annotated().is_none();
        ensure!(
            // An ended native chat's composer takes keys too: sending goes on with it.
            !talk.keys || (talk.open && m.talk_writable(&talk.task) && free),
            "the keyboard is in a conversation that is closed, has no agent, or under another: {talk:?}"
        );
    }
    // A city's card is of an agent that waits there; the keyboard is in it or in the conversation, not both.
    if let Some(card) = m.city_card() {
        ensure!(m.city_asks(card.at, card.task), "a card in the city with nothing asked: {card:?}");
        let talks = m.talk.as_ref().is_some_and(|talk| talk.keys);
        let free = m.live.is_none() && m.list.is_none() && m.visual.is_none() && m.annotated().is_none();
        ensure!(!card.keys || (free && !talks), "the city's card has keys another has: {card:?}");
    }
    ensure!(m.mode() != Mode::Talk || m.talk.as_ref().is_some_and(|talk| talk.keys), "talk mode with no conversation");
    ensure!(unique(&m.agents), "an agent runs twice for one conversation: {:?}", m.agents);
    ensure!(!m.agents.iter().any(gone), "an agent runs for a task that is gone");
    // A session's conversation is never also a task's: adopting it moved it.
    let adopted = |subject: &Subject| match subject {
        Subject::Session { runner, id } => m.tasks.adopted(runner, id),
        Subject::Task(_) => false,
    };
    ensure!(!m.agents.iter().any(adopted), "an agent runs for a session a task owns: {:?}", m.agents);
    let width = m.talk_width;
    ensure!((talk::MIN_WIDTH..=talk::MAX_WIDTH).contains(&width), "the drawer is {width} wide");
    let width = m.sidebar_width;
    let bounds = crate::sidebar::MIN_WIDTH..=crate::sidebar::MAX_WIDTH;
    ensure!(bounds.contains(&width), "the sidebar is {width} wide");

    // Who has the keyboard, and that what has it is there.
    let boxed = m.picker.is_some() || m.compose_modal() || m.compose_keys() || m.annotated().is_some();
    if let Some(live) = m.live {
        let app = m.pane(live).is_some_and(|p| matches!(p.kind, Kind::App { .. }));
        ensure!(app && shown.contains(&live), "live pane {live} is no app pane on show");
        ensure!(m.focused == Some(live), "pane {live} is live and {:?} is focused", m.focused);
        ensure!(m.mode() == Mode::App && !m.keys && m.visual.is_none(), "an app is live in {:?} mode", m.mode());
        ensure!(m.list.is_none(), "an app is live and the list has a selection");
    }
    if let Some(visual) = m.visual {
        let terminal = m.pane(visual).is_some_and(|p| p.kind == Kind::Terminal);
        ensure!(terminal && shown.contains(&visual), "visual mode is on pane {visual}, no terminal on show");
        ensure!(m.focused == Some(visual), "visual mode is on pane {visual} and {:?} is focused", m.focused);
        ensure!(!boxed, "visual mode is on under a box");
    }
    ensure!(!(m.picker.is_some() && m.compose_modal()), "the picker and the new-task box are both open");
    // The user's ⌘/ closes the picker. The new-task box it leaves open under the reference,
    // with its line kept and its field out of reach (below) until the reference closes.
    ensure!(!(m.keys && m.picker.is_some()), "the key reference is open over the picker");
    if let Some(picker) = &m.picker {
        let matches = picker.matches().len();
        ensure!(picker.selected < matches.max(1), "the picker selects {} of {matches}", picker.selected);
    }
    // The inspector is of a pane that is there; what it selects and folds is in its tree.
    if let Some(inspector) = &m.inspector {
        ensure!(m.pane(inspector.pane).is_some(), "the inspector is of pane {}, which is gone", inspector.pane);
        let rows = inspector.rows();
        let selected = inspector.selected.as_ref();
        ensure!(selected.is_none() || inspector.selected_node().is_some(), "the inspector selects {selected:?}");
        ensure!(!(inspector.filtering && m.live.is_some()), "the inspector's filter has the keyboard over a live app");
        for row in &rows {
            let shown = format!("{}{}", row.role, row.text);
            ensure!(shown.chars().all(|c| !c.is_control() && c != '\u{202e}'), "a row shows {shown:?}");
        }
    }
    // The palette opens over nothing that has the keyboard, and nothing takes it from under it
    // but the quit question.
    if let Some(palette) = &m.palette {
        let matches = palette.count();
        ensure!(palette.selected < matches.max(1), "the palette selects {} of {matches}", palette.selected);
        ensure!(!boxed && !m.keys && m.visual.is_none() && m.live.is_none(), "the palette is open with {:?}", m.mode());
        ensure!(matches!(m.mode(), Mode::Palette | Mode::Confirm), "the palette is open in {:?} mode", m.mode());
        // Go-to never lists a place that went, and a drill never outlives its place.
        if let Some(goto) = &palette.goto {
            let gone = goto.places.iter().find(|row| !m.place_exists(&row.place));
            ensure!(gone.is_none(), "go-to lists {gone:?}, gone");
            let drill = goto.drill.as_ref().map(|drill| &drill.row.place);
            ensure!(
                drill.is_none_or(|place| goto.places.iter().any(|row| row.place == *place)),
                "a drill into {drill:?}"
            );
        }
    }
    // The text field is the picker's filter, else the new-task box's line; with neither open
    // there is none. It has the keyboard in their modes only, and not under the key reference.
    // A mark's name being typed is a text field too, before either.
    let renaming = m.mark_input.as_ref().and_then(MarkInput::text);
    // Else a note being typed on a capture, unless the draft's title has the keyboard.
    let note = m.note().filter(|_| !m.compose_keys());
    let whose = match (m.open_field(), renaming, &m.picker, note, &m.compose) {
        // The slot dialog's title words: over every other field while its rule is by title.
        (Some(("slot", field)), ..) => m.slot_words().is_some_and(|words| std::ptr::eq(field, words)),
        (
            Some((
                "mark" | "workbook" | "tab" | "task" | "worktree" | "project" | "address" | "comment" | "design"
                | "applet",
                field,
            )),
            Some(name),
            ..,
        ) => std::ptr::eq(field, name),
        (Some(("picker", field)), None, Some(picker), ..) => std::ptr::eq(field, &picker.query),
        (Some(("palette", field)), None, None, ..) => m.palette.as_ref().is_some_and(|p| std::ptr::eq(field, &p.query)),
        (Some(("clone", field)), None, None, ..) => {
            m.palette.is_none() && m.clone.as_ref().is_some_and(|d| std::ptr::eq(field, &d.query))
        }
        (Some(("cookie", field)), None, None, ..) => {
            m.palette.is_none()
                && m.clone.is_none()
                && m.cookie_import.as_ref().is_some_and(|d| std::ptr::eq(field, &d.filter))
        }
        (Some(("inspector", field)), None, None, ..) => {
            m.inspector.as_ref().is_some_and(|i| i.filtering && std::ptr::eq(field, &i.filter))
        }
        (Some(("note", field)), None, None, Some(note), _) => std::ptr::eq(field, note),
        (Some(("compose", field)), None, None, None, Some(line)) => std::ptr::eq(field, line),
        (None, None, None, None, None) => true,
        _ => false,
    };
    ensure!(whose, "the open text field is {:?}; it is not the open box's", m.open_field().map(|(of, _)| of));
    // The slot dialog covers every mode: its title words have the keys while its rule is by title.
    let has_keys = !m.keys
        && match m.mode() {
            _ if m.slot_words().is_some() => true,
            // A comment's field, unless the editor has it.
            Mode::Mark => renaming.is_some() && !m.edits_comment(),
            Mode::Pick | Mode::Palette | Mode::Clone | Mode::Inspect => true,
            // The import dialog's filter, over the modes under it.
            mode if m.cookie_import.is_some() && !matches!(mode, Mode::Sneak | Mode::Confirm | Mode::Annotate) => true,
            // The new-task box's line, unless the user's editor has it.
            Mode::Compose => !m.edits_compose(),
            // A bug report's comment, over any capture's note.
            Mode::Annotate if m.bug.is_some() => m.bug.as_ref().and_then(crate::bug::Report::comment).is_some(),
            Mode::Annotate => m.note().is_some(),
            // A native conversation's composer, while no card has the keys.
            Mode::Talk => m.talk_typing() || m.btw_typing(),
            // A city's card: a Deny's words, or a question's own.
            Mode::Card => m.city_card_chat().is_some_and(|chat| chat.deny || chat.answers_other()),
            _ => false,
        };
    ensure!(m.field().is_some() == has_keys, "a text field has the keyboard in {:?} mode", m.mode());
    // The drawer's editor has the keyboard: no text field does, and it is on show.
    ensure!(!m.editor_keys() || (m.field().is_none() && m.editor_drawn()), "the editor has keys it cannot");
    // The new-task box: its dropdown, what its line points at, and what it says.
    let menu = m.dropdown();
    ensure!(menu.is_none() || m.field().is_some_and(|(of, _)| of == "compose"), "a dropdown with no line to finish");
    if let Some(menu) = &menu {
        let rows = menu.rows.len();
        // A path's rows are cut; a name's are all there, the shell showing eight (↑ ↓ the rest).
        ensure!(menu.mark != '/' || rows <= complete::MAX_ROWS, "the dropdown has {rows} rows");
        ensure!(menu.selected.is_none_or(|at| at < rows), "the dropdown highlights row {:?} of {rows}", menu.selected);
        ensure!(!menu.rows.is_empty() || menu.note.is_some(), "a dropdown with no row and nothing to say");
        // What ↵ takes is on show: a row is highlighted, but while rows are read or at a folder's end.
        let whole = menu.mark == '/' && (menu.stale || menu.typed == "~" || menu.typed.ends_with('/'));
        ensure!(rows == 0 || whole || menu.selected.is_some(), "rows on show and none highlighted: {menu:?}");
        let names: Vec<&String> = menu.rows.iter().map(|row| &row.name).collect();
        ensure!(unique(&names), "a name is on the dropdown twice: {names:?}");
        let line = m.compose_line().map(String::as_str).unwrap_or_default();
        ensure!(line.is_char_boundary(menu.start) && menu.start <= line.len(), "the dropdown hangs off the line");
    }
    let (aliases, targets): (Vec<&String>, Vec<(RefKind, Option<u32>, &Option<String>)>) =
        m.compose_refs.iter().map(|r| (&r.name, (r.kind, r.id, &r.bundle))).unzip();
    ensure!(
        unique(&aliases) && unique(&targets),
        "the line points at one thing twice, or two by one name: {aliases:?}"
    );
    let kept = !m.compose_refs.is_empty() || m.compose_folder.is_some() || m.compose_note.is_some();
    ensure!(m.compose.is_some() || m.path_shown.is_none(), "the box is closed and a path's rows are kept");
    // A path's rows still being read are not to be taken; fresh ones are of the folder typed.
    if let Some(menu) = m.dropdown().filter(|menu| menu.mark == '/') {
        ensure!(!menu.stale || menu.selected.is_none(), "a row still being read is highlighted: {menu:?}");
        let folder = compose::path_folder(&menu.typed);
        let inside = menu.rows.iter().all(|row| row.name.starts_with(&folder) && row.name.len() > folder.len());
        ensure!(menu.stale || inside, "a path's row is not in the folder typed: {menu:?}");
    }
    if let Some(folder) = m.compose_folder() {
        let named = m
            .compose_line()
            .is_some_and(|line| compose::path_words(line).concat().iter().any(|p| folder.starts_with(p.as_str())));
        ensure!(named, "the box's folder {folder:?} is no word of its line");
    }
    ensure!(m.compose.is_some() || !kept, "the box is closed and something of its line is kept");
    let offered: Vec<String> = m.ref_candidates().into_iter().map(|(r, _)| r.name).collect();
    ensure!(unique(&offered), "two things are offered by one name: {offered:?}");
    // One line under an open box says what ↵ does; the tags' sheet only while asked for.
    ensure!(m.compose_status().is_some() == m.compose.is_some(), "an open box with no status line, or the reverse");
    ensure!(m.compose_hint().is_none() || m.compose_sheet, "the tags' sheet shows unasked");
    // A picker's list and the tag's dropdown never both; a list only of a picker the box shows.
    ensure!(m.picker_menu().is_none() || m.dropdown().is_none(), "a picker's list and the dropdown at once");
    ensure!(m.picker_menu().is_none_or(|menu| m.picker_offered(menu.mark)), "a list of no picker");
    // A draft waits in its recipient's queue exactly while it is `queued`; its id is its alone.
    let mut ids = std::collections::BTreeSet::new();
    for draft in m.every_draft() {
        use crate::drafts::Status;
        ensure!(ids.insert(draft.id), "two drafts are {}", draft.id);
        let queue = m.queue_of(&draft.given.to);
        let entries = queue.iter().filter(|q| q.draft == Some(draft.id)).count();
        let most = usize::from(matches!(draft.status, Status::Queued | Status::Failed));
        ensure!(
            entries <= most && (draft.status != Status::Queued || entries == 1),
            "draft {} is {:?}, {entries} times in its queue",
            draft.id,
            draft.status
        );
        ensure!(queue.iter().all(|q| q.draft != Some(draft.id) || q.text == draft.message()), "its words changed");
    }
    // A queued message is never empty, and a queue stays small enough for its task's file.
    for task in &m.tasks.list {
        ensure!(task.queued.iter().all(|q| !q.text.trim().is_empty()), "an empty message queued in task {}", task.id);
        let ids: std::collections::BTreeSet<u64> = task.queued.iter().map(|q| q.id).collect();
        ensure!(ids.len() == task.queued.len(), "task {} queues two messages under one id", task.id);
        // A message that did not reach its agent comes back over the limit rather than be lost.
        let used: usize = task
            .queued
            .iter()
            .map(|q| q.text.chars().count())
            .sum::<usize>()
            .saturating_sub(crate::model::chat::MAX_DRAFT);
        ensure!(used <= crate::model::chat::MAX_QUEUE, "task {} queues {used} characters", task.id);
    }
    if let Some((of, field)) = m.open_field() {
        let most = match of {
            "compose" => crate::tasks::MAX_PROMPT,
            "mark" | "workbook" | "tab" => marks::MAX_NAME,
            "worktree" => crate::repos::MAX_BRANCH,
            "note" => capture::MAX_NOTE,
            // Whole: a window's title or a kept pattern (`slot_dialog_open`).
            "slot" => usize::MAX,
            _ => MAX_FILTER,
        };
        let text = field.text();
        ensure!(text.chars().count() <= most, "the {of} field holds {} characters", text.chars().count());
        // A field of several lines (the box, a composer) keeps its line breaks; no other control.
        let breaks = matches!(of, "talk" | "btw" | "compose" | "card");
        let control = |c: &char| c.is_control() && !(breaks && *c == '\n');
        ensure!(!text.chars().any(|c| control(&c)), "the {of} field holds a control character: {text:?}");
        let (cursor, selection) = (field.cursor(), field.selection());
        ensure!(
            text.get(selection.clone()) == Some(field.selected()),
            "the {of} field selects {selection:?} of {text:?}"
        );
        ensure!(
            selection.contains(&cursor) || selection.end == cursor,
            "the {of} field's cursor is outside its selection"
        );
        ensure!(field.byte(field.utf16(cursor)) == cursor, "the {of} field's cursor is inside a character");
        ensure!(
            field.marked().is_none_or(|marked| text.get(marked).is_some()),
            "the {of} field marks no text of its own"
        );
    }
    if let Some(sneak) = &m.sneak {
        // A control with a key of its own has no letters; one that draws its key, no pill.
        let keyed = |t: &&crate::ax::Labelled| t.target.key.is_some();
        let lettered = sneak.targets.iter().filter(|t| !keyed(t));
        ensure!(sneak.targets.iter().filter(keyed).all(|t| t.label.is_empty()), "a control with a key has letters");
        ensure!(lettered.clone().all(|t| !t.label.is_empty()), "a control without a key has no letters");
        let drawn = |t: &crate::ax::Labelled| t.target.key == Some(crate::ax::Shortcut::Drawn);
        ensure!(sneak.targets.iter().filter(|t| drawn(t)).all(|t| t.pill.is_none()), "a drawn key has a pill");
        let labels: Vec<&str> = lettered.map(|t| t.label.as_str()).collect();
        ensure!(!labels.is_empty(), "sneak mode is on with no label");
        let prefix = |a: &&str, b: &&str| a.starts_with(*b);
        let free =
            labels.iter().enumerate().all(|(i, a)| labels.iter().enumerate().all(|(j, b)| i == j || !prefix(a, b)));
        ensure!(free, "a label starts another: {labels:?}");
        // An app's elements are labelled only in the one pane read, and the state counts them.
        let apps: Vec<_> = sneak.targets.iter().filter(|t| matches!(t.target.source, Source::App { .. })).collect();
        let pane = sneak.app.map(|a| a.pane);
        ensure!(
            apps.iter().all(|t| matches!(t.target.source, Source::App { pane: p, .. } if Some(p) == pane)),
            "a label is on an app's node of a pane not read: {pane:?}"
        );
        // One stray key never presses in another app: its labels have two letters at least.
        let short = apps.iter().find(|t| t.label.chars().count() < sneak_apps::MIN_LETTERS);
        ensure!(short.is_none(), "a one-letter label in an app: {short:?}");
        let counted = sneak.app.is_none_or(|a| a.controls == apps.len() && a.controls <= a.found.min(sneak_apps::CAP));
        ensure!(counted, "the app's count is off: {:?}", sneak.app);
        // Each app label names one element.
        let sources: Vec<String> = apps.iter().map(|t| format!("{:?}", t.target.source)).collect();
        ensure!(unique(&sources), "two labels on one element");
        // Every label is drawn where its targets now place it (`{:?}`: a NaN frame is never `==`).
        let mut again = sneak.targets.clone();
        crate::sneak_place::place(&mut again);
        let placed = sneak.targets.iter().filter(|t| !drawn(t)).all(|t| t.pill.is_some());
        ensure!(placed && format!("{again:?}") == format!("{:?}", sneak.targets), "a pill is stale or missing");
        // Over the new-task box: its own controls alone, none of an app's.
        let own =
            |t: &crate::ax::Labelled| matches!(&t.target.source, Source::Own { id } if crate::sneak::in_compose(id));
        let over_box = m.compose_keys() && sneak.targets.iter().all(own);
        ensure!(!m.compose_keys() || over_box, "a label over the new-task box is not the box's");
        let boxed = boxed && !over_box;
        let covered = boxed || m.keys || m.live.is_some() || m.visual.is_some() || m.mark_input.is_some();
        ensure!(!covered && !m.ax_overlay && m.confirm.is_none(), "sneak mode is on under something else");
        let _ = sneak.visible().count();
    }
    if let Some(confirm) = &m.confirm {
        let loses = match confirm.dismiss {
            Some(id) => m.call_runs(id),
            // "Close <title>? It has unsaved changes".
            None if let Some(pane) = confirm.edited => m.unsaved(pane),
            None if let Some(path) = &confirm.unlist => m.repos.iter().any(|r| r.path == *path),
            // "Delete this worktree?" of a listed linked worktree nothing is in.
            None if let Some(path) = &confirm.delete => m.deletable(path),
            // "Delete this routine?" of the listed one, read from the file it asked about.
            None if let Some((name, file)) = &confirm.routine => m.routine_listed(name, file),
            None if !confirm.review.is_empty() => confirm.review.iter().all(|on| m.review_stands(on)),
            None => !confirm.running.is_empty() || !confirm.agents.is_empty() || !confirm.unsent.is_empty(),
        };
        ensure!(loses, "the question asks about nothing: no terminal, agent or draft");
        if confirm.quits() {
            ensure!(
                (&confirm.agents, &confirm.unsent) == (&m.quit_agents(), &m.unsent()),
                "the quit question's rows are not what quitting loses now"
            );
        }
        ensure!(
            confirm.running.iter().all(|r| m.pane(r.pane).is_some()),
            "the quit question names a pane that is gone"
        );
        ensure!(m.live.is_none(), "the quit question is up under a live app");
        let _ = (confirm.title(), confirm.lines());
    }
    let rows = m.list_rows();
    if let Some(at) = m.list {
        ensure!(m.sidebar().is_some(), "the list has a selection and the bar is closed");
        ensure!(at < rows.len().max(1), "the list selects row {at} of {}", rows.len());
    }
    match &m.mark_input {
        Some(MarkInput::Rename { mark, text }) => {
            ensure!(m.marks.get(*mark).is_some(), "a name is typed for mark {mark}, which is gone");
            ensure!(
                text.text().chars().count() <= marks::MAX_NAME,
                "a typed mark name has {} characters",
                text.text().chars().count()
            );
        }
        Some(MarkInput::SetKey { mark }) => {
            ensure!(m.marks.get(*mark).is_some(), "mark {mark} waits for a letter and is gone")
        }
        Some(MarkInput::Workbook { workbook, .. }) => {
            ensure!(m.workbooks.get(*workbook).is_some(), "a name is typed for workbook {workbook}, which is gone")
        }
        Some(MarkInput::Tab { tab, text }) => {
            ensure!(m.tabs.iter().any(|open| open.id == *tab), "a name is typed for tab {tab}, which is gone");
            ensure!(text.text().chars().count() <= marks::MAX_NAME, "a typed tab name is too long");
        }
        Some(MarkInput::Task { task, text }) => {
            ensure!(m.task_listed(*task), "a name is typed for task {task}, whose row is gone");
            ensure!(text.text().chars().count() <= marks::MAX_NAME, "a typed task name is too long");
        }
        Some(MarkInput::Worktree { repo, text }) => {
            ensure!(m.repos.iter().any(|r| r.path == *repo), "a branch is typed for {repo:?}, which is not listed");
            ensure!(text.text().len() <= crate::repos::MAX_BRANCH, "a typed branch has {} bytes", text.text().len());
        }
        Some(MarkInput::Project { .. } | MarkInput::Todo { .. }) => {
            ensure!(m.sidebar() == Some(Section::Projects), "a project's name is typed with its section closed");
        }
        Some(MarkInput::Address { pane, .. }) => {
            let web = matches!(m.pane(*pane).map(|p| &p.kind), Some(Kind::Web { .. }));
            ensure!(web, "an address is typed for pane {pane}, which is no web pane");
        }
        Some(MarkInput::Comment { pane, comment, text, .. }) => {
            let selects = m.viewers.get(pane).is_some_and(|view| view.select.is_some());
            ensure!(selects, "a comment is typed for viewer {pane}, which selects nothing");
            let known = comment.is_none_or(|id| m.diff_comments.iter().any(|c| c.id == id));
            ensure!(known, "comment {comment:?} is written again, and is gone");
            ensure!(text.text().chars().count() <= super::diff_comments::MAX_COMMENT, "a typed comment is too long");
        }
        Some(MarkInput::Design { pane, text }) => {
            ensure!(m.design.as_ref().is_some_and(|d| d.pane == *pane), "a change is typed for {pane}, not in Design");
            ensure!(text.text().chars().count() <= super::design::MAX_WORDS, "a typed change is too long");
        }
        Some(MarkInput::Applet { text }) => {
            ensure!(m.sidebar() == Some(Section::Apps), "a new app is typed, its section closed");
            ensure!(text.text().chars().count() <= super::design::MAX_WORDS, "a new app's words are too long");
        }
        Some(MarkInput::Jump) | None => {}
    }
    let mut ids: Vec<u32> = m.diff_comments.iter().map(|c| c.id).collect();
    ids.sort_unstable();
    ids.dedup();
    ensure!(ids.len() == m.diff_comments.len(), "two comments share an id");
    for gone in &m.comments_discarded {
        let there = m.spaces.iter().any(|space| space.of == gone.space);
        ensure!(gone.count > 0 && m.now < gone.until && there, "discarded comments kept: {gone:?}");
    }
    let gone = &m.comments_discarded;
    let twice = gone.iter().enumerate().any(|(i, one)| gone[..i].iter().any(|other| other.space == one.space));
    ensure!(!twice, "two Undos for one workspace");
    for c in &m.diff_comments {
        ensure!(m.spaces.iter().any(|space| space.of == c.space), "comment {} of a gone space", c.id);
        let words = !c.said.is_empty() && c.said.iter().all(|said| !said.trim().is_empty());
        ensure!(c.rows[0] <= c.rows[1] && words, "comment {} on {:?}: {:?}", c.id, c.rows, c.said);
        ensure!(c.sent <= c.said.len(), "comment {}: {} sent of {}", c.id, c.sent, c.said.len());
        ensure!(
            c.to == crate::model::threads::Audience::Agent || c.sent == 0,
            "comment {}, the user's alone, sent",
            c.id
        );
    }
    if m.mark_input.is_some() {
        let covered = boxed || m.keys || m.live.is_some() || m.visual.is_some();
        ensure!(
            !covered && m.mode() == Mode::Mark,
            "a mark waits for input in {:?} mode, under something else",
            m.mode()
        );
    }

    // The captures' draft, and what it collected.
    ensure!(m.capture.is_none() || m.compose.is_some(), "captures are held with no box");
    ensure!(
        (m.mode() == Mode::Annotate) <= (m.annotated().is_some() || m.bug.is_some()),
        "annotate mode with no picture"
    );
    if let Some(draft) = &m.capture {
        let numbers: Vec<u32> = draft.materials.iter().map(|material| material.n).collect();
        ensure!(unique(&numbers) && !numbers.contains(&0), "capture numbers {numbers:?}");
        ensure!(numbers.len() <= capture::MAX_MATERIALS, "the draft holds {} captures", numbers.len());
        ensure!(!draft.asked || !numbers.is_empty(), "an empty draft asks before it goes");
        ensure!(
            draft.annotating.is_none_or(|n| numbers.contains(&n)),
            "capture {:?} is annotated and gone",
            draft.annotating
        );
        if let Some(material) = m.annotated() {
            let pane = material.pane;
            let drawn = pane.is_some_and(|pane| shown.contains(&pane)) && m.live != pane;
            ensure!(drawn, "pane {pane:?} is annotated: not on show, or live");
        }
        for material in &draft.materials {
            let marks = &material.marks;
            ensure!(
                marks.shapes.len() <= capture::MAX_SHAPES,
                "capture {} holds {} shapes",
                material.n,
                marks.shapes.len()
            );
            ensure!(
                marks.selected.is_none_or(|at| at < marks.shapes.len()),
                "capture {} selects no shape of its own",
                material.n
            );
            let typed = marks.note.is_some() || marks.drawing();
            ensure!(
                !typed || draft.annotating == Some(material.n),
                "capture {} is drawn on and not annotated",
                material.n
            );
            for shape in &marks.shapes {
                let (region, points) = (
                    shape.region(),
                    matches!(shape, capture::Shape::Stroke { points } if points.len() > capture::MAX_POINTS + 1),
                );
                let on = |v: f64| (0.0..=1.0).contains(&v);
                let inside = on(region.x) && on(region.y) && on(region.x + region.w) && on(region.y + region.h);
                ensure!(inside && !points, "capture {} holds a shape off its picture: {shape:?}", material.n);
                ensure!(
                    shape
                        .note()
                        .is_none_or(|text| !text.trim().is_empty() && text.chars().count() <= capture::MAX_NOTE),
                    "a note: {shape:?}"
                );
            }
        }
    }
    ensure!(
        m.back_to.is_none_or(|pane| m.pane(pane).is_some()),
        "the way back leads to pane {:?}, which is gone",
        m.back_to
    );
    // Each live task's badge is told apart from the others'.
    let mut badges: Vec<String> = m.badges().into_iter().map(|(_, mono)| mono).collect();
    let count = badges.len();
    badges.sort_unstable();
    badges.dedup();
    ensure!(badges.len() == count, "two tasks share a badge: {badges:?}");
    // A done task shows only in Tasks' Done group: on no repository row, as no workspace's badge or title.
    let undone = |id: &TaskId| m.tasks.get(*id).is_some_and(Task::undone);
    for path in m.repos.iter().flat_map(Repo::checkouts).map(|checkout| checkout.path) {
        ensure!(m.repo_task(&path).is_none_or(|id| undone(&id)), "{path}'s row shows a done task");
    }
    for of in m.spaces().iter().map(|space| &space.of) {
        let marked: Vec<TaskId> = m.space_badges(of).into_iter().chain(m.space_task(of)).collect();
        ensure!(marked.iter().all(undone), "{of:?}'s item shows a done task: {marked:?}");
        ensure!((m.glyph(of) == Glyph::Tasks) == !m.space_badges(of).is_empty(), "{of:?}'s glyph: {:?}", m.glyph(of));
    }
    for task in &m.tasks.list {
        let dir = task.materials_dir();
        let own = |file: &String| tasks::material_file(task.id, file).map(|(dir, _)| dir) == dir && dir.is_some();
        ensure!(
            task.materials.iter().all(own) && unique(&task.materials),
            "task {} names captures {:?}",
            task.id,
            task.materials
        );
    }

    // Tasks.
    let task_ids: Vec<TaskId> = m.tasks.list.iter().map(|t| t.id).collect();
    ensure!(unique(&task_ids) && !task_ids.contains(&0), "task ids {task_ids:?}");
    ensure!(m.tasks.list.iter().all(|t| (1..=9).contains(&t.priority)), "a task's priority is out of range");
    ensure!(unique(&m.collapsed), "a heading is collapsed twice");
    match m.undo_offer.map(|offer| offer.moved) {
        Some(Moved::MarkRemoved) => {
            ensure!(m.marks.removed().is_some(), "a removed mark is offered back and there is none")
        }
        Some(_) => ensure!(m.tasks.can_undo(), "a task move is offered back and there is none"),
        None => {}
    }
    // Marks.
    let list = &m.marks.list;
    let mark_ids: Vec<MarkId> = list.iter().map(|mark| mark.id).collect();
    ensure!(unique(&mark_ids) && !mark_ids.contains(&0), "mark ids {mark_ids:?}");
    ensure!(m.marks.removed().is_none_or(|mark| !mark_ids.contains(&mark.id)), "the removed mark is also listed");
    let names: Vec<&str> = list.iter().map(|mark| mark.name.as_str()).collect();
    ensure!(unique(&names), "two marks share a name: {names:?}");
    let named = |name: &&str| {
        !name.is_empty() && name.chars().count() <= marks::MAX_NAME && !name.chars().any(char::is_control)
    };
    ensure!(names.iter().all(named), "a mark's name is empty, too long or not one line: {names:?}");
    let keys: Vec<char> = list.iter().filter_map(|mark| mark.key).collect();
    ensure!(unique(&keys) && keys.iter().all(char::is_ascii_lowercase), "mark letters {keys:?}");
    for mark in list {
        let stands_for = |pane: &Pane| match (&mark.target, &pane.kind) {
            (marks::Target::Pane(PaneRecord { kind: RecordKind::Terminal, .. }), Kind::Terminal) => true,
            (
                marks::Target::Pane(PaneRecord { kind: RecordKind::File { path, .. }, .. }),
                Kind::File { path: open },
            ) => path == open,
            (
                marks::Target::Pane(PaneRecord { kind: RecordKind::Explorer { root }, .. }),
                Kind::Explorer { root: open },
            ) => root == open,
            (
                marks::Target::Pane(PaneRecord { kind: RecordKind::App { bundle, name, .. }, .. }),
                Kind::App { bundle: b, name: n, .. } | Kind::Slot { bundle: b, name: n },
            ) => marks::same_app((bundle.as_deref(), name), (b.as_deref(), n)),
            // A pane that waits for its app's remade window keeps its mark's place.
            (marks::Target::Pane(PaneRecord { kind: RecordKind::App { bundle, name, .. }, .. }), Kind::Empty) => {
                let offer = m.offer_of(pane.id).filter(|_| m.offer_waits(pane.id));
                offer.is_some_and(|o| marks::same_app((bundle.as_deref(), name), (o.app.0.as_deref(), &o.app.1)))
            }
            _ => false,
        };
        // A tab mark's live panes: each of one record of its own, one pane each (#592).
        let (recorded, now): (Vec<u32>, Vec<PaneId>) = mark.panes.iter().copied().unzip();
        let ids: Vec<u32> = match &mark.target {
            marks::Target::Tab(record) => record.panes.iter().map(|pane| pane.id).collect(),
            marks::Target::Pane(_) => Vec::new(),
        };
        ensure!(
            unique(&recorded) && unique(&now) && recorded.iter().all(|id| ids.contains(id)),
            "mark {:?}'s panes {:?} are not its record's {ids:?}, one each",
            mark.name,
            mark.panes
        );
        match (&mark.target, mark.live) {
            (_, None) => {}
            (marks::Target::Tab(_), Some(tab)) => {
                ensure!(tab_ids.contains(&tab), "mark {:?} stands for tab {tab}, which is gone", mark.name)
            }
            (marks::Target::Pane(_), Some(pane)) => {
                ensure!(
                    m.pane(pane).is_some_and(stands_for),
                    "mark {:?} stands for pane {pane}, which is gone or of another kind",
                    mark.name
                )
            }
        }
        ensure!(
            m.mark_pane(mark).is_none_or(|pane| m.pane(pane).is_some()),
            "mark {:?} is open in a pane that is gone",
            mark.name
        );
    }

    // A row's menu is of a row the open section lists, on one of its items.
    if let Some((menu, items)) = m.row_menu() {
        let listed = match &menu.row {
            MenuOf::Row(ListRow::Task(id)) | MenuOf::RowSnooze(id) | MenuOf::TaskProject(id) => m.task_listed(*id),
            MenuOf::Row(row) => m.list_rows().contains(row),
            // The header's ⋯: of the conversation on show.
            MenuOf::Task(id) | MenuOf::HeadProject(id) => {
                m.talk.as_ref().is_some_and(|talk| talk.open && m.hosted(&talk.task).task() == Some(*id))
            }
            MenuOf::ProjectPriority(path) => m.list_rows().contains(&ListRow::ProjectEntry(path.clone())),
            // A workspace's item on the top row: on the row.
            MenuOf::Space(id) => m.shown_spaces().iter().any(|space| space.of == Owner::Workbook { id: *id }),
            // A tab of the row on show.
            MenuOf::Tab(id) => m.space_tabs(m.space()).iter().any(|at| m.tabs[*at].id == *id),
            MenuOf::Explorer(pane, _) => m.shown_panes().contains(pane),
            // A file pane's title, on show.
            MenuOf::Title(pane) => m.shown_panes().contains(pane) && m.title_path(*pane).is_some(),
            MenuOf::Crumb(pane, _) => m.shown_panes().contains(pane) && !items.is_empty(),
            MenuOf::Link(..) => !items.is_empty(),
            // The bar over an agent's file, on show.
            MenuOf::Front(pane, _) => m.shown_panes().contains(pane) && m.agent_front(*pane).is_some(),
            MenuOf::ReposAdd => m.sidebar() == Some(Section::Repos) && !m.repo_dirs.fixed,
            MenuOf::ProjectsAdd => m.sidebar() == Some(Section::Projects),
            MenuOf::RailTools => m.rail_folded() && !items.is_empty(),
            MenuOf::Machine(_) | MenuOf::Host(_) => m.sidebar() == Some(Section::Machines) && !items.is_empty(),
            // The selected space, with two tasks or more to pick.
            MenuOf::SpaceTasks(of) => of == m.space() && items.len() > 1,
            MenuOf::Back => !items.is_empty(),
            MenuOf::ChangesBase | MenuOf::ChangesPr => {
                m.sidebar() == Some(Section::Changes) && m.changes_root().is_some()
            }
            MenuOf::ReviewBase(crate::model::city::At::Rail)
            | MenuOf::ReviewOthers(crate::model::city::At::Rail)
            | MenuOf::ReviewStack(crate::model::city::At::Rail, ..) => m.rail_page().is_some(),
            MenuOf::ReviewBase(crate::model::city::At::Pane(id))
            | MenuOf::ReviewOthers(crate::model::city::At::Pane(id))
            | MenuOf::ReviewStack(crate::model::city::At::Pane(id), ..) => {
                m.shown_panes().contains(id) && m.review(*id).is_some()
            }
            MenuOf::ReviewBase(_) | MenuOf::ReviewStack(..) | MenuOf::ReviewOthers(_) => false,
            MenuOf::Awake | MenuOf::CallMode => true,
            MenuOf::CityLayers(at) => m.empty_places().contains(at),
            MenuOf::DesktopApps | MenuOf::Notices => !items.is_empty(),
            MenuOf::DesktopApp(_) => true,
            // The shown conversation's agent runs natively on a runner that changes models.
            MenuOf::Model(subject) => {
                m.talk.as_ref().is_some_and(|talk| talk.task == *subject) && m.talk_switch(subject)
            }
            // The shown task's agent takes effort levels.
            MenuOf::Effort(subject) => {
                m.talk.as_ref().is_some_and(|talk| talk.task == *subject) && !m.talk_efforts(subject).is_empty()
            }
            // A task not started, its conversation shown.
            MenuOf::Start(id, _) => {
                m.talk.as_ref().is_some_and(|talk| talk.task == Subject::Task(*id)) && !m.start_picks(*id).is_empty()
            }
            // The shown conversation's agent takes a permission mode.
            MenuOf::Permission(subject) => {
                m.talk.as_ref().is_some_and(|talk| talk.task == *subject) && m.talk_modes(subject)
            }
            // A task's Snooze: while its header offers it.
            MenuOf::Snooze(id) => m.finish(&Subject::Task(*id)).is_some_and(|b| b.snooze),
            // A pane's ⋯: on show, an app pane, a slot or a web pane.
            MenuOf::Pane(id) => {
                let shown = m.layout.as_ref().is_some_and(|layout| layout.leaves().contains(id));
                match m.pane(*id).map(|pane| &pane.kind) {
                    Some(Kind::App { .. } | Kind::Slot { .. } | Kind::Web { .. }) => shown,
                    _ => false,
                }
            }
        };
        ensure!(listed, "a menu of {:?}, which is not listed", menu.row);
        let on = menu.selected.is_none_or(|at| at < items.len());
        ensure!(on, "a menu on item {:?} of {}", menu.selected, items.len());
    }
    // A picked pull request or base is one there is to pick, while its repository's pull requests are read (a
    // failed read keeps it), on the branch it was picked on.
    for (root, pick) in &m.picks {
        let read = m.prs.iter().any(|(_, _, b)| b.iter().any(|b| b.path == *root));
        let base = pick.base.is_none() || m.base_choices(root).iter().any(|c| c.base == pick.base);
        let pr = pick.pr.is_none() || m.shown_pr(root).map(|pr| pr.number) == pick.pr;
        ensure!(!read || (base && pr), "a pick {pick:?} that is no choice at {root}");
        let whole = m.whole_at(root).is_some_and(|line| line.len() > 1 && pick.base.is_none());
        ensure!(!read || !pick.whole || whole, "the whole of no stack at {root}: {pick:?}");
        ensure!(m.repo_listed(root), "a pick at {root}, which Repos does not list");
    }
    // Workbooks: each is one file, named by its id, that reads back as it was written.
    let books = &m.workbooks.list;
    let book_ids: Vec<WorkbookId> = books.iter().map(|book| book.id).collect();
    ensure!(unique(&book_ids) && !book_ids.contains(&0), "workbook ids {book_ids:?}");
    let uids: Vec<&str> = books.iter().map(|book| book.uid.as_str()).collect();
    ensure!(unique(&uids) && uids.iter().all(|uid| workbook::valid_uid(uid)), "workbook file names {uids:?}");
    let names: Vec<&str> = books.iter().map(|book| book.name.as_str()).collect();
    ensure!(unique(&names) && names.iter().all(named), "workbook names {names:?}");
    // A task whose worktree is being made has no agent yet: it starts once git made it.
    for making in &m.making {
        ensure!(!m.agent_runs(&Subject::Task(making.task)), "task {} started before its worktree", making.task);
    }
    // Every task is in one space at most: a joined one is live, joined once, and has no space
    // of its own; only a task's space is joined; the task in front is one of the space's.
    let joined: Vec<TaskId> = m.spaces().iter().flat_map(|space| space.joined.clone()).collect();
    ensure!(unique(&joined), "a task joined two spaces: {joined:?}");
    for space in m.spaces() {
        let own = space.of.task();
        ensure!(own.is_some() || space.joined.is_empty(), "{:?} is no task's and has tasks", space.of);
        for id in &space.joined {
            ensure!(m.tasks.live(*id).is_some() && Some(*id) != own, "task {id} joined {:?}", space.of);
            let tabs = m.tabs.iter().any(|tab| tab.space == Owner::Task { id: *id });
            ensure!(!tabs, "task {id} is in {:?} and has a space of its own", space.of);
            ensure!(m.task_space(*id) == space.of, "task {id} is in {:?}, not where it is said", space.of);
        }
        let members = m.members(&space.of);
        ensure!(space.front.is_none_or(|id| members.contains(&id)), "{:?}: front {:?}", space.of, space.front);
        ensure!(m.front(&space.of).is_none_or(|id| members.contains(&id)), "{:?}: its front is not its", space.of);
        // A task the user put away (Done, Later) is never in front: with only those, none is.
        let shown = members.iter().any(|id| !m.put_away(*id));
        ensure!(m.front(&space.of).is_some() == shown, "{:?}: tasks and no front", space.of);
        ensure!(m.front(&space.of).is_none_or(|id| !m.put_away(id)), "{:?}: a task put away in front", space.of);
    }
    // One workspace a task, a live one; and a bound workspace has no space of its own.
    let bound: Vec<TaskId> = books.iter().filter_map(|book| book.task).collect();
    ensure!(unique(&bound), "two workspaces bound to one task: {bound:?}");
    ensure!(bound.iter().all(|id| m.tasks.live(*id).is_some()), "a workspace bound to a task that is gone: {bound:?}");
    for book in books.iter().filter(|book| book.task.is_some()) {
        let own = m.tabs.iter().any(|tab| tab.space == Owner::Workbook { id: book.id });
        ensure!(!own, "workspace {:?} is bound to a task and has a space of its own", book.name);
    }
    // One of no task, not closing, has a tab: one left with none goes (`settle_closing`).
    for book in books.iter().filter(|book| book.task.is_none() && book.closing.is_none()) {
        let tab = m.tabs.iter().any(|tab| tab.space == Owner::Workbook { id: book.id });
        ensure!(tab, "workspace {:?} is listed with no tab", book.name);
    }
    // One closing is not listed, not on the row and not in `layout.json`, nor are its tabs.
    let layout = m.layout_file(&[], &[], 0);
    // What is written reads back (#786).
    ensure!(layout.unsound().is_none(), "layout.json is unsound: {:?}", layout.unsound());
    // Each workspace in it keeps a tab, the one on show its tab on show: restore drops one with none (#819).
    for (at, space) in layout.spaces.iter().enumerate().filter(|(_, space)| space.kind == "workbook") {
        ensure!(layout.tabs.iter().any(|saved| saved.space == Some(at)), "{:?} has no tab in layout.json", space.name);
    }
    let on_show =
        matches!(m.space(), Owner::Workbook { id } if m.workbooks.get(*id).is_some_and(|b| b.closing.is_none()));
    ensure!(!on_show || layout.selected.is_some(), "layout.json selects no tab of the workspace on show");
    for book in books.iter().filter(|book| book.closing.is_some()) {
        let of = Owner::Workbook { id: book.id };
        ensure!(!m.workbook_rows().iter().any(|row| row.id == book.id), "closing workspace {:?} is listed", book.name);
        ensure!(
            *m.space() != of && m.shown_spaces().iter().all(|s| s.of != of),
            "closing {:?} is on the row",
            book.name
        );
        let named = layout.spaces.iter().any(|space| space.workbook.as_deref() == Some(book.uid.as_str()));
        ensure!(!named, "closing workspace {:?} is in layout.json", book.name);
    }
    // `layout.json` alone keeps a workspace: it names each as it is, its name, default worktree and place.
    for space in layout.spaces.iter().filter(|space| space.workbook.is_some()) {
        let book = books.iter().find(|book| Some(book.uid.as_str()) == space.workbook.as_deref());
        let kept = |book: &&Workbook| {
            space.name.as_ref() == Some(&book.name) && space.worktree == book.worktree && space.order == book.order
        };
        ensure!(book.is_some_and(|book| kept(&book)), "layout.json names a workspace as it is not");
    }
    let waiting: Vec<PaneId> = m.marks.unfilled().iter().map(|empty| empty.pane).collect();
    let empty = |id: &PaneId| m.pane(*id).is_some_and(|p| p.kind == Kind::Empty);
    ensure!(
        unique(&waiting) && waiting.iter().all(empty),
        "panes {waiting:?} wait to be filled; not each is one empty pane"
    );
    Ok(())
}

/// Each change of a listed checkout, its files plain paths, at most `MAX_FILES`, read from a base
/// it asked; one review for each review pane and none for another, holding its checkout's change;
/// its cursor on a row or none; `]` typed only where the keys go.
fn check_reviews(m: &Model) -> Result<(), String> {
    for (root, change) in &m.changes {
        ensure!(m.repo_listed(root), "the change of {root:?}, not listed");
        // Asked only from bases git takes as names, or the last commit.
        let named = |base: &String| crate::review::base_ref(base) || base == crate::review::LAST_COMMIT;
        ensure!(change.asked.iter().all(named), "{root:?} asked {:?}", change.asked);
        if let crate::review::Listing::Read { files, base, .. } = &change.listing {
            ensure!(change.asked.contains(base), "{root:?} read from {base:?}, asked {:?}", change.asked);
            ensure!(files.len() <= crate::review::MAX_FILES, "{root:?} holds {} files", files.len());
            let plain = files.iter().all(|f| f.path.split('/').all(crate::explorer::listable));
            ensure!(plain, "{root:?} holds a path that is not plain");
        }
    }
    for pane in &m.panes {
        if let Kind::Review { root } = &pane.kind {
            ensure!(crate::viewer::sound(root), "review {} of {root:?}", pane.id);
            ensure!(m.reviews.contains_key(&pane.id), "review {} has no change", pane.id);
        }
    }
    for (id, review) in &m.reviews {
        ensure!(
            m.pane(*id).is_some_and(|p| matches!(p.kind, Kind::Review { .. })),
            "a change for pane {id}, no review"
        );
        let root = match m.pane(*id).map(|p| &p.kind) {
            Some(Kind::Review { root }) => root.as_str(),
            _ => "",
        };
        let shared = m.changes.get(root).is_some_and(|change| std::sync::Arc::ptr_eq(change, &review.change));
        let none = review.change.listing == crate::review::Listing::Unlisted;
        ensure!(shared || none, "review {id} holds another change than its checkout's");
        let rows = review.rows();
        ensure!(review.selected.is_none() || review.selected_at(&rows).is_some(), "review {id}'s cursor is on no row");
        ensure!(review.bracket.is_none() || m.focused == Some(*id), "review {id} waits for `f` without the keys");
    }
    Ok(())
}

/// One view for each viewer pane and none for another; its file by a path it opens; its line no
/// further than the shell says it goes; a count typed only where the keys go now; marked lines
/// from 1, in order, within the file read.
fn check_explorers(m: &Model) -> Result<(), String> {
    for pane in &m.panes {
        if let Kind::Explorer { root } = &pane.kind {
            ensure!(crate::viewer::sound(root), "explorer {} of {root:?}", pane.id);
            ensure!(m.explorers.contains_key(&pane.id), "explorer {} has no tree", pane.id);
        }
    }
    for (id, explorer) in &m.explorers {
        ensure!(
            m.pane(*id).is_some_and(|p| matches!(p.kind, Kind::Explorer { .. })),
            "a tree for pane {id}, no explorer"
        );
        for dir in explorer.listings.keys() {
            ensure!(dir.is_empty() || dir.split('/').all(crate::explorer::listable), "explorer {id} lists {dir:?}");
        }
        let rows = explorer.rows();
        ensure!(
            rows.iter().all(|row| row.path.split('/').all(crate::explorer::listable)),
            "explorer {id} shows a bad name"
        );
        ensure!(rows.iter().all(|row| !(row.link && (row.dir || row.open))), "explorer {id} opens a link");
        ensure!(rows.iter().all(|row| explorer.show_ignored || !row.ignored), "explorer {id} shows an ignored file");
    }
    Ok(())
}

fn check_viewers(m: &Model) -> Result<(), String> {
    // A file's text is kept only while a viewer is on it, or it is an idea's still to write.
    for (file, doc) in &m.buffers {
        ensure!(!m.file_viewers(file).is_empty() || doc.owed(), "the text of {file} kept with no viewer on it");
    }
    ensure!(
        m.editing.is_some() == m.viewers.contains_key(&editor::DRAFT),
        "{:?} edited, its view says otherwise",
        m.editing
    );
    ensure!(
        m.pane(rail_review::RAIL).is_some() == m.viewers.contains_key(&rail_review::RAIL),
        "the rail's diff and its view are two"
    );
    ensure!(!m.unsaved_texts().any(|(file, ..)| file.is_empty()), "a message kept as a file's text");
    for pane in &m.panes {
        if let Kind::File { path } = &pane.kind {
            ensure!(crate::viewer::sound(path), "pane {} shows a file by {path:?}", pane.id);
            ensure!(m.viewers.contains_key(&pane.id), "viewer {} has no view", pane.id);
        }
    }
    for (id, view) in &m.viewers {
        let file = m.pane(*id).is_some_and(|p| matches!(p.kind, Kind::File { .. }));
        // Or the editor on a message, while it is open.
        ensure!(file || *id == editor::DRAFT, "a view for pane {id}, no viewer");
        ensure!(view.most.is_none_or(|most| view.top <= most), "viewer {id} at {} past {:?}", view.top, view.most);
        ensure!(view.opener.is_none_or(|o| o != *id && m.pane(o).is_some()), "viewer {id} opened by {:?}", view.opener);
        if let Some(at) = view.marked {
            let lines = match view.read {
                crate::viewer::Read::Shown { lines } => lines,
                _ => u32::MAX,
            };
            ensure!(0 < at.first && at.first <= at.last && at.last <= lines, "viewer {id} marks {at:?} of {lines}");
        }
        let typing = m.keyboard_viewer() == Some(*id);
        ensure!(typing || view.pending.pending().is_none(), "viewer {id} keeps a count it has no keys for");
        ensure!(typing || !(view.delete || view.fold), "viewer {id} waits for dc's c or z's key with no keys");
        if let Some([a, b]) = view.select {
            ensure!(view.selectable() && a.max(b) < view.rows(), "viewer {id} selects {a}..{b} of {}", view.rows());
        }
        // A caret only with the editor on and a text to be in, on its boundaries.
        let buffer = m.viewer_buffer(*id);
        ensure!(
            view.caret.is_some() == buffer.is_some(),
            "viewer {id}: a caret {:?}, a text {}",
            view.caret,
            buffer.is_some()
        );
        if let (Some(c), Some(b)) = (&view.caret, buffer) {
            ensure!(
                !view.diff || b.lines() == view.rows() as usize,
                "diff {id}: {} lines, {} rows",
                b.lines(),
                view.rows()
            );
            ensure!(!view.diff || (!view.types() && !b.dirty() && view.cursors.is_empty()), "diff {id} was typed in");
            for end in [c.anchor, c.head] {
                ensure!(b.snap(end) == end, "viewer {id}'s caret at {end}, no boundary of {:?}", b.text());
            }
            ensure!(
                c.marked.as_ref().is_none_or(|r| r.start <= r.end && r.end <= b.text().len()),
                "viewer {id} marks {:?} past its text",
                c.marked
            );
            // Vim's keys while `editor.vim` is on; out of Insert the caret is on a character, and
            // only Visual mode selects.
            ensure!(
                view.vim.is_some() == (m.vim || view.diff),
                "viewer {id}: vim {:?} with the setting {}",
                view.vim,
                m.vim
            );
            if let Some(mode) = view.vim.as_ref().map(|vim| vim.mode).filter(|mode| !mode.types()) {
                ensure!(
                    crate::vim_edit::normal_at(b, c.head) == c.head,
                    "viewer {id} in {mode:?} at {} of {:?}",
                    c.head,
                    b.text()
                );
                ensure!(mode.visual() || c.anchor == c.head, "viewer {id} selects in Normal mode");
            }
        }
        ensure!(view.caret.is_some() || view.vim.is_none(), "viewer {id} keeps vim's keys with no caret");
        // Other cursors only beside a main one, each on a boundary, no two in one place; none is mid-turn.
        let mut heads: Vec<usize> = view.cursors.others.iter().map(|cursor| cursor.caret.head).collect();
        ensure!(heads.is_empty() || view.caret.is_some(), "viewer {id} has cursors and no caret");
        ensure!(buffer.is_none_or(|b| heads.iter().all(|at| b.snap(*at) == *at)), "viewer {id}: cursors {heads:?}");
        heads.extend(view.caret.as_ref().map(|c| c.head));
        let count = heads.len();
        heads.sort();
        heads.dedup();
        ensure!(heads.len() == count, "viewer {id}: two cursors in one place, {:?} {:?}", view.caret, view.cursors);
        let kept = view.cursors.taken.is_some() || view.cursors.others.iter().any(|cursor| cursor.taken.is_some());
        let kept = kept || !view.cursors.before.is_empty();
        let block = m.viewer_mode(*id) == Some(crate::vim_edit::Mode::VisualBlock);
        ensure!(block == view.cursors.block.is_some(), "viewer {id}: a block and its mode part: {:?}", view.cursors);
        ensure!(!view.cursors.aside && !kept, "viewer {id}: a cursor's turn never ended");
        // The dot says unsaved, and a conflict asks only of a text.
        ensure!(view.dirty == m.viewer_dirty(*id), "viewer {id} dirty {}, its text says otherwise", view.dirty);
        ensure!(view.conflict.is_none() || buffer.is_some(), "viewer {id} asks with no text");
        // Every pane on a file shows its one text, dot and conflict; each caret on its boundaries.
        if let Some(file) = &view.file {
            for other in m.file_viewers(file) {
                let theirs = m.viewer(other);
                let ptr = |b: Option<&crate::buffer::Buffer>| b.map(|b| b as *const crate::buffer::Buffer);
                ensure!(
                    ptr(m.viewer_buffer(other)) == ptr(buffer)
                        && theirs.is_some_and(|v| v.dirty == view.dirty && v.conflict == view.conflict),
                    "viewers {id} and {other} on {file} disagree"
                );
            }
        }
        // A zoom only of a picture, within its bounds; a pan only of a zoomed one, finite and bounded.
        use crate::viewer::{MAX_PAN, MAX_ZOOM, MIN_ZOOM};
        ensure!(view.zoom.is_none_or(|z| (MIN_ZOOM..=MAX_ZOOM).contains(&z)), "viewer {id} zoomed to {:?}", view.zoom);
        let pan_ok = view.pan.iter().all(|d| d.is_finite() && d.abs() <= MAX_PAN);
        ensure!(pan_ok && (view.zoom.is_some() || view.pan == [0., 0.]), "viewer {id} panned {:?}", view.pan);
    }
    Ok(())
}

/// Each tab that holds a pane, by id, with its panes: where every pane is.
/// Panes and tabs' panes, as sets, with the conversations of `m` left out: a task's
/// start shows its conversation in a pane (an empty one it fills, or a tab over the focused one).
type PanesHeld = (Vec<Pane>, Vec<(u32, Vec<PaneId>)>);
fn but_talks(m: &Model, (panes, tabs): &PanesHeld) -> PanesHeld {
    let talk = |id: &PaneId| m.pane(*id).is_some_and(|p| matches!(p.kind, Kind::Conversation { .. }));
    // A window's size hint (`fit`) is no place: one stacked behind a conversation lets it go.
    let panes = panes.iter().filter(|p| !talk(&p.id)).map(|p| Pane { fit: None, ..p.clone() }).collect();
    // In any order: a pane a conversation is stacked onto goes behind it.
    let kept = |ids: &Vec<PaneId>| {
        let mut ids: Vec<PaneId> = ids.iter().copied().filter(|id| !talk(id)).collect();
        ids.sort_unstable();
        ids
    };
    let tabs = tabs.iter().map(|(tab, ids)| (*tab, kept(ids)));
    (panes, tabs.filter(|(_, ids)| !ids.is_empty()).collect())
}

/// The panes held now, less the city a new task opened beside its conversation
/// (`city_beside_task`): a start moves no pane but adds that one. Two new cities: neither is.
fn started_panes(m: &Model, (before, _): &PanesHeld) -> PanesHeld {
    let city = |id: &PaneId| {
        m.city_beside_task && m.pane(*id).is_some_and(|p| p.kind == Kind::City) && !before.iter().any(|p| p.id == *id)
    };
    let one = m.panes.iter().filter(|p| city(&p.id)).count() == 1;
    let new_city = |id: &PaneId| one && city(id);
    let panes = m.panes.iter().filter(|p| !new_city(&p.id)).cloned().collect();
    let tabs =
        tab_panes_by_id(m).into_iter().map(|(tab, ids)| (tab, ids.into_iter().filter(|id| !new_city(id)).collect()));
    (panes, tabs.collect())
}

fn tab_panes_by_id(m: &Model) -> Vec<(u32, Vec<PaneId>)> {
    let held = m.tabs.iter().zip(m.tab_panes()).filter(|(_, panes)| !panes.is_empty());
    held.map(|(tab, panes)| (tab.id, panes)).collect()
}

/// The keyboard is on one place there is: a pane on show, a row of the list, a rail's cell.
/// The state with app panes' titles left out: what a slot's look found must be nowhere else.
struct StateWithoutApps<'a>(&'a Model);

impl Serialize for StateWithoutApps<'_> {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut state = serde_json::to_value(self.0).map_err(serde::ser::Error::custom)?;
        for pane in state.get_mut("panes").and_then(serde_json::Value::as_array_mut).into_iter().flatten() {
            if let Some(title) = pane.pointer_mut("/kind/title") {
                *title = serde_json::Value::Null;
            }
        }
        // A capture's record of open windows names app panes by title too.
        state.as_object_mut().map(|state| state.remove("capture"));
        state.serialize(to)
    }
}

/// Whether pane `pane` went with a workspace the user closed: its Undo ran out at this `Tick`,
/// whoever sent it. Time ends one, and with it what its panes held (a slot, a transcript).
fn closed_with(m: &Model, action: &Action, closing_was: &[(u32, Vec<(PaneId, bool)>)], pane: PaneId) -> bool {
    let held = closing_was.iter().any(|(_, panes)| panes.iter().any(|(p, _)| *p == pane));
    matches!(action, Action::Tick { .. }) && m.pane(pane).is_none() && held
}

/// Slots: each is a pane; one that waits is a slot pane, one filled holds a window of its app;
/// a window is offered by one slot at most, never one in a pane or passed over; a slot on a
/// hidden tab offers nothing.
fn check_slots(m: &Model) -> Result<(), String> {
    use crate::marks::same_app;
    for pane in &m.panes {
        let slot = m.slots.get(&pane.id);
        match &pane.kind {
            Kind::Slot { name, bundle } => {
                let run = slot.ok_or(format!("slot pane {} with no slot", pane.id))?;
                ensure!((&run.name, &run.bundle) == (name, bundle), "slot {} names another app", pane.id);
                ensure!(run.status != crate::slot::Status::Filled, "slot {} filled with no window", pane.id);
            }
            Kind::App { bundle, name, .. } if let Some(run) = slot => {
                let app = same_app((bundle.as_deref(), name), (run.bundle.as_deref(), &run.name));
                ensure!(app && run.status == crate::slot::Status::Filled, "slot {} holds {name}'s window", pane.id);
            }
            _ => ensure!(slot.is_none(), "pane {} is a slot of kind {:?}", pane.id, pane.kind),
        }
    }
    ensure!(m.slots.keys().all(|id| m.pane(*id).is_some()), "a slot with no pane");
    // Only the user opens the dialog: on an app pane or a slot, with the flag on.
    if let Some(dialog) = &m.slot_dialog {
        let kind = m.pane(dialog.pane).map(|p| &p.kind);
        ensure!(matches!(kind, Some(Kind::App { .. } | Kind::Slot { .. })), "the dialog on {kind:?}");
        ensure!(dialog.by != crate::model::slots::By::Id || dialog.has_id, "by id with no id");
    }
    let in_pane = |w: u32| m.panes.iter().any(|p| matches!(p.kind, Kind::App { window, .. } if window == w));
    let shown = m.layout.as_ref().map(Node::leaves).unwrap_or_default();
    let offered: Vec<u32> = m.slots.values().filter_map(|run| run.offered).collect();
    let mut once = offered.clone();
    once.sort_unstable();
    once.dedup();
    ensure!(once.len() == offered.len(), "a window offered by two slots: {offered:?}");
    for (id, run) in &m.slots {
        if let Some(window) = run.offered {
            ensure!(
                !in_pane(window) && !run.declined.contains(&window),
                "slot {id} offers {window}, taken or passed over"
            );
            ensure!(shown.contains(id), "slot {id} on a hidden tab offers {window}");
            // Only what the user's own pick could put in a pane: never a sheet, a tiny one or one ignored.
            if let Some(look) = m.slot_looks.iter().find(|look| run.of(look)) {
                let pickable = |seen: &crate::slot::Seen| {
                    seen.window == window && crate::rules::pickable(&m.window_rules, &look.facts(seen), &seen.shape())
                };
                ensure!(
                    look.windows.iter().any(pickable),
                    "slot {id} offers {window}, which the picker would not list"
                );
            }
            ensure!(
                run.status == crate::slot::Status::Offered || run.status == crate::slot::Status::Away,
                "slot {id} offers as {:?}",
                run.status
            );
        }
        ensure!(run.offered.is_none() || run.offered != run.pending, "slot {id} offers what it asked for");
        // No slot starves: one that waits on the tab on show (asking for none) offers nothing only
        // while each window it could take is in a pane, asked for, passed over, or another's offer.
        let look = m.slot_looks.iter().find(|look| run.of(look) && look.running);
        let waits = run.status == crate::slot::Status::Empty && run.pending.is_none() && shown.contains(id);
        if let Some(look) = look.filter(|_| waits) {
            let asked: Vec<u32> = m.slots.values().filter_map(|other| other.pending.or(other.offered)).collect();
            let free = |w: u32| !in_pane(w) && !asked.contains(&w) && !run.declined.contains(&w);
            let found = look.candidates(&run.slot, &m.window_rules, |w| !free(w));
            ensure!(found.is_empty(), "slot {id} waits while {:?} could be its", found.first().map(|s| s.window));
        }
        ensure!(run.matching == run.slot.matching, "slot {id}'s matching");
    }
    Ok(())
}

/// An offered window is in no pane, offered once, with a chip in a pane that exists; its title is
/// never in the state.
fn check_offers(m: &Model) -> Result<(), String> {
    for (at, offer) in m.offers.iter().enumerate() {
        let held = m.panes.iter().any(|p| matches!(p.kind, Kind::App { window, .. } if window == offer.window));
        ensure!(!held, "offered window {} is in a pane", offer.window);
        // Its chip is in a pane that exists: its app's, or an empty one that waits for it.
        let shown = m.pane(offer.pane).is_some_and(|p| matches!(p.kind, Kind::App { .. }) || m.offer_waits(offer.pane));
        ensure!(shown, "window {} offered in pane {}, which shows no chip", offer.window, offer.pane);
        ensure!(m.offers[..at].iter().all(|o| o.window != offer.window), "window {} offered twice", offer.window);
    }
    // A list is open only under a chip that groups offers.
    if let Some(pane) = m.offer_list {
        ensure!(m.offer_groups(pane), "pane {pane}'s offer list is open under no chip that groups offers");
        ensure!(m.live != Some(pane), "pane {pane}'s offer list is open under its live window");
    }
    let state = serde_json::to_string(m).unwrap_or_default();
    ensure!(!state.contains(OFFERED), "an offered window's title reached the state");
    Ok(())
}

fn check_zones(m: &Model) -> Result<(), String> {
    use crate::model::zones::Target;
    let leaves = m.layout.as_ref().map(Node::leaves).unwrap_or_default();
    match m.focus_target() {
        Target::Pane(pane) => ensure!(leaves.contains(&pane), "the keyboard is on pane {pane}, not on show"),
        Target::Nothing => {
            ensure!(leaves.is_empty() || m.mode() != Mode::Normal, "panes on show, and the keyboard on none")
        }
        _ => {}
    }
    if m.rail_focus.is_some() {
        ensure!(m.list.is_none() && m.mode() == Mode::List, "a rail and {:?} have the keyboard", m.mode());
    }
    // The left rail's keys are on what is drawn: a folded tool's cell is the ….
    match m.rail_focus {
        Some(crate::model::zones::RailFocus::More) => ensure!(m.rail_folded(), "the keyboard on the …, not folded"),
        Some(crate::model::zones::RailFocus::Left(section)) if section.tool() => {
            ensure!(!m.rail_folded(), "the keyboard on {section:?}, folded into the …")
        }
        _ => {}
    }
    if let Some(crate::model::zones::RailFocus::Right(item)) = m.rail_focus {
        ensure!(m.rail().contains(&item), "the keyboard on {item:?}, not on the rail");
    }
    // No right rail; over the left one, a section or the transcript: never the drawer's.
    ensure!(m.rail().is_empty(), "a right rail {:?}", m.rail());
    ensure!(!m.listen.shown, "the drawer's transcript");
    Ok(())
}

/// The marks' file: written and read again, every mark is there as it was, and so are the keys
/// this build does not know.
/// Each view of the Tasks section lists every task of the inbox once, in the groups and order
/// it says; a project's bar counts its tasks; a task's file reads back as it was.
fn check_views(m: &Model) -> Result<(), String> {
    let mut inbox: Vec<TaskId> = m.tasks.inbox().iter().map(|(_, t)| t.id).collect();
    inbox.sort_unstable();
    let ids = |rows: &[ListRow]| {
        let mut ids: Vec<TaskId> =
            rows.iter().filter_map(|r| if let ListRow::Task(id) = r { Some(*id) } else { None }).collect();
        ids.sort_unstable();
        ids
    };
    // The State view also lists the tasks snoozed for a time, under Later.
    let timed = m.tasks.list.iter().filter(|t| t.snoozed_until().is_some() && t.undone() && t.state.group().is_some());
    let mut state: Vec<TaskId> = inbox.iter().copied().chain(timed.map(|t| t.id)).collect();
    state.sort_unstable();
    for (view, want) in [(TasksView::State, &state), (TasksView::Project, &inbox)] {
        // As if nothing were folded: every task shows.
        ensure!(ids(&m.task_list_rows(view, true)) == *want, "the {view:?} view does not list each task once");
    }
    let groups = m.project_groups(0);
    let mut seen: Vec<&Option<String>> = Vec::new();
    for group in &groups {
        ensure!(!seen.contains(&&group.project), "project {:?} is two groups", group.project);
        seen.push(&group.project);
        let bar = group.bar;
        let open = bar.needs_you + bar.running + bar.sleeping + bar.later;
        ensure!(bar.done == group.done, "the bar of {:?} counts {} done of {}", group.project, bar.done, group.done);
        // A routine's runs past its cap are counted, folded into the row after its fifth.
        let hidden: usize = group.rows.iter().filter_map(|r| r.fold.as_ref().filter(|f| !f.open)).map(|f| f.more).sum();
        ensure!(
            group.folded || group.rows.len() + hidden == open,
            "{:?} lists {} open of {open}, {hidden} folded",
            group.project,
            group.rows.len()
        );
        let order: Vec<Heading> = group.rows.iter().map(|r| r.group.into()).collect();
        ensure!(order.is_sorted(), "{:?} is not by state: {order:?}", group.project);
        let shares = bar.shares();
        let sum: f32 = shares.iter().sum();
        ensure!(open + bar.done == 0 || (sum - 1.).abs() < 1e-4, "the bar's shares sum to {sum}");
    }
    ensure!(
        groups.iter().position(|g| g.project.is_none()).is_none_or(|at| at + 1 == groups.len()),
        "no project is not last"
    );
    for task in &m.tasks.list {
        // Its file's form: its queued words are only there (`file_json`).
        let text = serde_json::to_string(&task.file_json()).map_err(|e| e.to_string())?;
        let back: Task =
            serde_json::from_str(&text).map_err(|e| format!("task {} does not read back: {e}", task.id))?;
        // A call member's memory is ottospace's own, in no file.
        let mut kept = task.for_file();
        kept.board.iter_mut().flat_map(|call| &mut call.members).for_each(|member| member.memory = None);
        ensure!(back == kept, "task {} reads back changed", task.id);
        ensure!(task.work.len() <= progress::MAX_SESSIONS, "task {} keeps {} sessions", task.id, task.work.len());
    }
    Ok(())
}

fn check_file(m: &Model) -> Result<(), String> {
    let list = &m.marks.list;
    let loaded = marks::parse(&marks::write(list, &m.marks.extra))
        .map_err(|why| format!("marks.json does not read back: {why}"))?;
    ensure!(loaded.skipped.is_empty(), "a mark does not read back: {:?}", loaded.skipped);
    ensure!(loaded.extra == m.marks.extra, "marks.json loses the file's own keys");
    // As text: a ratio is kept to three places. A mark the shell gave no id yet gets one when read.
    let named = |(kept, read): (&Mark, &Mark)| {
        let uid = if kept.uid.is_empty() { read.uid.clone() } else { kept.uid.clone() };
        Mark { uid, ..kept.clone() }
    };
    let kept: Vec<Mark> = list.iter().zip(&loaded.marks).map(named).collect();
    let (kept, read) = (marks::write(&kept, &m.marks.extra), marks::write(&loaded.marks, &loaded.extra));
    ensure!(kept == read, "the marks read back changed: {kept} then {read}");
    Ok(())
}

/// The layout file: no terminal text with no lines to keep, never an app's title, and it reads
/// back as written. Restored into a fresh model with the same tasks, marks and workbooks, it is
/// the model's layout again: tabs, order, trees, ratios, focus, the scope and tab on show.
fn check_layout(m: &Model) -> Result<(), String> {
    let marked = |pane: &Pane| {
        let lines = vec![format!("{SAVED} line")];
        (pane.id, History { lines, command: Some(format!("echo {SAVED}")), saved: 1 })
    };
    let marked: Vec<(PaneId, History)> = m.panes.iter().map(marked).collect();
    let bare = layout_file::write(&m.layout_file(&[], &marked, 0));
    ensure!(!bare.contains(SAVED), "terminal text is kept with no lines to keep: {bare}");
    let file = m.layout_file(&[], &marked, 500);
    let records = || file.tabs.iter().flat_map(|saved| saved.tab.panes.iter());
    // Only a slot keeps a title: the user's own pattern, under `slot`, never a window's.
    let titled = |pane: &PaneRecord| match &pane.kind {
        RecordKind::App { title, extra, .. } => {
            let slot =
                extra.get("slot").is_some_and(|slot| ![SLOT_SEEN, HOSTED].iter().any(|m| slot.to_string().contains(m)));
            !title.is_empty() || extra.keys().any(|key| key != "slot") || (extra.contains_key("slot") && !slot)
        }
        _ => false,
    };
    ensure!(!records().any(titled), "an app's title is kept in the layout file");
    let read = layout_file::parse(&layout_file::write(&file))
        .map_err(|why| format!("layout.json does not read back: {why:?}"))?;
    ensure!(layout_file::write(&read) == layout_file::write(&file), "layout.json read back changed");
    // Every tab is kept, or the comparison below says nothing.
    if file.tabs.len() != m.tabs.len() {
        return Ok(());
    }
    let mut fresh = Model::default();
    let floor = m.tasks.all().map(|task| task.id).max().unwrap_or(0);
    let (on, notify, links_only) = (m.calendar.on, m.calendar.notify, m.calendar.links_only);
    let (hide_free, colors) = (m.calendar.hide_free, m.calendar.rules.clone());
    for action in [
        // The settings are read before the layout, as at a start.
        Action::SetCalendar { on, notify, links_only, hide_free, colors },
        Action::RestoreTasks { tasks: m.tasks.all().cloned().collect(), floor },
        Action::SetRepos { repos: m.repos.clone() },
        Action::RestoreMarks { marks: m.marks.list.clone(), extra: m.marks.extra.clone() },
        Action::RestoreLayout { layout: Box::new(read), gone: Vec::new(), home: None, launch: false },
    ] {
        fresh.update(action.sent_by(Origin::System));
    }
    // A task a file would not keep (an id past `tasks::MAX_ID`) is not one the comparison can use.
    let ids = |m: &Model| m.tasks.all().map(|task| task.id).collect::<Vec<_>>();
    if ids(&fresh) != ids(m) {
        return Ok(());
    }
    // A session's space is not kept: its tabs come back in Workspace.
    if m.spaces.iter().any(|space| matches!(space.of, Owner::Session { .. })) {
        return Ok(());
    }
    // As text: a ratio is kept to three places.
    let was = m.layout_file(&[], &[], 0);
    let (was, now) = (layout_file::write(&was), layout_file::write(&fresh.layout_file(&[], &[], 0)));
    ensure!(was == now, "restored, the layout is another:\n{was}\nthen\n{now}");
    ensure!(fresh.tab_task() == m.tab_task(), "the tab on show is of another task");
    Ok(())
}

/// What the shell draws and sends: none of it may panic, the state is JSON, and what is kept
/// or read from disk reads back as written.
fn check_state(m: &Model) -> Result<(), String> {
    let state = serde_json::to_value(m).map_err(|why| format!("the state is not JSON: {why}"))?;
    ensure!(
        state.get("tabs").is_some_and(|tabs| tabs.as_array().is_some_and(|tabs| tabs.len() == m.tabs.len())),
        "tabs"
    );
    fn round_trips<T: Serialize + serde::de::DeserializeOwned + PartialEq>(what: &T) -> bool {
        let text = serde_json::to_string(what).unwrap_or_default();
        serde_json::from_str::<T>(&text).is_ok_and(|read| read == *what)
    }
    ensure!(round_trips(&m.repos), "the repositories do not read back as written");
    ensure!(round_trips(&m.found), "the sessions do not read back as written");
    // A web pane's URL is never written (it may carry a token), and no request reads one back.
    let reads_back = |pane: &Pane| matches!(pane.kind, Kind::Web { .. }) || round_trips(&pane.kind);
    ensure!(m.panes.iter().all(reads_back), "a pane's kind does not read back as written");
    ensure!(round_trips(&(m.sidebar(), m.collapsed.clone())), "the bar does not read back as written");
    // Elsewhere: each row once and in range; under All every listed one, unless folded.
    let bar = m.sessions_bar();
    let ids: Vec<(String, String)> = bar.rows.iter().map(|row| (row.runner.clone(), row.id.clone())).collect();
    ensure!(unique(&ids), "a session is listed twice: {ids:?}");
    ensure!(bar.count <= bar.total && bar.range == m.sessions_range, "{} of {} in range", bar.count, bar.total);
    ensure!(bar.rows.len() == if bar.collapsed { 0 } else { bar.count }, "{} rows of {}", bar.rows.len(), bar.count);
    ensure!(bar.range != sessions::Range::All || bar.count == bar.total, "All lists {} of {}", bar.count, bar.total);
    let session = |runner: &str, id: &str| m.found.iter().find(|s| (s.runner.as_str(), s.id.as_str()) == (runner, id));
    for row in &bar.rows {
        let shown = session(&row.runner, &row.id).is_some_and(|s| s.in_range(bar.range, m.now, m.session_day));
        ensure!(shown, "{}:{} is listed out of range {:?}", row.runner, row.id, bar.range);
    }
    let _ = (m.task_sections(m.now), m.compose_spans(), m.home(&[]), m.mark_rows());
    let _ = (m.keyboard_terminal(), m.due(m.now), m.followed_sessions(), m.compose_read(), m.needs());
    let _ = (m.workbook_rows(), m.workbooks.offered());
    // A terminal's saved history is kept, and never shown in the state.
    ensure!(!state.to_string().contains(SAVED), "a saved history reached the state");
    ensure!(!state.to_string().contains(HEARD), "what a transcript heard reached the state");
    ensure!(!state.to_string().contains(MEETING), "a meeting's title or place reached the state");
    // Nor a title or identifier a slot's look found; a filled slot's pane carries its window's title,
    // as every app pane does, and nothing more.
    let state = serde_json::to_value(StateWithoutApps(m)).unwrap_or_default().to_string();
    ensure!(!state.to_lowercase().contains(&SLOT_SEEN.to_lowercase()), "a slot's look reached the state");
    ensure!(!state.contains(PICKED), "a title the slot dialog showed reached the state");
    let _ = (
        m.draft(m.compose_line().map(String::as_str).unwrap_or_default()),
        m.mark_refusal(MarkOf::Pane(None)),
        m.mark_of(MarkOf::Tab(None)),
    );
    let _: Vec<String> = m.tasks.list.iter().map(|task| m.task_tags(task)).collect();
    Ok(())
}

/// What the shell holds after the effects so far: the panes it opened, the window that is
/// live, the terminal with a visual cursor.
#[derive(Default)]
struct Shell {
    panes: Vec<PaneId>,
    live: Option<PaneId>,
    visual: Option<PaneId>,
    /// Its window fills the display.
    filled: bool,
    /// What it keeps of the box's captures: (the draft, the capture's number).
    kept: Vec<(String, u32)>,
    /// The bug report whose window picture it holds.
    bug: Option<String>,
}

/// A model, the shell's view of it, and every step taken.
struct Run {
    m: Model,
    shell: Shell,
    steps: Vec<Envelope>,
    /// The marks before the last step, if all it did was take one off.
    before_removal: Option<Vec<Mark>>,
    /// Each mark's `live`, and whether it was a pane's id when it was set (else a tab's).
    live: Vec<(MarkId, u32, bool)>,
    /// Write the state and the marks' file out after every eighth step only: nine tenths of a
    /// run's time is spent there. A replay, and the long run, do it after every step.
    sparse: bool,
    /// The app elements labelled when nothing was last typed: a press must be of one of them,
    /// so every letter of its label was typed after the label was drawn.
    drawn_before: Vec<String>,
    /// The toast's slot for a step's line, kept as the shell keeps it (`notice::Held`).
    held: crate::notice::Held,
    /// What the user's last picker choice chose: only an open of it may end a waiting slot (#776).
    chosen: Option<PickItem>,
}

impl Default for Run {
    fn default() -> Self {
        let mut m = Model::default();
        // Two machines with a line of their own (`room_line`).
        m.workers_reach.max_running_tasks = [("atlas".to_string(), 1), ("mini".to_string(), 2)].into();
        Run {
            m,
            shell: Default::default(),
            steps: Default::default(),
            before_removal: Default::default(),
            live: Default::default(),
            sparse: Default::default(),
            drawn_before: Default::default(),
            held: Default::default(),
            chosen: Default::default(),
        }
    }
}

/// What the toast shows: the step's line it holds, the settings' line, the editor's note.
fn bar(m: &Model, held: &crate::notice::Held) -> Option<crate::notice::Notice> {
    use crate::notice::{Kind, Notice};
    let settings = m.settings_line().map(|text| Notice { kind: m.settings_kind(), text });
    let editor = m.editor_note().map(|text| Notice { kind: Kind::Editor, text: text.into() });
    let live: Vec<Notice> = held.said.clone().into_iter().chain(settings).chain(editor).collect();
    crate::notice::shown(&live, &m.notice_hidden)
}

/// An app's label as `drawn_before` keeps it: the letters and the element, whatever its frame.
fn app_label(t: &crate::ax::Labelled) -> Option<String> {
    match &t.target.source {
        Source::App { pane, path, role, .. } => Some(format!("{pane} {path:?} {role}")),
        Source::Own { .. } => None,
    }
}

impl Run {
    /// Takes a step, then checks the model, the effects and what the step may have changed.
    fn step(&mut self, sent: Envelope) -> Result<(), String> {
        self.steps.push(sent.clone());
        let Envelope { action, origin } = sent.clone();
        if let Some(sneak) = self.m.sneak.as_ref().filter(|s| s.typed.is_empty()) {
            self.drawn_before = sneak.targets.iter().filter_map(app_label).collect();
        }
        let drawn_before = self.drawn_before.clone();
        let m = &mut self.m;
        let refused = m.refusal(&action, origin).map(|_| format!("{m:?}"));
        // A worker's action other than its own status (plan rule 6).
        let worker_foreign = match (&action, origin) {
            (Action::WorkerSaid { worker, .. }, Origin::Worker(from)) if *worker == from => None,
            (_, Origin::Worker(_)) => Some(format!("{m:?}")),
            _ => None,
        };
        let started: Vec<(TaskId, Option<WorkerId>)> =
            m.tasks.list.iter().filter(|t| m.task_started(t.id)).map(|t| (t.id, t.machine)).collect();
        let here: Vec<TaskId> = m.tasks.list.iter().filter(|t| t.machine.is_none()).map(|t| t.id).collect();
        let (why, bar_before) = (m.refusal(&action, origin), bar(m, &self.held));
        let awaiting = m.awaiting.clone();
        let making_before = m.making.clone();
        let later_before = m.later.arms.clone();
        let fired_before = m.later.fired.clone();
        let unsaid_before = m.later.unsaid.clone();
        let routines_before = (m.routines.arms.clone(), m.routines.paused);
        let (deleting_before, delete_asked) = (m.deleting.clone(), m.confirm.as_ref().and_then(|c| c.delete.clone()));
        let discard_asked = m.confirm.as_ref().and_then(|c| c.discard.as_ref()).map(|d| d.task);
        let done_asked = m.confirm.as_ref().and_then(|c| c.done);
        let switching = m.switching.clone();
        let continuing = m.continuing.clone();
        let runs_here = m.runs_here.clone();
        let import_before = m.cookie_import.is_some();
        let rules_before = m.profile_rules.clone();
        let (addressed_before, lane_before) = (m.talk_addressed(), m.talk_lane());
        let posting_before = m.posting.clone();
        let chats_before = m.chats.clone();
        let handing_before = m.handing.clone();
        let queued_before: Vec<TaskId> = m.tasks.list.iter().filter(|t| !t.queued.is_empty()).map(|t| t.id).collect();
        let webs = |m: &Model| m.panes.iter().filter(|p| matches!(p.kind, Kind::Web { .. })).count();
        let webs_before = webs(m);
        // Web pages waiting to be put back (a tab restored, a workspace reopened): their panes'.
        let waiting_webs = m.marks.unfilled.iter().filter(|empty| empty.record.web().is_some()).count();
        // A go to a mark by its letter or its row's ↵: the user's brings a closed tab's page back.
        let to_mark = match &action {
            Action::MarkType { .. } => matches!(m.mark_input, Some(MarkInput::Jump)),
            Action::ListChoose { .. } => m.rail_focus.is_none() && m.selected_mark().is_some(),
            _ => matches!(action, Action::MarkGo { .. }),
        };
        // A project's link, by a click or ↵ on its row.
        let to_link = match &action {
            Action::ListChoose { .. } => matches!(m.list_row(), Some(crate::list::ListRow::ProjectLink(..))),
            _ => matches!(action, Action::ProjectLink { .. }),
        };
        let drafts: Vec<(Subject, String)> =
            m.chats.iter().map(|chat| (chat.subject.clone(), chat.draft.text().to_string())).collect();
        let editing_before = m.editing.clone();
        let panes: Vec<PaneId> = m.panes.iter().map(|p| p.id).collect();
        let sneak = m.sneak.as_ref().map(|sneak| sneak.typed.clone());
        let labelled: Vec<String> =
            m.sneak.iter().flat_map(|s| s.targets.iter()).map(|t| format!("{:?}", t.target.source)).collect();
        // ottospace's own labels, which an app's tree arriving must not change.
        let own_labels = |m: &Model| -> Vec<(String, String)> {
            let own =
                m.sneak.iter().flat_map(|s| s.targets.iter()).filter(|t| matches!(t.target.source, Source::Own { .. }));
            own.map(|t| (t.label.clone(), format!("{:?}", t.target.source))).collect()
        };
        let own_before = own_labels(m);
        let typed_before = m.sneak.as_ref().map(|s| s.typed.clone());
        let asked: Option<Vec<PaneId>> =
            m.confirm.as_ref().map(|confirm| confirm.running.iter().map(|r| r.pane).collect());
        let comment_edited = m.editor_keys() && m.edits_comment();
        let (mark_input, marks, removed) = (m.mark_input.clone(), m.marks.list.clone(), m.marks.removed().cloned());
        let rows = m.picker.iter().flat_map(|picker| picker.matches());
        let offered: Vec<String> = rows.map(|row| row.label().to_string()).collect();
        // The second step's windows, by app and id: only one of them is hosted.
        let window_rows: Vec<(String, u32)> = m
            .picker
            .iter()
            .flat_map(|picker| picker.matches())
            .filter_map(|row| match row {
                PickItem::Window { app, window, .. } => Some((app.clone(), *window)),
                _ => None,
            })
            .collect();
        let chosen = m.picker.as_ref().and_then(|picker| picker.matches().get(picker.selected).copied().cloned());
        let field = (m.field().is_some(), m.open_field().map(|(_, field)| field.text().to_string()));
        let task_ids: Vec<TaskId> = m.tasks.list.iter().map(|task| task.id).collect();
        // ↵ or ⇧↵ while the dropdown shows rows files nothing: no half-typed tag starts an agent.
        // Unless the word is whole: its row spelled out, or a folder's end (none highlighted).
        let takes = match (&action, m.dropdown().filter(|menu| !menu.rows.is_empty())) {
            (Action::ComposeSubmit { open: false } | Action::ComposeEnter | Action::ComposeThere, Some(menu)) => {
                !menu.selected.map_or(!menu.stale, |row| m.taking(row).is_some() && !m.changes(row))
            }
            _ => false,
        };
        // So does ↵ in a picker's list: it takes the row.
        let takes = takes
            || (matches!(action, Action::ComposeSubmit { open: false } | Action::ComposeEnter | Action::ComposeThere)
                && m.picker_menu().is_some());
        // While the bar asks before discarding, ↵ is the answer: it files nothing.
        let answers = m.capture.as_ref().is_some_and(|draft| draft.asked);
        let submits = matches!(action, Action::ComposeSubmit { .. });
        // A line for a call or a machine that cannot take it stays, and the box says why (seed 25438).
        m.by_user = origin == Origin::User;
        let box_keeps = submits && (m.box_refused().is_some() || m.box_called().is_err());
        m.by_user = false;
        let filing = m.compose_line().filter(|_| submits && !takes && !answers && refused.is_none());
        // A draft with captures is filed under a name of its own when none was typed.
        let named = m.capture_title();
        // The box cuts a long first line for the title (`compose::cut_title`).
        let filing = filing.map(|line| {
            // With the pickers' choices where the line names none.
            let mut draft = m.compose_draft().unwrap_or_else(|| m.draft(line));
            // Not the user's own ↵: a project only they are shown is left out (seed 53102).
            if origin != Origin::User {
                draft.project = m.project_told(draft.project.take());
            }
            crate::compose::cut_title(&mut draft, MAX_TITLE);
            (line.clone(), draft)
        });
        // A quick note files under its project, that of what was in front, unless its line names one.
        let quick_project = m.quick_project();
        // The default worktree of the workspace a task started now would join, and the box's folder.
        let joins_default = m.joins().and_then(|of| m.space_worktree(&of).map(String::from));
        let box_folder = m.compose_folder().map(String::from);
        let box_no_repo = m.compose_picked.no_repo;
        let box_shared = m.box_shared_place().0;
        // The repository of the new worktree the box asks for, while that is chosen.
        let box_fresh = m.box_worktree().filter(|_| m.box_makes()).map(|new| new.fresh().repo);
        // Each pane's kind before: a terminal made now with no folder given starts in its space's default.
        let kinds_before: Vec<(PaneId, Kind)> = m.panes.iter().map(|p| (p.id, p.kind.clone())).collect();
        // The transcript on, while it hears the mic: its id.
        let mic_before = m.listen.on.as_ref().filter(|on| on.mic).map(|on| on.id.clone());
        // The strays last read: what a stop may name.
        let strays_before = m.strays.clone();
        // Empty panes made in a folder of their own (`OpenOwned`), and that folder.
        let empty_before: Vec<(PaneId, String)> =
            m.panes.iter().filter(|p| p.kind == Kind::Empty).filter_map(|p| Some((p.id, p.cwd.clone()?))).collect();
        // Owned app panes and their windows, and the window "New window" waited for.
        let owned_before: Vec<(PaneId, u32)> = m
            .panes
            .iter()
            .filter(|p| p.owned)
            .filter_map(|p| match p.kind {
                Kind::App { window, .. } => Some((p.id, window)),
                _ => None,
            })
            .collect();
        let waited = m.new_window.clone();
        // A row taken reads back as the tag it is, of that very name.
        let taken = match (&action, m.dropdown()) {
            (Action::ComposeAccept { index }, Some(menu)) => {
                menu.rows.get(*index).map(|row| (menu.mark, row.name.clone(), *index))
            }
            (Action::ComposeComplete, Some(menu)) => {
                let at = menu.selected.unwrap_or(0);
                menu.rows.get(at).map(|row| (menu.mark, row.name.clone(), at))
            }
            _ => None,
        };
        let taken = taken.filter(|(.., at)| m.taking(*at).is_some());
        // Esc or × on a draft with captures asks first: it never drops them at once.
        let cancels = matches!(action, Action::ComposeEscape | Action::ComposeAside | Action::CloseCompose);
        let unasked =
            m.capture.as_ref().filter(|draft| cancels && !draft.asked).map(|draft| draft.materials.len()).unwrap_or(0);
        let drafted: Option<(Option<String>, Vec<Vec<crate::capture::Shape>>)> =
            m.capture.as_ref().map(|draft| (m.compose_line().cloned(), draft.materials.iter().map(drawn).collect()));
        let line_before = m.compose_line().cloned();
        let composing = m.composing();
        let palette_typing = m.field().is_some_and(|(of, _)| of == "palette");
        // ↵ in list mode on a meeting row of the Calendar section: that row's Join.
        let on_meeting = matches!(m.list.and_then(|at| m.list_rows().into_iter().nth(at)), Some(ListRow::Meeting(_)));
        // The user's opening of a done task (a click, ↵, ⌘J) makes it a task again, its session gone on with (`revive`).
        let resume_before: Vec<TaskId> = m.finish.resume.clone();
        let done_before: Vec<TaskId> = m.tasks.list.iter().filter(|t| t.state == State::Done).map(|t| t.id).collect();
        let tab_before = m.tabs[m.active].id;
        // An item of ‹'s list goes back to its space, as ⌃- does.
        let chose_back = matches!(action, Action::RowMenuChoose { .. })
            && m.row_menu().is_some_and(|(menu, _)| menu.row == MenuOf::Back);
        let space_before = m.space().clone();
        let tabs_before: Vec<u32> = m.tabs.iter().map(|tab| tab.id).collect();
        // Yes to "Close this workspace?" hides it, as its × would.
        let closes = matches!(action, Action::QuitConfirm) && m.confirm.as_ref().is_some_and(|c| c.close.is_some());
        let tab_held_before: Vec<(u32, Vec<PaneId>)> = m.tabs.iter().map(|t| t.id).zip(m.tab_panes()).collect();
        let talks = matches!(
            action,
            Action::TaskTalk { .. }
                | Action::TaskCard { .. }
                | Action::SessionOpen { .. }
                | Action::HistoryOpen { .. }
                | Action::SessionAdopt { .. }
                | Action::BugSend { .. }
        );

        // Selecting a conversation, a tab, a space or a row, hiding or opening a space, only
        // shows: never an agent, never a transcript.
        let selects = matches!(
            action,
            Action::TaskTalk { .. }
                | Action::TaskCard { .. }
                | Action::SessionOpen { .. }
                | Action::HistoryOpen { .. }
                | Action::TaskGo { .. }
                | Action::ListChoose { .. }
                | Action::SelectTab { .. }
                | Action::SelectVisibleTab { .. }
                | Action::CycleTab { .. }
                | Action::SpaceSelect { .. }
                | Action::SpaceClick { .. }
                | Action::SpaceCycle { .. }
                | Action::SpaceHistory { .. }
                | Action::TalkFront { .. }
                | Action::TalkCycle { .. }
                | Action::RailSelect { .. }
                | Action::SpaceHide { .. }
                | Action::SpaceHideAsked { .. }
                | Action::SpaceOpen { .. }
        );
        let hides = matches!(action, Action::SpaceHide { .. } | Action::SpaceHideAsked { .. });
        let owners_before: Vec<(u32, Owner)> = m.tabs.iter().map(|tab| (tab.id, tab.space.clone())).collect();
        let books_before: Vec<String> = m.workbooks.list.iter().map(|book| format!("{book:?}")).collect();
        let uids_before: Vec<String> = m.workbooks.list.iter().map(|book| book.uid.clone()).collect();
        // Each listed workspace by its uid.
        let listed = |m: &Model| -> Vec<String> { m.workbooks.listed().map(|b| b.uid.clone()).collect() };
        // Each listed workspace: its uid, id, task, and whether it had a tab (its own or its task's).
        let books_listed_before: Vec<(String, workbook::WorkbookId, Option<TaskId>, bool)> = (m.workbooks.listed())
            .map(|b| {
                let of = |space: &Owner| {
                    *space == Owner::Workbook { id: b.id } || b.task.is_some_and(|id| *space == Owner::Task { id })
                };
                (b.uid.clone(), b.id, b.task, m.tabs.iter().any(|t| of(&t.space)))
            })
            .collect();
        let closing_before: Vec<workbook::WorkbookId> =
            m.workbooks.list.iter().filter(|book| book.closing.is_some()).map(|book| book.id).collect();
        let until = |m: &Model| -> Vec<(workbook::WorkbookId, Option<u64>)> {
            m.workbooks.list.iter().map(|book| (book.id, book.closing)).collect()
        };
        let until_before = until(m);
        // Each open workspace's panes: what closing it keeps for its Undo.
        let book_panes: Vec<(workbook::WorkbookId, PaneId)> = (m.tabs.iter().zip(m.tab_panes()))
            .filter_map(|(tab, panes)| match tab.space {
                Owner::Workbook { id } if !m.workbooks.closing(id) => Some(panes.into_iter().map(move |p| (id, p))),
                _ => None,
            })
            .flatten()
            .collect();
        // Each closing workspace's tabs, each with its panes and whether they are empty: what its Undo brings back.
        let closing_held = |m: &Model| -> Vec<(u32, Vec<(PaneId, bool)>)> {
            let panes = m.tab_panes();
            let shown = |pane: &PaneId| m.pane(*pane).map(|p| (*pane, p.kind == Kind::Empty));
            let held = |(at, tab): (usize, &Tab)| {
                let of = matches!(tab.space, Owner::Workbook { id } if closing_before.contains(&id));
                of.then(|| (tab.id, panes.get(at).into_iter().flatten().filter_map(shown).collect()))
            };
            m.tabs.iter().enumerate().filter_map(held).collect()
        };
        let closing_was = closing_held(m);
        // What a choice in a menu stands for: a pane's Clear slot is a `SlotClear`.
        let menu_chose = match &action {
            Action::RowMenuChoose { index } => m.row_menu_action(*index),
            _ => None,
        };
        let bindings = |m: &Model| -> Vec<(String, Option<TaskId>)> {
            m.workbooks.list.iter().map(|book| (book.uid.clone(), book.task)).collect()
        };
        let (bound_before, panes_before) = (bindings(m), (m.panes.clone(), tab_panes_by_id(m)));
        // By id: one made in the step another went can have its uid here (no names are passed in).
        let defaults = |m: &Model| -> Vec<(WorkbookId, Option<String>)> {
            m.workbooks.list.iter().map(|book| (book.id, book.worktree.clone())).collect()
        };
        let defaults_before = defaults(m);
        let task_worktrees = |m: &Model| -> Vec<(TaskId, Option<String>)> {
            m.tasks.list.iter().map(|task| (task.id, task.worktree.clone())).collect()
        };
        let task_worktrees_before = task_worktrees(m);
        let menu_before = m.row_menu.clone();
        let rail_before = (m.space().clone(), m.rail_selected());
        let fronts_before: Vec<(Owner, TaskId)> =
            (m.spaces().iter()).filter_map(|space| Some((space.of.clone(), m.front(&space.of)?))).collect();
        let joined_before: Vec<(Owner, TaskId)> =
            m.spaces().iter().flat_map(|space| space.joined.iter().map(|id| (space.of.clone(), *id))).collect();
        let typing_to = m.talk.clone().filter(|talk| talk.keys && origin != Origin::User);
        // A click on the selected space that is not the user's opens no conversation; another
        // space's selected shows its own.
        let clicked = matches!(action, Action::SpaceClick { index } if origin != Origin::User
            && m.shown_spaces().get(index).is_some_and(|space| space.of == *m.space()));
        let closed_to = m.talk.clone().filter(|talk| !talk.open && clicked);
        let written = m.compose_line().is_some_and(|line| !line.is_empty());
        let composing_before = m.composing() && written && !m.compose_theirs && origin != Origin::User;
        // The drawer the user collapsed: no client opens the new-task box in it, but by its draft.
        let draft = origin == Origin::Socket && matches!(action, Action::OpenCompose { .. });
        let folded_before = m.folded.is_some() && m.compose.is_none() && origin != Origin::User && !draft;
        let pin_before =
            m.compose_to.clone().filter(|_| m.compose.is_some() && m.capture.is_none() && origin != Origin::User);
        let agents_before = (m.agents.clone(), m.starting.clone());
        let spaces_before: Vec<Owner> = m.spaces.iter().map(|space| space.of.clone()).collect();
        let task_held_before = m.task_spaces_held(origin);

        // An action of a feature that is off changes nothing at all, whoever sent it.
        // Of a feature off, a device's or worker's action from anyone else, or one it may not send: no move at all.
        let foreign =
            crate::model::remote::refusal(&action, origin).or(crate::workers::refusal(&action, origin)).is_some();
        // Off: a feature's, or the briefer's setting's (`briefing_allows`): the action changes nothing.
        let gated = (m.disabled(&action).is_some() || !m.briefing_allows(&action) || foreign).then(|| format!("{m:?}"));
        let listed_flags: Vec<(Feature, bool)> =
            m.palette.iter().flat_map(|p| p.feature_matches()).map(|c| (c.feature, c.on)).collect();
        let key_use = m.key_use.clone();
        let hidden = m.notice_hidden.clone();
        let offer_before = m.workbooks.notice();
        // The new task in the drawer with the keyboard, the bar beside it, and the user's line.
        let beside = (m.compose_modal() && m.mode() == Mode::Compose && !m.keys && gated.is_none())
            .then(|| (m.sidebar(), m.compose.clone().filter(|field| !field.text().is_empty() && !m.compose_theirs)));
        let kept_before = m.compose_kept.clone().filter(|kept| !kept.theirs).map(|kept| kept.line);
        let kept_any = m.compose_kept.as_ref().map(|kept| kept.line.line().clone());
        let listen_before = m.listen.on.as_ref().map(|on| on.id.clone());
        let ax_before = m.ax_mode.apps.clone();
        let dictate_before = m.dictation.as_ref().map(|on| (on.id.clone(), on.press));
        // Words said into Ask are the user's own, kept at the mic's close (⌘⌘).
        let said_to_ask = matches!(action, Action::DictateClosed { .. })
            && m.dictation.as_ref().is_some_and(|on| on.target == crate::dictation::Target::Ask);
        // Nothing said over an ask that waited: the same is asked again, never other words.
        let waiting_ask =
            m.ask_bar().filter(|_| origin != Origin::Socket).and_then(|bar| bar.back.as_ref()?.asked.clone());
        let setting_before = m.setting_asks.pending.clone();
        let agent_menu_before =
            m.row_menu.as_ref().is_some_and(|menu| matches!(menu.row, MenuOf::Row(ListRow::Agent(_))));
        let armed_before = m.listen.on.as_ref().is_some_and(|on| on.session.armed.is_some());
        let listen_pane = m.listen.on.as_ref().and_then(|on| on.source.pane());
        let transcribe_picker = m.picker.as_ref().is_some_and(|picker| picker.transcribe);
        let filled_before = m.fill_display;
        let zen_before = m.zen.is_some();
        let (chosen_before, restored_before) = (m.agent.chosen.clone(), m.agent.restored.clone());
        // The level each marked tab's record keeps, by its mark and its pane there; and each empty
        // pane's that waits to be filled from one.
        let mut tab_levels: Vec<(u32, u32, Level)> = Vec::new();
        for mark in &m.marks.list {
            if let crate::marks::Target::Tab(record) = &mark.target {
                let levels = record.held().into_iter().filter_map(|pane| Some((mark.id, pane.id, pane.kept_level()?)));
                tab_levels.extend(levels);
            }
        }
        let unfilled = m.marks.unfilled.iter();
        let unfilled_levels: Vec<(PaneId, Level)> =
            unfilled.filter_map(|empty| Some((empty.pane, empty.record.kept_level()?))).collect();
        let last_before = m.agent.last.clone();
        let slots_before = m.slots.clone();
        // A choice the picker takes: refused, none open, the transcript's, or a second "New window" changes nothing.
        let picker = m.picker.as_ref().filter(|p| p.start.is_none() && why.is_none());
        if let (Action::PickerChoose { index }, Some(p)) = (&action, picker) {
            let row = p.matches().get(index.unwrap_or(p.selected)).copied().cloned();
            if !(matches!(row, Some(PickItem::NewWindow { .. })) && m.new_window.is_some()) {
                self.chosen = row.filter(|_| origin == Origin::User);
            }
        }
        let waiting_before: Vec<PaneId> =
            m.panes.iter().filter(|p| matches!(p.kind, Kind::Slot { .. })).map(|p| p.id).collect();
        let ids_before: Vec<PaneId> = m.panes.iter().map(|p| p.id).collect();
        // App panes the user put a window in, not slots yet: theirs to keep when it closes.
        let placed_before: Vec<PaneId> = m
            .panes
            .iter()
            .filter(|p| {
                matches!(p.kind, Kind::App { .. }) && !m.not_placed.contains(&p.id) && !m.slots.contains_key(&p.id)
            })
            .map(|p| p.id)
            .collect();
        // Whether the window rules manage a window of pane `id` (a dialog, one ignored: no slot's
        // candidate, so its pane closes). Unknown facts: managed.
        let managed = |m: &Model, id: PaneId, seen: Option<&crate::slot::Seen>| {
            let Some(Kind::App { bundle, name, .. }) = m.pane(id).map(|p| &p.kind) else { return true };
            let seen = seen.filter(|seen| !seen.subrole.is_empty());
            seen.is_none_or(|seen| {
                let facts = crate::rules::Facts {
                    app: name,
                    bundle: bundle.as_deref(),
                    title: &seen.title,
                    subrole: &seen.subrole,
                    identifier: seen.identifier.as_deref(),
                };
                crate::rules::slot_holds(&m.window_rules, &facts, &seen.shape())
            })
        };
        let look_seen =
            |window: u32| m.slot_looks.iter().flat_map(|look| &look.windows).find(|seen| seen.window == window);
        let placed_unmanaged: Vec<PaneId> = m
            .panes
            .iter()
            .filter(|p| matches!(p.kind, Kind::App { window, .. } if !managed(m, p.id, look_seen(window))))
            .map(|p| p.id)
            .collect();
        let was_managed = match &action {
            Action::WindowGone { pane, was: Some(seen), .. } => managed(m, *pane, Some(seen)),
            Action::WindowGone { pane, was: None, .. } => !placed_unmanaged.contains(pane),
            _ => true,
        };
        let held_before: Vec<(PaneId, u32)> = m
            .panes
            .iter()
            .filter_map(|p| match p.kind {
                Kind::App { window, .. } => Some((p.id, window)),
                _ => None,
            })
            .collect();
        // Not while something over the workspace waits for the click (the palette, a question, a bug report).
        let over = m.confirm.is_some() || m.bug.is_some();
        let rail_shown = m.rail_shown().filter(|_| m.waits_for(&action, origin).is_none() && !over);
        let (sidebar_was, collapsed_was, pinned_was) = (m.sidebar().is_some(), m.drawer_collapsed(), m.sidebar_pinned);
        let section_was = m.sidebar();
        let transcript_was = m.transcript_left();
        let zoom_before = m.zoom.clone();
        let made = |m: &Model| {
            (m.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), m.panes.iter().map(|p| p.id).collect::<Vec<_>>())
        };
        let made_before = made(m);
        let talk_before = m.talk.clone();
        // The conversations with a pane in the tab on show, also behind another in its stack; and what is drawn.
        let paned = |m: &Model, subject: &Subject| m.talk_pane(subject).is_some();
        let talks_paned: Vec<Subject> = (m.panes.iter())
            .filter_map(|pane| match &pane.kind {
                Kind::Conversation { subject } if paned(m, subject) => Some(subject.clone()),
                _ => None,
            })
            .collect();
        let laid_before = (m.layout.clone(), m.focused);
        // Ask's message to task `t`: the dispatcher's answer, or the user's ↵ on its proposal.
        let ask_proposal_before = m.ask_bar().and_then(|bar| bar.proposal.clone());
        let moved_proposals: Vec<(TaskId, Routed)> =
            m.dispatches.iter().filter_map(|d| Some((d.task, d.proposal.clone()?))).collect();
        let ask_messages = |t: TaskId| match &action {
            Action::AskBarRouted { answer: Ok(answer), .. } if origin == Origin::System => {
                matches!(Routed::parse(answer), Routed::Message { task, .. } if task == t)
            }
            Action::AskBarConfirm | Action::AskBarKey { enter: true, .. } | Action::AskBarAnswer { send: true, .. }
                if origin == Origin::User =>
            {
                matches!(&ask_proposal_before, Some(Routed::Message { task, .. }) if *task == t)
            }
            // Send on a kept ask's proposal, in its task.
            Action::AskTaskAnswer { task: ask, send: true } if origin == Origin::User => moved_proposals
                .iter()
                .any(|(of, proposal)| of == ask && matches!(proposal, Routed::Message { task, .. } if *task == t)),
            _ => false,
        };
        let asks = |subject: &Subject| subject.task().is_some_and(ask_messages);
        // A device without `control` messaging a task whose live agent asks nothing: its queue then.
        let unasked_before = match (&action, origin) {
            (Action::RemoteMessage { task, .. }, Origin::Remote(g)) if !g.control => {
                let subject = Subject::Task(*task);
                let unasked = m.chat(&subject).is_some_and(|chat| {
                    chat.transcript.live
                        && (chat.unasked || chat.transcript.mode.as_deref() == Some(crate::routines::BYPASS))
                });
                unasked.then(|| (subject.clone(), m.queue_of(&subject).to_vec()))
            }
            _ => None,
        };
        // Each task's messages a device without `control` queued, by their words.
        let device_queued: Vec<(Subject, String)> = (m.tasks.list.iter())
            .flat_map(|task| task.queued.iter().filter(|q| q.device).map(|q| (Subject::Task(task.id), q.text.clone())))
            .collect();
        // A reorder moves the Repos entries and repositories, never adds or drops one.
        let repo_set = |m: &Model| {
            let mut dirs: Vec<String> = m.repo_dirs.dirs.iter().map(|dir| dir.path.clone()).collect();
            let mut found: Vec<String> = m.repos.iter().map(|repo| repo.path.clone()).collect();
            (dirs.sort(), found.sort());
            (dirs, found)
        };
        let repos_before = matches!(action, Action::ReorderDrop).then(|| repo_set(m));
        // An agent's message or setting is answered on its row alone, on show before the step.
        let row_before = match action {
            Action::SessionSendDecide { draft, .. } => m.draft_row(draft).is_some(),
            Action::SettingAccept { revision } | Action::SettingDecline { revision } => m.setting_row_on_show(revision),
            _ => false,
        };
        // The keyboard viewer's caret and top before a key.
        let caret_place = |m: &Model| {
            let id = m.keyboard_viewer()?;
            let view = m.viewer(id)?;
            Some((id, view.caret.as_ref()?.head, view.top))
        };
        let caret_before = matches!(action, Action::ViewerKey { .. }).then(|| caret_place(m)).flatten();
        let all_drafts = |m: &Model| m.every_draft().cloned().collect::<Vec<_>>();
        let drafts_before = all_drafts(m);
        // Whose card a call's conversation shows.
        let shown_card = |m: &Model| {
            let place = m.talk.as_ref().filter(|talk| talk.open)?.task.clone();
            let chat = m.shown_chat().filter(|chat| !chat.transcript.cards.is_empty())?;
            Some((place, chat.subject.clone()))
        };
        let card_before = shown_card(m);
        let city_card_before = m.city_card();
        let fronted = match action {
            Action::CityCard { .. } => m.city_card_chat(),
            _ => m.shown_chat(),
        };
        let front_before = fronted.and_then(crate::model::chat::Chat::card_shown);
        let effects = m.update(sent);
        check(m)?;
        // An answer reaches the agent and the card it names, no other.
        if let Some(card) = action.card() {
            let other = effects.iter().find(|e| match e {
                Effect::AgentAnswer { task, ticket: n, .. } | Effect::AgentAnswers { task, ticket: n, .. } => {
                    (task, *n) != (&card.of, card.ticket) || front_before.as_ref() != Some(card)
                }
                _ => false,
            });
            ensure!(other.is_none(), "{action:?} answered another: {other:?}");
        }
        // The card on show stays its agent's while one of its waits, but for the user's own moves.
        if let Some((place, of)) = card_before.filter(|_| origin == Origin::System)
            && m.talk.as_ref().is_some_and(|talk| talk.open && talk.task == place)
            && m.call_agents(&place).contains(&of)
            && m.chat(&of).is_some_and(|chat| chat.transcript.live && !chat.transcript.cards.is_empty())
        {
            ensure!(m.addressed(&place) == of, "{action:?} put another agent's card in place of {of:?}'s");
        }
        // A key that moved the caret or the view leaves the caret on show, unless the view can go
        // no further (`most`) or has no rows.
        if let (Some(before), Some(after)) = (caret_before, caret_place(m))
            && before.0 == after.0
            && before != after
            && let (Some(view), Some(buffer)) = (m.viewer(after.0), m.viewer_buffer(after.0))
        {
            let line = view.caret_row(buffer, after.1);
            // Or an inset's words fill the view.
            let end = view.top.saturating_add(view.page.max(1) - 1);
            let inset = |at: u32| match view.insets.at(at) {
                crate::insets::Shown::Inset { index, .. } => view.insets.get(index).map(|inset| inset.after),
                _ => None,
            };
            let filled = inset(view.top).is_some() && inset(view.top) == inset(end);
            let pinned = view.most.is_some_and(|most| view.top >= most);
            ensure!(
                view.page == 0 || (view.top <= line && line < view.top + view.page) || pinned || filled,
                "{action:?}: the caret's row {line} off show, top {} page {} most {:?}",
                view.top,
                view.page,
                view.most
            );
        }
        // It tells that agent nothing, now or queued: as strong as a shell, `control`'s alone.
        if let Some((subject, queue)) = unasked_before {
            let told = effects.iter().any(|e| matches!(e, Effect::AgentSend { task, .. } if *task == subject));
            ensure!(!told && m.queue_of(&subject) == queue, "{origin:?}'s {action:?} told an agent asking nothing");
        }
        // Nor goes later by itself to one asking nothing once the step is over: only the user's ↵ sends it.
        let asks_nothing = |subject: &Subject| {
            m.chat(subject).is_some_and(|chat| {
                chat.transcript.live
                    && (chat.unasked || chat.transcript.mode.as_deref() == Some(crate::routines::BYPASS))
            })
        };
        for (subject, text) in device_queued.iter().filter(|_| origin != Origin::User) {
            let sent = effects
                .iter()
                .any(|e| matches!(e, Effect::AgentSend { task, text: t } if task == subject && t == text));
            ensure!(
                !sent || !asks_nothing(subject),
                "{origin:?}'s {action:?} sent a device's {text:?} to {subject:?}, asking nothing"
            );
        }
        let answered = match &action {
            Action::SettingAccept { .. } | Action::SettingDecline { .. } => m.setting_asks.pending != setting_before,
            Action::SessionSendDecide { .. } => all_drafts(m) != drafts_before,
            _ => false,
        };
        ensure!(!answered || row_before, "{action:?} applied to a row that was not on show");
        // No draft is sent or declined but by the user's key on it.
        for was in drafts_before.iter().filter(|d| d.status == crate::drafts::Status::Pending) {
            use crate::drafts::Status;
            // Its sender's task gone, it went with it; or the tasks read back from disk, drafts kept with them.
            if m.tasks.get(was.from).is_none() || matches!(action, Action::RestoreTasks { .. }) {
                continue;
            }
            let now = m.message_draft(was.id).map(|d| d.status);
            let named = matches!(action, Action::SessionSendDecide { draft, .. } if draft == was.id);
            ensure!(
                matches!(now, Some(Status::Pending | Status::Expired)) || (named && origin == Origin::User),
                "{origin:?}'s {action:?} took draft {} to {now:?}",
                was.id
            );
        }
        ensure!(repos_before.is_none_or(|was| was == repo_set(m)), "a reorder changed the Repos list's entries");
        // No client or timer opens an overlay over the user's work by the way: only by asking for one.
        if origin != Origin::User && !Model::opens_overlay(&action, origin) {
            let restored = m.restores_pinned(&action);
            ensure!(
                sidebar_was || restored || m.sidebar().is_none(),
                "{action:?} from {origin:?} opened the sidebar overlay"
            );
            let opened = collapsed_was && !m.drawer_collapsed();
            ensure!(!opened, "{action:?} from {origin:?} opened the drawer overlay");
        }
        // Pinned, no client or timer moves the panes by opening or closing the sidebar, a section or
        // the transcript (swapping one for another moves none); a restore may, and a section gone
        // (its flag off, no feed) closes it, as does a transcript with nothing left to hear (seed 49842).
        let gone = section_was.is_some_and(|section| !m.sections().contains(&section));
        let gone = gone || (transcript_was && !m.listen_item());
        let open_was = sidebar_was || transcript_was;
        if origin != Origin::User && !m.restores_pinned(&action) && pinned_was && m.sidebar_pinned && !gone {
            ensure!(open_was == m.on_left.is_some(), "{action:?} from {origin:?} opened or closed the pinned sidebar");
        }
        // The overview is a view: its steps add, close and move no tab or pane. Only the user opens
        // it, and leaving it lands on a tab that exists: the one it opened on, or the one chosen. An
        // inspector that waited opens as it ends.
        let zooms = action.zooms();
        let mut made_now = made(m);
        let inspects = |id: &PaneId| m.pane(*id).is_some_and(|p| matches!(p.kind, Kind::Inspector { .. }));
        made_now.1.retain(|id| made_before.1.contains(id) || m.zoom.is_some() || !inspects(id));
        ensure!(!zooms || made_now == made_before, "{action:?} changed the tabs or panes");
        ensure!(zoom_before.is_some() || m.zoom.is_none() || origin == Origin::User, "{origin:?} zoomed out");
        if let (Some(was), None, true, Origin::User) = (&zoom_before, &m.zoom, zooms, origin) {
            let main = m.tabs[m.active].id;
            let into = match action {
                Action::ZoomEnter { tab } => tab.unwrap_or(was.selected),
                _ => was.from,
            };
            ensure!(main == into, "left the overview of {was:?} for tab {main}, not {into}");
        }
        // The user's click on the item the drawer shows collapses it, as ⌘⇧R.
        if let (Action::RailSelect { item }, None) = (&action, &refused) {
            let collapses = rail_shown == Some(*item);
            ensure!(!collapses || m.drawer_collapsed(), "the user's click on the shown {item:?} left the drawer open");
        }
        // A pick is the user's own choice, or the one a restore kept for the pane, once its window came.
        let users_level =
            origin == Origin::User && matches!(action, Action::AgentLevel { .. } | Action::AgentMenuChoose { .. });
        for (pane, level) in &m.agent.chosen {
            let new = chosen_before.get(pane) != Some(level);
            let kept = restored_before.get(pane).is_some_and(|waiting| waiting.level == *level);
            // The user's other profile is other logins: Off, as their own pick.
            let profile = origin == Origin::User && matches!(action, Action::WebProfile { .. }) && *level == Level::Off;
            // A terminal rebuilt from its record has its level at once: no window is waited for.
            let was = kinds_before.iter().find(|(id, _)| id == pane).map(|(_, kind)| kind);
            let from_mark = m.marks.list.iter().any(|mark| {
                mark.panes.iter().any(|(old, id)| id == pane && tab_levels.contains(&(mark.id, *old, *level)))
            });
            let rebuilt = m.pane(*pane).is_some_and(|p| p.kind == Kind::Terminal)
                && was != Some(&Kind::Terminal)
                && (from_mark || unfilled_levels.contains(&(*pane, *level)));
            ensure!(
                !new || users_level || kept || profile || rebuilt,
                "{origin:?}'s {action:?} picked {level:?} for pane {pane}"
            );
        }
        // Only ottospace records a use of an app.
        ensure!(
            m.agent.last == last_before
                || (origin == Origin::System && matches!(action, Action::AppUsed { .. }))
                || m.agent.last.iter().all(|(pane, uses)| last_before.get(pane) == Some(uses)),
            "{origin:?}'s {action:?} changed when an app was last read"
        );
        // A slot is the user's: only they make, change or clear one, and a client fills none.
        let made: Vec<PaneId> = m.slots.keys().filter(|id| !slots_before.contains_key(id)).copied().collect();
        let users = origin == Origin::User;
        // Else a restore of the user's own (a layout, a tab's mark): new panes, waiting.
        let restored =
            made.iter().all(|id| m.slots[id].status != crate::slot::Status::Filled && !ids_before.contains(id));
        // A slot that fills takes a window no other pane holds: several slots of one app fill one
        // by one, never two with one window.
        let filled = |id: &PaneId| {
            let was = slots_before.get(id).is_some_and(|run| run.status == crate::slot::Status::Filled);
            !was && m.slots.get(id).is_some_and(|run| run.status == crate::slot::Status::Filled)
        };
        if !matches!(action, Action::SlotMake { .. } | Action::SlotDialogKeep) {
            for id in m.slots.keys().filter(|id| filled(id)) {
                let Some(Kind::App { window, .. }) = m.pane(*id).map(|p| &p.kind) else { continue };
                let others = m.panes.iter().filter(|p| p.id != *id);
                let twice = others.into_iter().any(|p| matches!(p.kind, Kind::App { window: w, .. } if w == *window));
                ensure!(!twice, "{action:?} filled slot {id} with window {window}, which another pane holds");
            }
        }
        // A waiting slot ends at an open only by what the user chose: a stale pick ends none (#776).
        let opens = matches!(
            action,
            Action::Open { .. } | Action::OpenFile { .. } | Action::NewWindowCame { .. } | Action::PickerChoose { .. }
        );
        for id in waiting_before.iter().filter(|_| opens) {
            let Some(kind) = m.pane(*id).map(|p| &p.kind).filter(|k| !matches!(k, Kind::Slot { .. })) else {
                continue;
            };
            let picked = match (&self.chosen, kind) {
                (Some(PickItem::Terminal), Kind::Terminal)
                | (Some(PickItem::Web), Kind::Web { .. })
                | (Some(PickItem::File), Kind::File { .. })
                | (Some(PickItem::City), Kind::City)
                | (Some(PickItem::NewWindow { .. } | PickItem::Closed { .. }), Kind::App { .. }) => true,
                (Some(PickItem::Window { window, .. }), Kind::App { window: w, .. }) => w == window,
                _ => false,
            };
            ensure!(picked, "{action:?} ended waiting slot {id} as {kind:?}; the user chose {:?}", self.chosen);
        }
        // A pane the user put a standard window in never goes because the window did.
        if let Action::WindowGone { pane, .. } = &action
            && origin == Origin::System
            && placed_before.contains(pane)
        {
            ensure!(!was_managed || m.pane(*pane).is_some(), "{action:?} closed the user's pane {pane}");
        }
        // The user's place, its window gone: it waits as a slot (`kept_place`).
        let kept = matches!(&action, Action::WindowGone { pane, .. } if origin == Origin::System
            && made == [*pane] && placed_before.contains(pane));
        ensure!(
            made.is_empty()
                || (users && matches!(action, Action::SlotMake { .. } | Action::SlotDialogKeep))
                || restored
                || kept,
            "{origin:?}'s {action:?} made slot {made:?}"
        );
        for (id, run) in &slots_before {
            let now = m.slots.get(id);
            // Cleared, or gone with its pane: never by a client. A workspace the user closed goes
            // with its panes when its Undo runs out, at any `Tick`.
            let gone = now.is_none() && !closed_with(m, &action, &closing_was, *id);
            ensure!(!gone || origin != Origin::Socket, "{origin:?}'s {action:?} cleared slot {id}");
            ensure!(!gone || m.pane(*id).is_none() || users, "{origin:?}'s {action:?} cleared slot {id}");
            // A window of its own app keeps it a slot: only Clear makes it an app pane (an app's quit then closed it).
            let own = matches!(m.pane(*id).map(|p| &p.kind), Some(Kind::App { bundle, name, .. })
                if crate::marks::same_app((bundle.as_deref(), name), (run.bundle.as_deref(), &run.name)));
            ensure!(
                !gone
                    || !own
                    || matches!(action, Action::SlotClear { .. })
                    || matches!(menu_chose, Some(Action::SlotClear { .. })),
                "{action:?} ended slot {id} with its app in it"
            );
            let Some(now) = now else { continue };
            ensure!(users || now.slot == run.slot, "{origin:?}'s {action:?} changed slot {id}");
            ensure!(
                origin != Origin::Socket || now.declined == run.declined,
                "a client's {action:?} passed over a window in {id}"
            );
            let filled = run.status != crate::slot::Status::Filled && now.status == crate::slot::Status::Filled;
            let hosted = origin == Origin::System
                && matches!(action, Action::SlotHosted { .. } | Action::Adopt { seen: Some(_), .. });
            // Or the user's pick of its own app's window (⌘E into it), as the shell opens it.
            let hosted =
                hosted || (users && own && matches!(action, Action::Open { .. } | Action::NewWindowCame { .. }));
            // Or the user's Swap or Re-sort: a window moved from another slot of its app.
            let moved = |a: Option<&Action>| matches!(a, Some(Action::SlotSwap { .. } | Action::SlotResort { .. }));
            let swapped = users && (moved(Some(&action)) || moved(menu_chose.as_ref()));
            let hosted = hosted || swapped;
            ensure!(!filled || hosted, "{origin:?}'s {action:?} filled slot {id}");
            // An adopted window goes straight in only as Away's return: a new one waits for a look.
            let adopted = matches!(action, Action::Adopt { .. });
            ensure!(!filled || !adopted || run.away.is_some(), "{action:?} took a new window into slot {id}");
            // A window is in one pane at most: a slot takes none another pane holds.
            let window =
                m.pane(*id).and_then(|p| if let Kind::App { window, .. } = p.kind { Some(window) } else { None });
            let twice = held_before.iter().any(|(pane, held)| pane != id && Some(*held) == window);
            ensure!(!filled || !twice || swapped, "slot {id} filled with {window:?}, which another pane holds");
        }
        // Swap and Re-sort only move windows among panes: the same windows are held, none twice more.
        let moves = matches!(action, Action::SlotSwap { .. } | Action::SlotResort { .. })
            || matches!(menu_chose, Some(Action::SlotSwap { .. } | Action::SlotResort { .. }));
        if moves {
            let held = |list: Vec<u32>| {
                let mut list = list;
                list.sort_unstable();
                list
            };
            let now: Vec<u32> = m
                .panes
                .iter()
                .filter_map(|p| if let Kind::App { window, .. } = p.kind { Some(window) } else { None })
                .collect();
            let before = held(held_before.iter().map(|(_, window)| *window).collect());
            ensure!(held(now) == before, "{action:?} changed which windows are held");
        }
        // Only the user starts a transcript: their click, their key, or their pick in its picker.
        let listen_now = m.listen.on.as_ref().map(|on| on.id.clone());
        let picks = transcribe_picker && matches!(action, Action::PickerChoose { .. });
        let starts = matches!(action, Action::ListenStart { .. } | Action::ListenToggle { .. }) || picks;
        ensure!(
            listen_now.is_none() || listen_now == listen_before || (origin == Origin::User && starts),
            "{origin:?}'s {action:?} started a transcript"
        );
        // Only the user puts the window over the menu bar and the Dock, now or in the run whose
        // layout is restored (a client's restore is refused); anyone's end of it tells the shell.
        let restores = matches!(action, Action::RestoreLayout { .. }) && origin != Origin::Socket;
        let fills = matches!(action, Action::FillDisplay | Action::Zen) && origin == Origin::User;
        ensure!(fills || restores || !m.fill_display || filled_before, "{origin:?}'s {action:?} filled the display");
        // Zen is the user's to start, shows the focused pane of the tab on show, and fills the display.
        let zens = action == Action::Zen && origin == Origin::User;
        ensure!(m.zen.is_none() || zen_before || zens, "{origin:?}'s {action:?} started zen");
        if let Some(zen) = &m.zen {
            ensure!(m.focused == Some(zen.pane), "zen's pane {} is not the focused {:?}", zen.pane, m.focused);
            ensure!(m.shown_panes().contains(&zen.pane) && m.fill_display, "zen on a pane or window not on show");
        }
        // A notice is said to the user: only their dismissal, its time, or (the settings' line they
        // dispatched) an agent that has it takes one off the bar, and only a read of the settings (their
        // line fixed or changed) puts one back. No input: one effect.
        let dismisses = matches!(&action, Action::NoticeDismiss { notice, .. } if origin == Origin::User
            || (origin == Origin::System && notice.lasts().is_some()));
        let has_it = matches!(action, Action::SettingsDispatch { .. }) && origin == Origin::User
            || matches!(action, Action::AgentStarted { .. }) && origin != Origin::Socket;
        let reads = matches!(action, Action::SettingsRead { .. }) && origin != Origin::Socket;
        ensure!(
            dismisses || has_it || reads || m.notice_hidden == hidden,
            "{origin:?} changed the dismissed notices: {action:?}"
        );
        ensure!(!reads || m.notice_hidden.iter().all(|n| hidden.contains(n)), "a read dismissed a notice");
        // The offer on the bar: only the user's × on it ends it early.
        if let (Action::NoticeDismiss { notice: crate::notice::Kind::Undo, text }, Some(said)) =
            (&action, &offer_before)
        {
            let ended = m.workbooks.notice().is_none();
            ensure!(ended == (origin == Origin::User && *text == said.text), "{origin:?}'s dismissal: {ended}");
        }
        if let Action::NoticeDismiss { notice, .. } = &action {
            let told = if dismisses { vec![Effect::NoticeDismissed { kind: *notice }] } else { vec![] };
            ensure!(effects == told, "a notice's dismissal by {origin:?} made {effects:?}");
        }
        // The user's click on a rail icon or the bar's × acts beside the new task, which keeps its
        // line, its cursor and the keyboard; anyone else's waits. No click beside it loses the
        // line: it stays, or is put aside for the box's next opening.
        // A line of the user's put aside stays there until a box takes it back, or a later line
        // of the user's is put aside: never for an empty line or a client's. That later line may be
        // back in a box already: the empty place arrived at took it (seed 26).
        if let Some(line) = kept_before {
            let aside = m.compose_kept.as_ref().is_some_and(|kept| kept.line == line || !kept.theirs);
            let later = origin == Origin::User
                && !m.compose_theirs
                && line_before.as_ref().is_some_and(|l| !l.is_empty())
                && m.compose_line() == line_before.as_ref();
            ensure!(
                aside || later || m.compose.as_ref() == Some(&line),
                "{origin:?}'s {action:?} lost the line put aside"
            );
        }
        if let Some((sidebar, field)) = beside {
            let asked = match &action {
                Action::ToggleSection { section: Section::Calendar } if !m.calendar.on => Some(sidebar),
                Action::ToggleSection { section } => Some((sidebar != Some(*section)).then_some(*section)),
                Action::CloseSidebar => Some(None),
                _ => None,
            };
            if let Some(asked) = asked {
                let user = origin == Origin::User;
                let kept = m.mode() == Mode::Compose && (field.is_none() || m.compose == field);
                ensure!(
                    !user || (m.sidebar() == asked && kept),
                    "the user's {action:?} beside the new task: {:?}",
                    m.sidebar()
                );
                ensure!(user || m.sidebar() == sidebar, "{origin:?}'s {action:?} changed the bar behind the new task");
            }
            let clicks = matches!(
                action,
                Action::OpenRepo { .. }
                    | Action::RepoClick { .. }
                    | Action::RepoNewTask { .. }
                    | Action::ProjectNewTask { .. }
                    | Action::MachineNewTask { .. }
                    | Action::MarkGo { .. }
                    | Action::MarkEdit { .. }
                    | Action::WorkbookEdit { .. }
                    | Action::TabEdit { .. }
                    | Action::TaskRename { .. }
                    | Action::WorktreeEdit { .. }
                    | Action::AppletNew
                    | Action::ProjectAdd { .. }
                    | Action::Focus { .. }
                    | Action::Enter { .. }
                    | Action::SelectTab { .. }
                    | Action::SpaceSelect { .. }
                    | Action::SpaceClick { .. }
                    | Action::SpaceCycle { .. }
                    | Action::SpaceHistory { .. }
                    | Action::TalkFront { .. }
                    | Action::TalkCycle { .. }
                    | Action::RailSelect { .. }
                    | Action::SpaceHide { .. }
                    | Action::SpaceHideAsked { .. }
                    | Action::SpaceOpen { .. }
                    | Action::WorkbookNew { .. }
            );
            if let Some(field) = field.filter(|_| clicks) {
                let aside = m.compose_kept.as_ref().is_some_and(|kept| kept.line == field);
                ensure!(
                    m.compose.as_ref() == Some(&field) || aside,
                    "{origin:?}'s {action:?} lost the new task's line"
                );
            }
        }
        if let Some(before) = closed_to {
            let opened = m.talk.as_ref().is_some_and(|talk| talk.task == before.task && talk.open);
            ensure!(!opened, "{origin:?}'s click on a space opened its conversation");
        }
        // The counts are the user's keys: only their count and reset change them, and the shell's
        // read of keys.json. A count changes nothing else: no effect.
        let counts = matches!(action, Action::KeyUsed { .. } | Action::ResetKeyUse) && origin == Origin::User;
        let read = matches!(action, Action::RestoreKeyUse { .. }) && origin != Origin::Socket;
        ensure!(counts || read || m.key_use == key_use, "{origin:?} changed the key counts: {action:?}");
        let keyed = matches!(action, Action::KeyUsed { .. } | Action::ResetKeyUse | Action::RestoreKeyUse { .. });
        ensure!(!keyed || effects.is_empty(), "a key count made {effects:?}");
        if let Some(before) = &gated {
            ensure!(
                effects.is_empty() && format!("{m:?}") == *before,
                "{action:?} of a feature that is off did something"
            );
        }
        let acts = |e: &Effect| {
            matches!(
                e,
                Effect::StartAgent { .. }
                    | Effect::ReadSession { .. }
                    | Effect::AgentSend { .. }
                    | Effect::AgentSendWith { .. }
            )
        };
        let resumes = |e: &Effect| {
            matches!(e, Effect::StartAgent { start: agents::Start::Resume { .. }, .. } | Effect::ReadSession { .. })
        };
        let reopens = origin == Origin::User
            && done_before.iter().any(|id| m.tasks.get(*id).is_some_and(|t| t.state != State::Done));
        let acts = |e: &Effect| acts(e) && !(reopens && resumes(e));
        ensure!(!selects || !effects.iter().any(acts), "{origin:?}'s {action:?} started an agent: {effects:?}");
        // A card's row brings its card to the front (`card_first`, and Deny's message goes): an
        // order, not what the transcript holds.
        // A preview (`settle_preview`) is no transcript: made and dropped as the shown task changes.
        let previews: Vec<Subject> = (m.chats.iter().chain(&chats_before))
            .filter(|chat| chat.transcript.preview)
            .map(|chat| chat.subject.clone())
            .collect();
        let ordered = |chats: &[crate::model::chat::Chat]| {
            let mut chats = chats.to_vec();
            for chat in chats.iter_mut().filter(|chat| chat.transcript.preview) {
                (chat.transcript, chat.asked) = (Default::default(), None);
            }
            let blank = |c: &crate::model::chat::Chat| {
                c.transcript == Default::default()
                    && c.draft.text().is_empty()
                    && c.images.is_empty()
                    && c.queued.is_none()
            };
            chats.retain(|chat| !(previews.contains(&chat.subject) && blank(chat)));
            for chat in chats.iter_mut().filter(|_| matches!(action, Action::TaskCard { .. })) {
                chat.transcript.cards.make_contiguous().sort_by_key(|card| card.ticket);
                chat.deny = false;
            }
            chats
        };
        ensure!(
            !selects || ordered(&m.chats) == ordered(&chats_before),
            "{origin:?}'s {action:?} changed a transcript"
        );
        // A dial moves only on what its agent did (an app it read too), a message sent, or its process starting or ending.
        let moves = matches!(
            action,
            Action::AgentEvents { .. }
                | Action::AppUsed { .. }
                | Action::TalkSend
                | Action::TalkSendNow
                | Action::QueueSendAll
                | Action::RemoteSendNow { .. }
                | Action::RemoteMessage { .. }
                | Action::AgentStarted { .. }
                | Action::AgentExited { .. }
        );
        // Or Ask's message sent to it.
        for chat in m.chats.iter().filter(|chat| !moves && !asks(&chat.subject)) {
            let was = chats_before.iter().find(|was| was.subject == chat.subject);
            let same = was.is_none_or(|was| was.transcript.activity == chat.transcript.activity);
            ensure!(same, "{origin:?}'s {action:?} moved the dial of {:?}", chat.subject);
        }
        // Hiding ends nothing: no agent, no pane, no tab.
        let ends = |e: &Effect| matches!(e, Effect::Closed(_) | Effect::StopAgent { .. });
        ensure!(!hides || !effects.iter().any(ends), "{action:?} ended something: {effects:?}");
        ensure!(!hides || (m.agents.clone(), m.starting.clone()) == agents_before, "{action:?} changed an agent");
        let tabs_kept = m.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>() == tabs_before;
        let row_kept = m.spaces.iter().map(|space| space.of.clone()).collect::<Vec<_>>() == spaces_before;
        ensure!(!hides || (tabs_kept && row_kept), "{action:?} changed the tabs or the spaces");
        // Only the user's step brings a closing workspace back, or moves when it goes (× on its offer).
        for id in closing_before.iter().filter(|_| origin != Origin::User) {
            let still = m.workbooks.get(*id).is_none() || m.workbooks.closing(*id);
            ensure!(still, "{origin:?}'s {action:?} brought closing workspace {id} back");
            let was = until_before.iter().find(|(book, _)| book == id);
            let moved = until(m).iter().find(|(book, _)| book == id).is_some_and(|now| Some(now) != was);
            ensure!(!moved, "{origin:?}'s {action:?} moved when closing workspace {id} goes");
        }
        // A workspace closed by a step keeps its panes until its Undo runs out (#784). The user's
        // `CloseTab` is past its question: the shell sends `CloseTabAsked`.
        for (id, pane) in book_panes.iter().filter(|_| !matches!(action, Action::CloseTab { .. })) {
            let gone = m.workbooks.closing(*id) && m.pane(*pane).is_none();
            ensure!(!gone, "{origin:?}'s {action:?} closed workspace {id} and its pane {pane}");
        }
        // Nor does a client change what a closing one holds (no pane moved in or out, opened, closed); time
        // ends it. The shell's step may end a pane there (a window quit), or give a waiting one its window
        // (`Fill`), never add one.
        let held = closing_held(m);
        let was: Vec<&(PaneId, bool)> = closing_was.iter().flat_map(|(_, panes)| panes).collect();
        let changed = match origin {
            Origin::Socket => !matches!(action, Action::Tick { .. }) && held != closing_was,
            Origin::System => {
                held.iter().flat_map(|(_, panes)| panes).any(|(pane, _)| !was.iter().any(|(p, _)| p == pane))
            }
            Origin::Worker(_) => held != closing_was,
            Origin::User | Origin::Remote(_) => false,
        };
        ensure!(!changed, "{origin:?}'s {action:?} changed a closing workspace: {closing_was:?} to {held:?}");
        // Nobody but the user moves what the user types to: not the chat (its agent may end), not
        // the new-task box.
        if let Some(was) = &typing_to {
            let now = m.talk.as_ref();
            let gone = was.task.task().is_some_and(|id| m.tasks.live(id).is_none());
            // A session made a task is the same chat, now the task's (seed 60727).
            let adopted = matches!(&action, Action::SessionAdopt { runner, id }
                if was.task == Subject::Session { runner: runner.clone(), id: id.clone() });
            let same = now.filter(|t| t.task == was.task || (adopted && t.task.task().is_some()));
            ensure!(same.is_some() || gone, "{origin:?}'s {action:?} moved the chat typed in: {now:?}");
            let ended = gone || (!adopted && !m.talk_live(&was.task));
            ensure!(now.is_some_and(|t| t.keys) || ended, "{origin:?}'s {action:?} took the keys from the chat");
        }
        ensure!(
            !composing_before || m.compose.is_some(),
            "{origin:?}'s {action:?} took the new-task box from the user"
        );
        ensure!(
            !folded_before || m.compose.is_none(),
            "{origin:?}'s {action:?} opened the new-task box in the drawer the user collapsed"
        );
        // The box stays pinned where it was opened: only the user moves it, or its space going (closed or hidden).
        let shown = |tab: &u32| {
            let of = m.tabs.iter().find(|t| t.id == *tab).map(|t| &t.space);
            of.is_some_and(|of| m.spaces.iter().any(|s| s.of == *of && !s.hidden))
        };
        if let Some((tab, _)) = pin_before.filter(|(tab, _)| m.compose.is_some() && m.capture.is_none() && shown(tab)) {
            let now = m.compose_to.as_ref().map(|(at, _)| *at);
            ensure!(now == Some(tab), "{origin:?}'s {action:?} moved the new-task box from tab {tab} to {now:?}");
        }
        // A tab changes space only by a move of the user's, a task started from it, its space
        // gone, an undo of a dismissal or a workspace's delete, or a session made a task.
        for (id, was) in &owners_before {
            let Some(now) = m.tabs.iter().find(|tab| tab.id == *id).map(|tab| &tab.space) else { continue };
            if now == was {
                continue;
            }
            let moved =
                origin == Origin::User && matches!(action, Action::TabPlace { .. } | Action::PaletteChoose { .. });
            // A task started by the user's ↵ takes the workspace it was started in.
            let bound = origin == Origin::User
                && matches!(was, Owner::Workbook { .. })
                && matches!(now, Owner::Task { id } if !task_ids.contains(id))
                && matches!(
                    action,
                    Action::ComposeSubmit { .. }
                        | Action::ComposeEnter
                        | Action::ComposeThere
                        | Action::TaskFromLine { .. }
                );
            // Its space gone (a task, a workspace), a tab is the workspace's the task was bound
            // to, else the workspace selected last's. Never Home's (`check`).
            let gone = matches!(now, Owner::Task { .. } | Owner::Workbook { .. }) && !m.owner_valid(was);
            let undone = matches!(
                action,
                Action::TaskUndo | Action::ListUndo | Action::WorkbookUndo | Action::DoneUndo | Action::DoneBack { .. }
            );
            let adopted =
                matches!((was, now, &action), (Owner::Session { .. }, Owner::Task { .. }, Action::SessionAdopt { .. }));
            ensure!(
                moved || bound || gone || undone || adopted,
                "{origin:?}'s {action:?} moved tab {id} from {was:?} to {now:?}"
            );
        }
        // Nothing of another's takes the keyboard while the user's keys are in a row's menu.
        let under_menu = menu_before.is_some() && origin != Origin::User && action.takes_keyboard();
        ensure!(!under_menu || refused.is_some(), "{origin:?}'s {action:?} took the keyboard under a row's menu");
        // Only the user opens a row's menu or moves in it: another's step leaves it, or its row went.
        let menu_kept = m.row_menu.is_none() || m.row_menu == menu_before;
        ensure!(origin == Origin::User || menu_kept, "{origin:?}'s {action:?} opened or moved a row's menu");
        // Only the user changes what the drawer's rail has selected: after another's step in the
        // same space, an item still on the rail stays selected, unless a new-task box or the
        // editor took the drawer from the transcript.
        if let (of, Some(item)) = &rail_before
            && origin != Origin::User
            && m.space() == of
            && m.rail().contains(item)
            && m.compose.is_none()
            && m.editing.is_none()
        {
            ensure!(m.rail_selected() == Some(*item), "{origin:?}'s {action:?} moved the rail from {item:?}");
        }
        // Only the user says which conversation is in front: after another's step, a task that
        // was in front and is still there to be, is. And only the user's ↵ on a new task (or
        // their undo of its dismissal) puts a task in a workspace that has one.
        if origin != Origin::User && !matches!(action, Action::RestoreLayout { .. }) {
            let on_row = |of: &Owner| m.spaces().iter().any(|space| space.of == *of);
            // A routine run its own `normal` verdict made done is set aside, as Done does (`verdict_done`).
            let verdict_done = |id: TaskId| {
                matches!(action, Action::RoutineVerdict { task, .. } if task == id)
                    && m.tasks.get(id).is_some_and(|t| t.state == State::Done)
            };
            for (was, id) in fronts_before.iter().filter(|(_, id)| m.tasks.live(*id).is_some() && !verdict_done(*id)) {
                // The space it was in front of, or the one that space became (its own task gone).
                let of = if on_row(was) { was.clone() } else { m.task_space(*id) };
                let front = m.front(&of);
                ensure!(!on_row(&of) || front == Some(*id), "{origin:?}'s {action:?} took task {id} from the front");
            }
            // Nor does a task leave a workspace by another's step, but with the workspace:
            // its tabs gone, or its own task gone and this one its heir.
            for (was, id) in joined_before.iter().filter(|(_, id)| m.tasks.live(*id).is_some()) {
                let stays = m.task_space(*id) == *was || !on_row(was);
                ensure!(stays, "{origin:?}'s {action:?} took task {id} out of {was:?}");
            }
        }
        let joined_now: Vec<TaskId> = m.spaces().iter().flat_map(|space| space.joined.clone()).collect();
        if joined_now.iter().any(|id| !joined_before.iter().any(|(_, was)| was == id)) {
            let starts = matches!(
                action,
                Action::ComposeSubmit { open: true }
                    | Action::ComposeEnter
                    | Action::ComposeThere
                    | Action::TaskFromLine { open: true, .. }
            );
            let undone = matches!(action, Action::TaskUndo | Action::ListUndo);
            ensure!(
                origin == Origin::User && (starts || undone),
                "{origin:?}'s {action:?} joined a task to a workspace"
            );
            if starts {
                let now = started_panes(m, &panes_before);
                ensure!(
                    but_talks(m, &now) == but_talks(m, &panes_before),
                    "{action:?} joined a task to a workspace and moved or closed a pane"
                );
            }
        }
        // Only the user's ↵ on a new task binds a workspace (or an undo of its dismissal, or the
        // files read again); and binding moves no pane, closes none and ends nothing.
        let bound_now = bindings(m);
        // Its task gone, a task that had joined its space is its heir: the link goes with the space.
        let heir = |was: &Option<TaskId>, task: &Option<TaskId>| {
            let gone = was.is_some_and(|was| m.tasks.live(was).is_none());
            let joined = |(of, id): &(Owner, TaskId)| {
                was.is_some_and(|was| *of == Owner::Task { id: was }) && Some(*id) == *task
            };
            gone && joined_before.iter().any(joined)
        };
        let newly = |(uid, task): &(String, Option<TaskId>)| {
            let was = bound_before.iter().find(|(was, _)| was == uid);
            task.is_some() && was.is_none_or(|(_, was)| was != task && !heir(was, task))
        };
        if bound_now.iter().any(newly) {
            let read = matches!(action, Action::RestoreLayout { .. });
            // ⇧↵ (`open: false`) binds nothing.
            let starts = matches!(
                action,
                Action::ComposeSubmit { open: true }
                    | Action::ComposeEnter
                    | Action::ComposeThere
                    | Action::TaskFromLine { open: true, .. }
            );
            let undone = matches!(
                action,
                Action::TaskUndo | Action::ListUndo | Action::WorkbookUndo | Action::DoneUndo | Action::DoneBack { .. }
            );
            ensure!(
                read || (origin == Origin::User && (starts || undone)),
                "{origin:?}'s {action:?} bound a workspace"
            );
            if starts {
                let now = started_panes(m, &panes_before);
                ensure!(
                    but_talks(m, &now) == but_talks(m, &panes_before),
                    "{action:?} bound a workspace and moved or closed a pane"
                );
            }
        }
        // A workspace's default worktree is set only by the user's act (a Repos click, a worktree
        // their + made), or the files read again; a new workspace of anyone else's has none.
        let moved = |(id, worktree): &(WorkbookId, Option<String>)| {
            let was = defaults_before.iter().find(|(known, _)| known == id).map(|(_, was)| was);
            was.map_or(worktree.is_some(), |was| was != worktree)
        };
        // Or its one task's agent moved (its session read, or the list read again for it).
        // (Anyone's list read again may find the folder the session said: the agent chose it, not they.)
        let follows = match action {
            Action::SessionWork { .. } => origin != Origin::Socket,
            Action::SetRepos { .. } | Action::WorktreeAdded { .. } | Action::WorktreeFailed { .. } => true,
            // A done task's own worktree removed: its workspace falls back to the repository.
            Action::WorktreeRemoved { .. } => origin != Origin::Socket,
            _ => false,
        };
        if defaults(m).iter().any(moved) {
            let read = matches!(action, Action::RestoreLayout { .. });
            let made = matches!(action, Action::WorktreeAdded { .. });
            ensure!(
                read || made || follows || origin == Origin::User,
                "{origin:?}'s {action:?} changed a workspace's default"
            );
            // A new task's worktree made: only its workspace of that one task, to that worktree.
            let waited = match &action {
                Action::WorktreeAdded { asked, path, fresh: true, .. } => {
                    making_before.iter().find(|w| w.asked == *asked).map(|w| (w.task, path.clone()))
                }
                _ => None,
            };
            if let Some((task, path)) = waited {
                for book in m.workbooks.list.iter().filter(|book| moved(&(book.id, book.worktree.clone()))) {
                    let of = m.workbooks.space_of(&Owner::Workbook { id: book.id });
                    let ok = m.members(&of) == [task] && book.worktree.as_ref() == Some(&path);
                    ensure!(ok, "the worktree of task {task} moved the default of {:?}", book.name);
                }
            }
            // Followed: only a workspace's whose one task moved, to where that task works now.
            if follows && !read && !made && origin != Origin::User {
                for book in m.workbooks.list.iter().filter(|book| moved(&(book.id, book.worktree.clone()))) {
                    let of = m.workbooks.space_of(&Owner::Workbook { id: book.id });
                    let members = m.members(&of);
                    let one = members.len() == 1
                        && m.tasks.get(members[0]).and_then(|t| t.worktree.as_ref()) == book.worktree.as_ref();
                    // Or a Done's removal of its task's own worktree: from it to its repository.
                    let was = defaults_before.iter().find(|(id, _)| *id == book.id).and_then(|(_, was)| was.as_ref());
                    let fell = matches!(&action, Action::WorktreeRemoved { task: Some(task), path, kept: None, .. }
                        if was == Some(path)
                            && book.worktree.as_ref() == m.tasks.get(*task).and_then(|t| t.made.as_ref()).map(|made| &made.repo));
                    // Or the user's delete of it: from it to its repository.
                    let gone = matches!(&action, Action::WorktreeRemoved { task: None, path, kept: None, .. }
                        if was == Some(path)
                            && deleting_before.iter().any(|d| d.path == *path && book.worktree.as_ref() == Some(&d.repo)));
                    let fell = fell || gone;
                    ensure!(one || fell, "{action:?} moved the default of {:?} with tasks {members:?}", book.name);
                }
            }
        }
        // A task's worktree moves only with its agent: the system's reading of its session (or the
        // list read again for a folder it said), or the tasks read again.
        let changed = task_worktrees(m)
            .into_iter()
            .filter(|(id, worktree)| task_worktrees_before.iter().any(|(was, before)| was == id && before != worktree));
        if let Some((id, worktree)) = changed.into_iter().next() {
            let read = matches!(action, Action::RestoreTasks { .. });
            let follows = match action {
                Action::SessionWork { .. } => origin != Origin::Socket,
                Action::SetRepos { .. } | Action::WorktreeAdded { .. } | Action::WorktreeFailed { .. } => true,
                _ => false,
            };
            ensure!(read || follows, "{origin:?}'s {action:?} moved task {id} to {worktree:?}");
        }
        // Only the user closes a workspace: no one else's step discards one, or takes one off the list,
        // but one it left with no task and no tab, which nothing could show again: one of no task, or
        // one whose task the step took that had no tab before (seed 959). A tick closes one with nothing in it
        // (`spent_spaces`), its task, if it had one, done.
        if origin != Origin::User && !matches!(action, Action::RestoreLayout { .. } | Action::WorktreeAdded { .. }) {
            let now = listed(m);
            let ticked = matches!(action, Action::Tick { .. });
            let stranded = |id: workbook::WorkbookId, task: Option<TaskId>, had_tabs: bool| {
                task.is_none_or(|task| m.tasks.live(task).is_none() && !had_tabs)
                    && !m.tabs.iter().any(|t| t.space == Owner::Workbook { id })
            };
            let gone: Vec<&String> = (books_listed_before.iter())
                .filter(|(uid, id, task, had_tabs)| !now.contains(uid) && !stranded(*id, *task, *had_tabs))
                .filter(|(_, _, task, _)| {
                    !(ticked && task.is_some_and(|id| m.tasks.get(id).is_none_or(|t| !t.undone())))
                })
                .map(|(uid, ..)| uid)
                .collect();
            ensure!(gone.is_empty(), "{origin:?}'s {action:?} took workspaces {gone:?} off the list");
        }
        // + makes at most one workbook, with a new empty tab on show in its space; it changes no
        // other, and no tab there was changes space (above).
        // ⌘⌃I's is one too, an idea's page in that tab.
        let idea = matches!(action, Action::IdeaOpen { workspace: Some(_), .. });
        if idea || matches!(action, Action::WorkbookNew { .. }) {
            let books: Vec<String> = m.workbooks.list.iter().map(|book| format!("{book:?}")).collect();
            let new: Vec<&Workbook> =
                m.workbooks.list.iter().filter(|book| !books_before.contains(&format!("{book:?}"))).collect();
            let kept = books_before.iter().all(|book| books.contains(book));
            ensure!(kept && new.len() <= 1, "{origin:?}'s + changed a workbook there was, or made {}", new.len());
            for book in new {
                ensure!(origin == Origin::User, "{origin:?}'s + made workbook {:?}", book.name);
                let shown = *m.space() == Owner::Workbook { id: book.id } && (idea || m.layout.is_none());
                ensure!(shown && !tabs_before.contains(&m.tabs[m.active].id), "+ did not show a new empty tab");
            }
        }
        // A step that is not the user's makes a workspace only for a tab that had none to go
        // to: one at most, and no workspace there was is on the row. A worktree made
        // (`WorktreeAdded`) is the user's +, and opens as their click would.
        let users = matches!(action, Action::WorktreeAdded { .. });
        if origin != Origin::User && !users && !matches!(action, Action::RestoreLayout { .. }) {
            let made: Vec<&Workbook> =
                m.workbooks.list.iter().filter(|book| !uids_before.contains(&book.uid)).collect();
            ensure!(made.len() <= 1, "{origin:?}'s {action:?} made {} workspaces", made.len());
            for book in made {
                let of = Owner::Workbook { id: book.id };
                let held = !m.space_tabs(&of).is_empty();
                ensure!(held, "{origin:?}'s {action:?} made workspace {:?} for no tab", book.name);
                let other = |space: &&Space| {
                    space.of != of && !space.hidden && matches!(space.of, Owner::Task { .. } | Owner::Workbook { .. })
                };
                let was = m.spaces.iter().filter(other).find(|space| spaces_before.contains(&space.of));
                ensure!(was.is_none(), "{origin:?}'s {action:?} made a workspace beside {:?}", was.map(|s| &s.of));
            }
        }
        // Tabs in panes: a task's own space the user's step emptied, closing a pane of it, is closed,
        // but while a task of it is pending (task 183).
        let emptied = |(of, panes): &&(Owner, Vec<PaneId>)| {
            !m.space_tabs(of).is_empty()
                && !m.space_holds(of)
                && !m.space_pending(of)
                && panes.iter().any(|id| m.pane(*id).is_none())
        };
        let left = task_held_before.iter().find(emptied).map(|(of, _)| of);
        ensure!(left.is_none(), "the user's {action:?} emptied {left:?}, a task's own space, and left it open");
        check_zones(m)?;
        if !self.sparse || self.steps.len().is_multiple_of(8) {
            check_state(m)?;
            check_file(m)?;
            check_views(m)?;
        }

        // A draft's title and drawings are the user's: nobody else changes them, and a line
        // someone else wrote is never a draft's title.
        if let (Some(before), Some(draft), false) = (&drafted, &m.capture, origin == Origin::User) {
            let now = (m.compose_line().cloned(), draft.materials.iter().map(drawn).collect());
            ensure!(*before == now, "a draft's title or drawings changed, and not by the user: {before:?}");
        }
        ensure!(m.capture.is_none() || !m.compose_theirs, "a draft's title holds what a client wrote");
        // Only a move to a tab changes the tab on show, or its closing, or a pane put on Home:
        // the tab made for it is on show.
        let tab_now = m.tabs[m.active].id;
        let left_home = tab_before == HOME_TAB && !tabs_before.contains(&tab_now);
        // "New window" for a new tab, asked from the tab on show: its window came, in the tab made for it.
        let asked_here = waited.as_ref().is_some_and(|wait| wait.tab_of.is_some() && wait.tab == tab_before);
        let new_window_tab =
            matches!(action, Action::NewWindowCame { .. }) && asked_here && !tabs_before.contains(&tab_now);
        ensure!(
            tab_now == tab_before
                || !m.tabs.iter().any(|tab| tab.id == tab_before)
                || selects_tab(&action)
                || chose_back
                || closes
                || left_home
                || new_window_tab,
            "{origin:?}'s {action:?} changed the tab on show from {tab_before} to {tab_now}"
        );
        // A task's agent's file or page opens in its workspace: never another on show.
        let owned = matches!(
            action,
            Action::OpenFile { owner: Some(_), .. }
                | Action::OpenPage { owner: Some(_), .. }
                | Action::OpenOwned { .. }
                | Action::AppHost { .. }
        );
        ensure!(!owned || *m.space() == space_before, "{origin:?}'s {action:?} changed the workspace on show");
        // Its app's window moves no focus either.
        let kept = tab_now == tab_before && (laid_before.1.is_none() || m.focused == laid_before.1);
        ensure!(!matches!(action, Action::AppHost { .. }) || kept, "{origin:?}'s {action:?} moved the focus");
        // Starting, going on with, adopting or clicking a conversation closes no tab, and makes at
        // most one: the first of its space, new.
        let tabs_now: Vec<u32> = m.tabs.iter().map(|tab| tab.id).collect();
        // A device's answer, message or new task leaves what the Mac shows alone: its drawer, tab and tabs.
        if matches!(origin, Origin::Remote(_))
            && matches!(
                action,
                Action::RemoteAnswer { .. }
                    | Action::RemoteMessage { .. }
                    | Action::RemoteStop { .. }
                    | Action::RemoteSendNow { .. }
                    | Action::RemoteSnooze { .. }
                    | Action::RemoteTask { .. }
                    | Action::RemoteCity { .. }
                    | Action::RemoteRoutines
            )
        {
            // A put-away task keeps its pane: brought back, its conversation is the space's again, nothing drawn anew.
            let back = talk_before.is_none()
                && (m.layout.clone(), m.focused) == laid_before
                && m.talk.as_ref().is_some_and(|talk| !talk.keys && (!talk.open || talks_paned.contains(&talk.task)));
            ensure!(
                (m.talk == talk_before || back) && tab_now == tab_before && tabs_now == tabs_before,
                "{origin:?}'s {action:?} changed the view"
            );
        }
        let made: Vec<u32> = tabs_now.iter().copied().filter(|id| !tabs_before.contains(id)).collect();
        // A tab whose panes all went on in another (its space's one tab, a pane's tabs) closed nothing.
        let merged = |panes: &Vec<PaneId>| !panes.is_empty() && panes.iter().all(|p| m.tab_of(*p).is_some());
        let closed = tab_held_before.iter().any(|(id, panes)| !tabs_now.contains(id) && !merged(panes));
        let first =
            |id: &u32| m.tabs.iter().find(|tab| tab.id == *id).is_some_and(|tab| !spaces_before.contains(&tab.space));
        ensure!(!talks || (!closed && made.len() <= 1 && made.iter().all(first)), "{action:?} changed the tabs");
        let held = m.capture.as_ref().map_or(0, |draft| draft.materials.len());
        ensure!(unasked == 0 || held == unasked, "a draft's {unasked} captures went with no question");
        // Only the user starts a capture: a client's or a timer's is refused, whatever the mode.
        let foreign = matches!(action, Action::CaptureStart { .. }) && origin != Origin::User;
        ensure!(!foreign || refused.is_some(), "a capture that is not the user's was not refused");
        // Only the user takes "Done · <task>"'s New task here.
        let foreign = matches!(action, Action::DoneNewTask) && origin != Origin::User;
        ensure!(!foreign || refused.is_some(), "a New task here that is not the user's was not refused");
        // Only the user starts, marks, sends or cancels a bug report; only the shell says what it read.
        let foreign = match &action {
            Action::BugRepo { .. } => origin == Origin::Socket,
            action => action.bugs() && origin != Origin::User,
        };
        ensure!(!foreign || refused.is_some(), "a client's {action:?} reached the bug report");
        // Only the user opens the palette, types or moves in it, or chooses.
        let palette_own = matches!(
            action,
            Action::PaletteOpen
                | Action::PaletteTasks
                | Action::PaletteFeatures
                | Action::PaletteThemes
                | Action::PaletteGoTo
                | Action::GoToDrill
                | Action::GoToSplit
                | Action::GoToBack
                | Action::PaletteMove { .. }
                | Action::PaletteChoose { .. }
                | Action::ClosePalette
        ) || (palette_typing && matches!(action, Action::FieldEdit { .. }));
        ensure!(
            origin == Origin::User || !palette_own || refused.is_some(),
            "a client's {action:?} reached the palette"
        );
        // Only the user opens and moves in the inspector; no client fills it with a tree.
        let inspector_own = match &action {
            Action::InspectorRead { .. } | Action::InspectorFailed { .. } => origin == Origin::Socket,
            Action::InspectorOpen { .. }
            | Action::InspectorClose
            | Action::InspectorFold { .. }
            | Action::InspectorSelect { .. }
            | Action::InspectorMove { .. }
            | Action::InspectorFilter { .. } => origin != Origin::User,
            _ => false,
        };
        ensure!(!inspector_own || refused.is_some(), "a client's {action:?} reached the inspector");
        // A meeting's link opens only on the user's own Join (its button, or ↵ on its selected row,
        // which shows Join), and only one the allow-function passes.
        for effect in &effects {
            if let Effect::OpenLink { url } = effect {
                let chose = matches!(action, Action::ListChoose { .. }) && on_meeting;
                let joins = (matches!(action, Action::CalendarJoin { .. }) || chose) && origin == Origin::User;
                ensure!(joins && calendar::joinable(url), "{origin:?}'s {action:?} opened {url:?}");
            }
        }
        // A resume waits on a read only when the user asked for it, or a device messaged or
        // started a task (its grant starts that task's agent).
        // One the session waited on goes on as its task's, once adopted.
        let awaited = |s: &Subject| {
            let session = m.session_of(s).map(|(runner, id)| Subject::Session { runner, id });
            awaiting.contains(s) || session.is_some_and(|session| awaiting.contains(&session))
        };
        let waits_more = m.awaiting.iter().any(|subject| !awaited(subject));
        let devices = matches!(origin, Origin::Remote(_))
            && matches!(action, Action::RemoteMessage { .. } | Action::RemoteTask { .. });
        let devices = devices || m.awaiting.iter().filter(|s| !awaited(s)).all(asks);
        ensure!(origin == Origin::User || devices || !waits_more, "{origin:?}'s {action:?} asked for a resume");
        // Every action from a worker that is not its own status changes nothing.
        if let Some(before) = &worker_foreign {
            ensure!(effects.is_empty() && format!("{m:?}") == *before, "{origin:?}'s {action:?} changed the model");
        }
        // A started task is never re-routed, but by the user's Run here (to this Mac), or a move they began. Tasks read
        // again from their files are as their files say. One started here with the flag off is this Mac's.
        let off = !m.features.on(Feature::Workers);
        let started_here =
            |id: TaskId| off && matches!(&action, Action::AgentStarted { task, .. } if task.task() == Some(id));
        let moves = matches!(
            action,
            Action::RestoreTasks { .. } | Action::RunHere { .. } | Action::WorkSent { .. } | Action::WorkBack { .. }
        );
        for (id, machine) in started.iter().filter(|(id, _)| !moves && !started_here(*id)) {
            let now = m.tasks.list.iter().find(|t| t.id == *id).map(|t| t.machine);
            ensure!(now.is_none_or(|now| now == *machine), "{origin:?}'s {action:?} moved started task {id}'s machine");
        }
        // A task here goes to a worker only by the user's act, or the dispatcher's task the user
        // sent (`AskRouted`, the shell's); tasks read again are as their files say. A suggestion moves none.
        let routes = origin == Origin::User
            || matches!(
                action,
                Action::AskRouted { .. }
                    | Action::RestoreTasks { .. }
                    | Action::WorkersRestore { .. }
                    | Action::WorkSent { .. }
            );
        if let Some(t) = m.tasks.list.iter().find(|t| here.contains(&t.id) && t.machine.is_some()).filter(|_| !routes) {
            return Err(format!("{origin:?}'s {action:?} moved task {} to a worker", t.id));
        }
        // An action refused for who sent it changes nothing at all.
        if let Some(before) = &refused {
            ensure!(
                effects.is_empty() && format!("{m:?}") == *before,
                "a refused action changed the model, or had effects"
            );
        }
        // The step's line: the core's reason why it did nothing. Another sender's refusal is
        // its answer: the bar shows what it did, so nothing under it moves (and the model, all
        // that is drawn there, is as it was: above).
        let reason = effects.iter().find_map(|effect| match effect {
            Effect::Notice { text } => Some(text.clone()),
            _ => None,
        });
        if let Some(text) = reason.or(why.map(String::from)) {
            let kind = crate::notice::said(true, false, origin);
            self.held = self.held.after(Some(crate::notice::Notice { kind, text }), origin);
            ensure!(
                origin == Origin::User || bar(m, &self.held) == bar_before,
                "{origin:?}'s refused {action:?} changed the toast: {:?}, was {bar_before:?}",
                bar(m, &self.held)
            );
        }
        // What the shell says beside the core, every few steps: the app's failure, or a line
        // cleared, by whoever's step it was. A client's never covers or clears the user's, and
        // clears no timer's; any other failure of the app shows. A device's step says nothing on
        // the bar: its reply answers it.
        let (stood, by) = (self.held.clone(), origin);
        let failed = crate::notice::Notice { kind: crate::notice::said(false, true, by), text: "no shell".into() };
        let now = match self.steps.len() % 5 {
            0 => Some(Some(failed)),
            1 => Some(None),
            _ => None,
        };
        if let Some(now) = now.filter(|_| !matches!(by, Origin::Remote(_) | Origin::Worker(_))) {
            self.held = stood.after(now.clone(), by);
            let theirs = |of| stood.said.is_some() && stood.by == Some(of);
            let kept = by == Origin::Socket && (theirs(Origin::User) || (now.is_none() && theirs(Origin::System)));
            let wanted = if kept { &stood.said } else { &now };
            ensure!(self.held.said == *wanted, "{by:?}'s line {now:?} over {stood:?} left {:?}", self.held);
        }
        let user = origin == Origin::User;
        // A web pane opens by the user's ⌘-click on a link alone, or their link menu's Open link.
        // Or by their ⌘B, the picker's Web page, their click on a pull request (#1208), or their go
        // to a closed tab's mark (`to_mark`), which brings its page back.
        let opens = |action: Option<&Action>| {
            matches!(
                action,
                Some(
                    Action::LinkOpen { .. }
                        | Action::CallGo { .. }
                        | Action::PrOpen { browser: false, .. }
                        | Action::CityPrOpen { browser: false, .. }
                )
            )
        };
        let picked = matches!(action, Action::WebNew { .. } | Action::PickerChoose { .. }) || to_mark || to_link;
        let link = user && (opens(Some(&action)) || opens(menu_chose.as_ref()) || picked);
        // Or a task's agent's `web_open`, on the socket. Or an `OpenPage` (an agent's HTML file), by anyone.
        let link = link || (origin == Origin::Socket && matches!(action, Action::WebOpen { .. }));
        let link = link || matches!(action, Action::OpenPage { .. });
        let back = webs(m) <= webs_before + waiting_webs;
        ensure!(webs(m) <= webs_before || link || back, "{origin:?}'s {action:?} opened a web pane");
        // git's answer to the user's delete, as the shell says it.
        let answered = origin != Origin::Socket
            && matches!(&action, Action::WorktreeRemoved { task: None, path, .. } if deleting_before.iter().any(|d| d.path == *path));
        // Only the shell's runner reports what an agent said.
        let past = matches!(&action, Action::SessionRead { past, .. } if !past.is_empty());
        let reports = (past || matches!(action, Action::AgentEvents { .. })) && origin != Origin::System;
        ensure!(!reports || m.chats == chats_before, "{origin:?} reported an agent's events");
        // A btw never reaches the main conversation: no message, answer or interrupt, and its
        // transcript as it was. Use as my answer fills a field (a card's "Other…"), never a card's answer.
        let btw = matches!(
            action,
            Action::BtwOpen
                | Action::BtwKeys { .. }
                | Action::BtwAsk
                | Action::BtwAnswered { .. }
                | Action::BtwFailed { .. }
                | Action::BtwUse { .. }
                | Action::BtwClose
        );
        let main = |e: &Effect| {
            matches!(
                e,
                Effect::AgentSend { .. }
                    | Effect::AgentSendWith { .. }
                    | Effect::AgentAnswer { .. }
                    | Effect::AgentAnswers { .. }
                    | Effect::AgentInterrupt { .. }
                    | Effect::AgentSetModel { .. }
                    | Effect::AgentSetPermission { .. }
                    | Effect::StartAgent { .. }
                    | Effect::StopAgent { .. }
            )
        };
        ensure!(
            !btw || !effects.iter().any(main),
            "{origin:?}'s {action:?} reached the main conversation: {effects:?}"
        );
        for chat in m.chats.iter().filter(|_| btw) {
            let Some(was) = chats_before.iter().find(|was| was.subject == chat.subject) else { continue };
            let (now, then) = (&chat.transcript, &was.transcript);
            let items = now.items().eq(then.items());
            let cards: Vec<u64> = now.cards.iter().map(|card| card.ticket).collect();
            let cards_then: Vec<u64> = then.cards.iter().map(|card| card.ticket).collect();
            let form_only = matches!(action, Action::BtwUse { .. }) || now == then;
            ensure!(
                items && cards == cards_then && form_only,
                "{origin:?}'s {action:?} changed the transcript of {:?}",
                chat.subject
            );
            ensure!(now.turn == then.turn, "{action:?} changed the turn of {:?}", chat.subject);
        }
        // An open btw is of a conversation that offers one; its in-flight question, one at most.
        for chat in &m.chats {
            let Some(btw) = &chat.btw else { continue };
            ensure!(m.btw_offered(&chat.subject), "a btw open on {:?}, which offers none", chat.subject);
            let waiting = btw.pairs.iter().filter(|p| p.reply == crate::model::btw::Reply::Waiting).count();
            ensure!(
                waiting <= 1 && btw.pairs.len() <= crate::model::btw::MAX_PAIRS,
                "{:?}'s btw: {waiting} waiting",
                chat.subject
            );
        }
        // A composer's draft is the user's words alone: it starts empty, and only the user changes it.
        // Or the user's own message comes back to it: one that waited on a start that failed, or a
        // send its agent never got (`AgentSendFailed`, a session no task owns).
        let returned = |chat: &chat::Chat| {
            let was = chats_before.iter().find(|was| was.subject == chat.subject);
            let waited = was.and_then(|was| was.queued.clone()).filter(|_| chat.queued.is_none());
            let failed = match &action {
                Action::AgentSendFailed { task, text, .. } if *task == chat.subject => Some(text.clone()),
                _ => None,
            };
            [waited, failed].into_iter().flatten().any(|text| chat.draft.text().ends_with(text.as_str()))
        };
        for chat in m.chats.iter().filter(|chat| !user && !returned(chat)) {
            let before = drafts.iter().find(|(subject, _)| *subject == chat.subject).map(|(_, text)| text.as_str());
            ensure!(before.unwrap_or("") == chat.draft.text(), "{origin:?} changed the draft of {:?}", chat.subject);
        }
        let comment_left = editing_before.as_ref().is_some_and(|was| was.target == editor::Target::Comment);
        // What the user types to is theirs to move: no one else opens the editor, moves the keyboard
        // to it or from it, or ends it. An adopted session's draft is its task's, the editor's with it.
        if !user && m.editing != editing_before {
            let renamed = match (&editing_before, &m.editing) {
                (Some(was), Some(now)) => {
                    let moved = matches!(
                        (&was.target, &now.target),
                        (editor::Target::Chat(Subject::Session { .. }), editor::Target::Chat(Subject::Task(_)))
                    );
                    moved && was.given == now.given
                }
                _ => false,
            };
            // A comment's ends with the comment (its pane closed).
            let left = comment_left && m.editing.is_none() && m.mark_input.is_none();
            ensure!(
                renamed || left,
                "{origin:?}'s {action:?} changed the editor: {editing_before:?} to {:?}",
                m.editing
            );
        }
        // A count of a key is no input: it ends no mode or wait.
        let counted = matches!(
            action,
            Action::KeyUsed { .. } | Action::ResetKeyUse | Action::RestoreKeyUse { .. } | Action::NoticeSaid { .. }
        );
        // Nor is a notice dismissed: the bar is outside every mode. Nor the note that a key is on its way.
        let counted = counted || dismisses || matches!(action, Action::AskBarElsewhere);
        let sneak_own = matches!(
            action,
            Action::Sneak { .. }
                | Action::SneakEnter { .. }
                | Action::SneakDrawn { .. }
                | Action::SneakType { .. }
                | Action::SneakBackspace
                | Action::LeaveSneak
                | Action::SneakApp { .. }
                | Action::AppWheel { .. }
                // The accessibility icon ends its app's mode, not sneak's.
                | Action::AxModeOff { .. }
        ) || counted;
        let mark_own = counted
            || matches!(
                action,
                Action::MarkPrefix
                | Action::MarkEdit { .. }
                | Action::ListMarkEdit { .. }
                | Action::MarkType { .. }
                | Action::MarkBackspace
                | Action::MarkSubmit
                | Action::MarkCancel
                | Action::MarkLeave
                | Action::AppWheel { .. }
                // These start the typing of a workbook's name.
                | Action::WorkbookEdit { .. }
                // And of a tab's name.
                | Action::TabEdit { .. }
                // And of a task's.
                | Action::TaskRename { .. }
                // And of a worktree's branch.
                | Action::WorktreeEdit { .. }
                // And of a new project's name.
                | Action::ProjectAdd { .. }
                // And of a web pane's address (⌘B's too).
                | Action::WebAddressEdit { .. }
                | Action::WebNew { .. }
                // And of a change to an app.
                | Action::Design { .. }
                | Action::AppletNew
            );
        // A name being typed is a text field: an edit of it is the wait's own, whoever sends it.
        let typing = mark_input.as_ref().is_some_and(|input| input.text().is_some());
        // And a copy from it (`Copied`): the name typed so far stays.
        let mark_own = mark_own || (typing && matches!(action, Action::FieldEdit { .. } | Action::Copied { .. }));
        // Who sees a comment being typed, and its box's height, are its own field's.
        let shows = matches!(action, Action::Thread { act: ThreadAct::To(_) | ThreadAct::Pr(_) | ThreadAct::Tall, .. });
        let mark_own = mark_own || (typing && shows);
        // Or it is typed in the editor.
        let mark_own = mark_own || (comment_edited && action.edits_comment());
        // Right ⌥ leaves what is typed; a comment's editor takes the words, its mic button's too.
        let mark_own = mark_own
            || (typing && matches!(action, Action::DictateKey { .. } | Action::DictateCancel))
            || (comment_edited && matches!(action, Action::DictateToggle { .. }));
        // Only the user, or the mode's own keys, end sneak mode, the quit question or a mark's wait.
        // No letter but the user's is typed toward an app's label.
        if let Some(sneak) = m.sneak.as_ref().filter(|_| !user && matches!(action, Action::SneakType { .. })) {
            let app = sneak.targets.iter().filter(|t| matches!(t.target.source, Source::App { .. }));
            let toward = !sneak.typed.is_empty() && app.clone().any(|t| t.label.starts_with(&sneak.typed));
            ensure!(
                !toward || typed_before.as_deref() == Some(sneak.typed.as_str()),
                "{origin:?} typed toward an app's label"
            );
        }
        if matches!(action, Action::SneakApp { .. }) && m.sneak.is_some() {
            ensure!(own_labels(m) == own_before, "an app's tree changed Taloplex's own labels");
        }
        if sneak.is_some() && !sneak_own {
            let now = m.sneak.as_ref().map(|sneak| sneak.typed.clone());
            // An action of a feature that is off, or refused, is no move at all: it ends nothing.
            let moved = user && gated.is_none() && refused.is_none();
            ensure!(if moved { now.is_none() } else { now == sneak }, "sneak mode: {sneak:?} before, {now:?} after");
        }
        if let Some(asked) = asked.filter(|_| !user && !matches!(action, Action::QuitCancel)) {
            let left = asked.iter().any(|pane| m.pane(*pane).is_some());
            ensure!(m.confirm.is_some() || !left, "the quit question went, and not by the user's answer");
            let quits = effects.contains(&Effect::Quit);
            ensure!(
                !quits || matches!(action, Action::QuitConfirm | Action::Quit),
                "a quit under the question, not by an answer"
            );
        }
        if mark_input.is_some() && !mark_own {
            let gone = matches!(&mark_input, Some(MarkInput::Rename { mark, .. } | MarkInput::SetKey { mark }) if m.marks.get(*mark).is_none());
            let gone = gone
                || matches!(&mark_input, Some(MarkInput::Workbook { workbook, .. }) if m.workbooks.get(*workbook).is_none());
            // A branch being typed goes with its repository (`repo_field_gone`).
            let gone = gone
                || matches!(&mark_input, Some(MarkInput::Worktree { repo, .. }) if !m.repos.iter().any(|r| r.path == *repo));
            // A project's name being typed goes with its section (`settle_project_name`).
            let gone = gone
                || matches!(&mark_input, Some(MarkInput::Project { .. } | MarkInput::Todo { .. }) if m.sidebar() != Some(Section::Projects));
            // A tab's name being typed goes with its tab (`settle_tab_name`).
            let gone =
                gone || matches!(&mark_input, Some(MarkInput::Tab { tab, .. }) if !m.tabs.iter().any(|t| t.id == *tab));
            // A task's name being typed goes with its row (`settle_task_name`).
            let gone = gone || matches!(&mark_input, Some(MarkInput::Task { task, .. }) if !m.task_listed(*task));
            // A comment being typed goes with its selection (`settle_diff_comments`).
            let gone = gone
                || matches!(&mark_input, Some(MarkInput::Comment { pane, .. }) if m.viewers.get(pane).is_none_or(|v| v.select.is_none()));
            // An address being typed goes with its pane (`settle_web_address`).
            let gone = gone
                || matches!(&mark_input, Some(MarkInput::Address { pane, .. }) if !m.panes.iter().any(|p| p.id == *pane));
            // The user's + (or `c`, `r`) ends it too, and starts the typing of a comment (seed 35268).
            let starts = matches!(
                action,
                Action::ViewerComment { .. }
                    | Action::ViewerKey { .. }
                    | Action::ViewerInput { .. }
                    | Action::Thread { .. }
            );
            let commenting = starts && matches!(m.mark_input, Some(MarkInput::Comment { .. }));
            // A change being typed goes with its Design (`settle_design`).
            let gone = gone || matches!(&mark_input, Some(MarkInput::Design { .. })) && m.design.is_none();
            // A new app's words go with their section.
            let gone =
                gone || matches!(&mark_input, Some(MarkInput::Applet { .. })) && m.sidebar() != Some(Section::Apps);
            // An app just made opens in Design, its line typed in: after the user's wait their own step ended,
            // else only over another Design's line with no words (seed 16500).
            // And the user's comment on an app's pane.
            let designing = matches!(action, Action::AppletMade { .. } | Action::CommentTake)
                && matches!(m.mark_input, Some(MarkInput::Design { .. }));
            let empty = matches!(&mark_input, Some(MarkInput::Design { text, .. }) if text.text().is_empty());
            // An action of a feature off ends none.
            let kept = if user && gated.is_none() {
                m.mark_input.is_none() || commenting || designing
            } else {
                m.mark_input == mark_input || gone || (designing && empty)
            };
            ensure!(kept, "a mark's wait: {mark_input:?} before, {:?} after", m.mark_input);
        }

        // An edit goes to the field that has the keyboard, or nowhere. With none it is a move
        // of the user's like any other: an open field may close (the inspector's filter under
        // the key reference), but nothing is typed in it.
        if matches!(action, Action::FieldEdit { .. }) && !field.0 {
            let now = m.open_field().map(|(_, field)| field.text().to_string());
            let same = now.is_none() || now == field.1;
            ensure!(same, "an edit changed a field with no keyboard: {:?} to {now:?}", field.1);
        }
        // The picker's rows change under the selection: it stays on its item while that is a row.
        if let (Action::SetInstalled { .. }, Some(chosen), Some(picker)) = (&action, &chosen, &m.picker) {
            let rows = picker.matches();
            let now = rows.get(picker.selected).copied();
            ensure!(!rows.contains(&chosen) || now == Some(chosen), "the picker was on {chosen:?} and is on {now:?}");
        }
        // What the new-task box files is what its line reads as: one task, or none and the box stays.
        if takes && refused.is_none() {
            ensure!(m.tasks.list.len() == task_ids.len() && m.compose.is_some(), "↵ on a row to take filed a task");
        }
        // A name over `MAX_TAG` is no tag (`compose::knows`): it stays in the title.
        if let Some((mark, name, _)) =
            taken.filter(|(_, name, _)| refused.is_none() && name.chars().count() <= tasks::MAX_TAG)
        {
            // Up to the word taken: of two `>repo` the last counts, and one may follow.
            let upto = m.compose.as_ref().map(|field| &field.text()[..field.cursor()]).unwrap_or_default();
            let draft = m.draft(upto);
            let reads = match mark {
                '#' => draft.project.as_ref() == Some(&name),
                '>' => draft.repo.as_ref() == Some(&name),
                '@' => draft.agent.as_ref() == Some(&name),
                '$' => draft.skills.iter().any(|skill| skill.eq_ignore_ascii_case(&name)),
                '^' => draft.refs.contains(&name),
                // A path is read once the shell has looked it up.
                _ => true,
            };
            ensure!(reads, "{mark}{name} was taken, and {:?} reads as {draft:?}", m.compose_line());
        }
        // What only the box's own line takes does nothing while the line has no keyboard. The user's
        // own move may give it back first (it ends sneak mode): then the line has it.
        if matches!(action, Action::ComposeAttach { .. } | Action::ComposeRef { .. } | Action::ComposePick { .. })
            && !composing
            && !(origin == Origin::User && m.composing())
        {
            ensure!(m.compose_line() == line_before.as_ref(), "the line changed with no keyboard: {line_before:?}");
        }
        if let Some((line, draft)) = filing {
            let filed: Vec<&Task> = m.tasks.list.iter().filter(|task| !task_ids.contains(&task.id)).collect();
            if box_keeps {
                ensure!(
                    filed.is_empty() && m.compose_line() == Some(&line) && m.compose_note.is_some(),
                    "{line:?} cannot start, and filed {filed:?} or left the box unsaid"
                );
            } else if let Some(named) = named.filter(|_| draft.title.is_empty()) {
                // Named by fixed words, and marked as not typed: nothing captured is in a title.
                let fixed = ["Capture from an app", "Capture from a terminal"].contains(&named.as_str());
                ensure!(
                    filed.len() == 1 && filed[0].title == named && filed[0].title_generated && fixed,
                    "a draft with captures and no title filed {filed:?}"
                );
            } else if draft.title.is_empty() {
                ensure!(
                    filed.is_empty() && m.compose_line() == Some(&line),
                    "a line with no title filed a task, or closed the box"
                );
            } else {
                // Closed, or the box at the empty place it arrived at: fresh, or with the
                // line put aside before, a client's too (seed 1522).
                let placed = |l: &String| l.is_empty() || kept_any.as_ref() == Some(l);
                let closed = m.compose.is_none() || (m.compose_placed() && m.compose_line().is_some_and(placed));
                ensure!(filed.len() == 1 && closed, "{line:?} filed {} tasks; the box is {:?}", filed.len(), m.compose);
                ensure!(!filed[0].title_generated, "a title that was typed is marked as made up");
                let task = filed[0];
                // Started in a workspace with a default, naming no folder: it works there.
                let joined =
                    m.task_space(task.id) != Owner::Task { id: task.id } || m.workbooks.bound_to(task.id).is_some();
                let named = draft.repo.as_deref().and_then(|name| m.repo_named(name)).is_some();
                // "no repository" chosen, none named: the home folder, not the workspace's.
                if box_no_repo && !named && box_folder.is_none() {
                    // Authoring tasks still work in their own settings folder.
                    let expected = if task.routine_draft {
                        m.routines.dir.as_ref()
                    } else if task.agent_draft.is_some() {
                        m.agents_dir.as_ref()
                    } else {
                        None
                    };
                    ensure!(task.dir() == expected, "{task:?}: no repository chosen, expected {expected:?}");
                }
                if let Some(default) = joins_default.as_ref().filter(|_| joined && box_folder.is_none() && !box_no_repo)
                {
                    ensure!(named || task.dir() == Some(default), "{task:?} joined a workspace of default {default:?}");
                }
                let repo = draft.repo.as_deref().and_then(|name| m.repo_named(name));
                // A task that joined a workspace (or made it its own) and named no repository shares
                // the workspace's.
                // So does one started in its own workspace from there.
                let own = task.repo.is_some() && task.repo == box_shared;
                let shares = repo.is_none() && (joined || own) && !box_no_repo;
                // Saved with the box's new worktree: in the repository it is made of, not the worktree the box
                // was in (seed 245).
                let made =
                    task.new_worktree().map(|fresh| &fresh.repo).filter(|made| box_fresh.as_ref() == Some(*made));
                let saved = made.is_some() && task.repo.as_ref() == made;
                let repo = if shares || saved { task.repo.clone() } else { repo };
                let project = quick_project.clone().or(draft.project.clone());
                // One with a time says who runs it now: the default, with none named (`later_file`).
                let timed = task.later.as_ref().map(|_| m.default_agent().to_string());
                let agent = draft.agent.clone().or(timed);
                let read = (&draft.title, draft.priority.unwrap_or(3), &project, &repo, &agent);
                ensure!(
                    (&task.title, task.priority, &task.project, &task.repo, &task.agent) == read,
                    "{line:?} reads as {draft:?} and filed {task:?}"
                );
                let most = |names: &[String]| names.iter().take(tasks::MAX_TAGS).cloned().collect::<Vec<_>>();
                ensure!(
                    task.skills == most(&draft.skills) && task.paths == most(&draft.paths),
                    "{line:?} reads as {draft:?} and filed {task:?}"
                );
                ensure!(
                    task.state == State::Captured && task.resolved.len() == task.paths.len(),
                    "{line:?} filed {task:?}"
                );
            }
        }

        // A terminal made now by a step that names no folder starts in its tab's own checkout (as
        // listed now), else its space's default worktree, as listed now, or where terminals start
        // (none).
        let unnamed = matches!(
            action,
            Action::Split { .. }
                | Action::Open { .. }
                | Action::Fill { .. }
                | Action::NewEmptyTab
                | Action::PickerChoose { .. }
        );
        for pane in m.panes.iter().filter(|p| unnamed && p.kind == Kind::Terminal) {
            if kinds_before.iter().any(|(id, kind)| *id == pane.id && *kind == Kind::Terminal) {
                continue;
            }
            // Filled (by `Fill`, or an `Open` onto it), an empty pane keeps the folder the step
            // that made it named (`OpenOwned`).
            let kept = empty_before.iter().any(|(id, cwd)| *id == pane.id && pane.cwd.as_ref() == Some(cwd));
            if kept {
                continue;
            }
            let tab = m.tab_of(pane.id).and_then(|id| m.tabs.iter().find(|tab| tab.id == id));
            let own = tab.and_then(|tab| tab.folder.as_deref()).filter(|path| m.repo_listed(path));
            let default = own.or_else(|| tab.and_then(|tab| m.space_worktree(&tab.space)));
            // Filled, an empty pane keeps the folder the step that made it named (`OpenOwned`).
            let fill = matches!(action, Action::Fill { .. });
            let filled = empty_before.iter().find(|(id, _)| fill && *id == pane.id).map(|(_, cwd)| cwd.as_str());
            let default = filled.or(default);
            ensure!(
                pane.cwd.as_deref() == default,
                "{action:?} started terminal {pane:?}, its tab's checkout or space's default {default:?}"
            );
        }
        // A refused start is said until the user dismisses it.
        let read = user && matches!(&action, Action::NoticeDismiss { notice: crate::notice::Kind::Unstarted, .. });
        ensure!(read || m.later.unsaid.starts_with(&unsaid_before), "{action:?} lost one of {unsaid_before:?}");
        // A start its time fired is looked at until it starts: no change, the user's pick neither, lets it go.
        for fired in &fired_before {
            let id = fired.task;
            let kept = m.later.fired.iter().any(|f| f.task == id && (fired.who.is_some() || f.who.is_none()));
            let starts = effects.iter().any(|effect| match effect {
                Effect::StartAgent { task, .. } => task.task() == Some(id),
                Effect::AddWorktree { .. } => true,
                _ => false,
            });
            let over = matches!(action, Action::WorktreeFailed { .. }) || m.tasks.get(id).is_none();
            let picks = matches!(action, Action::TalkEffort { .. });
            ensure!(kept || starts || over || (origin != Origin::System && !picks), "{action:?} let {fired:?} go");
        }
        // The effects: each names what is there, and after them the shell holds what the model does.
        for effect in &effects {
            match effect {
                // A draft's news is what the model holds; approved or declined, by the user's key alone.
                Effect::DraftStatus { draft, to, status, .. } => {
                    use crate::drafts::Status;
                    let decided = matches!(status, Status::Declined | Status::Queued | Status::Copied);
                    ensure!(!decided || user, "{origin:?}'s {action:?} took draft {draft} to {status:?}");
                    // A session is copied by the user, never written to.
                    let written = matches!(status, Status::Queued | Status::Delivered | Status::Failed);
                    ensure!(!written || to.task().is_some(), "draft {draft} to {to:?} is {status:?}");
                }
                // A pairing's confirm, end, or a worker forgotten: the user's own act, or the flag off.
                Effect::WorkerPairConfirm => {
                    ensure!(origin == Origin::User, "{origin:?}'s {action:?} confirmed a pairing");
                }
                Effect::WorkerPairCancel => {
                    let flag = matches!(action, Action::SetFeatures { .. });
                    ensure!(origin == Origin::User || flag, "{origin:?}'s {action:?} ended a pairing");
                }
                // A provider's command runs on the user's word alone, as the settings name it; one set up at a time, one that can be.
                Effect::HostsRead { provider, .. } => {
                    let reading = m.hosts.of.get(provider).is_some_and(|l| l.reading);
                    let known = m.workers_reach.providers.contains_key(provider);
                    // Asked for, or read again as the making or deletion the user asked for ends.
                    let asked = user && matches!(action, Action::HostsRead { .. });
                    let made = origin == Origin::System
                        && matches!(action, Action::HostDone { .. } | Action::HostsSaid { .. });
                    ensure!((asked || made) && reading && known, "{origin:?} listed {provider}'s hosts")
                }
                Effect::HostSignIn { pane, host, .. } => {
                    let opened = effects.contains(&Effect::Opened(*pane));
                    let asked = user && matches!(action, Action::HostSignIn { .. });
                    ensure!(asked && opened && m.host_worker(host).is_some(), "{origin:?}'s {action:?} signed in")
                }
                Effect::HostShell { pane, host } => {
                    let opened = effects.contains(&Effect::Opened(*pane)) && m.shell_host(*pane).is_some();
                    let asked = user && matches!(action, Action::HostShell { .. } | Action::RowMenuChoose { .. });
                    ensure!(asked && opened && m.host_worker(host).is_some(), "{origin:?}'s {action:?} opened a shell")
                }
                Effect::HostVars { host, ask, .. } => {
                    let asked = user && matches!(action, Action::HostVars { .. } | Action::RowMenuChoose { .. });
                    let open = m.hosts.vars.as_ref().is_some_and(|v| v.host == *host && v.ask == *ask && v.busy);
                    ensure!(
                        asked && open && m.host_worker(host).is_some(),
                        "{origin:?}'s {action:?} asked its variables"
                    )
                }
                Effect::HostClone { host, .. } => {
                    // The user's choice, or the next they queued once one ended.
                    let next = origin == Origin::System && matches!(action, Action::HostCloned { .. });
                    let asked = next || user && matches!(action, Action::CloneChoose { .. });
                    let there = m.hosts.cloning.as_ref() == Some(host) && m.host_worker(host).is_some();
                    ensure!(asked && there, "{origin:?}'s {action:?} cloned on {host:?}")
                }
                Effect::HostOffers => {
                    ensure!(
                        user && m.clone.as_ref().is_some_and(|d| d.on.is_some()),
                        "{origin:?}'s {action:?} read them"
                    )
                }
                Effect::HostSignCheck { host, .. } => {
                    ensure!(m.workers_reach.providers.contains_key(&host.provider), "asked {host:?}, no provider's")
                }
                Effect::HostCreate { provider, .. } => {
                    let making = m.hosts.making.contains(provider);
                    ensure!(user && matches!(action, Action::HostDo { .. }) && making, "{origin:?} made a machine")
                }
                Effect::HostDelete { host, .. } => {
                    let going = m.hosts.deleting.as_ref() == Some(host);
                    let busy = m.host_worker(host).is_some_and(|w| {
                        let job = |t: &&crate::tasks::Task| t.job.as_ref().is_some_and(crate::workers::Job::resumes);
                        w.state(m.now) == crate::workers::State::Busy
                            || w.lease_left(m.now).is_some_and(|ms| ms > 0)
                            || (w.link == WorkerLink::Up
                                && m.tasks.all().filter(|t| t.machine == Some(w.id) && t.undone()).any(|t| job(&t)))
                    });
                    ensure!(
                        user && matches!(action, Action::HostDo { .. }) && going && !busy,
                        "{origin:?}'s {action:?} deleted {host:?}"
                    )
                }
                Effect::HostEditor { host, .. } => {
                    let there = m.hosts.opening.as_ref() == Some(host) && m.host_worker(host).is_some();
                    let asked = matches!(action, Action::HostDo { .. } | Action::RowMenuChoose { .. });
                    ensure!(user && asked && there, "{origin:?}'s {action:?} opened an editor on {host:?}")
                }
                Effect::HostAccess { host, .. } => {
                    let there = m.hosts.granting.as_ref() == Some(host) && m.host_worker(host).is_some();
                    let said = matches!(action, Action::HostDo { ask: crate::hosts::Ask::Access(..) });
                    ensure!(user && said && there, "{origin:?}'s {action:?} changed what agents may do on {host:?}")
                }
                Effect::HostConnect { host, .. } => {
                    let at = m.hosts.connecting.as_ref().is_some_and(|(id, _)| *id == host.id);
                    let fit = host.ready && host.os == Os::Linux;
                    ensure!(
                        user && matches!(action, Action::HostDo { .. }) && at && fit,
                        "{origin:?}'s {action:?} set up {host:?}"
                    )
                }
                // A worktree goes at the user's yes alone, no agent in it.
                Effect::TreesRead { worker, gone: None } => {
                    ensure!(m.repos_open(*worker, None), "{origin:?}'s {action:?} read {worker:?}'s, closed")
                }
                Effect::TreesRead { worker, gone: Some((alias, name, _)) } => {
                    let asked = crate::hosts::Ask::Tree(*worker, alias.clone(), name.clone());
                    let said = matches!(action, Action::HostDo { ref ask } if *ask == asked);
                    let list = m.trees.get(worker).and_then(|t| t.list.as_ref());
                    let busy = list.iter().flat_map(|l| l.iter()).any(|t| t.name == *name && t.busy);
                    ensure!(user && said && !busy, "{origin:?}'s {action:?} removed {name} on {worker:?}")
                }
                Effect::WorkerForget(worker) => {
                    let removed =
                        matches!(action, Action::HostDo { ask: crate::hosts::Ask::Remove(w) } if w == *worker);
                    // Or its machine set up anew by another key, or deleted: the user's own acts, as they end.
                    let ended = matches!(
                        action,
                        Action::HostStepped { .. } | Action::HostDone { .. } | Action::HostsSaid { .. }
                    );
                    let ended = ended && origin == Origin::System;
                    ensure!((user && removed) || ended, "{origin:?}'s {action:?} forgot {worker:?}");
                }
                // And comes back only from its worker, once no agent there writes to it.
                Effect::WorkFetch { task, worker, .. } => {
                    let there = m.tasks.get(*task).is_some_and(|t| t.machine == Some(*worker));
                    ensure!(
                        there && !m.agents.contains(&Subject::Task(*task)),
                        "{origin:?}'s {action:?} took task {task}'s work with its agent at it"
                    );
                }
                // A task's work goes only from here, once no agent writes to it.
                Effect::WorkSend { task, .. } => {
                    let here = m.tasks.get(*task).is_some_and(|t| t.machine.is_none());
                    ensure!(
                        here && !m.agents.contains(&Subject::Task(*task)),
                        "{origin:?}'s {action:?} sent task {task}'s work with its agent at it"
                    );
                }
                // A job dropped for *Run here*: the user's alone; the task then on this Mac, keeping none.
                Effect::WorkerJobDrop(task) => {
                    let here = m.tasks.get(*task).is_none_or(|t| t.machine.is_none() && t.job.is_none());
                    ensure!(
                        origin == Origin::User && matches!(action, Action::RunHere { .. }) && here,
                        "{origin:?}'s {action:?} dropped task {task}'s job"
                    );
                }
                // Streams open for the transcript just started, close for one that was on.
                Effect::ListenOpen { id, .. } => {
                    let on = m.listen.on.as_ref().map(|on| &on.id);
                    ensure!(on == Some(id) && listen_before.is_none(), "{origin:?}'s {action:?} opened {id:?}");
                }
                // Ended by the user, the shell or a flag: never by a client.
                // The mic opens for the user's start alone, with none on; closes once, for the one on.
                Effect::MicOpen { id } => {
                    let on = m.dictation.as_ref().map(|on| &on.id);
                    ensure!(origin == Origin::User, "{origin:?}'s {action:?} opened the mic");
                    ensure!(dictate_before.is_none() && on == Some(id), "{action:?} opened the mic for {id:?}");
                }
                Effect::MicClose { id } => {
                    let open = dictate_before.as_ref().is_some_and(|(on, press)| on == id && *press != Press::Closing);
                    ensure!(open, "{action:?} closed the mic of {id:?}, not open");
                }
                // Typed into a terminal only at the close of a kept dictation into it, or by the
                // user's key on its card.
                Effect::DictateType { pane, .. } => {
                    let into = dictate_before.as_ref().is_some_and(|(_, press)| *press == Press::Closing);
                    let closed = matches!(action, Action::DictateClosed { .. }) && into;
                    let card = matches!(action, Action::DictateCardKey { .. }) && origin == Origin::User;
                    let terminal = m.pane(*pane).is_some_and(|p| p.kind == Kind::Terminal);
                    ensure!((closed || card) && terminal, "{origin:?}'s {action:?} typed into {pane}");
                }
                // A command goes in, and the answer is kept, only by the user's key on the card.
                // Typed by a device with `control` alone, into a terminal of a task's workspace.
                Effect::RemoteInput { pane, .. } => {
                    let control = matches!(origin, Origin::Remote(grants) if grants.control);
                    ensure!(
                        control && m.remote_terminals().contains(pane),
                        "{origin:?}'s {action:?} typed into {pane}"
                    );
                }
                Effect::TypeCommand { pane, .. } => {
                    let user = matches!(action, Action::DictateCardKey { enter: true }) && origin == Origin::User;
                    ensure!(user && m.pane(*pane).is_some(), "{origin:?}'s {action:?} typed a command into {pane}");
                }
                Effect::SaveTranslate { .. } => {
                    let user = matches!(action, Action::DictateCardKey { .. }) && origin == Origin::User;
                    ensure!(user, "{origin:?}'s {action:?} answered the card's question");
                }
                // A name is asked for only of a task whose title is too long and that has none.
                Effect::NameTask { id, title } => {
                    let task = m.tasks.get(*id);
                    let wants =
                        task.is_some_and(|task| task.name.is_none() && &task.title == title && task.needs_name());
                    ensure!(wants && m.briefing.names, "{action:?} asked to name {id} ({title:?})");
                }
                // A needs line is asked for only of a task that needs you for that very reply.
                Effect::SummarizeNeeds { id, item, .. } => {
                    let wants = m.needs_wanted().any(|(task, at, _)| (task, at) == (*id, *item));
                    let asked = m.needs_asked.contains(&(*id, *item));
                    // Its key is the reply the task needs you for now, read apart from what was asked.
                    let last = m.last_reply(*id).is_some_and(|(at, _)| at == *item);
                    let line = m.briefing.names && !m.briefing.briefs;
                    ensure!(asked && !wants && last && line, "{action:?} asked what {id} needs");
                }
                // A brief likewise, with `task_summaries`, its input's links kept to judge its answer;
                // a suggested reply asked for only with `suggested_reply`.
                Effect::SummarizeTask { id, item, input, suggest } => {
                    let wants = m.needs_wanted().any(|(task, at, _)| (task, at) == (*id, *item));
                    let asked = m.needs_asked.contains(&(*id, *item));
                    let last = m.last_reply(*id).is_some_and(|(at, _)| at == *item);
                    let urls = m
                        .brief_urls
                        .iter()
                        .any(|(task, at, urls)| (*task, *at) == (*id, *item) && *urls == crate::summary::urls(input));
                    ensure!(
                        asked && !wants && last && urls && m.briefing.briefs && *suggest == m.briefing.suggest,
                        "{action:?} asked for {id}'s brief"
                    );
                }
                // Words go to the translator only while a card translates them.
                Effect::Translate { by, .. } => {
                    let translating =
                        m.dictate_card.as_ref().is_some_and(|card| card.stage == crate::dictation::Stage::Translating);
                    ensure!(translating, "{action:?} translated with no card translating");
                    // By the dispatcher as it is, and a yes given to it alone.
                    ensure!(m.dispatcher(true).as_ref() == Ok(by), "{action:?} translated by {by:?}");
                    if let Action::DictateCard { yes, .. } = &action {
                        ensure!(*yes == Some(by.runner), "{action:?} translated by {by:?} unasked");
                    }
                }
                Effect::ListenClose { id } => {
                    ensure!(listen_before.as_ref() == Some(id), "{action:?} closed {id:?}, not on");
                    // Or with its pane, in a workspace the user closed (`closed_with`).
                    let closed = listen_pane.is_some_and(|pane| closed_with(m, &action, &closing_was, pane));
                    ensure!(origin != Origin::Socket || closed, "a client's {action:?} ended {id:?}")
                }
                // The file of the transcript that was on, or of the one just started: made with its
                // streams, closed with them, and between, final lines and pauses only.
                Effect::ListenWrite { id, records } => {
                    let on = m.listen.on.as_ref().map(|on| &on.id);
                    ensure!(listen_before.as_ref() == Some(id) || on == Some(id), "{action:?} wrote to {id:?}, not on");
                    let opens =
                        effects.iter().any(|e| matches!(e, Effect::ListenOpen { id: opened, .. } if opened == id));
                    let closes = effects.contains(&Effect::ListenClose { id: id.clone() });
                    for record in records {
                        match record {
                            // Or a session's: its first words after the one before ended.
                            crate::listen::Record::Begin(_) => {
                                ensure!(opens || armed_before, "{action:?} began a file with no streams")
                            }
                            // A session's end closes its file alone: the streams go on.
                            crate::listen::Record::End { .. } if matches!(action, Action::ListenWindows { .. }) => {
                                let armed = m.listen.on.as_ref().is_some_and(|on| on.session.armed.is_some());
                                ensure!(armed && !closes, "{action:?} ended a session not armed")
                            }
                            crate::listen::Record::End { .. } | crate::listen::Record::Failed => {
                                ensure!(closes, "{action:?} ended a file with its streams on")
                            }
                            crate::listen::Record::Line { text, .. } => {
                                ensure!(!text.is_empty(), "an empty line written")
                            }
                            crate::listen::Record::Paused { .. } => {}
                            // The mic's loss, said by the shell, into a file of a transcript that heard it.
                            crate::listen::Record::MicOff { .. } => {
                                let lost = matches!(action, Action::ListenMicLost { .. }) && origin == Origin::System;
                                ensure!(lost && !armed_before, "{action:?} wrote a mic's loss")
                            }
                            // A meeting's line comes with the clock, never with what was heard.
                            crate::listen::Record::Meeting(_) => {
                                ensure!(matches!(action, Action::Tick { .. }), "{action:?} wrote a meeting's line")
                            }
                        }
                    }
                }
                // A window goes in a slot by the user's Bring it here, or a look (the shell's) that
                // found its window back or a new one for an Automatic slot: never a client's.
                Effect::HostSlot { pane, window, .. } => {
                    let run = m.slots.get(pane);
                    ensure!(origin != Origin::Socket, "a client's {action:?} filled slot {pane}");
                    ensure!(
                        run.is_some_and(|run| run.pending == Some(*window)),
                        "{action:?} hosts {window} in {pane}, not asked"
                    );
                    let users = origin == Origin::User && matches!(action, Action::SlotAccept { .. });
                    // Or a new window the shell saw: only Away's return, of the process the slot held.
                    let back = match &action {
                        Action::WindowOffered { seen, .. } => slots_before.get(pane).is_some_and(|run| {
                            run.away.is_some() && run.pid == Some(seen.pid) && origin == Origin::System
                        }),
                        _ => false,
                    };
                    ensure!(
                        users || back || matches!(action, Action::SlotWindows { .. }),
                        "{origin:?}'s {action:?} filled a slot"
                    );
                    // A look takes only for Away's return or Automatic, on the tab on show, never
                    // the window the user is in.
                    if let Action::SlotWindows { look } = &action {
                        let before = slots_before.get(pane);
                        let may = before.is_some_and(|run| {
                            run.away.is_some() || run.slot.matching == crate::slot::Matching::Automatic
                        });
                        let shown = m.layout.as_ref().is_some_and(|l| l.leaves().contains(pane));
                        let front = before.is_some_and(|run| run.away.is_none()) && look.frontmost == Some(*window);
                        // Automatic takes only a window first listed after the slot's first look.
                        let old = before.is_some_and(|run| {
                            run.away.is_none() && run.known.as_ref().is_none_or(|known| known.contains(window))
                        });
                        ensure!(may && shown && !front && !old, "a look took {window} into slot {pane}");
                    }
                }
                // A window an app opened goes in a pane only by the user's Put in a pane.
                Effect::Placed { .. } => {}
                Effect::HostOffer { window, .. } => {
                    let users = origin == Origin::User
                        && matches!(action, Action::OfferAccept { window: w, .. } if w == *window);
                    ensure!(users, "{origin:?}'s {action:?} put offered window {window} in a pane");
                }
                Effect::GiveBack { pane } => {
                    ensure!(origin == Origin::User, "{origin:?}'s {action:?} gave back {pane}'s window");
                    let waits = m.pane(*pane).is_some_and(|p| matches!(p.kind, Kind::Slot { .. }));
                    ensure!(waits, "{action:?} gave back the window of {pane}, which is no slot that waits");
                }
                Effect::SlotSwapped { a, b } => {
                    ensure!(origin == Origin::User, "{origin:?}'s {action:?} swapped slots {a} and {b}");
                    ensure!(
                        m.slots.contains_key(a) && m.slots.contains_key(b),
                        "{action:?} swapped {a}, {b}: no slots"
                    );
                }
                Effect::WatchSlots { apps } => {
                    let mut names: Vec<&String> = apps.iter().map(|(_, name)| name).collect();
                    names.dedup();
                    ensure!(names.len() == apps.len(), "an app looked at twice: {apps:?}");
                }
                Effect::ListenPauseStreams { id } | Effect::ListenResumeStreams { id } => {
                    let users = origin == Origin::User;
                    ensure!(users && listen_before.as_ref() == Some(id), "{origin:?}'s {action:?} paused or resumed")
                }
                // Grows into a task's conversation just put in a pane: new, or an empty place it filled.
                Effect::TaskFill(pane) => {
                    let conv = matches!(
                        m.pane(*pane).map(|p| &p.kind),
                        Some(Kind::Conversation { subject: Subject::Task(_) })
                    );
                    let held =
                        kinds_before.iter().any(|(id, kind)| id == pane && matches!(kind, Kind::Conversation { .. }));
                    ensure!(conv && !held, "{origin:?}'s {action:?} grew into pane {pane}");
                }
                // Only for the user's own answer of the card a city showed.
                Effect::CityGlow { task, .. } => {
                    ensure!(user, "{origin:?}'s {action:?} lit task {task}'s building");
                }
                // Back from where it was to another view, and no tour of a review left on it.
                Effect::CityBack { at, from } => {
                    ensure!(
                        m.city_view(*at) != *from && m.city_stop(*at).is_none(),
                        "{at:?} went back to no other view"
                    );
                }
                // Glides only into a city pane this step opened, new beside a task's conversation.
                Effect::CityGlide(pane) => {
                    let city = m.pane(*pane).is_some_and(|p| p.kind == Kind::City);
                    let new = !kinds_before.iter().any(|(id, _)| id == pane);
                    ensure!(city && new && m.city_beside_task, "{origin:?}'s {action:?} glided pane {pane}");
                }
                Effect::Opened(pane) => {
                    ensure!(m.pane(*pane).is_some(), "pane {pane} was opened and is not there");
                    self.shell.panes.retain(|id| id != pane);
                    self.shell.panes.push(*pane);
                }
                Effect::Closed(pane) => {
                    ensure!(
                        panes.contains(&pane.id) && m.pane(pane.id).is_none(),
                        "pane {} was closed: not there before, or still there",
                        pane.id
                    );
                    self.shell.panes.retain(|id| *id != pane.id);
                    self.shell.live = self.shell.live.filter(|live| *live != pane.id);
                    self.shell.visual = self.shell.visual.filter(|visual| *visual != pane.id);
                }
                // Each wait is answered once, and is over then.
                Effect::ProgramEdited { ticket, .. } => {
                    ensure!(!m.program_waits(*ticket), "{action:?} answered wait {ticket}, still on");
                    let ends = |e: &&Effect| matches!(e, Effect::ProgramEdited { ticket: t, .. } if t == ticket);
                    ensure!(effects.iter().filter(ends).count() == 1, "{action:?} answered wait {ticket} twice");
                }
                // The user's editor on a viewer's file: in a terminal just opened beside it, by ⌃G or Edit.
                Effect::EditFile { pane, path } => {
                    let opened = effects.contains(&Effect::Opened(*pane));
                    let terminal = m.pane(*pane).is_some_and(|p| p.kind == Kind::Terminal);
                    let asked = matches!(&action, Action::ViewerEdit { .. })
                        || matches!(&action, Action::ViewerKey { key } if key == "ctrl-g");
                    let viewed = kinds_before.iter().any(|(_, kind)| *kind == Kind::File { path: path.clone() });
                    let text = crate::viewer::shows(path) != crate::viewer::Shows::Image;
                    ensure!(
                        opened && terminal && asked && viewed && text,
                        "{origin:?}'s {action:?} edited {path:?} in {pane}"
                    );
                }
                Effect::ChooseFile { .. } => {
                    ensure!(matches!(action, Action::PickerChoose { .. }), "{action:?} asked for a file");
                }
                // A built-in's file is written by the user's ✎ alone, in the agents folder.
                Effect::AgentSeed { path, .. } => {
                    let dir = m.agents_dir().map(|dir| format!("{dir}/"));
                    let theirs = origin == Origin::User && matches!(action, Action::AgentOpen { .. });
                    ensure!(
                        theirs && dir.is_some_and(|dir| path.starts_with(&dir)),
                        "{origin:?}'s {action:?} wrote {path}"
                    );
                }
                // An agent's file rewritten by the user's pick on the bar over it, in the agents folder.
                Effect::AgentFront { path, .. } => {
                    let dir = m.agents_dir().map(|dir| format!("{dir}/"));
                    let theirs = origin == Origin::User && matches!(action, Action::RowMenuChoose { .. });
                    ensure!(
                        theirs && dir.is_some_and(|dir| path.starts_with(&dir)),
                        "{origin:?}'s {action:?} wrote {path}"
                    );
                }
                // Posted by the user's yes alone, one at a time: the next of those said yes to, once one ends.
                Effect::ReviewPost { submission, .. } => {
                    let yes = user && matches!(action, Action::QuitConfirm) && posting_before.is_empty();
                    let next = matches!(action, Action::ReviewPosted { .. })
                        && posting_before.get(1..) == Some(&m.posting[..]);
                    ensure!(
                        (yes || next) && m.posting.first() == Some(submission),
                        "{origin:?}'s {action:?} posted a review"
                    )
                }
                Effect::StackFetch { .. } => ensure!(
                    user && matches!(action, Action::StackFetch { .. }),
                    "{origin:?}'s {action:?} fetched a stack"
                ),
                Effect::ThreadResolve { .. } => ensure!(
                    user && matches!(action, Action::Thread { .. } | Action::ViewerKey { .. }),
                    "{origin:?}'s {action:?} resolved a thread"
                ),
                // A quote asked for the comment being written on the selection, of its rows.
                Effect::CommentQuote { pane, rows } => {
                    let writing = matches!(&m.mark_input, Some(MarkInput::Comment { pane: on, .. }) if on == pane);
                    let picked = m.viewers.get(pane).and_then(|view| view.selected()) == Some(*rows);
                    ensure!(writing && picked, "{action:?} asked a quote of {rows:?} in {pane}");
                }
                // After a read, a kept comment or Undo: a viewer that draws comments has some.
                Effect::CommentsAnchor { pane } => {
                    let drawn = m.viewers.get(pane).is_some_and(crate::viewer::Viewer::selectable);
                    ensure!(drawn && !m.viewer_comments(*pane).is_empty(), "{action:?} anchors comments in {pane}");
                }
                // The notes are added to, or another folder asked for, by the user's choice alone.
                Effect::IdeaNew | Effect::PickNotesFolder => ensure!(
                    user && matches!(action, Action::ProjectAdd { .. } | Action::RowMenuChoose { .. }),
                    "{origin:?}'s {action:?} adds to the notes"
                ),
                Effect::ProjectMake { name, .. } => {
                    ensure!(user && matches!(action, Action::MarkSubmit), "{origin:?}'s {action:?} makes a project");
                    ensure!(crate::compose::taggable('#', name), "a project no task can name: {name:?}");
                }
                // The notes' files move by the user's choice alone, to the Trash only after a question.
                Effect::NoteArchive { .. } => {
                    ensure!(user && matches!(action, Action::RowMenuChoose { .. }), "{origin:?}'s {action:?} archives")
                }
                // A project's note is changed by the user's choice or typed value alone.
                Effect::NoteSet { note, .. } => {
                    let theirs = matches!(action, Action::RowMenuChoose { .. } | Action::MarkSubmit);
                    ensure!(user && theirs, "{origin:?}'s {action:?} sets a project's key");
                    ensure!(m.note_unsaved(note).is_none(), "a note with unsaved words is written");
                }
                // So is the to-do note.
                Effect::TodoWrite { note, .. } => {
                    let theirs =
                        matches!(action, Action::TodoTick { .. } | Action::ListChoose { .. } | Action::MarkSubmit);
                    ensure!(user && theirs, "{origin:?}'s {action:?} writes the to-do note");
                    ensure!(m.note_unsaved(note).is_none(), "a to-do note with unsaved words is written");
                }
                Effect::TodoSuggested { .. } => {
                    let theirs = matches!(action, Action::TodoAnswer { add: true, .. });
                    ensure!(user && theirs, "{origin:?}'s {action:?} adds a suggested to-do");
                }
                Effect::IdeaPromote { name, .. } => {
                    ensure!(user && matches!(action, Action::RowMenuChoose { .. }), "{origin:?}'s {action:?} promotes");
                    ensure!(crate::compose::taggable('#', name), "a project no task can name: {name:?}");
                }
                Effect::IdeaBack { .. } => {
                    ensure!(user && matches!(action, Action::NoteUndo), "{origin:?}'s {action:?} takes back a project")
                }
                Effect::NoteTrash { .. } => {
                    ensure!(user && matches!(action, Action::QuitConfirm), "{origin:?}'s {action:?} trashed a note")
                }
                Effect::NoteBack { .. } => {
                    ensure!(user && matches!(action, Action::NoteUndo), "{origin:?}'s {action:?} takes back an archive")
                }
                Effect::IdeaDrop { file } => {
                    ensure!(m.file_viewers(file).is_empty(), "an idea open is dropped");
                }
                // A file is written by the user's ⌘S or Keep mine alone, its viewer's, of its text as it is.
                // An idea, at any step.
                Effect::SaveFile { file, text, .. } => {
                    let asked = matches!(&action, Action::ViewerKey { key } if key == "cmd-s")
                        || matches!(&action, Action::ViewerConflict { choice: crate::caret::Choice::Mine, .. });
                    // Or by ⌘↵ on what a program waits for.
                    let done = |step: &_| matches!(step, crate::model::program_edit::Step::Done { .. });
                    let asked = asked || matches!(&action, Action::ProgramEdit { wait: step } if done(step));
                    let shows = !m.file_viewers(file).is_empty();
                    let same = m.buffers.get(file).is_some_and(|doc| doc.buffer.text() == &**text);
                    let idea = m.buffers.get(file).is_some_and(|doc| doc.idea);
                    // What a ⌘S on its way at ⌘↵ had missed.
                    let again = matches!(action, Action::ViewerSaved { .. })
                        && m.program_edits.iter().any(|w| m.file_viewers(file).contains(&w.pane));
                    ensure!(
                        same && (idea || again || user && asked && shows),
                        "{origin:?}'s {action:?} wrote {file:?}"
                    );
                }
                Effect::DiffAgain { pane } => {
                    ensure!(m.viewer(*pane).is_some_and(|v| v.diff), "{action:?} reads {pane} again, no diff");
                }
                Effect::MenuOpen { row } => {
                    ensure!(user && !m.menu_items(row).is_empty(), "{origin:?}'s {action:?} opens {row:?}, empty");
                }
                Effect::DiffFolded { pane, .. } => {
                    ensure!(m.viewer(*pane).is_some_and(|v| v.diff), "{action:?} folds {pane}, no diff");
                }
                Effect::ViewFile { pane } => {
                    let file = m.pane(*pane).is_some_and(|p| matches!(p.kind, Kind::File { .. }));
                    ensure!(file && m.viewer(*pane).is_some(), "{action:?} reads a file into pane {pane}, no viewer");
                }
                Effect::ViewerScroll { pane, top } => {
                    let at = m.viewer(*pane).map(|view| view.top);
                    // A page, then as far as its caret needs: the last is where it stays (seed 21840).
                    let of = |e: &&Effect| matches!(e, Effect::ViewerScroll { pane: p, .. } if p == pane);
                    let last = effects.iter().rfind(of) == Some(effect);
                    ensure!(
                        !last || at == Some(*top),
                        "{action:?} scrolled viewer {pane} to {top}, the model says {at:?}"
                    );
                }
                // Only the editor's text goes to the clipboard, when the user ends it,
                // the folder the user's own click on the status bar copies, and the past notice they chose.
                Effect::Clip { text } => {
                    let ended = editing_before.is_some() && m.editing.is_none();
                    let copied = matches!(&action, Action::CopyPath { path } if user && path == text);
                    let past = user
                        && matches!(action, Action::RowMenuChoose { .. })
                        && menu_before.as_ref().is_some_and(|menu| menu.row == crate::row_menu::MenuOf::Notices)
                        && m.notice_log.past().any(|past| past.notice.text == *text);
                    ensure!(
                        ((user || comment_left) && ended) || copied || past,
                        "{origin:?}'s {action:?} wrote the clipboard"
                    );
                }
                // Only the shell's read of the file applies settings, and only one with no problem.
                Effect::ApplySettings { .. } => {
                    let read = matches!(action, Action::SettingsRead { .. }) && origin != Origin::Socket;
                    ensure!(read && m.settings_errors() == 0, "{origin:?} applied settings: {action:?}");
                }
                // A theme is the settings': no client changes the colours.
                Effect::ApplyTheme { .. } | Effect::ReadTheme { .. } | Effect::ListThemes => {
                    ensure!(origin != Origin::Socket, "{origin:?}'s {action:?} changed the theme");
                }
                // A history goes to a terminal that has just started, of the user's opening, and is clean.
                Effect::History { pane, history } => {
                    let opened = effects.contains(&Effect::Opened(*pane));
                    let terminal = m.pane(*pane).is_some_and(|p| p.kind == Kind::Terminal);
                    // Or the layout file's, read by the shell at start.
                    let restored = origin == Origin::System && matches!(action, Action::RestoreLayout { .. });
                    ensure!(
                        opened && terminal && (user || restored),
                        "a history for pane {pane}, not a terminal just opened by the user"
                    );
                    // Plain, and nothing credential-shaped left in it.
                    let plain = |text: &String| text.chars().all(crate::capture::shows);
                    let hidden = history.lines.iter().all(|line| plain(line) && crate::secrets::hide(line) == *line);
                    let command = history.command.as_ref().is_none_or(|c| plain(c) && !crate::secrets::holds_secret(c));
                    ensure!(hidden && command, "a history not cleaned: {history:?}");
                }
                Effect::Live(pane) => {
                    ensure!(self.shell.live.is_none(), "pane {pane} goes live over {:?}", self.shell.live);
                    // A wheel enters only as the user's own, not dragging, over an active window.
                    let wheel = matches!(action, Action::AppWheel { .. });
                    let own = matches!(action, Action::AppWheel { dragging: false, active: true, .. });
                    ensure!(!wheel || (user && own), "{origin:?} entered pane {pane} by {action:?}");
                    self.shell.live = Some(*pane);
                }
                Effect::Parked(pane) => {
                    let live = self.shell.live;
                    ensure!(live == Some(*pane), "pane {pane} is parked: {live:?} live");
                    self.shell.live = None;
                }
                Effect::Visual { pane, on: true } => {
                    ensure!(self.shell.visual.is_none(), "visual mode starts on {pane} over {:?}", self.shell.visual);
                    self.shell.visual = Some(*pane);
                }
                Effect::Visual { pane, on: false } => {
                    ensure!(
                        self.shell.visual == Some(*pane),
                        "visual mode ends on {pane}; it was on {:?}",
                        self.shell.visual
                    );
                    self.shell.visual = None;
                }
                Effect::LaunchApp { name, .. } => {
                    ensure!(offered.contains(name), "an app that was not offered is hosted: {name:?}")
                }
                // The picker's second step: an app it listed, then one of the windows it listed, in no pane.
                Effect::PickWindows { app } => {
                    let step = m.picker.as_ref().is_some_and(|picker| picker.app.is_none());
                    let chose = matches!(action, Action::PickerChoose { .. });
                    ensure!(chose && step && offered.contains(app), "{action:?} listed the windows of {app:?}")
                }
                Effect::HostPicked { app, window, .. } => {
                    let listed = window_rows.contains(&(app.clone(), *window));
                    let free = m.pane_holding(*window).is_none() && m.picker.is_none();
                    ensure!(listed && free, "{action:?} hosted window {window} of {app:?}")
                }
                Effect::HostWindow { mark, into, .. } => {
                    ensure!(
                        mark.is_none_or(|id| m.marks.get(id).is_some()),
                        "a window is hosted for mark {mark:?}, which is gone"
                    );
                    let empty = |pane: PaneId| m.pane(pane).is_some_and(|p| p.kind == Kind::Empty);
                    ensure!(into.is_none_or(empty), "a window is hosted into {into:?}, no empty pane");
                }
                Effect::FillDisplay { on } => self.shell.filled = *on,
                // ottospace moves only at the user's drop of the side rail.
                Effect::MoveMain { .. } => ensure!(
                    origin == Origin::User
                        && matches!(action, Action::SideRail(crate::model::side_rail::Act::Drop { .. })),
                    "{origin:?}'s {action:?} moved Taloplex"
                ),
                // Only known windows move; an agent's never while arrange is off, nor the one the user is in.
                Effect::MoveWindows { moves, by_user } => {
                    let known = |id: u32| m.desktop().windows.iter().find(|w| w.id == id);
                    ensure!(moves.iter().all(|mv| known(mv.window).is_some()), "{action:?} moved an unknown window");
                    let agents =
                        origin != Origin::User && !matches!(action, Action::DesktopWindows { .. }) && !said_to_ask;
                    let front = moves.iter().any(|mv| known(mv.window).is_some_and(|w| w.front));
                    ensure!(!agents || !by_user, "{origin:?}'s {action:?} moved windows as the user");
                    ensure!(!agents || (m.desktop().arrange && !front), "{origin:?}'s {action:?} moved {moves:?}");
                }
                // Only the user's own words from Ask go to the dispatcher.
                Effect::AskDispatch { words, .. } => {
                    let again = waiting_ask.as_ref().is_some_and(|asked| asked.words == *words);
                    let ask = origin == Origin::User
                        && matches!(
                            action,
                            Action::AskBarSubmit { .. }
                                | Action::AskBarOffer { offer: super::super::ask_bar::Offer::Pick(_), .. }
                        );
                    ensure!(ask || said_to_ask || again, "{origin:?}'s {action:?} dispatched")
                }
                // The router warmed only as the user opens Ask or says anything.
                Effect::AskWarm => {
                    let opened =
                        origin == Origin::User && matches!(action, Action::AskBarOpen | Action::SayToggle { .. });
                    ensure!(opened, "{origin:?}'s {action:?} warmed the router")
                }
                // A task Ask files: the dispatcher's answer, or the user's ↵ on its proposal.
                Effect::AskFile { .. } => {
                    let answered = origin != Origin::Socket && matches!(action, Action::AskBarRouted { .. });
                    let confirmed = origin == Origin::User
                        && matches!(
                            action,
                            Action::AskBarOffer {
                                offer: super::super::ask_bar::Offer::Task | super::super::ask_bar::Offer::Here,
                                ..
                            } | Action::AskBarConfirm
                                | Action::AskBarKey { enter: true, .. }
                                | Action::AskBarAnswer { send: true, .. }
                                | Action::AskTaskAnswer { send: true, .. }
                        );
                    ensure!(answered || confirmed, "{origin:?}'s {action:?} filed a task from Ask")
                }
                // An idea kept from Ask: the user's words or Send, or the dispatcher's answer to them.
                Effect::AskIdea { text, .. } => {
                    let answered = origin != Origin::Socket && matches!(action, Action::AskBarRouted { .. });
                    let sent = matches!(
                        action,
                        Action::AskBarSubmit { .. }
                            | Action::AskBarConfirm
                            | Action::AskBarKey { enter: true, .. }
                            | Action::AskBarAnswer { send: true, .. }
                            | Action::AskTaskAnswer { send: true, .. }
                    );
                    let said = origin == Origin::User && sent;
                    ensure!((said || said_to_ask || answered) && !text.is_empty(), "{origin:?} kept an idea")
                }
                // A to-do of Ask's: added as an idea is, taken back by the user's Undo alone.
                Effect::AskTodo { note, change, .. } => {
                    let answered = origin != Origin::Socket && matches!(action, Action::AskBarRouted { .. });
                    let undo = matches!(action, Action::AskBarOffer { offer: super::super::ask_bar::Offer::Undo, .. });
                    let sent = matches!(
                        action,
                        Action::AskBarSubmit { .. }
                            | Action::AskBarConfirm
                            | Action::AskBarKey { enter: true, .. }
                            | Action::AskBarAnswer { send: true, .. }
                            | Action::AskTaskAnswer { send: true, .. }
                    );
                    let user = origin == Origin::User;
                    let ok = match change {
                        Change::Add { words } => {
                            (user && sent || said_to_ask || answered) && note.is_none() && !words.is_empty()
                        }
                        _ => user && undo && note.is_some(),
                    };
                    ensure!(ok, "{origin:?}'s {action:?} changed the to-dos from Ask: {change:?}")
                }
                // A command Ask ran: at once if it is a quick one, else on the user's yes.
                Effect::RunCommand { command } => {
                    let answered = origin != Origin::Socket
                        && matches!(action, Action::AskBarRouted { .. })
                        && super::super::ask_here::quick(*command);
                    let confirmed = user
                        && matches!(
                            action,
                            Action::AskBarAnswer { send: true, .. } | Action::AskTaskAnswer { send: true, .. }
                        );
                    ensure!(answered || confirmed, "{origin:?}'s {action:?} ran {command:?}")
                }
                Effect::OpenApp { app, front } => {
                    let asked = matches!(&action, Action::AppOpen { app: asked, .. } if asked == app);
                    let ask = origin == Origin::User
                        && matches!(
                            action,
                            Action::AskBarSubmit { .. }
                                | Action::AskBarOffer { offer: super::super::ask_bar::Offer::Pick(_), .. }
                        );
                    let rail = {
                        use crate::model::side_rail::Act;
                        matches!(action, Action::SideRail(Act::App { .. } | Act::Snap { .. }))
                    };
                    ensure!(asked || ask || said_to_ask || rail, "{action:?} opened {app:?}");
                    // In front only for the user's own act: never an agent's.
                    ensure!(
                        *front == (origin == Origin::User || said_to_ask),
                        "{origin:?}'s {action:?} opened {app:?} front {front}"
                    )
                }
                Effect::Activate { id } => {
                    let own = format!("{:?}", Source::Own { id: id.clone() });
                    ensure!(labelled.contains(&own), "a control with no label is activated: {id:?}");
                }
                Effect::StartAgent { task: subject, start, cwd, .. } => {
                    let gone = |subject: &Subject| subject.task().is_some_and(|id| m.tasks.get(id).is_none());
                    // An agent runs with the user's rights: no client's action starts one. A
                    // session read answers a resume the user asked for, and only that.
                    let asked = awaiting.contains(subject) && matches!(action, Action::SessionRead { .. });
                    // So does the end of an agent the user stopped to switch its view.
                    let switched = switching.contains(subject) && matches!(action, Action::AgentExited { .. });
                    let resumes = matches!(start, agents::Start::Resume { .. });
                    // A switch of runner the user's Continue asked for starts a new session, once its agent is gone.
                    let handed = switched && !resumes && subject.task().is_some_and(|id| continuing.contains(&id));
                    // And the worktree the user's ↵ asked for, made: the task they started starts there.
                    let made = matches!(&action, Action::WorktreeAdded { asked: at, fresh: true, .. }
                        if making_before.iter().any(|w| Subject::Task(w.task) == *subject && w.asked == *at));
                    let made = made && !resumes && origin == Origin::System;
                    // And a done task opened again, once its worktree is back.
                    let back = resumes
                        && origin == Origin::System
                        && matches!(&action, Action::WorktreeAdded { fresh: false, .. })
                        && subject.task().is_some_and(|id| resume_before.contains(&id));
                    let made = made || back;
                    // And ottospace's clock firing a routine the user armed, its file as armed: a new run.
                    // Never while all are paused.
                    let fired = origin == Origin::System
                        && matches!(action, Action::Tick { .. })
                        && !m.routines.paused
                        && !resumes
                        && subject
                            .task()
                            .and_then(|id| m.tasks.get(id))
                            .and_then(|t| t.routine.as_deref())
                            .is_some_and(|name| {
                                m.routines.listed.iter().any(|r| r.name == name && m.routines.armed(r) == Armed::On)
                            });
                    // A run that asks nothing: only an armed routine's, its file as armed and asking for it.
                    if let agents::Start::New(launch) = start {
                        let task = subject.task().and_then(|id| m.tasks.get(id));
                        let name = task.and_then(|task| task.routine.as_deref());
                        let routine = name.and_then(|name| m.routines.listed.iter().find(|r| r.name == name));
                        let honoured = routine.is_some_and(|r| m.routines.armed(r) == Armed::On && r.bypasses());
                        ensure!(!launch.bypass || honoured, "{action:?} started {subject:?} asking nothing");
                        let device = matches!(origin, Origin::Remote(g) if !g.control);
                        ensure!(
                            !launch.bypass || !device,
                            "{origin:?}'s {action:?} started {subject:?} asking nothing"
                        );
                    }
                    // And a device's message to the task's agent, or its new task: as the user's ↵.
                    let device = match (&action, origin) {
                        (Action::RemoteMessage { task, .. }, Origin::Remote(g)) => {
                            g.answer && Subject::Task(*task) == *subject
                        }
                        (Action::RemoteTask { .. }, Origin::Remote(g)) => g.start && !resumes && !gone(subject),
                        _ => asks(subject),
                    };
                    // And ottospace's clock starting a task at its time, armed by the user as it was.
                    let timed = origin == Origin::System
                        && matches!(action, Action::Tick { .. })
                        && !resumes
                        && subject.task().is_some_and(|id| {
                            later_before.iter().any(|arm| arm.task == id)
                                && m.later.started.iter().any(|(of, _)| *of == id)
                        });
                    // Who starts is who was armed: runner, model, effort and instructions (a hash is the words here).
                    // Its time's, or one its time fired that waited for its worktree.
                    if let agents::Start::New(launch) = start
                        && origin == Origin::System
                    {
                        let arm = later_before.iter().find(|arm| timed && subject.task() == Some(arm.task));
                        let fired = fired_before.iter().find(|fired| subject.task() == Some(fired.task));
                        let armed = arm
                            .and_then(|arm| arm.who.as_ref())
                            .or(fired.and_then(|fired| fired.who.as_ref()))
                            .and_then(|who| who.agents.first());
                        let as_armed = armed.is_none_or(|armed| {
                            let effort = m.models.takes(launch.runner, armed.model.as_deref(), &armed.efforts);
                            let said = launch.instructions.as_deref().unwrap_or_default();
                            armed.runner.as_deref() == Some(launch.runner.name())
                                && armed.model == launch.model
                                && effort == launch.effort
                                && said.ends_with(armed.instructions.as_deref().unwrap_or_default())
                        });
                        ensure!(as_armed, "{action:?} started {launch:?}, not as armed: {armed:?}");
                    }
                    // And a task the user started on a worker, its kept job taken up again after a quit;
                    // or the user's Run here, once its worker's conversation ended.
                    let task = subject.task().and_then(|id| m.tasks.get(id));
                    let kept = origin == Origin::System
                        && matches!(action, Action::WorkersRestore { .. })
                        && task.is_some_and(|t| t.job.as_ref().is_some_and(crate::workers::Job::resumes));
                    let here = origin == Origin::System
                        && matches!(action, Action::AgentExited { .. })
                        && subject.task().is_some_and(|id| runs_here.contains(&id));
                    ensure!(
                        user || made
                            || fired
                            || timed
                            || device
                            || handed
                            || kept
                            || here
                            || ((asked || switched) && resumes),
                        "{origin:?} started an agent for {subject:?}"
                    );
                    ensure!(!gone(subject) && m.agent_runs(subject), "an agent starts for nothing: {subject:?}");
                    // A session no task owns is gone on with only where it started, in a listed
                    // checkout, and only if nothing has it: not at work, held by no process.
                    if let Subject::Session { runner, id } = subject {
                        // As listed, else as read for the resume (the Tasks section closed).
                        let found = m.facts(runner, id).flatten();
                        let free = found.is_some_and(|s| !m.in_use(s) && Some(&s.cwd) == cwd.as_ref());
                        let listed =
                            cwd.as_ref().is_some_and(|cwd| m.repo_names().any(|(_, path)| sessions::below(cwd, path)));
                        ensure!(free && listed, "session {id} gone on with in {cwd:?}: at work, held, or outside");
                    }
                    // A task's session is never gone on with while a program of ours runs it in a pane:
                    // two writers on one transcript.
                    let link = subject.task().and_then(|id| m.tasks.get(id)).and_then(|task| task.session.as_ref());
                    if let Some(link) = link.filter(|_| resumes) {
                        let pane = m
                            .in_panes
                            .iter()
                            .any(|at| (&at.runner, &at.id) == (&link.runner, &link.id) && m.in_pane_live(at));
                        ensure!(!pane, "task {subject:?} resumed {} while a pane runs it", link.id);
                    }
                    let task = subject.task().unwrap_or_default();
                    let uuid = "8f14e45f-ceea-467f-a8d3-0242ac130003";
                    let command = match start {
                        agents::Start::New(launch) => launch.command(uuid, None, None),
                        agents::Start::Resume { runner, session, model, effort, .. } => {
                            agents::resume(*runner, session, model.as_deref(), effort.as_deref(), Vec::new())
                        }
                    };
                    ensure!(command.is_some(), "an agent that cannot be started is asked for: {start:?}");
                    // Its prompt is the task's title alone: nothing captured from a pane or an app
                    // (a title nobody typed is fixed words), and never the brief's text.
                    if let agents::Start::New(launch) = start {
                        let title = m.tasks.get(task).map(|task| task.title.as_str());
                        ensure!(title == Some(launch.title.as_str()), "task {task} starts with {:?}", launch.title);
                    }
                }
                Effect::ReadSession { runner, id, past } => {
                    // Read for a resume the user asks for now: a task's session, not listed, or for its
                    // turns (`past`: a done task opened again shows none).
                    let waits = m.awaiting.iter().any(|s| m.session_of(s) == Some((runner.clone(), id.clone())));
                    let listed = m.found.iter().any(|s| (&s.runner, &s.id) == (runner, id));
                    // Or at the first tick, for an agent that ran at quit (`resume_agents`).
                    let left = m
                        .resume_reads
                        .iter()
                        .any(|t| m.session_of(&Subject::Task(*t)) == Some((runner.clone(), id.clone())));
                    let ticked = origin == Origin::System && matches!(action, Action::Tick { .. }) && left;
                    // Or a device's message or new task, which starts that task's agent.
                    let asked = user
                        || (matches!(origin, Origin::Remote(_))
                            && matches!(action, Action::RemoteMessage { .. } | Action::RemoteTask { .. }))
                        || matches!(
                            action,
                            Action::AskBarRouted { .. }
                                | Action::AskBarConfirm
                                | Action::AskBarKey { enter: true, .. }
                                | Action::AskBarAnswer { send: true, .. }
                                | Action::AskTaskAnswer { send: true, .. }
                        );
                    ensure!(
                        (asked && waits && (!listed || (user && *past))) || ticked,
                        "{origin:?} read {runner} {id}: no resume waits on it"
                    );
                }
                // Asked by a recheck alone, of every runner.
                Effect::ReadModels { asked, runners } => ensure!(
                    matches!(action, Action::RecheckModels { .. })
                        && runners.len() == RunnerId::ALL.len()
                        && *asked == m.models_asked,
                    "{origin:?}'s {action:?} read the models of {runners:?}"
                ),
                Effect::StopAgent { task } => {
                    // Or a run's verdict, read by ottospace: it is done (`normal`, or an earlier run's
                    // alert speaks for it); or its `normal` clears an earlier run on its key.
                    let key = |t: TaskId| m.tasks.get(t).and_then(|t| Some(t.verdict.as_ref()?.incident_key.clone()));
                    let routine = |t: TaskId| m.tasks.get(t).and_then(|t| t.routine.as_ref().map(|r| r.to_lowercase()));
                    let cleared = |t: TaskId| match task {
                        Subject::Task(other) => {
                            let keyed = key(t).is_some_and(|k| !k.is_empty()) && key(*other) == key(t);
                            keyed && routine(*other).is_some() && routine(*other) == routine(t)
                        }
                        _ => false,
                    };
                    let normal = |text: &Option<String>| {
                        text.as_deref()
                            .and_then(crate::routines::Verdict::read)
                            .is_some_and(|v| v.level == crate::routines::Level::Normal)
                    };
                    let done = origin == Origin::System
                        && matches!(&action, Action::RoutineVerdict { task: t, text, .. } if Subject::Task(*t) == *task || (normal(text) && cleared(*t)));
                    // Or a handover the user picked and asked for, its handoff saved.
                    let handed =
                        handing_before.iter().any(|h| Some(h.task) == task.task() && h.armed && h.asked.is_some());
                    ensure!(
                        (user || done || handed) && m.agent_runs(task),
                        "{origin:?} stops the agent of {task:?}, or none runs"
                    );
                }
                // A model the user picked mid-turn, switched at its turn's end.
                Effect::AgentSetModel { task, model } if !user => {
                    let waited =
                        chats_before.iter().any(|c| c.subject == *task && c.model_next.as_ref() == Some(model));
                    ensure!(
                        waited && matches!(action, Action::AgentEvents { .. }) && m.agent_runs(task),
                        "{origin:?}'s {action:?} switched {task:?} to {model}: no pick waited"
                    );
                }
                // The limits are read by the clock alone, of an agent that runs.
                Effect::AgentReadLimits { task } => {
                    let clock = origin == Origin::System && matches!(action, Action::LimitsAsk { .. });
                    ensure!(clock && m.agent_runs(task), "{origin:?}'s {action:?} read {task:?}'s limits");
                }
                // A message, an answer or an interrupt is the user's, to the conversation shown.
                Effect::AgentSend { task, .. }
                | Effect::AgentSendWith { task, .. }
                | Effect::AgentAnswer { task, .. }
                | Effect::AgentAnswers { task, .. }
                | Effect::AgentInterrupt { task }
                | Effect::AgentSetModel { task, .. }
                | Effect::AgentSetPermission { task, .. } => {
                    // Whom the composer wrote to (a call's tab, or whose card shows); its members, at the
                    // mediator's while they work.
                    let to_all = matches!(action, Action::TalkSend)
                        && addressed_before
                            .as_ref()
                            .is_some_and(|to| *to == m.hosted(task) && m.everyone(to).is_some());
                    // A model or mode picked, or a stop, is the picked tab's agent's, also while another's card
                    // is docked (seed 243).
                    let picked = matches!(
                        action,
                        Action::TalkModel { .. }
                            | Action::TalkPermission { .. }
                            | Action::RowMenuChoose { .. }
                            | Action::TalkInterrupt
                    );
                    let to = match picked {
                        true => lane_before.as_ref() == Some(task),
                        false => [&addressed_before, &m.talk_addressed()].into_iter().flatten().any(|to| to == task),
                    };
                    // Or on its card in a city.
                    let city = matches!(action, Action::CityCard { .. })
                        && city_card_before.is_some_and(|card| Subject::Task(card.task) == *task);
                    let shown = to || to_all || city;
                    // Or Send on an agent's message to it, in its sender's conversation.
                    let decided = matches!(&action, Action::SessionSendDecide { draft, act: crate::chat_page::RowAct::Send }
                        if drafts_before.iter().find(|d| d.id == *draft).is_some_and(|d| d.given.to == *task));
                    // Or a device's answer to its card: the user's, on another screen.
                    // Or a device's message to its agent: sent now, or the next queued once it is idle.
                    // Or its stop of the turn, or its queue sent now.
                    let device = matches!(origin, Origin::Remote(grants) if grants.answer)
                        && matches!(&action, Action::RemoteAnswer { task: t, .. } | Action::RemoteMessage { task: t, .. } | Action::RemoteStop { task: t } | Action::RemoteSendNow { task: t } if Subject::Task(*t) == *task);
                    // Or Ask's message to it: the user's own words, or ↵ on the dispatcher's proposal.
                    let device = device || asks(task);
                    // Or its queue's next, a device's that waited for the start, now it has started, or
                    // for the turn, now it is over.
                    // Or the user's message that waited on the start (`Chat::queued`).
                    let queued = task.task().is_some_and(|id| queued_before.contains(&id));
                    let held = match &action {
                        Action::AgentStarted { task: t, .. } if t == task => {
                            queued || chats_before.iter().any(|c| c.subject == *task && c.queued.is_some())
                        }
                        Action::AgentEvents { task: t, .. } if t == task => queued,
                        _ => false,
                    };
                    // Or `continue`, the user's Resume after a limit, come due on ottospace's own clock.
                    let resumed = origin == Origin::System
                        && matches!(effect, Effect::AgentSend { text, .. } if text == "continue")
                        && matches!(action, Action::Tick { now } if chats_before.iter().any(|c| c.subject == *task && c.resume_at.is_some_and(|at| at <= now)));
                    ensure!(
                        (user && (shown || decided) || device || held || resumed) && m.agent_runs(task),
                        "{origin:?} reached {task:?}: not the user, or not shown"
                    );
                }
                // A side question: the user's ↵ in the btw of the conversation shown, whose runner takes one.
                Effect::AgentSideQuestion { task, id, .. } => {
                    // Or the user's Brief…: the new box waits for it.
                    if matches!(action, Action::RowMenuChoose { .. }) {
                        let waits = m.compose_brief.as_ref().is_some_and(|b| b.waits == Some(*id));
                        ensure!(user && waits && m.agent_runs(task), "{origin:?} asked {task:?} for a brief");
                        continue;
                    }
                    let shown = m.shown_chat().is_some_and(|chat| chat.subject == *task);
                    ensure!(
                        user && shown && matches!(action, Action::BtwAsk) && m.btw_offered(task),
                        "{origin:?}'s {action:?} asked side question {id} of {task:?}"
                    );
                    let open = m.shown_btw().is_some_and(|btw| btw.asking() == Some(*id));
                    ensure!(open, "side question {id} of {task:?} is not the one waiting");
                }
                Effect::AgentMoved { from, to } => {
                    let task = to.task().and_then(|id| m.tasks.get(id));
                    ensure!(matches!(from, Subject::Session { .. }) && task.is_some(), "{from:?} moved to {to:?}");
                    ensure!(
                        m.agent_runs(to) && !m.agent_runs(from),
                        "{from:?} moved to {to:?}, and it runs for neither"
                    );
                }
                // A check only for an app that has a new reason; a write on only after a check said
                // it was off; a write off only of what ottospace wrote on, once.
                Effect::AxModeCheck { pid, .. } => {
                    let now = m.ax_mode.app(*pid).map(|app| app.by);
                    ensure!(now == Some(By::Checking), "{action:?} checked {pid}, now {now:?}");
                    ensure!(!ax_before.iter().any(|app| app.pid == *pid), "{action:?} checked {pid} again");
                }
                Effect::AxModeWrite { pid, on: true, .. } => {
                    let was = ax_before.iter().find(|app| app.pid == *pid).map(|app| app.by);
                    ensure!(was == Some(By::Checking), "{action:?} wrote {pid} on, it was {was:?}");
                    ensure!(
                        matches!(action, Action::AxModeChecked { already: false, .. }),
                        "{action:?} wrote {pid} on"
                    );
                    ensure!(origin != Origin::Socket, "a client's {action:?} wrote {pid} on");
                }
                Effect::AxModeWrite { pid, on: false, .. } => {
                    let was = ax_before.iter().find(|app| app.pid == *pid);
                    ensure!(was.is_some_and(|app| app.ours()), "{action:?} wrote {pid} off, not Taloplex's: {was:?}");
                    ensure!(m.ax_mode.app(*pid).is_none(), "{action:?} wrote {pid} off and kept it");
                }
                Effect::PressApp { pane, path, role, at, .. } => {
                    // Only the user's own letter presses in another app, and only what was labelled.
                    ensure!(user, "{origin:?} pressed in an app: {path:?}");
                    ensure!(matches!(action, Action::SneakType { .. }), "{action:?} pressed in an app");
                    // A single keystroke, with nothing typed before it, never presses there.
                    let one = matches!(&action, Action::SneakType { text } if text.chars().count() == 1);
                    let fresh = typed_before.as_deref().is_none_or(str::is_empty);
                    ensure!(!(one && fresh), "a single keystroke pressed in an app: {path:?}");
                    let source = Source::App { pane: *pane, path: path.clone(), role: role.clone(), at: *at };
                    ensure!(labelled.contains(&format!("{source:?}")), "an element with no label is pressed: {path:?}");
                    let key = format!("{pane} {path:?} {role}");
                    ensure!(drawn_before.contains(&key), "a label drawn after its first letter pressed {key}");
                }
                // The armed routines' file: written for the user's arming, or a fire of ottospace's clock.
                // The arms are spent by ottospace's clock, or by the user's own start.
                Effect::SaveLaterArms { arms } => {
                    let fired = origin == Origin::System && matches!(action, Action::Tick { .. });
                    // Or any start of an armed task, which spends its arm.
                    let spent = arms.len() < later_before.len();
                    // What the user asked the dispatcher to start, over the limit: filed for room.
                    let asked = origin == Origin::System
                        && matches!(action, Action::AskRouted { .. })
                        && !m.room_lines().concat().is_empty();
                    ensure!(
                        fired || spent || asked || origin == Origin::User,
                        "{origin:?}'s {action:?} wrote the arms"
                    );
                    ensure!(*arms == m.later.arms, "{action:?} wrote arms the model does not hold");
                    // Only the user's own ↵ with a time on the clock arms one more, or Start on a machine at its limit.
                    let files = origin == Origin::User
                        && (matches!(
                            action,
                            Action::ComposeSubmit { .. } | Action::ComposeEnter | Action::ComposeThere
                        ) || (matches!(action, Action::RowMenuChoose { .. })
                            && m.room_lines().iter().skip(1).any(|line| !line.is_empty())));
                    ensure!(
                        arms.len() <= later_before.len() + usize::from(files || asked),
                        "{origin:?}'s {action:?} armed a task"
                    );
                }
                Effect::SaveRoutineArms { kept } => {
                    let armed = origin == Origin::User
                        && matches!(action, Action::RoutineArm { .. } | Action::RoutinesPause { .. });
                    let fired = origin == Origin::System && matches!(action, Action::Tick { .. });
                    // Or written back over a file something else wrote.
                    let back = origin != Origin::Socket && matches!(action, Action::RoutineArmsChanged);
                    // Or a routine's notes shown, seen: its arms and pause as they were.
                    let shown = matches!(
                        action,
                        Action::RoutineView { .. }
                            | Action::ViewerTab { .. }
                            | Action::ViewerKey { .. }
                            | Action::SetRoutineNotes { .. }
                    ) && (&kept.arms, kept.paused) == (&routines_before.0, routines_before.1);
                    ensure!(armed || fired || back || shown, "{origin:?}'s {action:?} wrote the armed routines");
                    ensure!(*kept == m.routines.kept(), "{action:?} wrote routines the model does not hold");
                }
                // A verdict is read for a routine run whose turn just ended, needing the user.
                Effect::RoutineVerdictRead { task } => {
                    let waits = m.tasks.get(*task).is_some_and(|t| t.routine.is_some() && t.state == State::NeedsYou);
                    ensure!(waits, "{action:?} read task {task}'s verdict");
                }
                // A report is opened by the user's ask alone, the one its run wrote.
                Effect::OpenReport { task, report } => {
                    let asked = origin == Origin::User
                        && matches!(action, Action::RoutineReport { .. } | Action::RoutineRunOpen { .. });
                    let wrote = m.tasks.get(*task).is_some_and(|t| t.routine.is_some() && t.report == Some(*report));
                    ensure!(asked && wrote, "{origin:?}'s {action:?} opened task {task}'s report");
                }
                // A process is stopped by the user's Take over alone, of a stray last read, once.
                Effect::StopStray { group, started } => {
                    let asked = origin == Origin::User && matches!(action, Action::StrayStop { .. });
                    let read = strays_before.iter().any(|s| (s.group, s.started) == (*group, *started));
                    ensure!(asked && read, "{origin:?}'s {action:?} stopped group {group}");
                }
                // The hidden sessions' own file: written only for a hide or an unhide.
                Effect::SaveHiddenSessions { hidden } => {
                    // Or a read that ended a hide (it worked and asked again): the read decides, as
                    // the hide's own rule says, whoever sent it (no request of a client is a read).
                    let asked = matches!(action, Action::SessionHide { .. } | Action::SessionUnhide { .. });
                    let read = matches!(
                        action,
                        Action::SetSessions { .. } | Action::SessionsInPanes { .. } | Action::Tick { .. }
                    );
                    ensure!(asked || read, "{action:?} wrote the hidden sessions");
                    ensure!(hidden.len() <= sessions::MAX_HIDDEN, "{} hidden sessions kept", hidden.len());
                    // A hide takes the card off the list in that step.
                    if let Action::SessionHide { runner, id } = &action {
                        let shown = m.drawn_cards().iter().any(|c| (&c.row.runner, &c.row.id) == (runner, id));
                        ensure!(!shown, "{action:?} left its card on the list");
                    }
                }
                // The folder picker and a clone: only the user's choice; a cancel, only of the clone on its way.
                Effect::PickRepoFolder => {
                    ensure!(
                        user && matches!(action, Action::RepoPickFolder | Action::RowMenuChoose { .. }),
                        "{origin:?}'s {action:?} picks a folder"
                    )
                }
                // A routine's file to the Trash: only the user's yes to "Delete this routine?".
                Effect::TrashRoutine { .. } => {
                    ensure!(user && matches!(action, Action::QuitConfirm), "{origin:?}'s {action:?} trashed a routine")
                }
                Effect::Clone { remote, staging, dest, .. } => {
                    ensure!(user && matches!(action, Action::CloneChoose { .. }), "{origin:?}'s {action:?} cloned");
                    let dir = m.repo_dirs.clone.as_deref().unwrap_or("");
                    let inside = crate::clone::destination(dir, &remote.name).as_deref() == Some(dest.as_str());
                    ensure!(inside, "cloned {remote:?} into {dest}, not one name inside {dir}");
                    let beside = crate::clone::staging(dir, &remote.name).as_deref() == Some(staging.as_str());
                    ensure!(beside, "staged {remote:?} in {staging}, not beside {dest}");
                    ensure!(m.cloning.as_ref().is_some_and(|job| job.dest == *dest), "a clone with no job");
                }
                // Chrome is read only on the user's open, profile choice or Import; a profile is
                // written only with the rows the shell read, into a web pane.
                Effect::CookieSources { .. } => {
                    // Its ⋯ item too (`RowMenuChoose`).
                    let asked = matches!(
                        action,
                        Action::CookieImportOpen { .. }
                            | Action::CookieImportSource { .. }
                            | Action::RowMenuChoose { .. }
                    );
                    ensure!(user && asked, "{origin:?}'s {action:?} listed Chrome");
                }
                Effect::CookieRead { sites, .. } => {
                    ensure!(user && matches!(action, Action::CookieImportGo), "{origin:?}'s {action:?} read Chrome");
                    let ticked = m.cookie_import.as_ref().is_some_and(|d| sites.iter().eq(d.ticked.iter()));
                    ensure!(ticked && !sites.is_empty(), "read {sites:?}, not the ticked sites");
                }
                // Chrome's copy goes whenever an import ends, whoever ended it.
                Effect::CookieImportEnd => {
                    // Or opened again: the old import ends, a new one lists.
                    let again = import_before
                        && matches!(action, Action::CookieImportOpen { .. })
                        && m.cookie_import.as_ref().is_some_and(|d| d.stage == crate::cookie_import::Stage::Listing);
                    ensure!(
                        m.cookie_import.is_none() || again,
                        "{action:?} dropped Chrome's copy with the dialog open"
                    );
                }
                // Only the user's Save widens what agents may do, and only to what the dialog showed.
                Effect::SaveProfileRule { profile, change } => {
                    let shown = rules_before.as_ref().is_some_and(|d| (&d.profile, &d.change()) == (profile, change));
                    let saved = user && matches!(action, Action::ProfileRulesSave) && shown;
                    ensure!(saved, "{origin:?}'s {action:?} wrote a profile's rule {change:?}");
                }
                // The microphone opens at the user's own ↵ alone, never beside dictation's.
                Effect::SpeechCompare(crate::speech_compare::Do::Record { .. }) => {
                    let asked = matches!(action, Action::SpeechCompare(crate::speech_compare::Act::Talk { .. }));
                    ensure!(user && asked && m.dictation.is_none(), "{origin:?}'s {action:?} opened the microphone");
                }
                Effect::SpeechCompare(_) => {}
                Effect::CookieWrite { pane, .. } => {
                    let rows = origin != Origin::Socket && matches!(action, Action::CookieImportRows { .. });
                    ensure!(rows, "{origin:?}'s {action:?} wrote cookies");
                    let web = m.pane(*pane).is_some_and(|p| matches!(p.kind, Kind::Web { .. }));
                    ensure!(web, "wrote cookies for pane {pane}, no web pane");
                }
                Effect::CloneCancel { id } => {
                    ensure!(user && matches!(action, Action::CloneClose { cancel: true }), "{origin:?} cancelled {id}");
                }
                // Its pane may have closed; the shell asks `web_paints` (`check_page_uses`).
                Effect::WebPaints { .. } => {}
                // A recording starts for a client's ask, of the task's own terminal; one that ends is gone.
                Effect::PaneRecord { pane, task } => {
                    let held = m.recordings.get(pane).map(|r| r.task);
                    // At the clock's very end its cap is now: ended as it starts.
                    let held = held == Some(*task) || (held.is_none() && m.now == u64::MAX);
                    ensure!(origin != Origin::System && held, "{origin:?}'s {action:?} recorded {pane}");
                }
                // A site is let onto this Mac, blocked or forgotten by the user alone.
                Effect::LocalAnswer { answer, .. } => {
                    let theirs = user && matches!(action, Action::LocalAnswer { .. });
                    ensure!(theirs || *answer == LocalAnswer::NotNow, "{origin:?}'s {action:?} answered {answer:?}");
                }
                Effect::LocalForget { .. } => ensure!(user, "{origin:?}'s {action:?} forgot a site's answer"),
                Effect::PaneRecordEnd { pane, task, why } => {
                    ensure!(!m.recordings.contains_key(pane), "{action:?} ended {pane}'s recording, still held");
                    // An agent ends its own task's alone.
                    let own = matches!(action, Action::PaneRecordStop { task: Some(by), .. } if by == *task);
                    ensure!(
                        *why != crate::model::pane_record::Stopped::Agent || own,
                        "{action:?} ended task {task}'s recording"
                    );
                }
                // What is written is what is held.
                Effect::SaveEvidence { task, kept, .. } => {
                    let held: Vec<_> = m.evidence.of(*task).cloned().collect();
                    ensure!(*kept == held, "{action:?} wrote {kept:?}, not what is held");
                }
                // A task with evidence is checked; a piece opens on the user's click: on its brief, or its row's.
                Effect::CheckEvidence { task, .. } => {
                    ensure!(m.evidence.of(*task).next().is_some(), "{action:?} checked {task}, which has no evidence");
                }
                Effect::OpenEvidence { task, n } => {
                    let shown = m.evidence.statuses(*task).is_some_and(|p| crate::evidence::on_brief(&p, *n));
                    let row = matches!(action, Action::EvidenceOpen { .. }) && m.evidence.of(*task).any(|p| p.n == *n);
                    ensure!(user && (shown || row), "{origin:?}'s {action:?} opened {task}'s {n}, not on its brief");
                }
                // Only the user's ↵ in the focus editor writes the week's focus; and it is what is held.
                Effect::SaveFocus { kept } => {
                    let acts = user && matches!(action, Action::FocusEditSave { .. });
                    ensure!(acts && *kept == m.focus.kept(), "{origin:?}'s {action:?} wrote focus.json");
                }
                Effect::SaveTheme { theme, light } => {
                    // The user's choice in Color Theme….
                    let chose = user && matches!(action, Action::PaletteChoose { .. });
                    ensure!(chose && *light == m.system_light(), "{origin:?}'s {action:?} wrote the theme {theme:?}");
                }
                // Only the user's Set it on a setting's row writes a setting: the proposal of the revision it names, as it was.
                Effect::WriteSetting { key, value } => {
                    let named = match &action {
                        Action::SettingAccept { revision } => setting_before.iter().find(|p| p.revision == *revision),
                        _ => None,
                    };
                    let same = named.is_some_and(|p| (&p.key, &p.value) == (key, value));
                    // Or the user's pick in an agent's ⋯: every colour held, by name.
                    let colours = || {
                        let names = crate::theme::IDENTITY_NAMES;
                        let held =
                            m.agent_colours.iter().map(|(k, c)| (k.clone(), serde_json::json!(names[usize::from(*c)])));
                        serde_json::Value::Object(held.collect()).to_string()
                    };
                    let picked = matches!(action, Action::RowMenuChoose { .. })
                        && agent_menu_before
                        && key == "agent_colors"
                        && *value == colours();
                    // Or their yes to what they asked Ask to change.
                    let ask = matches!(
                        action,
                        Action::AskBarAnswer { send: true, .. } | Action::AskTaskAnswer { send: true, .. }
                    ) && super::super::ask_here::settable().any(|known| known == key);
                    ensure!(
                        user && (same || picked || ask),
                        "{origin:?}'s {action:?} wrote {key} = {value}, not the revision shown"
                    );
                }
                Effect::SaveProjects { kept } => {
                    // What the model holds, after the user's drop or an open.
                    let acts = matches!(action, Action::ReorderDrop | Action::ProjectOpen { .. } | Action::ListChoose { .. })
                            // Ask's Open of the idea it kept.
                            || matches!(action, Action::AskBarOffer { offer: super::super::ask_bar::Offer::Open, .. });
                    ensure!(
                        acts && *kept == m.projects.kept(),
                        "{origin:?}'s {action:?} wrote projects.json: {kept:?}"
                    );
                }
                Effect::SaveRepos { dirs } => {
                    // Only the user adds, removes, moves or pins, or the end of a clone the user's ↵
                    // started: what is written is what the list holds.
                    let cloned = matches!(action, Action::CloneDone { .. }) && origin == Origin::System;
                    ensure!((user || cloned) && !m.repo_dirs.fixed, "{origin:?} wrote the settings: {dirs:?}");
                    let acts = matches!(
                        action,
                        Action::RepoAdd { .. }
                            | Action::RepoRemove { .. }
                            | Action::QuitConfirm
                            | Action::ReorderDrop
                            | Action::CloneDone { .. }
                    );
                    ensure!(acts, "{action:?} wrote the Repos list");
                    ensure!(*dirs == m.repo_dirs.dirs, "written {dirs:?}, held {:?}", m.repo_dirs.dirs);
                    ensure!(dirs.len() <= MAX_DIRS, "more repositories than the settings may name");
                }
                // A worktree is the user's own ↵ in its field, or on a new task with the box's choice
                // (a new branch, and the task waits for it): a branch git takes, in a folder of `root`.
                Effect::AddWorktree { repo, branch, path, root, fresh, .. } => {
                    let field = !fresh && matches!(action, Action::MarkSubmit);
                    let boxed = *fresh
                        && matches!(
                            action,
                            Action::ComposeSubmit { open: true }
                                | Action::ComposeEnter
                                | Action::ComposeThere
                                | Action::BugSend { .. }
                        )
                        && m.making.iter().any(|w| w.asked == *path && !task_ids.contains(&w.task));
                    // Or Undo of a Done that removed the task's own: back on its branch.
                    // Or Undo, or a done task opened again, adding back the task's own worktree its Done removed.
                    // (Also git's answer to an Undo's removal: added back once removed.)
                    let undone = !fresh && origin != Origin::Socket && m.finish.readding.contains(path);
                    // A bug report's is of the repository it names, and only it.
                    let bugs = matches!(action, Action::BugSend { .. });
                    ensure!(!bugs || m.bug_repo.as_ref() == Some(repo), "a bug report made a worktree of {repo}");
                    // Or the user's start of a bug report saved for later: of the repository it was filed in.
                    let saved = *fresh
                        && !bugs
                        && m.making.iter().any(|w| w.asked == *path && w.bug && task_ids.contains(&w.task));
                    // Or a call's member's, its call at work: begun by the user's start, or its host's worktree made.
                    let member = |id: TaskId| m.tasks.host(id) != id && m.call_waits(m.tasks.host(id));
                    let called = *fresh
                        && origin != Origin::Socket
                        && m.making.iter().any(|w| w.asked == *path && w.from.is_some() && member(w.task));
                    // Or a start of a task a new worktree was chosen for: the user's, a device's or its time's.
                    let chosen = *fresh
                        && origin != Origin::Socket
                        && m.making.iter().any(|w| {
                            w.asked == *path && !w.bug && m.tasks.get(w.task).is_some_and(|task| task.fresh.is_some())
                        });
                    ensure!(
                        (user && (field || boxed || saved)) || chosen || undone || called,
                        "{origin:?}'s {action:?} made a worktree"
                    );
                    ensure!(crate::repos::check_branch(branch).is_ok(), "a worktree on {branch:?}");
                    ensure!(
                        bugs || saved || m.repos.iter().any(|r| r.path == *repo),
                        "a worktree of {repo:?}, not listed"
                    );
                    ensure!(crate::repos::in_worktrees(path, root), "a worktree at {path:?}, outside {root:?}");
                    ensure!(m.repo_dirs.worktrees.as_ref() == Some(root), "a worktree in {root:?}, not the setting's");
                }
                // An image's file goes only once nothing holds it, and only a name the shell made.
                Effect::ImagesDrop { images } => {
                    for image in images {
                        ensure!(
                            crate::tasks::Pasted::new(image.id(), image.kind())
                                .is_some_and(|made| made.file() == image.file()),
                            "dropped {image:?}"
                        );
                        ensure!(!m.images_held.contains(image), "{action:?} dropped {image:?}, still held");
                    }
                }
                Effect::Notice { text } => {
                    // Or why the Design the user opened could not, once the shell knows (seed 3122).
                    let shut = origin != Origin::Socket
                        && matches!(
                            &action,
                            Action::DesignSaid { news: super::super::design::DesignNews::Shut { .. }, .. }
                        );
                    // Or why the user's save failed (seed 805).
                    let failed = origin != Origin::Socket
                        && matches!(&action, Action::ViewerSaved { saved: crate::caret::Saved::Failed { .. }, .. });
                    // Or that the user's dictation, its mic closed, heard nothing (seed 1240).
                    let unheard = origin != Origin::Socket
                        && matches!(&action, Action::DictateClosed { .. })
                        && text == crate::dictation::NOTHING_HEARD;
                    ensure!(
                        (user || answered || shut || failed || unheard) && !text.is_empty(),
                        "{origin:?} is told {text:?}"
                    )
                }
                // Only a window that did not come in time, by a tick.
                // Or why the ask itself failed, as the shell said it.
                Effect::Failed { text } => {
                    let late = waited.as_ref().map(|wait| crate::new_window::late(&wait.app));
                    let tick = matches!(action, Action::Tick { .. }) && late.as_ref() == Some(text);
                    let failed = matches!(&action, Action::NewWindowFailed { text: why } if why == text);
                    // The shell found the transcript's mic stopped, while it heard the mic.
                    let mic_lost = origin == Origin::System
                        && matches!(&action, Action::ListenMicLost { id, .. } if mic_before.as_ref() == Some(id));
                    // The user's Fetch stack failed.
                    let fetched =
                        origin != Origin::Socket && matches!(&action, Action::StackFetched { why: Some(_), .. });
                    ensure!(
                        mic_lost || fetched || ((tick || failed) && waited.is_some() && m.new_window.is_none()),
                        "{action:?} said {text:?}"
                    )
                }
                Effect::NewWindow { app, .. } => {
                    let waits = m.new_window.as_ref().is_some_and(|wait| wait.app == *app);
                    ensure!(
                        matches!(action, Action::PickerChoose { .. }) && waits,
                        "{action:?} asked {app:?} for a window"
                    )
                }
                // Only an owned pane's window closes, with its pane.
                Effect::CloseWindow { pane, window } => {
                    let was = owned_before.contains(&(*pane, *window));
                    ensure!(was && m.pane(*pane).is_none(), "{action:?} closed window {window} of pane {pane}")
                }
                Effect::NoticeDismissed { kind } => {
                    let up = origin == Origin::System && kind.lasts().is_some();
                    ensure!(user || up, "{origin:?} dismissed a notice")
                }
                // Only the user's Done (or git's late answer to one) removes a worktree: its task's own, listed, never a checkout.
                // The user's Yes to "Delete this worktree?": the linked one it named, listed, nothing in it.
                Effect::RemoveWorktree { task: None, repo, path, force, .. } => {
                    ensure!(!force, "{origin:?}'s {action:?} forced the delete of {path}");
                    let yes = user && matches!(action, Action::QuitConfirm) && delete_asked.as_ref() == Some(path);
                    let linked = m.linked_worktree(path).is_some_and(|(of, _)| of.path == *repo);
                    let free = m.worktree_busy(path).is_none()
                        && !deleting_before.iter().any(|d| d.path == *path)
                        && m.removing(path).is_none();
                    ensure!(yes && linked && free && repo != path, "{origin:?}'s {action:?} deleted {path}");
                }
                // Only the user locks or unlocks, a listed linked worktree not so already.
                Effect::LockWorktree { repo, path, lock } => {
                    let linked = m.linked_worktree(path).is_some_and(|(of, w)| of.path == *repo && w.locked != *lock);
                    ensure!(user && linked, "{origin:?}'s {action:?} locked {path}: {lock}");
                }
                Effect::RemoveWorktree { task: Some(task), repo, path, branch: on, force } => {
                    let made = m.tasks.get(*task).and_then(|t| t.made.as_ref());
                    // In the worktrees folder the setting names, whatever the record says.
                    let inside = |made: &tasks::Made| {
                        m.repo_dirs.worktrees.as_ref().is_some_and(|root| {
                            crate::repos::in_worktrees(&made.asked, root)
                                && crate::repos::in_worktrees(&made.path, root)
                        })
                    };
                    let own = made.is_some_and(|made| made.path == *path && inside(made));
                    let listed = m.repos.iter().any(|r| r.path == *repo && r.worktrees.iter().any(|w| w.path == *path));
                    // Done as asked, or its yes to "Done, and close its workspace?".
                    // A member's goes with its task's, or once its call's rounds are over.
                    let host = m.tasks.host(*task);
                    let done = user
                        && (matches!(action, Action::TaskDone { id } | Action::TaskDoneAsked { id, .. } if id == host)
                            || (matches!(action, Action::QuitConfirm) && done_asked == Some(host)));
                    let through = host != *task
                        && m.tasks
                            .get(host)
                            .and_then(|t| t.board.as_ref())
                            .is_some_and(|call| matches!(call.phase, Phase::Closing | Phase::Answer));
                    // The user's yes to "Remove this worktree?" alone forces it, its changes with it.
                    let discards = user && matches!(action, Action::QuitConfirm) && discard_asked == Some(*task);
                    // Only on its task's own branch.
                    let branch = made.map(|made| made.branch.clone());
                    ensure!(
                        *force == discards && *on == branch,
                        "{origin:?}'s {action:?} removed {path} on {on:?}, force {force}"
                    );
                    let done = done || discards;
                    // Or Done while git made it: removed once made.
                    let late = origin == Origin::System
                        && matches!(&action, Action::WorktreeAdded { asked, fresh: true, .. }
                            if making_before.iter().any(|w| w.task == *task && w.asked == *asked));
                    // A member's Done stopped: once its agent is gone, never under it.
                    let left = host != *task && m.tasks.get(host).is_some_and(|t| t.state == State::Done);
                    let under = host != *task && m.agent_runs(&Subject::Task(*task));
                    // Never one the user's delete has at git.
                    let theirs = deleting_before.iter().any(|d| d.path == *path);
                    ensure!(
                        (done || late || through || left) && own && listed && repo != path && !theirs && !under,
                        "{origin:?}'s {action:?} removed {path}"
                    );
                }
                // The seal plays for the user's own Done, of a task now done and put away.
                Effect::Seal { task, .. } => {
                    let sealed = m.tasks.get(*task).is_some_and(|t| t.state == State::Done) && m.put_away(*task);
                    ensure!(
                        user && matches!(
                            action,
                            Action::TaskDone { .. } | Action::TaskDoneAsked { .. } | Action::QuitConfirm
                        ) && sealed,
                        "{origin:?}'s {action:?} sealed {task}"
                    )
                }
                Effect::Told { text } => {
                    let cloned = origin != Origin::Socket && matches!(action, Action::CloneDone { .. });
                    let back = origin != Origin::Socket && matches!(action, Action::ViewerRecovered { .. });
                    // A program the user ran waits for them, its file opened out of their way.
                    let waits = |step: &_| matches!(step, crate::model::program_edit::Step::Ask { .. });
                    let back = back || matches!(&action, Action::ProgramEdit { wait: step } if waits(step));
                    // Where an ask is kept, and what its answer did there.
                    let asked = (user
                        && matches!(
                            action,
                            Action::SayToggle { .. } | Action::AskTaskAnswer { .. }
                        ))
                        // A proposal left alone goes to Needs you, by a tick (seed 262).
                        || matches!(action, Action::Tick { .. })
                        // The answer: refused only from a client (`ask_bar_refusal`).
                        || (origin != Origin::Socket
                            && matches!(
                                action,
                                Action::AskBarRouted { .. }
                                    | Action::AskRouted { .. }
                                    | Action::AskIdeaFiled { .. }
                                    | Action::AskTodoWritten { .. }
                            ));
                    ensure!(
                        (user
                            && matches!(
                                action,
                                Action::RepoRemove { .. }
                                    | Action::QuitConfirm
                                    | Action::LocalForget { .. }
                                    | Action::TaskAwait { .. }
                                    | Action::RowDismiss { .. }
                                    | Action::RowMenuChoose { .. }
                            ))
                            || answered
                            || cloned
                            || back
                            || asked
                            || signs_in(&action, origin)
                            // Or the app the user made waits in its section.
                            || matches!(action, Action::ModelsRead { .. } | Action::AppletMade { .. }),
                        "{origin:?} is told {text:?}"
                    )
                }
                // The settings file is the user's.
                Effect::SaveTasksView { view } => {
                    ensure!(user && m.tasks_view == *view, "{origin:?} wrote tasks_view {view:?}")
                }
                Effect::SaveCityLayers { layers } => {
                    let pick = |a: Option<&Action>| matches!(a, Some(Action::CityLayers { .. }));
                    let picked = pick(Some(&action)) || pick(menu_chose.as_ref());
                    ensure!(user && picked && m.city_layers == *layers, "{origin:?}'s {action:?} wrote {layers:?}")
                }
                Effect::SaveAwake { mode, unlocked } => {
                    let held = m.awake.mode.saved() == *mode && m.awake.unlocked == *unlocked;
                    // Its own action, or a row of the ☕ menu that stands for one.
                    let pick =
                        |a: Option<&Action>| matches!(a, Some(Action::Awake { .. } | Action::AwakeUnlocked { .. }));
                    let picked = pick(Some(&action)) || pick(menu_chose.as_ref());
                    ensure!(user && picked && held, "{origin:?}'s {action:?} wrote awake {mode:?}")
                }
                Effect::SaveCallMode { mode } => {
                    let pick = |a: Option<&Action>| matches!(a, Some(Action::CallMode { .. }));
                    let picked = pick(Some(&action)) || pick(menu_chose.as_ref());
                    let held = m.call_mode.mode.saved() == *mode;
                    ensure!(user && picked && held, "{origin:?}'s {action:?} wrote call mode {mode:?}")
                }
                // The system is asked by the user's key, once a prompt: never by a client's.
                Effect::CurtainAsk { .. } => ensure!(
                    user && matches!(action, Action::CurtainStir { .. }) && m.curtain.is_some_and(|c| c.asking),
                    "{origin:?}'s {action:?} asked to lift the Curtain"
                ),
                Effect::LanguagePlace { .. } => {
                    ensure!(m.features.on(Feature::Language), "{action:?} placed a file, the flag off")
                }
                Effect::LanguageAsk { repo, .. } => {
                    ensure!(m.language_on(repo), "{action:?} asked a server of {repo}, not turned on")
                }
                // A repository is turned on by the user's own word, and asked of only then.
                Effect::SaveLanguageRepo { .. } => ensure!(
                    user && matches!(action, Action::Language(_) | Action::ViewerKey { .. }),
                    "{origin:?}'s {action:?} wrote language_repos"
                ),
                // Only the user's level from the apps' menu.
                Effect::SaveDesktopGrant { .. } => ensure!(
                    user && matches!(action, Action::RowMenuChoose { .. } | Action::DesktopGrant { .. }),
                    "{origin:?}'s {action:?} wrote desktop_grants"
                ),
                // Said once, as the Curtain is drawn with its note.
                Effect::SaveRailApps { apps } => ensure!(
                    origin == Origin::User && apps == m.side_rail_apps(),
                    "{origin:?}'s {action:?} wrote rail_apps"
                ),
                Effect::SaveRailReading { .. } => ensure!(origin == Origin::User, "{origin:?} wrote rail_tree"),
                Effect::Surge { .. } => ensure!(origin == Origin::User, "{origin:?} lit windows"),
                Effect::SaveWindowLayouts { .. } => ensure!(origin == Origin::User, "{origin:?} wrote window_layouts"),
                Effect::SaveCurtainNoted => ensure!(
                    user && matches!(action, Action::CurtainDraw { .. }) && m.curtain.is_some_and(|c| c.note),
                    "{origin:?}'s {action:?} wrote curtain_noted"
                ),
                // Its wink plays only as the system's yes lifts it.
                Effect::CurtainLift { .. } => ensure!(
                    origin == Origin::System
                        && matches!(action, Action::CurtainAnswer { ok: true, .. })
                        && m.curtain.is_none(),
                    "{origin:?}'s {action:?} played the Curtain's lift"
                ),
                // Brought back in front only by the system: another app came forward, or macOS's no.
                Effect::CurtainFront => ensure!(
                    origin == Origin::System
                        && matches!(action, Action::CurtainFrontLost | Action::CurtainAnswer { ok: false, .. })
                        && m.curtain.is_some_and(|c| !c.asking),
                    "{origin:?}'s {action:?} brought Taloplex in front"
                ),
                // A hold is the model's judgement, said once at its change.
                Effect::KeepAwake { hold } => ensure!(m.awake.held == *hold, "{origin:?}'s {action:?} held {hold:?}"),
                // The box's ✎ asks the shell for a capture: the user's alone, as the capture key is.
                Effect::PenStart => {
                    ensure!(
                        user && m.compose_pen
                            && matches!(
                                action,
                                Action::ComposePen
                                    | Action::ComposeAccept { .. }
                                    | Action::ComposeComplete
                                    | Action::ComposeEnter
                                    | Action::ComposeThere
                                    | Action::ComposeSubmit { .. }
                            ),
                        "{origin:?}'s {action:?} started the pen"
                    )
                }
                // So is the file panel, from the box's + menu.
                Effect::ComposeFiles => ensure!(user, "{origin:?}'s {action:?} opened the file panel"),
                // Only the user's check of a network writes the interfaces, one changed from those held.
                Effect::SaveWorkersInterfaces { interfaces } => {
                    let one = interfaces.len().abs_diff(m.workers_reach.interfaces.len()) == 1;
                    ensure!(
                        user && matches!(action, Action::MachinesReach { .. }) && one,
                        "{origin:?}'s {action:?} wrote workers.interfaces {interfaces:?}"
                    )
                }
                Effect::SaveDefaultAgent { agent } => {
                    let held = m.default_agent.as_deref() == Some(agent.as_str());
                    ensure!(
                        user && matches!(action, Action::ComposeDefault) && held,
                        "{origin:?} wrote default_agent {agent:?}"
                    )
                }
                Effect::Run { command } => {
                    ensure!(user && matches!(action, Action::PaletteChoose { .. }), "{command:?} run by {action:?}")
                }
                // Files are listed only for the user's go-to, in a listed checkout.
                // An explorer's folder, while it waits for it: never outside an explorer pane.
                Effect::ListDir { pane, root, dir } => {
                    let open = matches!(m.pane(*pane).map(|p| &p.kind), Some(Kind::Explorer { root: r }) if r == root);
                    let reading = m
                        .explorer(*pane)
                        .is_some_and(|e| e.listings.get(dir) == Some(&crate::explorer::Listing::Reading));
                    ensure!(
                        open && reading && dir.split('/').all(|p| p.is_empty() || crate::explorer::listable(p)),
                        "{action:?} listed {dir:?} of {pane}"
                    );
                }
                Effect::ExplorerMarks { pane, root } => {
                    let open = matches!(m.pane(*pane).map(|p| &p.kind), Some(Kind::Explorer { root: r }) if r == root);
                    ensure!(open, "{action:?} asked marks of {pane}");
                }
                // Finder shows a file, and the browser a page, only for the user's own menu.
                Effect::Reveal { .. } | Effect::OpenFileInBrowser { .. } => {
                    let acts = matches!(action, Action::RowMenuChoose { .. } | Action::WebPopOut { .. });
                    ensure!(user && acts, "{origin:?}'s {action:?} revealed")
                }
                Effect::ListFiles { folder } => {
                    let goto = matches!(action, Action::PaletteGoTo | Action::GoToDrill | Action::FieldEdit { .. });
                    ensure!(user && goto && m.repo_listed(folder), "{origin:?}'s {action:?} listed {folder:?}")
                }
                // A listed repository's branches, only while the box's where list is open on it.
                Effect::ReadBranches { repo } => {
                    ensure!(
                        m.compose.is_some() && m.branches.as_ref().is_some_and(|(of, _)| of == repo),
                        "read {repo}"
                    );
                    ensure!(m.repos.iter().any(|r| r.path == *repo), "branches of {repo}, not listed");
                }
                // The list is read again only for a folder an agent's session moved into, and a while after.
                Effect::ReadRepos => {
                    // A tick is anyone's: the retry is for the folder the session said.
                    let reads = match action {
                        Action::SessionWork { cwd: Some(_), .. } => origin != Origin::Socket,
                        Action::Tick { .. } => true,
                        // And once git removed the worktree a Done asked it to.
                        Action::WorktreeRemoved { kept: None, .. } => origin != Origin::Socket,
                        _ => false,
                    };
                    ensure!(reads, "{origin:?}'s {action:?} asked for the Repos list");
                }
                // Only the user starts fresh; after that the layout is never told to the shell.
                Effect::ForgetLayout => {
                    ensure!(user && matches!(action, Action::StartFresh), "{origin:?} forgot the layout: {action:?}");
                    ensure!(!m.layout_kept, "the layout is forgotten and still kept");
                }
                // An alert comes with time passing, of an event that runs.
                Effect::MeetingAlert { started, .. } => {
                    ensure!(matches!(action, Action::Tick { .. }) && *started <= m.now, "an alert by {action:?}")
                }
                Effect::OpenLink { .. } => {}
                // The network is reached again only by the user's Retry, with a feed set.
                Effect::CalendarRetry => {
                    ensure!(user && matches!(action, Action::CalendarRetry), "{origin:?}'s {action:?} fetched");
                    ensure!(m.calendar.on, "a retry with no feed");
                }
                // A pull request opens by the user's click alone, and only a plain GitHub link.
                Effect::OpenPr { url } => {
                    ensure!(
                        user && matches!(action, Action::PrOpen { .. } | Action::CityPrOpen { .. }),
                        "{origin:?}'s {action:?} opened {url}"
                    );
                    ensure!(crate::prs::openable(url), "{url} is opened");
                }
                // A web pane goes where the user typed, a web page or a file; steps by the user's ‹ › ↻ alone.
                Effect::WebLoad { pane, url } => {
                    ensure!(user && matches!(action, Action::MarkSubmit), "{origin:?}'s {action:?} loaded {url}");
                    let web = crate::model::web::page_url(url).as_deref() == Some(url.as_str());
                    ensure!(web, "{url} is loaded in pane {pane}");
                }
                // Or an `OpenPage` of the file it shows, reloaded.
                Effect::WebGo { pane, step, .. } => {
                    let again = *step == crate::model::web::WebStep::Reload
                        && matches!(&action, Action::OpenPage { path, .. } if matches!(m.pane(*pane).map(|p| &p.kind),
                            Some(Kind::Web { url, .. }) if crate::model::web::file_path(url).as_ref() == Some(path)));
                    ensure!(
                        user && matches!(action, Action::WebStep { .. }) || again,
                        "{origin:?}'s {action:?} stepped {pane}"
                    );
                    let web = matches!(m.pane(*pane).map(|p| &p.kind), Some(Kind::Web { .. }));
                    ensure!(web, "pane {pane}, no web pane, stepped");
                }
                // An app is made by the user's words or file alone.
                Effect::AppletMake { .. } => ensure!(user, "{origin:?}'s {action:?} makes an app"),
                // A design's jobs are for an app's pane, there unless Design ends.
                Effect::Design { job, .. } => {
                    use crate::model::design::DesignJob;
                    ensure!(
                        m.design.is_some() || *job == DesignJob::Close,
                        "{origin:?}'s {action:?}: {job:?}, not in Design"
                    );
                }
                // A page of ours opens again by the user's Reload alone, never after the WebRTC stop.
                Effect::PageReload { pane } => {
                    let reloads = matches!(action, Action::PageReload { stop, .. } if stop.reloads());
                    ensure!(user && reloads, "{origin:?}'s {action:?} reloaded {pane:?}");
                    let ours = pane.is_none_or(|id| {
                        matches!(m.pane(id).map(|p| &p.kind), Some(Kind::Page { .. } | Kind::Conversation { .. }))
                    });
                    ensure!(ours, "pane {pane:?}, no page of ours, reloaded");
                }
                // A terminal's link opens by the user's ⌘-click alone, and only a web page.
                Effect::OpenWeb { url } => {
                    let popped = user && matches!(action, Action::WebPopOut { .. });
                    // A brief's link: the user's click on one it kept, checked.
                    let briefed = user
                        && matches!(&action, Action::Brief { id, does: crate::summary::Act::Open { n, .. } } if m.brief_link(*id, *n).as_ref() == Some(url));
                    // A sign-in the user opened: GitHub's own page.
                    let signs = signs_in(&action, origin) && url == crate::hosts::DEVICE_PAGE;
                    ensure!(link || popped || briefed || signs, "{origin:?}'s {action:?} opened {url}");
                    let web = matches!(crate::links::target(url, None), Some(crate::links::Target::Web(_)));
                    ensure!(web, "{url} is opened");
                }
                // The settings file is the user's: only their choice in Features… writes a flag.
                Effect::SaveFeature { feature, on } => {
                    let listed = listed_flags.iter().any(|(f, was)| f == feature && was != on);
                    ensure!(user && listed, "{origin:?}'s {action:?} wrote the flag {feature:?} {on}")
                }
                Effect::Yanked { .. } => ensure!(user, "{origin:?}'s {action:?} yanked"),
                // A program's text reaches the clipboard only by the user's answer, or a pane they
                // let copy always; never one past the cap.
                Effect::CopyText { text } => {
                    // An explorer row's Copy path: the user's menu.
                    let answered = user && matches!(action, Action::CopyAnswer { .. } | Action::RowMenuChoose { .. });
                    let always = matches!(action, Action::CopyAsked { pane, .. } if m.copy_always.contains(&pane));
                    // A brief: the user's Copy, its links only those it keeps checked.
                    let briefed = user
                        && matches!(&action, Action::Brief { id, does: crate::summary::Act::Copy }
                            if m.brief_links(*id).into_iter().flatten().all(|url| text.contains(&url)));
                    // Copy on an agent's message to a session: the user's.
                    let drafted =
                        user && matches!(action, Action::SessionSendDecide { act: crate::chat_page::RowAct::Copy, .. });
                    // The open sign-in's code, and nothing else.
                    let signs = signs_in(&action, origin)
                        && m.hosts.signing.as_ref().is_some_and(|s| s.code.as_ref() == Some(text));
                    ensure!(answered || always || briefed || drafted || signs, "{origin:?}'s {action:?} copied");
                    ensure!(text.len() <= copy_ask::MOST, "{action:?} copied {} bytes", text.len());
                }
                // Dropped paths are typed only by the user's drop, into the terminal it gave the
                // keyboard to, quoted and with no line break.
                Effect::TypeDrop { pane, text } => {
                    let dropped = user && matches!(action, Action::PaneDrop { pane: on, .. } if on == *pane);
                    let terminal = m.pane(*pane).is_some_and(|p| p.kind == Kind::Terminal);
                    let breaks = text.chars().any(|c| c.is_control() || crate::capture::is_break(c));
                    ensure!(
                        dropped && terminal && m.focused == Some(*pane) && !breaks,
                        "{origin:?}'s {action:?} typed {text:?}"
                    );
                }
                // The user's clipboard goes only into a terminal, by their own ⌘V, and says so.
                Effect::Paste { pane } => {
                    let asked = matches!(action, Action::Paste { .. });
                    let terminal = m.pane(*pane).is_some_and(|p| p.kind == Kind::Terminal);
                    let said = m.clip.as_ref().is_some_and(|c| c.pane == Some(*pane) && c.verb == Verb::Pasted);
                    ensure!(user && asked && terminal && said, "{origin:?}'s {action:?} pasted into pane {pane}");
                }
                Effect::Quit => {
                    ensure!(
                        matches!(action, Action::QuitAsked { .. } | Action::QuitConfirm | Action::Quit),
                        "a quit by {action:?}"
                    )
                }
                // Comment mode: only the user's own steps show it, read a window or take a picture.
                Effect::CommentOverlay { on } => {
                    ensure!(*on == m.comment.is_some(), "{action:?} said the overlay is {on}, the mode says otherwise");
                    ensure!(!on || origin == Origin::User, "{origin:?}'s {action:?} showed the overlay");
                }
                Effect::CommentRead { window, .. } => {
                    let under = m.comment.as_ref().and_then(|c| c.under.as_ref());
                    // Or again, once the tree of the app the user points at filled (seed 9497).
                    let filled = origin == Origin::System
                        && matches!(action, Action::AxModeFilled { pid, .. } if under.is_some_and(|w| w.pid == pid));
                    ensure!(origin == Origin::User || filled, "{origin:?}'s {action:?} read window {window}");
                    ensure!(
                        under.is_some_and(|u| u.id == *window && !u.ignored),
                        "{action:?} read {window}, not under"
                    );
                }
                // A conversation's comment: the user's take, for a chat there.
                Effect::CommentPicture { chat, window, .. } => {
                    ensure!(
                        origin == Origin::User && action == Action::CommentTake && m.chat(chat).is_some(),
                        "{origin:?}'s {action:?} pictured {window} for {chat:?}"
                    );
                }
                Effect::CommentShot { draft, material, window, .. } => {
                    ensure!(
                        origin == Origin::User && action == Action::CommentTake,
                        "{origin:?}'s {action:?} pictured {window}"
                    );
                    let fresh = !self.shell.kept.contains(&(draft.clone(), *material));
                    ensure!(fresh, "capture {material} of {draft:?} is taken twice");
                    self.shell.kept.push((draft.clone(), *material));
                }
                Effect::Snapshot { draft, material, pane } => {
                    let empty = m.pane(*pane).is_none_or(|p| p.kind == Kind::Empty);
                    ensure!(!empty && m.live != Some(*pane), "a picture of pane {pane}: empty, gone or live");
                    let fresh = !self.shell.kept.contains(&(draft.clone(), *material));
                    ensure!(fresh, "capture {material} of {draft:?} is taken twice");
                    self.shell.kept.push((draft.clone(), *material));
                }
                Effect::CaptureDropped { draft, material } => {
                    let goes = |kept: &(String, u32)| kept.0 == *draft && material.is_none_or(|n| n == kept.1);
                    ensure!(
                        material.is_none() || self.shell.kept.iter().any(goes),
                        "a capture that was not kept is dropped"
                    );
                    self.shell.kept.retain(|kept| !goes(kept));
                }
                // A quick note of the user's: the task's own folder, and nothing of a meeting in the state.
                Effect::NoteKept { dir, brief } => {
                    let task = m.tasks.get(brief.task).ok_or("a note for a task that is gone")?;
                    ensure!(origin == Origin::User, "a client's {action:?} kept a note");
                    ensure!(
                        task.note.as_ref() == Some(dir) && task.materials_dir() == Some(dir),
                        "task {} keeps its note in {dir:?}",
                        task.id
                    );
                    let title =
                        brief.note.as_ref().and_then(|note| note.content.meeting.as_ref()).map(|m| m.title.as_str());
                    let state = serde_json::to_string(m).unwrap_or_default();
                    ensure!(
                        title.is_none_or(|title| title.is_empty() || !state.contains(&format!("\"{title}\""))),
                        "a meeting's title in the state"
                    );
                }
                Effect::CaptureKept { draft, dir, brief } => {
                    let task = m.tasks.get(brief.task).ok_or("a brief for a task that is gone")?;
                    let mut numbers: Vec<u32> = brief.materials.iter().map(|kept| kept.n).collect();
                    let mut held: Vec<u32> =
                        self.shell.kept.iter().filter(|kept| kept.0 == *draft).map(|kept| kept.1).collect();
                    (numbers.sort_unstable(), held.sort_unstable());
                    ensure!(
                        numbers == held && !numbers.is_empty(),
                        "the brief keeps captures {numbers:?}; the shell holds {held:?}"
                    );
                    let own = dir.strip_prefix(&format!("{}-", task.id)).is_some_and(|word| !word.contains(['/', '.']));
                    ensure!(own && task.materials_dir() == Some(dir), "task {} keeps its captures in {dir:?}", task.id);
                    let files: Vec<String> =
                        brief.materials.iter().map(|kept| format!("{dir}/{}.json", kept.n)).collect();
                    ensure!(
                        task.materials == files,
                        "task {} names {:?}; its brief keeps {files:?}",
                        task.id,
                        task.materials
                    );
                    let text = capture::markdown(brief);
                    let last = capture::fence_lines(&brief.fence).1;
                    let ends = text.lines().filter(|line| **line == last).count();
                    // One block a capture, one for what is open, one for a quick note's note.
                    let blocks = brief.materials.len() + 1 + usize::from(brief.note.is_some());
                    ensure!(ends == blocks, "a quoted block of the brief ends twice, or not at all");
                    self.shell.kept.retain(|kept| kept.0 != *draft);
                }
                // The window's picture: let go when its report goes; filed by the user's Send, with
                // a brief whose blocks hold what was read.
                Effect::BugDropped { word } => {
                    ensure!(self.shell.bug.as_ref() == Some(word), "report {word:?} dropped, not held");
                    self.shell.bug = None;
                }
                Effect::BugFiled { word, dir, brief, .. } => {
                    let sent = origin == Origin::User && matches!(action, Action::BugSend { .. });
                    ensure!(sent && self.shell.bug.as_ref() == Some(word), "{origin:?}'s {action:?} filed {word:?}");
                    let task = m.tasks.get(brief.task).ok_or("a bug report for a task that is gone")?;
                    ensure!(
                        task.materials_dir() == Some(dir) && task.repo == m.bug_repo,
                        "task {} files in {dir:?}",
                        task.id
                    );
                    let text = crate::bug::markdown(brief, None);
                    let (first, last) = capture::fence_lines(&brief.fence);
                    let count = |fence: &str| text.lines().filter(|line| *line == fence).count();
                    // What was read, the event log, the animations, the notices.
                    ensure!((count(&first), count(&last)) == (4, 4), "a bug brief's blocks: {text}");
                    ensure!(!text.contains(HEARD), "a bug brief holds what a transcript heard");
                    self.shell.bug = None;
                }
            }
        }
        // A report starts by the user's own start alone, and the shell keeps its picture until it goes.
        let started = self.shell.bug.is_none() && m.bug.is_some();
        let own = user && matches!(action, Action::BugStart { .. });
        ensure!(!started || own, "{origin:?}'s {action:?} started a report");
        if started {
            self.shell.bug = m.bug.as_ref().map(|report| report.word.clone());
        }
        ensure!(
            self.shell.bug == m.bug.as_ref().map(|report| report.word.clone()),
            "the shell holds the picture of {:?}; the model's report is {:?}",
            self.shell.bug,
            m.bug.as_ref().map(|report| &report.word)
        );
        // What the shell keeps of a draft is what the draft holds: a draft that is gone leaves nothing.
        let mut holds: Vec<(String, u32)> = m
            .capture
            .iter()
            .flat_map(|draft| draft.materials.iter().map(|material| (draft.draft.clone(), material.n)))
            .collect();
        let mut kept = self.shell.kept.clone();
        (holds.sort(), kept.sort());
        ensure!(holds == kept, "the draft holds {holds:?}; the shell keeps {kept:?}");
        // The shell was told of every pane that shows something. (Not of an empty pane of a
        // tab built from a mark, nor of a slot restored waiting: it hears of those when filled.)
        let waits = |pane: &Pane| matches!(pane.kind, Kind::Empty | Kind::Slot { .. });
        let unknown = |pane: &&Pane| !waits(pane) && !self.shell.panes.contains(&pane.id);
        let unknown: Vec<PaneId> = m.panes.iter().filter(unknown).map(|pane| pane.id).collect();
        ensure!(unknown.is_empty(), "the shell was never told panes {unknown:?} opened");
        let gone = |pane: &&PaneId| m.pane(**pane).is_none();
        ensure!(
            !self.shell.panes.iter().any(|pane| gone(&pane)),
            "the shell holds a pane the model closed without a word"
        );
        ensure!(self.shell.filled == m.fill_display, "the shell's window fills the display: {}", self.shell.filled);
        ensure!(self.shell.live == m.live, "the shell's live pane is {:?}; the model's {:?}", self.shell.live, m.live);
        ensure!(
            self.shell.visual == m.visual,
            "the shell's visual pane is {:?}; the model's {:?}",
            self.shell.visual,
            m.visual
        );

        // An id a mark stands for is a pane's or a tab's for as long as the mark keeps it: it
        // is never read as the other, though the two count from 1 alike.
        let mut live = Vec::new();
        for mark in &m.marks.list {
            let Some(id) = mark.live else { continue };
            let pane = matches!(mark.target, marks::Target::Pane(_));
            let was = self.live.iter().find(|(of, kept, _)| (*of, *kept) == (mark.id, id)).map(|(.., was)| *was);
            let kinds = |pane: bool| if pane { "pane" } else { "tab" };
            ensure!(
                was.is_none_or(|was| was == pane),
                "mark {:?} kept {id}, a {}'s id, as a {}'s",
                mark.name,
                kinds(!pane),
                kinds(pane)
            );
            live.push((mark.id, id, pane));
        }
        self.live = live;

        // A mark taken off and put straight back is the mark it was, where it was.
        let undone = m.marks.removed().is_none() && removed.is_some();
        if let Some(before) = self.before_removal.take().filter(|_| undone && matches!(action, Action::MarkUndo)) {
            ensure!(m.marks.list == before, "a mark put back is not as it was: {:?}, before {before:?}", m.marks.list);
        }
        let took_one =
            m.marks.list.len() + 1 == marks.len() && m.marks.removed().is_some_and(|mark| marks.contains(mark));
        self.before_removal = took_one.then_some(marks);
        Ok(())
    }
}

/// The steps from a new model, each checked. The error names the step that failed.
fn replay(steps: &[Envelope]) -> Result<(), String> {
    let run = || {
        let mut run = Run::default();
        let step = |(at, sent): (usize, &Envelope)| run.step(sent.clone()).map_err(|why| format!("step {at}: {why}"));
        steps.iter().enumerate().try_for_each(step)
    };
    fuzz::caught(run).unwrap_or_else(Err)
}

/// Where a sequence starts: a workspace (`BASES`), then a mode (`MODES`).
type Setup = &'static [fn(&Model) -> Action];

fn terminal() -> Action {
    Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }
}

fn slack(window: u32) -> Kind {
    Kind::App { window, title: "general".into(), bundle: Some("com.slack".into()), name: "Slack".into() }
}

fn mark(of: MarkOf, key: char, uid: &str) -> Action {
    Action::MarkAdd { of, name: None, key: Some(key), uid: uid.into(), cwds: vec![(1, "/code/app".into())] }
}

const BASES: &[(&str, Setup)] = &[
    ("empty", &[]),
    // Nested splits, a pane of two tabs, an app pane.
    (
        "splits",
        &[
            |_| Action::Split { axis: Axis::Right, kind: Kind::Terminal },
            |_| Action::Split { axis: Axis::Down, kind: Kind::Terminal },
            |_| Action::Open { kind: app(1), axis: Axis::Right, beside: Some(1) },
            |_| Action::NewTab,
            |_| Action::Split { axis: Axis::Right, kind: Kind::Terminal },
            |_| Action::Split { axis: Axis::Down, kind: Kind::Empty },
            |_| Action::Split { axis: Axis::Right, kind: Kind::Terminal },
            |_| Action::Resize { dir: Dir::Left },
            |_| Action::SelectTab { index: 0 },
        ],
    ),
    // Repositories, tasks in several states, one open with a tab, sessions, the Tasks section.
    (
        "tasks",
        &[
            |_| {
                let worktree =
                    Worktree { name: "app-2".into(), path: "/code/app-2".into(), branch: None, locked: false };
                let app = Repo {
                    name: "app".into(),
                    path: "/code/app".into(),
                    branch: Some("main".into()),
                    worktrees: vec![worktree],
                };
                Action::SetRepos { repos: vec![app] }
            },
            |_| Action::Tick { now: 1_000_000 },
            |_| Action::TaskAdd {
                title: "a".into(),
                priority: 2,
                state: State::Running,
                tab: None,
                assign: Assign::default(),
            },
            |_| Action::TaskAdd {
                title: "b".into(),
                priority: 1,
                state: State::NeedsYou,
                tab: None,
                assign: Assign::default(),
            },
            |_| Action::TaskFromLine {
                line: "fix zoom #canvas >app p1".into(),
                known: Known::default(),
                open: false,
                body: None,
                by: None,
            },
            |_| Action::SpaceOpen { space: Owner::Task { id: 3 } },
            |_| Action::Split { axis: Axis::Down, kind: Kind::Terminal },
            |_| Action::TaskSnooze { id: 1, until: 2_000_000 },
            |_| Action::RowHold { id: 2 },
            |_| {
                let (runner, cwd) = ("claude".to_string(), "/code/app".to_string());
                let s = Found {
                    runner,
                    id: "s1".into(),
                    repo: cwd.clone(),
                    cwd,
                    started: Some(1),
                    len: None,
                    last_activity: Some(999_000),
                    active: true,
                    station: None,
                    label: None,
                    title: None,
                    model: None,
                    held: false,
                    subagents: 0,
                    sub_files: Vec::new(),
                };
                Action::SetSessions {
                    found: vec![s.clone(), Found { id: "s2".into(), active: false, last_activity: Some(5), ..s }],
                    day: 0,
                }
            },
            // The tab first: a move of the view closes the sidebar (an overlay).
            |_| Action::SelectTab { index: 1 },
            |_| Action::ToggleSection { section: Section::Tasks },
        ],
    ),
    // App panes: one measured, one in a background tab.
    (
        "hosted",
        &[
            |_| Action::Open { kind: app(1), axis: Axis::Right, beside: None },
            |_| Action::Split { axis: Axis::Right, kind: Kind::Terminal },
            |_| Action::Open { kind: slack(2), axis: Axis::Down, beside: Some(1) },
            |_| Action::NewTab,
            |_| Action::Open { kind: app(3), axis: Axis::Right, beside: None },
            |_| Action::SelectTab { index: 0 },
            // Last: a change of the layout asks for a fresh measure.
            |_| Action::PaneWants { pane: 1, content: [400., 600.], outer: [406., 638.], window: [520., 600.] },
        ],
    ),
    // Marks of a terminal, an app and a tab: the tab closed and built again with a pane that
    // waits for its window, one mark just removed.
    (
        "marks",
        &[
            |_| terminal(),
            |_| mark(MarkOf::Pane(None), 'a', "u1"),
            |_| Action::Open { kind: slack(7), axis: Axis::Right, beside: None },
            |_| mark(MarkOf::Pane(None), 'b', "u2"),
            |_| mark(MarkOf::Tab(None), 'c', "u3"),
            |_| terminal(),
            |_| mark(MarkOf::Pane(None), 'd', "u4"),
            |_| Action::CloseTab { index: None },
            |_| Action::MarkGo { mark: MarkRef::Key('c'), axis: Axis::Right },
            |_| Action::MarksChecked { missing: vec![Need::Dir("/gone".into())] },
            |_| Action::MarkRemove { mark: MarkRef::Key('d') },
        ],
    ),
    // An app pane kept as a slot for any of its windows.
    (
        "slot",
        &[
            |_| Action::Split { axis: Axis::Right, kind: Kind::Terminal },
            |_| Action::Open { kind: app(1), axis: Axis::Right, beside: None },
            |m| Action::SlotMake { pane: m.focused.unwrap_or(0), pid: 1, slot: crate::slot::Slot::default() },
        ],
    ),
    // An Automatic slot that waits, its window given back: the next looks may take a new one.
    (
        "automatic slot",
        &[
            |_| Action::Split { axis: Axis::Right, kind: Kind::Terminal },
            |_| Action::Open { kind: app(1), axis: Axis::Right, beside: None },
            |m| {
                let slot = crate::slot::Slot { matching: crate::slot::Matching::Automatic, ..Default::default() };
                Action::SlotMake { pane: m.focused.unwrap_or(0), pid: 1, slot }
            },
            |m| Action::SlotGiveBack { pane: m.focused.unwrap_or(0) },
        ],
    ),
];

/// What needs the user, its own start, apart from `BASES`, so the main run's seeds stay as they were:
/// two tasks whose native agents each wait on a question, ⌘J on the P1 one.
const ASKING: &[(&str, Setup)] = &[(
    "asking",
    &[
        |_| Action::TaskAdd {
            title: "a".into(),
            priority: 2,
            state: State::Triaged,
            tab: None,
            assign: Assign::default(),
        },
        |_| Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::Triaged,
            tab: None,
            assign: Assign::default(),
        },
        |_| Action::TaskTalk { id: 1 },
        |_| Action::TalkStart,
        |_| Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 },
        |_| asks(1),
        |_| Action::TaskTalk { id: 2 },
        |_| Action::TalkStart,
        |_| Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 },
        |_| asks(2),
        |_| Action::TaskGo { id: None },
    ],
)];

/// A call's start, apart too: a task (1) and two members of it, their native agents running; one
/// member asks, the other works.
const CALLS: &[(&str, Setup)] = &[
    (
        "call",
        &[
            |_| filed("host"),
            |_| filed("bob"),
            |_| filed("ana"),
            |_| Action::TaskTalk { id: 1 },
            |_| Action::TalkStart,
            |_| Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 },
            |_| Action::TaskTalk { id: 2 },
            |_| Action::TalkStart,
            |_| Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 },
            |_| Action::TaskTalk { id: 3 },
            |_| Action::TalkStart,
            |_| Action::AgentStarted { task: Subject::Task(3), session: None, at: 1 },
            |m| {
                let mut tasks: Vec<Task> = m.tasks.all().cloned().collect();
                tasks.iter_mut().filter(|t| t.id != 1).for_each(|t| t.member_of = Some(1));
                Action::RestoreTasks { tasks, floor: 0 }
            },
            |_| asks(2),
            |_| Action::AgentEvents { task: Subject::Task(3), events: vec![Said::TurnStarted], at: 5 },
        ],
    ),
    (
        // Begun by its task's start, its members' worktrees made and both at work.
        "apart",
        &[
            |_| Action::SetRepoDirs { dirs: RepoDirs { worktrees: Some("/w".into()), ..Default::default() } },
            |_| Action::SetRepos { repos: vec![app_repo(&[])] },
            |_| filed("host"),
            |m| {
                let mut task = m.tasks.list[0].clone();
                let members = ["claude", "codex"].map(|name| Member::new(name.into(), None));
                (task.repo, task.board) = (Some("/code/app".into()), Some(Call::new(members.into())));
                Action::RestoreTasks { tasks: vec![task], floor: 0 }
            },
            |_| Action::TaskTalk { id: 1 },
            |_| Action::TalkStart,
            member_made,
            |_| Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 },
            member_made,
            |_| Action::AgentStarted { task: Subject::Task(3), session: None, at: 1 },
            |_| Action::AgentEvents { task: Subject::Task(3), events: vec![Said::TurnStarted], at: 5 },
        ],
    ),
];

/// Git made the first member's worktree still asked for.
fn member_made(m: &Model) -> Action {
    let asked = m.making.first().map(|making| making.asked.clone()).unwrap_or_default();
    let made = m.tasks.members.iter().filter_map(|task| Some(task.made.as_ref()?.path.as_str()));
    let repos = vec![app_repo(&made.chain([asked.as_str()]).collect::<Vec<_>>())];
    Action::WorktreeAdded { repo: "/code/app".into(), path: asked.clone(), asked, fresh: true, repos }
}

fn app_repo(worktrees: &[&str]) -> Repo {
    let tree = |path: &&str| Worktree {
        name: "app".into(),
        path: path.to_string(),
        branch: path.rsplit('/').next().map(String::from),
        locked: false,
    };
    let worktrees = worktrees.iter().map(tree).collect();
    Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees }
}

fn filed(title: &str) -> Action {
    Action::TaskAdd { title: title.into(), priority: 2, state: State::Triaged, tab: None, assign: Assign::default() }
}

const MODES: &[(Mode, Setup)] = &[
    // Esc out of an open sidebar's list too: it closes (an overlay).
    (Mode::Normal, &[|_| Action::Leave, |_| Action::LeaveList]),
    (
        Mode::App,
        &[
            |_| Action::Open { kind: app(9), axis: Axis::Right, beside: None },
            |m| Action::Enter { pane: m.focused.unwrap_or(0) },
        ],
    ),
    (
        Mode::Pick,
        &[|_| {
            let items = vec![PickItem::Terminal, PickItem::App { name: "Slack".into() }];
            Action::OpenPicker { axis: Axis::Right, new_tab: false, items }
        }],
    ),
    (Mode::Visual, &[|_| terminal(), |_| Action::ToggleVisual]),
    (
        Mode::List,
        &[
            |_| Action::Leave,
            // From a closed sidebar: ⌘L on an open one's list would leave it.
            |_| Action::LeaveList,
            |_| Action::FocusList,
        ],
    ),
    (Mode::Compose, &[|_| Action::OpenCompose { text: "fix zoom >ap".into() }]),
    (Mode::Palette, &[|_| Action::Leave, |_| Action::PaletteOpen]),
    (
        Mode::Inspect,
        &[
            |_| terminal(),
            |m| Action::InspectorOpen { pane: m.focused.unwrap_or(0), app: "Fixture".into() },
            |_| Action::InspectorFilter { on: true },
        ],
    ),
    (Mode::Sneak, &[|_| Action::Leave, |_| Action::Sneak { targets: controls(5) }]),
    (
        Mode::Confirm,
        &[
            |_| terminal(),
            |m| {
                let running =
                    vec![Running { pane: m.focused.unwrap_or(0), program: Some("cargo".into()), background: false }];
                Action::QuitAsked { running }
            },
        ],
    ),
    (Mode::Mark, &[|_| Action::Leave, |_| Action::MarkPrefix]),
    (
        Mode::Annotate,
        &[
            |_| terminal(),
            |_| Action::CaptureStart {
                pane: None,
                draft: "d1".into(),
                word: "k3f9a2c41b7d".into(),
                facts: Vec::new(),
                images: true,
            },
        ],
    ),
    // A bug report over the window, its repository set and a folder for worktrees.
    (
        Mode::Annotate,
        &[
            |_| terminal(),
            |_| Action::BugRepo { facts: Some(RepoFacts { path: "/code/ottospace".into(), exists: true, git: true }) },
            |_| Action::SetRepoDirs { dirs: RepoDirs { worktrees: Some("/w".into()), ..Default::default() } },
            |m| Action::BugStart {
                word: "k3f9a2c41b7d".into(),
                size: [1400.0, 900.0],
                controls: vec![("top:fill".into(), [1300.0, 0.0, 28.0, 22.0])],
                panes: m.panes.iter().map(|p| (p.id, [300.0, 40.0, 800.0, 800.0])).collect(),
                picture: true,
                beside: None,
                motion: Vec::new(),
                at: 0,
            },
        ],
    ),
];

/// The base and the mode sequence `seed` starts from.
fn start(
    bases: &'static [(&'static str, Setup)],
    seed: u64,
) -> (&'static str, Mode, impl Iterator<Item = fn(&Model) -> Action>) {
    let (name, base) = bases[seed as usize % bases.len()];
    let (mode, setup) = MODES[seed as usize / bases.len() % MODES.len()];
    (name, mode, base.iter().chain(setup).copied())
}

/// One sequence: `actions` random steps from the start `seed` names. `Err`: the report.
fn sequence(bases: &'static [(&'static str, Setup)], seed: u64, actions: usize, sparse: bool) -> Result<(), String> {
    let (mut rng, mut run) = (Rng::new(seed), Run { sparse, ..Run::default() });
    let (base, mode, setup) = start(bases, seed);
    let outcome = fuzz::caught(|| {
        for make in setup {
            // An agent's report is its runner's: the user's is dropped.
            let action = make(&run.m);
            let runners = matches!(action, Action::AgentStarted { .. } | Action::AgentEvents { .. });
            run.step(action.sent_by(if runners { Origin::System } else { Origin::User }))?;
        }
        (0..actions).try_for_each(|_| run.step(random(&mut rng, &run.m)))?;
        check_state(&run.m)?;
        check_layout(&run.m)?;
        check_file(&run.m)
    });
    let Err(why) = outcome.unwrap_or_else(Err) else { return Ok(()) };
    // The same failure, whatever its numbers and names: not another one met on the way down.
    let kind = |why: &str| {
        let why = why.split_once(": ").filter(|(step, _)| step.starts_with("step ")).map_or(why, |(_, why)| why);
        why.split('"').step_by(2).flat_map(str::chars).filter(|c| !c.is_ascii_digit()).collect::<String>()
    };
    // Replayed, every check runs after every step: a sparse run's failure may come second to
    // another. Then any failure is shrunk, and both are named.
    let replayed = replay(&run.steps).err();
    let other = replayed.as_ref().filter(|fails| kind(fails) != kind(&why));
    let same = |steps: &[Envelope]| replay(steps).is_err_and(|fails| other.is_some() || kind(&fails) == kind(&why));
    let least = if replayed.is_some() { fuzz::shrink(run.steps.clone(), same) } else { run.steps.clone() };
    let fails = match (replay(&least).err(), other) {
        (None, _) => "the replay does not fail: not shrunk".to_string(),
        (Some(fails), None) => fails,
        (Some(fails), Some(other)) => format!("{fails}; not the failure above: the replay fails first at {other}"),
    };
    let steps: String = least.iter().map(|sent| format!("            {},\n", code(sent))).collect();
    Err(format!(
        "seed {seed} (start: {base}, {mode:?} mode) failed at step {}: {why}\n\
         {} steps of {} still fail ({fails}). As a test:\n\n    \
         #[test]\n    fn regression() {{\n        replay(&[\n{steps}        ])\n        .unwrap();\n    }}\n",
        run.steps.len() - 1,
        least.len(),
        run.steps.len(),
    ))
}

fn explore(bases: &'static [(&'static str, Setup)], sequences: u64, actions: usize, sparse: bool) {
    let (first, count) = match std::env::var("OTTOSPACE_PROP_SEED").ok().and_then(|seed| seed.parse().ok()) {
        Some(seed) => (seed, 1),
        None => (0, sequences),
    };
    if let Some(report) = fuzz::each_seed(first, count, |seed| sequence(bases, seed, actions, sparse).err()) {
        panic!("{report}");
    }
}

/// An enveloped action as Rust that builds it, from its `Debug` text: strings get `.into()`,
/// lists `vec!`, and each variant its enum's name, which the field it is in tells
/// (`ENUM_OF`). `UNKNOWN::` marks a variant in a field not listed there.
fn code(sent: &Envelope) -> String {
    const STRUCTS: &[&str] = &[
        "Peer",
        "SourceProfile",
        "Row",
        "Amount",
        "Repo",
        "RepoDir",
        "RepoDirs",
        "RepoFacts",
        "Remote",
        "Call",
        "Member",
        "Worktree",
        "Pr",
        "Check",
        "Branch",
        "Login",
        "Heard",
        "Named",
        "Task",
        "Assign",
        "Names",
        "PathFound",
        "Known",
        "Found",
        "Seen",
        "InPane",
        "Stray",
        "PaneAgent",
        "Hidden",
        "Link",
        "Target",
        "Frame",
        "Display",
        "Window",
        "Running",
        "Installed",
        "Entry",
        "TerminalInfo",
        "Facts",
        "Started",
        "History",
        "Tree",
        "Node",
        "Truncated",
        "AppRead",
        "Event",
        "ColorRule",
        "PickWindow",
        "Project",
        "Front",
        "NoteLink",
        "Routine",
        "Broken",
        "Notes",
        "Skill",
        "SkillName",
        "Saved",
        "ScreenWindow",
        "Arm",
        "Runs",
        "Who",
        "Starts",
        "Later",
        "Fresh",
        "Made",
        "Ref",
        "PageStop",
        "Anchored",
        "Placed",
        "Thread",
        "Said",
        "Of",
        "Tokens",
        "ModelTokens",
        "Worker",
        "HostId",
        "Vitals",
        "Job",
        "Rect",
        "Stack",
    ];
    const ENUM_OF: &[(&str, &str)] = &[
        ("change", "crate::todo::Change"),
        ("undo", "crate::todo::Change"),
        ("engine", "crate::speech::Engine"),
        ("add", "projects::Add"),
        ("offer", "crate::model::ask_bar::Offer"),
        ("place", "To"),
        ("when", "crate::later::When"),
        ("outcome", "crate::model::pr_post::Outcome"),
        ("permission", "agents::Permission"),
        ("modes", "agents::Permission"),
        ("call_mode", "agents::Permission"),
        ("then", "crate::later::Then"),
        ("go", "crate::model::call_rows::Go"),
        ("verb", "Verb"),
        ("family", "crate::ax_mode::Family"),
        ("answer", "copy_ask::Answer"),
        ("level", "Level"),
        ("region", "Region"),
        ("what", "AppUse"),
        ("axis", "Axis"),
        ("phase", "Phase"),
        ("seat", "Seat"),
        ("at", "TabAt"),
        ("dir", "Dir"),
        ("zone", "Zone"),
        ("kind", "Kind"),
        ("state", "State"),
        ("stage", "crate::workers::JobState"),
        ("heading", "Heading"),
        ("section", "Section"),
        ("source", "Source"),
        ("key", "Shortcut"),
        ("of", "MarkOf"),
        ("mark", "MarkRef"),
        ("field", "marks::Field"),
        ("edit", "Edit"),
        ("to", "Motion"),
        ("items", "PickItem"),
        ("missing", "Need"),
        ("target", "Pointed"),
        ("tool", "Tool"),
        ("content", "Content"),
        ("view", "TasksView"),
        ("mode", "crate::awake::Mode"),
        ("power", "crate::awake::Power"),
        ("range", "sessions::Range"),
        ("waits_for", "WaitsFor"),
        ("runner", "RunnerId"),
        ("yes", "RunnerId"),
        ("models", "RunnerId"),
        ("marks", "crate::explorer::Mark"),
        // A conversation's: `TaskStop { id: Task(1) }`.
        ("task", "Subject"),
        ("id", "Subject"),
        ("shows", "View"),
        ("act", "crate::ask::Act"),
        ("does", "crate::summary::Act"),
        ("binding", "Binding"),
        ("notice", "crate::notice::Kind"),
        ("space", "Owner"),
        ("heavy", "Owner"),
        ("row", "ListRow"),
        ("item", "RailItem"),
        ("dots", "Rect"),
        ("show", "Show"),
        ("step", "DayStep"),
        ("wait", "crate::model::program_edit::Step"),
        ("caller", "crate::tasks::Caller"),
        ("pair", "crate::workers::PairStep"),
        ("failure", "Failure"),
        ("failed", "crate::cookie_import::Failure"),
        ("same_site", "crate::cookie_import::SameSite"),
        ("from", "crate::listen::Speaker"),
        ("why", "crate::listen::Ended"),
        ("read", "crate::viewer::Read"),
        ("pointer", "crate::caret::Pointer"),
        ("input", "crate::caret::Input"),
        ("saved", "crate::caret::Saved"),
        ("choice", "crate::caret::Choice"),
        ("report", "Report"),
        ("page", "crate::model::web::Page"),
        // An app's `applets::App`, a struct whose name a pane's kind also has.
        ("listed", "crate::applets"),
        ("looks", "crate::dispatch"),
        ("app", "crate::applets"),
        ("about", "crate::applets"),
        ("start", "crate::applets::Start"),
        ("end", "RendererEnd"),
        ("design", "crate::model::design::DesignAct"),
        ("news", "crate::model::design::DesignNews"),
        ("result", "crate::clone::Failure"),
        // A review's files: `review::File`, a struct whose name a pane's kind also has.
        ("files", "crate::review"),
        ("status", "crate::review::Status"),
        ("locals", "crate::changes"),
        ("area", "crate::changes::Area"),
        ("trigger", "Trigger"),
        ("ask", "crate::hosts::Ask"),
        ("login", "crate::hosts::Login"),
        ("github", "crate::hosts::Gh"),
        ("by", "crate::settings"),
        ("fields", "crate::settings"),
        ("os", "Os"),
        ("link", "WorkerLink"),
        ("said", "WorkerSays"),
        ("found", "crate::dispatch"),
        ("sought", "crate::dispatch::Sought"),
        ("looks", "crate::dispatch"),
        ("list", "crate::dispatch"),
        ("runners", "RunnerId"),
        ("runner", "Group"),
        ("scope", "Scope"),
        ("group", "crate::projects::Group"),
    ];
    // A mark is long, and half of it is JSON already: it is given as its file's text.
    if let Action::RestoreMarks { marks, extra } = &sent.action {
        let (marks, extra) =
            (serde_json::to_string(marks).unwrap_or_default(), serde_json::to_string(extra).unwrap_or_default());
        return format!("restore_marks({marks:?}, {extra:?}).sent_by(Origin::{:?})", sent.origin);
    }
    // Evidence is JSON on disk: given as its JSON.
    if let Action::EvidenceAdd { proof } = &sent.action {
        let proof = serde_json::to_string(proof).unwrap_or_default();
        return format!("evidence_add({proof:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::RestoreEvidence { kept } = &sent.action {
        let kept = serde_json::to_string(kept).unwrap_or_default();
        return format!("restore_evidence({kept:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::SetRoutineArms { kept } = &sent.action {
        let kept = serde_json::to_string(kept).unwrap_or_default();
        return format!("set_routine_arms({kept:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::RestoreFocus { kept } = &sent.action {
        let kept = serde_json::to_string(kept).unwrap_or_default();
        return format!("restore_focus({kept:?}).sent_by(Origin::{:?})", sent.origin);
    }
    // So are kept tasks, and a session's work: both are read from files.
    if let Action::RestoreTasks { tasks, floor } = &sent.action {
        // As their files have them, a call's members in no other form; their references whole.
        let written = |task: &crate::tasks::Task| {
            let mut written = task.file_json();
            written["refs"] = serde_json::json!(task.refs);
            written
        };
        let tasks: Vec<_> = tasks.iter().map(written).collect();
        let tasks = serde_json::to_string(&tasks).unwrap_or_default();
        return format!("restore_tasks({tasks:?}, {floor}).sent_by(Origin::{:?})", sent.origin);
    }
    // Key counts as keys.json has them.
    if let Action::RestoreKeyUse { uses } = &sent.action {
        return format!("restore_key_use({:?}).sent_by(Origin::{:?})", uses.write(), sent.origin);
    }
    if let Action::SessionWork { work, cwd } = &sent.action {
        let work = serde_json::to_string(work).unwrap_or_default();
        return format!("session_work({work:?}, {cwd:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::RestoreLayout { layout, gone, home, launch } = &sent.action {
        let (layout, gone, home) = (
            serde_json::to_string(layout).unwrap_or_default(),
            serde_json::to_string(gone).unwrap_or_default(),
            serde_json::to_string(home).unwrap_or_default(),
        );
        return format!("restore_layout({layout:?}, {gone:?}, {home:?}, {launch}).sent_by(Origin::{:?})", sent.origin);
    }
    let subject_code = |task: &Subject| match task {
        Subject::Task(id) => format!("Subject::Task({id})"),
        Subject::Session { runner, id } => {
            format!("Subject::Session {{ runner: {runner:?}.into(), id: {id:?}.into() }}")
        }
    };
    // A comment's picture: its checked name, as the shell made it.
    if let Action::CommentPictured { chat, image } = &sent.action {
        let chat = subject_code(chat);
        let image = image.as_ref().map(|i| format!("crate::tasks::Pasted::comment({:?}, {:?})", i.id(), i.kind()));
        let image = image.unwrap_or_else(|| "None".into());
        return format!(
            "Action::CommentPictured {{ chat: {chat}, image: {image} }}.sent_by(Origin::{:?})",
            sent.origin
        );
    }
    if let Action::CityLayers { layers } = &sent.action {
        let layers = serde_json::to_string(layers).unwrap_or_default();
        return format!("city_layers({layers:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::SessionSendDecide { draft, act } = &sent.action {
        let act = format!("crate::chat_page::RowAct::{act:?}");
        return format!(
            "Action::SessionSendDecide {{ draft: {draft}, act: {act} }}.sent_by(Origin::{:?})",
            sent.origin
        );
    }
    // A side answer's text, as an agent's: that many `x`.
    if let Action::BtwAnswered { task, id, text, plain, synthetic } = &sent.action {
        let (task, n, p) = (subject_code(task), text.len(), plain.len());
        return format!(
            "Action::BtwAnswered {{ task: {task}, id: {id}, text: Text::new(&\"x\".repeat({n})), plain: Text::new(&\"x\".repeat({p})), synthetic: {synthetic} }}.sent_by(Origin::{:?})",
            sent.origin
        );
    }
    // A handoff as the maker makes it: a summary and open items.
    if let Action::TaskHandoff { id, given, at } = &sent.action {
        let open: Vec<String> = given.open.iter().map(|item| format!("{item:?}.into()")).collect();
        return format!(
            "Action::TaskHandoff {{ id: {id}, given: Box::new(crate::handoff::Given {{ summary: {:?}.into(), open: vec![{}], ..Default::default() }}), at: {at} }}.sent_by(Origin::{:?})",
            given.summary,
            open.join(", "),
            sent.origin
        );
    }
    if let Action::SetAgentMemories { memories } = &sent.action {
        let memories: Vec<String> =
            memories.iter().map(|(name, text)| format!("({name:?}.into(), {text:?}.into())")).collect();
        return format!(
            "Action::SetAgentMemories {{ memories: vec![{}] }}.sent_by(Origin::{:?})",
            memories.join(", "),
            sent.origin
        );
    }
    if let Action::SessionSendDraft { from, given, title, at } = &sent.action {
        let to = subject_code(&given.to);
        return format!(
            "Action::SessionSendDraft {{ from: {from}, given: Box::new(crate::drafts::Given {{ to: {}, text: {:?}.into(), why: {:?}.into() }}), title: {title:?}, at: {at} }}.sent_by(Origin::{:?})",
            to, given.text, given.why, sent.origin
        );
    }
    if let Action::TaskDecision { id, ticket, .. } = &sent.action {
        return format!(
            r#"Action::TaskDecision {{ id: {id}, ticket: {ticket}, question: Box::new(crate::ask::task_question("What?", "Now", "Wait", vec![], true).unwrap()) }}.sent_by(Origin::{:?})"#,
            sent.origin
        );
    }
    // An agent's events carry text whose `Debug` is its length: written as that many `x`.
    if let Action::AgentEvents { task, events, at } = &sent.action {
        let task = subject_code(task);
        let events: Vec<String> = events.iter().map(event_code).collect();
        let events = events.join(", ");
        return format!(
            "Action::AgentEvents {{ task: {task}, events: vec![{events}], at: {at} }}.sent_by(Origin::{:?})",
            sent.origin
        );
    }
    // A session read's past, the same: the rest as any action's.
    if let Action::SessionRead { runner, id, found, past } = &sent.action
        && !past.is_empty()
    {
        let rest =
            Action::SessionRead { runner: runner.clone(), id: id.clone(), found: found.clone(), past: Vec::new() };
        let events: Vec<String> = past.iter().map(event_code).collect();
        let rest = code(&rest.sent_by(sent.origin));
        return rest.replacen("past: vec![]", &format!("past: vec![{}]", events.join(", ")), 1);
    }
    if let Action::SessionEvents { runner, id, events, at } = &sent.action {
        let events: Vec<String> = events.iter().map(event_code).collect();
        let events = events.join(", ");
        return format!(
            "Action::SessionEvents {{ runner: {runner:?}.into(), id: {id:?}.into(), events: vec![{events}], at: {at} }}\
             .sent_by(Origin::{:?})",
            sent.origin
        );
    }
    if let Action::ListenStart { source: crate::listen::Source::Pane(pane), mic, id, at } = &sent.action {
        return format!(
            "Action::ListenStart {{ source: crate::listen::Source::Pane({pane}), mic: {mic}, id: {id:?}.into(), \
             at: {at} }}.sent_by(Origin::{:?})",
            sent.origin
        );
    }
    if let Action::ListenPicker { apps, id, at } = &sent.action {
        let app = |app: &crate::listen::SoundApp| {
            let crate::listen::SoundApp { pid, name, bundle, windows, window_ids, playing } = app;
            let windows: Vec<String> = windows.iter().map(|w| format!("{w:?}.into()")).collect();
            format!(
                "crate::listen::SoundApp {{ pid: {pid}, name: {name:?}.into(), bundle: {bundle:?}.map(|b: &str| b.to_string()), \
                 windows: vec![{}], window_ids: vec!{window_ids:?}, playing: {playing} }}",
                windows.join(", ")
            )
        };
        let apps: Vec<String> = apps.iter().map(app).collect();
        return format!(
            "Action::ListenPicker {{ apps: vec![{}], id: {id:?}.into(), at: {at} }}.sent_by(Origin::{:?})",
            apps.join(", "),
            sent.origin
        );
    }
    if let Action::SetFeatures { features } = &sent.action {
        let on: Vec<&str> = features::ALL.into_iter().filter(|f| features.on(*f)).map(Feature::name).collect();
        return format!("set_features(&{on:?}).sent_by(Origin::{:?})", sent.origin);
    }
    // A slot and a look as JSON: their types' names are taken here by others (`Seen`).
    if let Action::SlotMake { pane, pid, slot } = &sent.action {
        let slot = serde_json::to_string(slot).unwrap_or_default();
        return format!("slot_make({pane}, {pid}, {slot:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::SlotWindows { look } = &sent.action {
        let look = serde_json::to_string(look).unwrap_or_default();
        return format!("slot_windows({look:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::SideRail(act) = &sent.action {
        use crate::model::side_rail::Act;
        if matches!(act, Act::Snap { .. } | Act::Menu { .. } | Act::Keep { .. } | Act::Seen { .. })
            || matches!(
                act,
                Act::Review(_) | Act::Read { .. } | Act::Local { .. } | Act::Commits { .. } | Act::Linked { .. }
            )
        {
            let act = serde_json::to_string(act).unwrap_or_default();
            return format!("side_rail({act:?}).sent_by(Origin::{:?})", sent.origin);
        }
    }
    if let Action::SlotDialogSet { choice } = &sent.action {
        use crate::model::slots::Choice;
        let choice = match choice {
            Choice::By(by) => format!("By(crate::model::slots::By::{by:?})"),
            Choice::Test(test) => format!("Test(crate::slot::Test::{test:?})"),
            Choice::Pick(crate::slot::Pick::Display(n)) => format!("Pick(crate::slot::Pick::Display({n}))"),
            Choice::Pick(pick) => format!("Pick(crate::slot::Pick::{pick:?})"),
            Choice::Matching(matching) => format!("Matching(crate::slot::Matching::{matching:?})"),
        };
        let choice = format!("crate::model::slots::Choice::{choice}");
        return format!("Action::SlotDialogSet {{ choice: {choice} }}.sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::SlotDialogOpen { pane, look } = &sent.action {
        let look = serde_json::to_string(look).unwrap_or_default();
        return format!("slot_dialog_open({pane}, {look:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::WindowOffered { pane, seen, why } = &sent.action {
        let seen = serde_json::to_string(seen).unwrap_or_default();
        return format!("window_offered({pane}, {seen:?}, {why:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::Adopt { kind, beside, seen: Some(seen) } = &sent.action {
        let (kind, seen) =
            (serde_json::to_string(kind).unwrap_or_default(), serde_json::to_string(seen).unwrap_or_default());
        return format!("adopt({kind:?}, {beside:?}, {seen:?}).sent_by(Origin::{:?})", sent.origin);
    }
    if let Action::SlotHosted { pane, kind } = &sent.action {
        let kind = serde_json::to_string(kind).unwrap_or_default();
        return format!("slot_hosted({pane}, {kind:?}).sent_by(Origin::{:?})", sent.origin);
    }
    let text: Vec<char> = format!("{:?}", sent.action).chars().collect();
    let (mut out, mut at) = (String::new(), 0);
    // The field being read, and the fields of what encloses it.
    let (mut field, mut outer): (Option<String>, Vec<Option<String>>) = (None, Vec::new());
    while at < text.len() {
        let c = text[at];
        let quoted = |quote: char| {
            let mut end = at + 1;
            while text[end] != quote {
                end += if text[end] == '\\' { 2 } else { 1 };
            }
            end + 1
        };
        let word = |more: fn(char) -> bool| at + text[at..].iter().take_while(|c| more(**c)).count();
        let end = match c {
            '"' | '\'' => quoted(c),
            c if c.is_ascii_digit() => word(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')),
            c if c.is_alphabetic() || c == '_' => word(|c| c.is_alphanumeric() || c == '_'),
            _ => at + 1,
        };
        let token: String = text[at..end].iter().collect();
        let is_field = text.get(end) == Some(&':');
        match c {
            '"' => out += &format!("{token}.into()"),
            '[' | '{' | '(' => {
                let sizes = matches!(
                    field.as_deref(),
                    Some("content" | "outer" | "window" | "at" | "to" | "size" | "stamp" | "over")
                );
                out += if c == '[' && !sizes { "vec![" } else { &token };
                outer.push(field.clone());
            }
            ']' | '}' | ')' => {
                field = outer.pop().flatten();
                out.push(c);
            }
            _ if is_field => {
                out += &token;
                field = Some(token);
            }
            _ if token == "NaN" => out += "f32::NAN as _",
            _ if token == "inf" => out += "f32::INFINITY as _",
            // `OpenFile`'s lines: a struct in `at`, a field `TabAt` names otherwise.
            _ if token == "Lines" && text.get(end + 1) == Some(&'{') => out += "crate::viewer::Lines",
            _ if token == "Stop" && text.get(end + 1) == Some(&'{') => out += "crate::model::tour::Stop",
            _ if token == "Wrap" && text.get(end + 1) == Some(&'{') => out += "crate::wraps::Wrap",
            _ if token == "Inset" && text.get(end + 1) == Some(&'{') => out += "crate::insets::Inset",
            // What a call's pane showed, inside `go`.
            _ if field.as_deref() == Some("go") && matches!(token.as_str(), "File" | "Web") => {
                out += &format!("crate::model::call_rows::Opened::{token}")
            }
            // A card's: a struct, and whose it is a `Subject`, a field `MarkOf` names otherwise.
            _ if token == "CardId" => out += "crate::model::chat::CardId",
            _ if field.as_deref() == Some("of") && outer.last() == Some(&Some("card".into())) => {
                out += &format!("Subject::{token}")
            }
            // `Moved` and `Back` alone are other types here.
            _ if matches!(token.as_str(), "Moved" | "Work" | "Back") && text.get(end + 1) == Some(&'{') => {
                out += &format!("crate::workers::{token}")
            }
            _ if token == "Limits" => out += "crate::model::room::Limits",
            _ if token == "Given" => out += "crate::dispatch::Given",
            // A worker's id: a tuple struct, never a variant.
            _ if token == "WorkerId" => out += "WorkerId",
            _ if field.as_deref() == Some("mode") && out.starts_with("Action::CallMode") => {
                out += &format!("crate::call_mode::Mode::{token}")
            }
            // `mode` is Stay awake's elsewhere.
            _ if field.as_deref() == Some("mode") && out.starts_with("Action::TalkPermission") => {
                out += &format!("agents::Permission::{token}")
            }
            _ if c.is_uppercase()
                && !(STRUCTS.contains(&token.as_str()) && text.get(end + 1) == Some(&'{'))
                && !matches!(token.as_str(), "Some" | "None" | "Ok" | "Err") =>
            {
                let named = field
                    .as_deref()
                    .map(|field| ENUM_OF.iter().find(|(of, _)| *of == field).map_or("UNKNOWN", |(_, name)| name));
                out += &format!("{}::{token}", named.unwrap_or("Action"));
            }
            _ => out += &token,
        }
        at = end;
    }
    if let Action::ThemeRead { of, theme: Ok(_) } = &sent.action {
        // Its values are its own to make: `MAKERS` sends ours.
        out = format!(
            "Action::ThemeRead {{ of: themes::Choice::{of:?}, theme: Ok(Box::new(crate::theme::Theme::DARK)) }}"
        )
        .replace("\"),", "\".into()),");
    }
    format!("{out}.sent_by(Origin::{:?})", sent.origin)
}

/// One runner event as code, for `code`.
fn event_code(event: &Said) -> String {
    let text = |text: &Text| format!("Text::new(&\"x\".repeat({}))", text.len());
    match event {
        Said::Started { session, model, mode } => {
            let some = |of: &Option<String>| of.as_ref().map_or("None".into(), |s| format!("Some({s:?}.into())"));
            format!("Said::Started {{ session: {}, model: {}, mode: {} }}", some(session), some(model), some(mode))
        }
        Said::TurnStarted => "Said::TurnStarted".into(),
        Said::TextDelta { text: t } => format!("Said::TextDelta {{ text: {} }}", text(t)),
        Said::Text { text: t } => format!("Said::Text {{ text: {} }}", text(t)),
        Said::ToolStart { id, parent, tool, station, label, detail, diff, gist } => format!(
            "Said::ToolStart {{ id: {id:?}.into(), parent: {}, tool: {tool:?}.into(), \
             station: crate::activity::Station::{station:?}, label: {label:?}.into(), detail: {}, diff: {}, gist: {} }}",
            match parent {
                Some(of) => format!("Some({of:?}.into())"),
                None => "None".into(),
            },
            text(detail),
            match diff {
                Some(_) =>
                    "crate::diff::claude(\"Edit\", &serde_json::json!({\"file_path\": \"/w/a\", \
                            \"old_string\": \"x\", \"new_string\": \"y\"}))",
                None => "None",
            },
            match gist {
                Some(_) => "crate::gist::claude(\"Bash\", &serde_json::json!({\"command\": \"x\"}))",
                None => "None",
            }
        ),
        Said::ToolEnd { id, failed, output } => format!(
            "Said::ToolEnd {{ id: {id:?}.into(), failed: {failed}, output: {} }}",
            output.as_ref().map_or("None".into(), |t| format!("Some({})", text(t)))
        ),
        Said::Subtask { id, description } => format!(
            "Said::Subtask {{ id: {:?}.map(str::to_string), description: {} }}",
            id.as_deref(),
            text(description)
        ),
        Said::SubtaskEnded { id, status, summary } => format!(
            "Said::SubtaskEnded {{ id: {:?}.map(str::to_string), status: crate::transcript::Status::{status:?}, summary: {} }}",
            id.as_deref(),
            text(summary)
        ),
        Said::Wakes { slot, at, reason } => {
            format!("Said::Wakes {{ slot: {slot:?}.into(), at: {at}, reason: {} }}", text(reason))
        }
        Said::WakeOver { slot } => {
            format!("Said::WakeOver {{ slot: {:?}.map(str::to_string) }}", slot.as_deref())
        }
        Said::Note { text: t } => format!("Said::Note {{ text: {} }}", text(t)),
        Said::DeniedBy { tool, by } => {
            format!("Said::DeniedBy {{ tool: {tool:?}.into(), by: crate::transcript::By::{by:?} }}")
        }
        Said::ModelFallback { from, to } => {
            format!("Said::ModelFallback {{ from: {:?}.map(str::to_string), to: {to:?}.into() }}", from.as_deref())
        }
        Said::Permission { ticket, tool, label, detail, len, cut, claim, questions } => format!(
            "Said::Permission {{ ticket: {ticket}, tool: {tool:?}.into(), label: {label:?}.into(), detail: {}, \
             len: {len}, cut: {cut}, claim: {}, questions: vec![{}] }}",
            text(detail),
            text(claim),
            questions
                .iter()
                .map(|q| format!("crate::ask::tests::question({}, {})", q.options.len(), q.multi))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Said::PermissionClosed { ticket } => format!("Said::PermissionClosed {{ ticket: {ticket} }}"),
        Said::AutoDenied { tool, label, reason, detail } => format!(
            "Said::AutoDenied {{ tool: {tool:?}.into(), label: {label:?}.into(), reason: {reason:?}.into(), detail: {} }}",
            text(detail)
        ),
        Said::Usage { context, window, cost_micro_usd, output } => format!(
            "Said::Usage {{ context: {context:?}, window: {window:?}, cost_micro_usd: {cost_micro_usd:?}, output: {output:?} }}"
        ),
        Said::Compaction => "Said::Compaction".into(),
        Said::Limit { resets } => format!("Said::Limit {{ resets: {resets:?} }}"),
        Said::Windows { windows, whole } => {
            let of = |w: &crate::limits::Window| {
                format!("crate::limits::Window {{ mins: {}, used: {}, resets: {:?} }}", w.mins, w.used, w.resets)
            };
            format!(
                "Said::Windows {{ windows: vec![{}], whole: {whole} }}",
                windows.iter().map(of).collect::<Vec<_>>().join(", ")
            )
        }
        Said::TurnFinished { outcome } => {
            let outcome = match outcome {
                Outcome::Completed => "Outcome::Completed".into(),
                Outcome::Interrupted => "Outcome::Interrupted".into(),
                Outcome::Failed { kind } => format!("Outcome::Failed {{ kind: {kind:?}.into() }}"),
            };
            format!("Said::TurnFinished {{ outcome: {outcome} }}")
        }
        Said::Error { kind, retrying } => format!("Said::Error {{ kind: {kind:?}.into(), retrying: {retrying} }}"),
        Said::Exited { code, signal, details } => {
            format!("Said::Exited {{ code: {code:?}, signal: {signal:?}, details: {details} }}")
        }
        Said::Unknown { kind } => format!("Said::Unknown {{ kind: {kind:?}.into() }}"),
        Said::Hook => "Said::Hook".into(),
        Said::MessageElsewhere => "Said::MessageElsewhere".into(),
        Said::Peer { name, text: t, msg } => {
            format!("Said::Peer {{ name: {}, text: {}, msg: {msg:?}.map(Into::into) }}", text(name), text(t))
        }
        Said::UserText { text: t, images } => {
            let images: Vec<String> = images
                .iter()
                .map(|i| format!("crate::tasks::Pasted::new({:?}, {:?}).expect(\"a name\")", i.id(), i.kind()))
                .collect();
            format!("Said::UserText {{ text: {}, images: vec![{}] }}", text(t), images.join(", "))
        }
        Said::WatchFromStart => "Said::WatchFromStart".into(),
        Said::CaughtUp => "Said::CaughtUp".into(),
        Said::Recorded { at } => format!("Said::Recorded {{ at: {at} }}"),
    }
}

/// `SetFeatures` with these flags on, as `code` writes it.
fn set_features(on: &[&str]) -> Action {
    Action::SetFeatures { features: Features::parse_list(&on.join(",")).expect("a regression names flags") }
}

/// `RestoreMarks` from the JSON of its marks and of the file's own keys, as `code` writes it.
/// `EvidenceAdd` and `RestoreEvidence` from their JSON, as `code` writes them.
#[allow(dead_code)] // for a regression `code` writes; none is pasted yet
fn evidence_add(proof: &str) -> Action {
    Action::EvidenceAdd { proof: Box::new(serde_json::from_str(proof).expect("evidence is JSON")) }
}

#[allow(dead_code)] // for a regression `code` writes; none is pasted yet
fn restore_evidence(kept: &str) -> Action {
    Action::RestoreEvidence { kept: serde_json::from_str(kept).expect("evidence is JSON") }
}

#[allow(dead_code)] // for a regression `code` writes; none is pasted yet
fn set_routine_arms(kept: &str) -> Action {
    Action::SetRoutineArms { kept: serde_json::from_str(kept).expect("routines.json is JSON") }
}

#[allow(dead_code)] // for a regression `code` writes; none is pasted yet
fn city_layers(layers: &str) -> Action {
    Action::CityLayers { layers: serde_json::from_str(layers).unwrap() }
}

#[allow(dead_code)] // for a regression `code` writes; none is pasted yet
fn restore_focus(kept: &str) -> Action {
    Action::RestoreFocus { kept: serde_json::from_str(kept).expect("focus.json is JSON") }
}

fn restore_marks(marks: &str, extra: &str) -> Action {
    let read = "a regression's marks are JSON";
    Action::RestoreMarks {
        marks: serde_json::from_str(marks).expect(read),
        extra: serde_json::from_str(extra).expect(read),
    }
}

/// `RestoreTasks` from the JSON of its tasks, and `SessionWork` from its work's, as `code` writes them.
fn restore_tasks(tasks: &str, floor: TaskId) -> Action {
    Action::RestoreTasks { tasks: serde_json::from_str(tasks).expect("a regression's tasks are JSON"), floor }
}

fn restore_key_use(text: &str) -> Action {
    Action::RestoreKeyUse { uses: KeyUse::parse(text).expect("a regression's key counts are keys.json") }
}

fn session_work(work: &str, cwd: Option<&str>) -> Action {
    let work = serde_json::from_str(work).expect("a regression's work is JSON");
    Action::SessionWork { work, cwd: cwd.map(String::from) }
}

/// `RestoreLayout` from the JSON of its file, as `code` writes it.
fn restore_layout(layout: &str, gone: &str, home: &str, launch: bool) -> Action {
    let read = "a regression's layout is JSON";
    let layout = Box::new(serde_json::from_str(layout).expect(read));
    let (gone, home) = (serde_json::from_str(gone).expect(read), serde_json::from_str(home).expect(read));
    Action::RestoreLayout { layout, gone, home, launch }
}

/// `SlotMake` with its slot's JSON, as `code` writes it.
fn slot_make(pane: PaneId, pid: i32, slot: &str) -> Action {
    Action::SlotMake { pane, pid, slot: serde_json::from_str(slot).expect("a regression's slot is JSON") }
}

/// `SlotWindows` from the JSON of its look, as `code` writes it.
fn slot_windows(look: &str) -> Action {
    Action::SlotWindows { look: serde_json::from_str(look).expect("a regression's look is JSON") }
}

/// `SideRail` from the JSON of an act with a look, as `code` writes it.
fn side_rail(act: &str) -> Action {
    Action::SideRail(serde_json::from_str(act).expect("a regression's act is JSON"))
}

/// `Adopt` with its kind's and its facts' JSON, as `code` writes it.
fn adopt(kind: &str, beside: Option<PaneId>, seen: &str) -> Action {
    let kind = serde_json::from_str(kind).expect("a regression's kind is JSON");
    Action::Adopt { kind, beside, seen: Some(serde_json::from_str(seen).expect("a regression's window is JSON")) }
}

/// `SlotDialogOpen` with its look's JSON, as `code` writes it.
fn slot_dialog_open(pane: PaneId, look: &str) -> Action {
    Action::SlotDialogOpen { pane, look: serde_json::from_str(look).expect("a regression's look is JSON") }
}

/// `WindowOffered` with its window's JSON, as `code` writes it.
fn window_offered(pane: PaneId, seen: &str, why: &str) -> Action {
    let seen = serde_json::from_str(seen).expect("a regression's window is JSON");
    Action::WindowOffered { pane, seen, why: why.into() }
}

/// `SlotHosted` with its kind's JSON, as `code` writes it.
fn slot_hosted(pane: PaneId, kind: &str) -> Action {
    Action::SlotHosted { pane, kind: serde_json::from_str(kind).expect("a regression's kind is JSON") }
}

#[test]
fn the_makers_make_every_action() {
    let (mut rng, m) = (Rng::new(1), Model::default());
    let mut made: Vec<usize> = MAKERS.iter().map(|make| index(&make(&mut Gen { rng: &mut rng, m: &m }))).collect();
    made.sort_unstable();
    assert_eq!(made, (0..COUNT).collect::<Vec<_>>(), "one maker for every action");
}

#[test]
fn every_start_is_in_its_mode() {
    for seed in 0..(BASES.len() * MODES.len()) as u64 {
        let (base, mode, setup) = start(BASES, seed);
        let mut run = Run::default();
        for make in setup {
            run.step(make(&run.m).sent_by(Origin::User)).unwrap_or_else(|why| panic!("{base}, {mode:?}: {why}"));
        }
        assert_eq!(run.m.mode(), mode, "{base}");
    }
    // The bases are what they say.
    let model = |seed: u64| {
        let mut run = Run::default();
        start(BASES, seed).2.for_each(|make| run.step(make(&run.m).sent_by(Origin::User)).unwrap());
        run.m
    };
    let (splits, tasks, hosted, marks) = (model(1), model(2), model(3), model(4));
    // One layout a space: Home's tab and the workspace's, its new tab one in a pane.
    assert_eq!((splits.tabs.len(), splits.panes.len()), (2, 7));
    // In normal mode: Esc closed the Tasks section the base opened (an overlay).
    assert_eq!((tasks.tasks.list.len(), tasks.sessions_bar().count, tasks.sidebar()), (3, 2, None));
    assert!(hosted.pane(1).is_some_and(|pane| pane.fit.is_some()));
    assert_eq!((marks.marks.list.len(), marks.marks.unfilled().len(), marks.marks.removed().is_some()), (3, 1, true));
}

/// A slot, a look and a hosted kind are written as JSON, and read back as they were.
#[test]
fn a_slots_actions_are_written_as_code_that_builds_them() {
    let (mut rng, mut run) = (Rng::new(3), Run::default());
    start(BASES, BASES.len() as u64 - 1).2.for_each(|make| drop(run.m.update(make(&run.m))));
    // And a new window's offer, which carries a look's window.
    let offered: Make = |g| Action::WindowOffered { pane: g.pane(), seen: g.seen(), why: "no slot".into() };
    let kept: Make =
        |g| Action::SideRail(crate::model::side_rail::Act::Keep { app: "Notes".into(), bundle: None, look: g.look() });
    for make in SLOT_MAKERS.into_iter().chain([offered, kept]) {
        let action = make(&mut Gen { rng: &mut rng, m: &run.m });
        let written = code(&action.clone().sent_by(Origin::System));
        // Its string literals: Debug text, which is JSON's but for an escape such as `\u{200b}`.
        let (mut texts, mut chars): (Vec<String>, _) = (Vec::new(), written.chars());
        while let Some(c) = chars.next() {
            if c != '"' {
                continue;
            }
            let mut text = String::from('"');
            while let Some(c) = chars.next() {
                match c {
                    '\\' if chars.as_str().starts_with("u{") => {
                        let hex: String = chars.by_ref().skip(2).take_while(|c| *c != '}').collect();
                        let c = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or_default();
                        c.encode_utf16(&mut [0; 2]).iter().for_each(|unit| text.push_str(&format!("\\u{unit:04x}")));
                    }
                    '\\' => text.extend([c].into_iter().chain(chars.next())),
                    '"' => break,
                    _ => text.push(c),
                }
            }
            text.push('"');
            texts.push(text);
        }
        let json: Vec<String> = texts.iter().map(|text| serde_json::from_str(text).unwrap_or_default()).collect();
        let json = |at: usize| json.get(at).cloned().unwrap_or_default();
        let rebuilt = match &action {
            Action::SlotMake { pane, pid, .. } => slot_make(*pane, *pid, &json(0)),
            Action::SlotWindows { .. } => slot_windows(&json(0)),
            Action::SideRail(_) => side_rail(&json(0)),
            Action::SlotHosted { pane, .. } => slot_hosted(*pane, &json(0)),
            Action::Adopt { beside, .. } => adopt(&json(0), *beside, &json(1)),
            Action::SlotDialogOpen { pane, .. } => slot_dialog_open(*pane, &json(0)),
            Action::WindowOffered { pane, .. } => window_offered(*pane, &json(0), &json(1)),
            _ => continue,
        };
        assert_eq!(rebuilt, action, "{written}");
    }
}

/// What `code` writes builds the action it was given: here for one of each, by eye for the
/// regressions below, which are its output.
#[test]
fn every_action_can_be_written_as_code() {
    let (mut rng, mut run) = (Rng::new(7), Run::default());
    start(BASES, 4).2.for_each(|make| drop(run.m.update(make(&run.m))));
    for _ in 0..40 {
        for make in MAKERS {
            let written = code(&make(&mut Gen { rng: &mut rng, m: &run.m }).sent_by(Origin::Socket));
            assert!(!written.contains("UNKNOWN::"), "{written}");
        }
    }
    let brief = Action::Brief { id: 1, does: crate::summary::Act::Open { n: 2, browser: true } };
    assert_eq!(
        code(&brief.sent_by(Origin::User)),
        "Action::Brief { id: 1, does: crate::summary::Act::Open { n: 2, browser: true } }.sent_by(Origin::User)"
    );
    let wants =
        Action::PaneWants { pane: 1, content: [f32::NAN, 600.], outer: [406., f32::NEG_INFINITY], window: [1e9, 0.] };
    assert_eq!(
        code(&wants.sent_by(Origin::System)),
        "Action::PaneWants { pane: 1, content: [f32::NAN as _, 600.0], outer: [406.0, -f32::INFINITY as _], \
         window: [1000000000.0, 0.0] }.sent_by(Origin::System)"
    );
    let open = Action::OpenPicker {
        axis: Axis::Down,
        new_tab: true,
        items: vec![PickItem::App { name: "a\"b".into() }, PickItem::Terminal],
    };
    assert_eq!(
        code(&open.sent_by(Origin::User)),
        "Action::OpenPicker { axis: Axis::Down, new_tab: true, items: vec![PickItem::App { name: \"a\\\"b\".into() }, \
         PickItem::Terminal] }.sent_by(Origin::User)"
    );
    // A file's stamp and an input's range are arrays, not lists.
    let idea = Action::IdeaOpen { path: "/a".into(), stamp: Some([1, 0, 1]), axis: Axis::Right, workspace: None };
    assert_eq!(
        code(&idea.sent_by(Origin::User)),
        "Action::IdeaOpen { path: \"/a\".into(), stamp: Some([1, 0, 1]), axis: Axis::Right, workspace: None }.sent_by(Origin::User)"
    );
    // A viewer's lines are no `TabAt`, though their field is `at`.
    let lines = crate::viewer::Lines { first: 3, last: 9 };
    let file = Action::OpenFile {
        path: "/a".into(),
        axis: Axis::Right,
        beside: None,
        reuse: false,
        at: Some(lines),
        owner: None,
        tab: false,
    };
    assert_eq!(
        code(&file.sent_by(Origin::User)),
        "Action::OpenFile { path: \"/a\".into(), axis: Axis::Right, beside: None, reuse: false, \
         at: Some(crate::viewer::Lines { first: 3, last: 9 }), owner: None, tab: false }.sent_by(Origin::User)"
    );
    // The helpers its output calls for actions read from files build them again.
    let work = serde_json::to_string(&progress::Work::default()).expect("work is JSON");
    let tasks = Action::RestoreTasks { tasks: vec![], floor: 3 };
    assert_eq!(restore_tasks("[]", 3), tasks);
    assert_eq!(code(&tasks.sent_by(Origin::System)), "restore_tasks(\"[]\", 3).sent_by(Origin::System)");
    // A task's call too, as its file has it.
    let called = r#"[{"id":1,"title":"x","state":"parked","priority":3,"board":{"phase":"filed","members":[{"name":"codex","seat":"making"}]}}]"#;
    let written = code(&restore_tasks(called, 1).sent_by(Origin::System));
    assert!(written.contains(r#"\"seat\":\"making\",\"spent\":0"#), "{written}");
    assert_eq!(session_work(&work, None), Action::SessionWork { work: progress::Work::default(), cwd: None });
}

#[test]
fn a_failure_is_shrunk_to_the_steps_it_needs() {
    // "Fails" once a tab is closed after a split: the two steps are all that is left.
    let fails = |steps: &[Envelope]| {
        let split = steps.iter().position(|sent| matches!(sent.action, Action::Split { .. }));
        split.is_some_and(|at| steps[at..].iter().any(|sent| matches!(sent.action, Action::CloseTab { .. })))
    };
    let (mut rng, m) = (Rng::new(3), Model::default());
    let mut steps: Vec<Envelope> = (0..200).map(|_| random(&mut rng, &m)).collect();
    // One split for sure, whatever the makers drew.
    steps.insert(50, Action::Split { axis: Axis::Right, kind: Kind::Empty }.into());
    steps.push(Action::CloseTab { index: None }.into());
    let least = fuzz::shrink(steps, fails);
    assert!(matches!(
        least.as_slice(),
        [Envelope { action: Action::Split { .. }, .. }, Envelope { action: Action::CloseTab { .. }, .. }]
    ));
    // A panic is a failure like any other, and names itself.
    assert_eq!(fuzz::caught(|| panic!("boom")).unwrap_or_else(|why| why), "panicked: boom");
}

/// 2,000 sequences of 200 actions, from every start.
#[test]
fn random_actions_keep_the_model_sound() {
    explore(BASES, 2_000, 200, true);
}

/// The same from two agents asking, in every mode: random runs rarely get there themselves.
#[test]
fn random_actions_keep_what_needs_the_user_sound() {
    explore(ASKING, 300, 200, true);
}

/// The same from a call at work: random runs rarely start a member's agent.
#[test]
fn random_actions_keep_calls_sound() {
    explore(CALLS, 300, 200, true);
}

/// `cargo test -p ottospace-core --release -- --ignored random_actions`: minutes.
#[test]
#[ignore = "long: 100,000 sequences of 400 actions"]
fn random_actions_keep_the_model_sound_for_long() {
    explore(BASES, 100_000, 400, false);
}

// Regressions: failures the run above found, shrunk as `sequence` printed them, then tidied by
// hand (a helper for a long action, `.into()` for the user's). Each says what was wrong.

/// An idea not written waits in a task: the user's Send there keeps it.
#[test]
fn an_idea_not_kept_is_sent_again_from_its_task() {
    let projects =
        Action::SetProjects { on: true, listed: vec![], areas: vec![], ideas: Some(("/raw/ideas".into(), vec![])) };
    replay(&[
        Action::AskIdeaFiled { ask: 0, text: "a made-up idea".into(), filed: Err("no room".into()) }
            .sent_by(Origin::System),
        projects.into(),
        Action::AskTaskAnswer { task: 1, send: true }.into(),
    ])
    .unwrap();
}

/// A dictation kept with nothing heard says so once its mic has closed, which the shell tells.
#[test]
fn a_dictation_that_heard_nothing_says_so() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.into(),
        Action::DictateToggle { id: "d2".into(), at: 1 }.into(),
        Action::DictateToggle { id: "d1".into(), at: 0 }.into(),
        Action::DictateClosed { id: "d2".into() }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// An idea made a project moved its pane to another file: its mark still stood for the pane.
#[test]
fn an_idea_made_a_project_leaves_no_mark_on_its_pane() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::Open {
            kind: Kind::App {
                window: 7,
                title: "general".into(),
                bundle: Some("com.slack".into()),
                name: "Slack".into(),
            },
            axis: Axis::Right,
            beside: None,
        }
        .sent_by(Origin::User),
        Action::MarkAdd {
            of: MarkOf::Tab(None),
            name: None,
            key: Some('c'),
            uid: "u3".into(),
            cwds: vec![(1, "/code/app".into())],
        }
        .sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::CloseTab { index: None }.sent_by(Origin::User),
        Action::MarkGo { mark: MarkRef::Key('c'), axis: Axis::Right }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::IdeaOpen { path: "/raw/ideas/1.md".into(), stamp: Some([1, 0, 1]), axis: Axis::Right, workspace: None }
            .sent_by(Origin::User),
        Action::MarkToggle {
            of: MarkOf::Pane(Some(6)),
            uid: ">/src/export,İ/".into(),
            cwds: vec![(3, "relative".into()), (6, "relative".into())],
        }
        .sent_by(Origin::System),
        Action::IdeaMoved {
            from: "/raw/ideas/1.md".into(),
            to: "/projects/0/README.md".into(),
            project: Some(Project {
                path: "/projects/0".into(),
                title: "#x  \t#123".into(),
                note: Some("/projects/0/README.md".into()),
                modified: 200000000,
                front: Front {
                    icon: None,
                    priority: None,
                    due: None,
                    links: vec![NoteLink { text: "~/a".into(), place: To::File("/projects/4/a.md".into()) }],
                    unread: vec![],
                },
            }),
            text: "\u{200b}a".into(),
            stamp: Some([2, 0, 1]),
        }
        .sent_by(Origin::User),
    ])
    .unwrap();
}

/// Right Option opened the mic for a conversation whose draft was in the editor, and closed it at once.
#[test]
fn right_option_leaves_a_draft_in_the_editor_alone() {
    replay(&[
        Action::TaskAdd {
            title: "ana".into(),
            priority: 2,
            state: State::Triaged,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::EditorOpen.sent_by(Origin::User),
        Action::IdeaOpen { path: "/raw/ideas/2.md".into(), stamp: Some([1, 0, 1]), axis: Axis::Down, workspace: None }
            .sent_by(Origin::User),
        Action::DictateKey { down: true, id: "d".into(), at: 0, shift: false }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A client's focus showed a slot's tab, zen took its own back, and the slot kept its offer.
#[test]
fn a_slot_behind_zen_offers_nothing_after_a_clients_focus() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::SelectTab { index: 1 }.sent_by(Origin::User),
        adopt("{\"type\":\"app\",\"window\":1,\"title\":\"HOSTEDTITLE general\",\"name\":\"🏳\u{fe0f}\u{200d}🌈p1\u{feff}#\"}", Some(4294967295), "{\"pid\":2,\"window\":1,\"title\":\"SLOTSEEN general\",\"identifier\":null,\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false}").sent_by(Origin::System),
        Action::WindowGone { pane: 2, app_running: true, at: 6000, was: None }.sent_by(Origin::System),
        Action::Zen.sent_by(Origin::User),
        slot_windows("{\"bundle\":null,\"name\":\"app\",\"running\":true,\"windows\":[{\"pid\":2,\"window\":10,\"title\":\"SLOTSEEN \u{7f}\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false},{\"pid\":1,\"window\":10,\"title\":\"SLOTSEEN /src/export,\u{200b}\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":true}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":10}").sent_by(Origin::System),
        Action::Focus { pane: 2 }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// A diff's first read went to its first change, past how far the empty view had been drawn to go.
#[test]
fn a_diff_first_read_is_not_held_to_the_empty_views_end() {
    let read = crate::viewer::Read::Diff {
        rows: 80,
        hunks: vec![18],
        ends: vec![],
        added: 3,
        removed: 1,
        cut: false,
        gone: false,
        folds: vec![],
        moved: vec![],
    };
    let mut m = Model::default();
    for step in [
        Action::OpenDiff { path: "/w/notes.txt".into(), beside: None }.sent_by(Origin::User),
        Action::ViewerScrolled { pane: 1, top: 205, most: 2, page: 47 }.sent_by(Origin::System),
        Action::ViewerRead { pane: 1, path: "/w/notes.txt".into(), read }.sent_by(Origin::User),
    ] {
        m.update(step);
    }
    let view = m.viewer(1).unwrap();
    assert_eq!((view.top, view.most), (15, None));
}

/// Another's focus under zen, taken back: the empty place left was still the one seen until the next step.
#[test]
fn zen_keeping_its_pane_sees_the_place_on_show_at_once() {
    replay(&[
        filed("a").into(),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        asks(1).sent_by(Origin::System),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::Leave.sent_by(Origin::User),
        Action::CloseTabAsked { index: None, running: vec![] }.sent_by(Origin::System),
        Action::NewTab.sent_by(Origin::Socket),
        Action::Zen.sent_by(Origin::User),
        Action::Focus { pane: 2 }.sent_by(Origin::System),
        Action::ProfileRulesClose.sent_by(Origin::System),
    ])
    .unwrap();
}

/// An idea typed into, `then` sent: its save, once asked, was still due, and a refused step cleared it.
fn idea_typed(text: &str, then: Envelope, refused: Envelope) {
    let input = crate::caret::Input::Paste { text: text.into() };
    replay(&[
        idea_at("/raw/ideas/1.md").sent_by(Origin::User),
        Action::ViewerInput { input, at: 1546 }.sent_by(Origin::User),
        then,
        refused,
    ])
    .unwrap();
}

/// Right ⌥ ends a mark's wait for a letter, and leaves a branch being typed (seeds 332, 21).
#[test]
fn right_option_ends_a_marks_wait_but_no_typed_name() {
    let dirs = RepoDirs { dirs: vec![], fixed: false, worktrees: Some("/w".into()), clone: None };
    let app = Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees: vec![] };
    replay(&[Action::MarkPrefix.into(), Action::DictateCancel.into()]).unwrap();
    replay(&[
        Action::SetRepoDirs { dirs }.into(),
        Action::SetRepos { repos: vec![app] }.into(),
        Action::WorktreeEdit { repo: "/code/app".into() }.into(),
        Action::DictateKey { down: true, id: "d1".into(), at: 6000, shift: true }.into(),
    ])
    .unwrap();
}

/// Saved as ottospace quits (seed 2832).
#[test]
fn an_idea_saved_at_quit_is_due_no_more() {
    idea_typed("\n", Action::IdeasSave.sent_by(Origin::Socket), Action::ClosePalette.sent_by(Origin::System));
}

/// Saved at its time (seed 5614).
#[test]
fn an_idea_saved_at_its_time_is_due_no_more() {
    let tick = Action::Tick { now: 400_000_000 }.sent_by(Origin::User);
    idea_typed("é", tick, Action::QueueRemove { id: 4 }.sent_by(Origin::System));
}

/// Typed into at the last time there is: when it was due went past it, round to 0 (seed 12077).
#[test]
fn an_idea_typed_into_at_the_end_of_time_is_saved_once() {
    let input = crate::caret::Input::Type { text: "\n".into(), over: None, mark: false };
    replay(&[
        idea_at("/raw/ideas/2.md").sent_by(Origin::User),
        Action::Tick { now: u64::MAX }.sent_by(Origin::User),
        Action::ViewerInput { input, at: 1302 }.sent_by(Origin::User),
        Action::AskBarOpen.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A done task opened again by a message's session, still listed: read for its turns, which the rule
/// took for a read nobody asked for (seed 6330).
#[test]
fn a_done_tasks_listed_session_is_read_for_its_turns() {
    let found = |id: &str, last, active, held| Found {
        runner: "claude".into(),
        id: id.into(),
        cwd: "/code/app".into(),
        repo: "/code/app".into(),
        started: Some(1),
        last_activity: Some(last),
        len: None,
        active,
        station: None,
        label: None,
        title: None,
        model: None,
        held,
        subagents: 0,
        sub_files: vec![],
    };
    let task = r#"[{"id":55,"title":"x","state":"running","priority":3,"session":{"runner":"claude","id":"s2","state":"running"}}]"#;
    let go = crate::model::call_rows::Go::Session {
        runner: "claude".into(),
        id: "s2".into(),
        found: Some(Box::new(found("s2", 1, false, true))),
    };
    replay(&[
        Action::SetSessions { found: vec![found("s1", 999_000, true, false), found("s2", 5, false, false)], day: 0 }
            .sent_by(Origin::User),
        restore_tasks(task, 55).sent_by(Origin::System),
        Action::TaskDone { id: 55 }.sent_by(Origin::User),
        Action::CallGo { go }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A closed workspace's idea in conflict: its Show diff opens beside it, so its tab shows. The rule
/// did not know Show diff for an `OpenDiff` (seed 17593).
#[test]
fn a_conflicts_diff_shows_its_viewers_tab() {
    let file = "/raw/ideas/1.md";
    replay(&[
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        idea_at(file).sent_by(Origin::User),
        Action::SpaceHide { index: None }.sent_by(Origin::User),
        Action::ViewerRecovered { file: file.into(), text: "x".into(), stamp: Some([0, 1, 0]) }.sent_by(Origin::User),
        Action::ViewerConflict { pane: 2, choice: crate::caret::Choice::Diff }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// An idea with unsaved text closed: the rule did not know its "Close?" (seed 25847).
#[test]
fn an_unsaved_idea_closed_asks_about_its_text() {
    let file = "/raw/ideas/1.md";
    replay(&[
        idea_at(file).sent_by(Origin::User),
        Action::ViewerRecovered { file: file.into(), text: "x".into(), stamp: Some([2, 1, 0]) }.sent_by(Origin::User),
        Action::Close { pane: None }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A marked tab's terminal, set Off, closed and gone to again: it is Off at once, as its record
/// says. The rule knew only an app's pane, whose level waits for its window (seed 36836).
#[test]
fn a_marked_tabs_terminal_takes_back_its_level() {
    let mark =
        Action::MarkAdd { of: MarkOf::Tab(None), name: Some("zoom".into()), key: None, uid: "u4".into(), cwds: vec![] };
    let mut run = Run::default();
    for sent in [
        Action::OpenCompose { text: "a".into() },
        Action::ComposeEnter,
        Action::Split { axis: Axis::Down, kind: Kind::Terminal },
        Action::AgentLevel { pane: None, level: Level::Off },
        mark,
        Action::CloseTabAsked { index: None, running: vec![] },
        Action::MarkGo { mark: MarkRef::Name("zoom".into()), axis: Axis::Right },
    ] {
        run.step(sent.into()).unwrap();
    }
    assert_eq!(run.m.agent.chosen.values().collect::<Vec<_>>(), [&Level::Off]);
}

/// A client said the settings' agent started, and their line went from the notices. Only the runner
/// says an agent started now (seed 10942, with the apps' makers).
#[test]
fn a_client_starts_no_agent() {
    let session = Some("8f14e45f-ceea-467f-a8d3-0242ac130003".into());
    replay(&[
        Action::SettingsRead { text: "{".into(), written: false }.sent_by(Origin::User),
        Action::SettingsDispatch { file: "/o/settings.json".into() }.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session, at: 61 }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// The user's + on a file's line while a workspace's name was typed: the name's typing ended and a
/// comment's began. The rule wanted no typing after (seed 35268).
#[test]
fn a_comment_started_ends_the_typing_of_a_name() {
    let path = "/raw/ideas/0.md";
    replay(&[
        idea_at(path).sent_by(Origin::User),
        Action::ViewerText { pane: 1, path: path.into(), file: path.into(), text: "a\nb\n".into(), stamp: None }
            .sent_by(Origin::User),
        Action::WorkbookEdit { workbook: 1 }.sent_by(Origin::User),
        Action::ViewerComment { pane: 1, line: 1 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The recogniser went while the pinned sidebar showed the transcript, which closed. The rule let
/// only a section's going close it (seed 49842).
#[test]
fn a_transcript_with_no_recogniser_closes_the_sidebar() {
    replay(&[
        Action::SidebarPin.sent_by(Origin::User),
        Action::ListenAvailable { on: true }.sent_by(Origin::System),
        Action::RailSelect { item: RailItem::Transcript }.sent_by(Origin::User),
        Action::ListenAvailable { on: false }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// The user picked a project no task names, and a client filed their line: the task does not tell
/// it. The rule wanted the project on the task (seed 53102).
#[test]
fn a_client_files_the_users_line_without_its_untold_project() {
    let path = "/projects/2";
    let project =
        Project { path: path.into(), title: "".into(), note: None, modified: 6000, front: Default::default() };
    replay(&[
        Action::SetProjects { on: false, listed: vec![project], areas: vec![], ideas: None }.sent_by(Origin::User),
        Action::ProjectNewTask { path: path.into() }.sent_by(Origin::User),
        Action::ComposeTag { mark: '^' }.sent_by(Origin::System),
        Action::ComposeSubmit { open: true }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// An ask's task was filed as the user wrote a new one: its conversation went over to it and took
/// their box (seed 1400).
#[test]
fn an_asks_filed_task_leaves_the_users_box() {
    replay(&[
        Action::OpenCompose { text: "fix zoom >ap".into() }.sent_by(Origin::User),
        Action::AskBarSubmit { text: "tile slack and zoom".into() }.sent_by(Origin::User),
        Action::SayToggle { id: "x".into(), at: 0 }.sent_by(Origin::User),
        Action::SpaceOpen { space: Owner::Task { id: 1 } }.sent_by(Origin::User),
        Action::AskTaskFiled { ask: 1, task: 1 }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A session being gone on with was made a task: its resume stayed the session's, and the chat
/// typed in lost the keyboard (seed 60727).
#[test]
fn a_session_adopted_as_it_resumes_keeps_the_keyboard() {
    let found = |cwd: &str| Found {
        runner: "claude".into(),
        id: "s1".into(),
        cwd: cwd.into(),
        repo: "/code/app".into(),
        started: Some(1),
        last_activity: Some(999_000),
        len: None,
        active: false,
        station: None,
        label: None,
        title: None,
        model: None,
        held: false,
        subagents: 0,
        sub_files: vec![],
    };
    let (runner, id) = ("claude".to_string(), "s1".to_string());
    replay(&[
        Action::SetSessions { found: vec![found("/code/app")], day: 0 }.sent_by(Origin::User),
        Action::SessionOpen { runner: runner.clone(), id: id.clone() }.sent_by(Origin::User),
        Action::SetSessions { found: vec![], day: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::SetSessions { found: vec![found("/code/app-2")], day: 1 }.sent_by(Origin::System),
        Action::SessionAdopt { runner, id }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A device's message to a cleaned task took it up again, and its worktree could not be made: it is
/// refused, as one to a done task is (seed 60457).
#[test]
fn a_device_messages_no_cleaned_task() {
    let tasks = r#"[{"id":7,"title":"x","state":"cleaned","priority":3,"agent":"claude","later":{"then":"start","when":{"at":1},"worktree":{"repo":"/code/app","seed":3}}}]"#;
    let grants = crate::model::remote::Grants { read: true, answer: true, start: true, control: true };
    replay(&[
        restore_tasks(tasks, 7).sent_by(Origin::System),
        Action::RowSnooze { id: 7, until: 1 }.sent_by(Origin::Socket),
        Action::RemoteMessage { task: 7, text: "rebase it".into() }.sent_by(Origin::Remote(grants)),
    ])
    .unwrap();
}

/// An idea open in two workspaces was read as no text in one, which stayed on the other's text
/// (seed 79656).
#[test]
fn a_viewer_of_no_text_leaves_the_text_another_types_in() {
    let path = "/raw/ideas/2.md";
    let open = || idea_at(path).sent_by(Origin::User);
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        open(),
        Action::SpaceHide { index: None }.sent_by(Origin::User),
        open(),
        Action::ViewerRead { pane: 3, path: path.into(), read: crate::viewer::Read::NotFile }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Home on show, the side rail kept the last workspace's city: the rule wanted none (seed 2655).
#[test]
fn the_side_rail_keeps_a_city_on_home() {
    let app = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
    let line = Action::TaskFromLine {
        line: "fix zoom >app".into(),
        known: Known::default(),
        open: false,
        body: None,
        by: None,
    };
    let display = |uid: &str, x| Display {
        uid: uid.into(),
        frame: Frame { x, y: 0.0, w: 1728.0, h: 1117.0 },
        scale: 2.0,
        visible: None,
    };
    let displays = vec![display("d1", 0.0), display("d2", 1728.0)];
    replay(&[
        Action::SetRepos { repos: vec![app] }.sent_by(Origin::User),
        line.sent_by(Origin::User),
        Action::SpaceOpen { space: Owner::Task { id: 1 } }.sent_by(Origin::User),
        Action::TaskDismiss { id: 1 }.sent_by(Origin::User),
        Action::SetDisplays { displays, main: Some("d1".into()) }.sent_by(Origin::System),
        Action::SideRail(crate::model::side_rail::Act::Code).sent_by(Origin::User),
    ])
    .unwrap();
}

/// Comment mode on an Electron app: its tree filled, it is read again. The rule let only the user's own
/// step read a window (seed 9497).
#[test]
fn a_window_pointed_at_is_read_again_once_its_tree_fills() {
    replay(&[
        Action::CommentStart { draft: "d1".into(), word: "k3f9a2c41b7d".into(), images: true, chat: false }
            .sent_by(Origin::User),
        Action::CommentPoint { at: [700.0, 60.0], window: Some(screen_window(11, false)) }.sent_by(Origin::User),
        Action::AxModeChecked { pid: 501, check: 1, already: false }.sent_by(Origin::System),
        Action::AxModeFilled { pid: 501, filled: true }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A viewer scrolled down, its text read again far shorter: it is not left past the end (seed 3483).
#[test]
fn a_text_read_again_shorter_keeps_its_view_within() {
    let note = "/projects/3/README.md";
    let project = Project {
        path: "/projects/3".into(),
        title: "x".into(),
        note: Some(note.into()),
        modified: 0,
        front: Default::default(),
    };
    let read =
        Action::ViewerText { pane: 1, path: note.into(), file: note.into(), text: "".into(), stamp: Some([1, 0, 0]) };
    replay(&[
        Action::ProjectMade { area: false, project, stamp: Some([1, 0, 1]) }.sent_by(Origin::User),
        Action::ViewerScrolled { pane: 1, top: 296, most: 79, page: 18 }.sent_by(Origin::System),
        read.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The app just made cannot open in Design: the shell's answer says why. The rule wanted only the
/// user's own step to say so (seed 3122).
#[test]
fn a_design_that_cannot_open_says_why() {
    let app = |id: &str| crate::applets::App { id: id.into(), name: "x".into(), why: None, about: Default::default() };
    let start = crate::applets::Start::Words { words: "a timer".into() };
    let shut = crate::model::design::DesignNews::Shut { why: "no room".into() };
    replay(&[
        Action::SetApplets { on: true, listed: vec![app("one")] }.sent_by(Origin::System),
        Action::AppletMade { app: app("two"), start }.sent_by(Origin::System),
        Action::DesignSaid { id: 1, news: shut }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// An app made ends the user's wait for a mark's letter, as any step of theirs, and its Design's line
/// takes the keyboard. The rule wanted nothing typed in after it (seed 16500).
#[test]
fn an_app_made_ends_a_marks_wait_and_types_in_design() {
    let app = crate::applets::App { id: "wheel".into(), name: "x".into(), why: None, about: Default::default() };
    let start = crate::applets::Start::Words { words: "a wheel".into() };
    replay(&[
        Action::SetApplets { on: true, listed: vec![] }.sent_by(Origin::User),
        Action::MarkPrefix.sent_by(Origin::User),
        Action::AppletMade { app, start }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// An app made again while another tab is on show goes to the pane that has it, as opening its page
/// does. The rule did not know the action (seed 3189).
#[test]
fn an_app_made_shows_the_tab_that_has_it() {
    let app = || crate::applets::App { id: "wheel".into(), name: "x".into(), why: None, about: Default::default() };
    let start = crate::applets::Start::Words { words: "a wheel".into() };
    let tree = |name: &str, path: &str| Worktree { name: name.into(), path: path.into(), branch: None, locked: false };
    let repo = Repo {
        name: "canvas".into(),
        path: "/code/app".into(),
        branch: None,
        worktrees: vec![tree("two", "/code/app-2")],
    };
    let added = Action::WorktreeAdded {
        repo: "/code/app".into(),
        path: "/code/app-2".into(),
        asked: "/code/app".into(),
        fresh: false,
        repos: vec![repo],
    };
    replay(&[
        Action::SetApplets { on: true, listed: vec![app()] }.sent_by(Origin::System),
        Action::PageOpen { page: crate::model::web::Page::App { id: "wheel".into() } }.sent_by(Origin::User),
        added.sent_by(Origin::System),
        Action::AppletMade { app: app(), start }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A project's link to a page a pane of another tab shows goes there. The rule did not know the
/// action (seed 63302).
#[test]
fn a_projects_link_shows_the_tab_that_has_its_page() {
    let url = || "https://example.com/a".to_string();
    let links = vec![NoteLink { text: "x".into(), place: To::Web(url()) }];
    let front = Front { links, ..Default::default() };
    let project = Project { path: "/projects/0".into(), title: "x".into(), note: None, modified: 1, front };
    replay(&[
        Action::SetProjects { on: true, listed: vec![project], areas: vec![], ideas: None }.sent_by(Origin::User),
        Action::LinkOpen { url: url(), pane: Some(0), browser: false }.sent_by(Origin::User),
        Action::SpaceHistory { steps: -1 }.sent_by(Origin::System),
        Action::ProjectLink { path: "/projects/0".into(), at: 0, axis: Axis::Right }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// An app page opened again: the pane that shows it is focused. The rule did not know that either
/// (seed 19498).
#[test]
fn a_page_opened_again_shows_the_tab_that_has_it() {
    let app = || crate::applets::App { id: "wheel".into(), name: "x".into(), why: None, about: Default::default() };
    let tree = |name: &str, path: &str| Worktree { name: name.into(), path: path.into(), branch: None, locked: false };
    let repo = Repo {
        name: "canvas".into(),
        path: "/code/app".into(),
        branch: None,
        worktrees: vec![tree("two", "/code/app-2")],
    };
    let added = Action::WorktreeAdded {
        repo: "/code/app".into(),
        path: "/code/app-2".into(),
        asked: "/code/app".into(),
        fresh: false,
        repos: vec![repo],
    };
    replay(&[
        Action::SetApplets { on: true, listed: vec![app()] }.sent_by(Origin::System),
        Action::PageOpen { page: crate::model::web::Page::App { id: "wheel".into() } }.sent_by(Origin::User),
        added.sent_by(Origin::System),
        Action::PageOpen { page: crate::model::web::Page::App { id: "wheel".into() } }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A project made again, its note open on the file it links to: the caret goes after that text, not
/// after the new note's (seed 51391).
#[test]
fn a_note_made_again_puts_the_caret_in_the_text_its_page_shows() {
    let made = |title: &str| {
        let note = Some("/projects/0/README.md".into());
        let project =
            Project { path: "/projects/0".into(), title: title.into(), note, modified: 1, front: Default::default() };
        Action::ProjectMade { area: true, project, stamp: Some([1, 0, 1]) }.sent_by(Origin::User)
    };
    let read = Action::ViewerText {
        pane: 1,
        path: "/projects/0/README.md".into(),
        file: "/w/real.rs".into(),
        text: "e\u{301} 👍🏽 x\n\ny".into(),
        stamp: None,
    };
    replay(&[made("x"), read.sent_by(Origin::User), made("a longer title than its text")]).unwrap();
}

/// The list's row selected, a task proposes a setting and joins the other under Needs you: its old
/// heading went after the selection settled, which was left past the last row (seed 45550).
#[test]
fn a_task_that_asks_moves_and_the_selection_follows_its_row() {
    let file = |line: &str| Action::TaskFromLine {
        line: line.into(),
        known: Known::default(),
        open: true,
        body: None,
        by: None,
    };
    let propose = Action::SettingPropose {
        task: 2,
        key: "tasks_view".into(),
        value: "\"project\"".into(),
        why: "".into(),
        current: None,
        now: 1,
    };
    replay(&[
        Action::ToggleSection { section: Section::Tasks }.sent_by(Origin::User),
        file("deploy fix").sent_by(Origin::System),
        file("tile slack").sent_by(Origin::System),
        Action::FocusList.sent_by(Origin::User),
        Action::TaskSetState { id: 1, state: State::NeedsYou }.sent_by(Origin::User),
        // The last row: task 2.
        Action::ListMove { delta: -2 }.sent_by(Origin::User),
        propose.sent_by(Origin::User),
    ])
    .unwrap();
}

/// ↵ on a line that calls two agents, part of it a client's: the box keeps it and says why. The rule
/// wanted a task filed (seed 25438).
#[test]
fn a_call_a_client_wrote_in_stays_in_the_box() {
    replay(&[
        Action::OpenCompose { text: "@claude-opus-5-5 @codex-gpt-6-astra P9".into() }.sent_by(Origin::User),
        Action::FieldEdit { edit: Edit::Insert("\r\n👍🏽👨\u{200d}👩\u{200d}👧".into()) }.sent_by(Origin::Socket),
        Action::ComposeSubmit { open: false }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// ⌃U far past a short text's end: a page up, then back to the caret's line. The rule wanted the first
/// scroll to be where it stays (seed 21840).
#[test]
fn a_page_past_the_end_ends_at_the_carets_line() {
    let note = Some("/projects/3/README.md".into());
    let project =
        Project { path: "/projects/3".into(), title: "x".into(), note, modified: 60_000, front: Default::default() };
    replay(&[
        Action::ProjectMade { area: false, project, stamp: Some([1, 0, 1]) }.sent_by(Origin::User),
        Action::ViewerScrolled { pane: 1, top: 127, most: 280, page: 16 }.sent_by(Origin::User),
        Action::ViewerKey { key: "ctrl-u".into() }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// An idea not kept, then a to-do of the same ask: the task keeps the newer for a restart (seed 252).
#[test]
fn what_waits_in_a_task_is_kept_as_it_is_now() {
    let change = crate::todo::Change::Add { words: "a made-up to-do".into() };
    replay(&[
        Action::AskIdeaFiled { ask: 0, text: "a made-up idea".into(), filed: Err("no room".into()) }
            .sent_by(Origin::System),
        Action::AskTodoWritten { ask: 0, change, written: Err("no room".into()), undo: None }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A call began: its member's memory, kept by ottospace alone, is not in its task's file. The rule
/// took that for a task that reads back changed (seed 15036).
#[test]
fn a_members_memory_is_not_in_its_tasks_file() {
    let tasks = r#"[{"id":53,"title":"x","state":"needs_you","priority":3,"board":{"phase":"filed","members":[{"name":"codex","seat":"making"}]}},{"id":54,"title":"y","state":"needs_you","priority":3}]"#;
    let grants = crate::model::remote::Grants { read: true, answer: true, start: true, control: true };
    replay(&[
        Action::SetSavedAgents { saved: vec![], dir: Some("/home/agents".into()) }.sent_by(Origin::User),
        restore_tasks(tasks, 54).sent_by(Origin::System),
        Action::AgentMemory { id: 54, text: "## General\n- [k] x\n".into() }.sent_by(Origin::Socket),
        Action::RemoteMessage { task: 53, text: "rebase it".into() }.sent_by(Origin::Remote(grants)),
    ])
    .unwrap();
}

fn unbundled(window: u32, title: &str, name: &str) -> Kind {
    Kind::App { window, title: title.into(), bundle: None, name: name.into() }
}

/// A client's "in a terminal" went to an agent's pane in a closing workspace: the workspace stayed
/// closing, but the pane came in front of the tab it was behind (seed 11504).
#[test]
fn a_client_shows_no_pane_of_a_closing_workspace() {
    let notes = "/Users/me/My Notes";
    let repo =
        |name: &str, path: &str, worktrees| Repo { name: name.into(), path: path.into(), branch: None, worktrees };
    let tree = |name: &str, path: &str| Worktree { name: name.into(), path: path.into(), branch: None, locked: false };
    let at = |id: &str, waits_for| InPane {
        pane: 2,
        runner: "claude".into(),
        id: id.into(),
        last_activity: None,
        len: None,
        waits_for,
        cwd: None,
        busy: false,
    };
    let open = |kind, axis, beside| Action::Open { kind, axis, beside }.sent_by(Origin::User);
    replay(&[
        open(unbundled(1, "w1", "app"), Axis::Right, None),
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        open(unbundled(2, "general", "Slack"), Axis::Down, Some(1)),
        open(unbundled(3, "w3", "app"), Axis::Right, None),
        Action::SetRepos { repos: vec![repo("~/", notes, vec![])] }.sent_by(Origin::Socket),
        open(Kind::Empty, Axis::Down, Some(2)),
        Action::OpenRepo { path: notes.into(), axis: Axis::Down }.sent_by(Origin::User),
        Action::WorktreeAdded {
            repo: notes.into(),
            path: notes.into(),
            asked: "/code/canvas".into(),
            fresh: false,
            repos: vec![
                repo("x", "/x", vec![tree("My Project", "/tmp")]),
                repo("canvas", "/code/app", vec![tree("", "/y"), tree("2048", notes)]),
            ],
        }
        .sent_by(Origin::User),
        Action::SpaceHide { index: None }.sent_by(Origin::User),
        Action::RepoClick { path: "/tmp".into(), axis: Axis::Down }.sent_by(Origin::Socket),
        Action::SessionsInPanes { found: vec![at("a", None), at("b", Some(WaitsFor::Question))] }.sent_by(Origin::User),
        Action::SpaceHide { index: None }.sent_by(Origin::User),
        Action::TerminalAgentGo.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// A client's tasks, none, took the place of the user's: a closing workspace's pane of one gone was
/// emptied. Only ottospace reads the files now (seed 11875).
#[test]
fn a_client_restores_no_tasks() {
    let running = |pane| Running { pane, program: None, background: false };
    let task = Action::TaskAdd {
        title: "x".into(),
        priority: 9,
        state: State::NeedsYou,
        tab: Some(0),
        assign: Assign::default(),
    };
    replay(&[
        Action::Open { kind: unbundled(1, "w1", "app"), axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: unbundled(2, "general", "Slack"), axis: Axis::Down, beside: Some(1) }
            .sent_by(Origin::User),
        Action::NewTab.sent_by(Origin::User),
        task.sent_by(Origin::User),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::WorkbookNew { uid: "00000000000000a3".into() }.sent_by(Origin::User),
        Action::TaskDismiss { id: 1 }.sent_by(Origin::User),
        Action::SpaceHideAsked { index: None, running: vec![running(2), running(4)] }.sent_by(Origin::User),
        restore_tasks("[]", 5).sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// An idea's time to be saved outlived its save: the next action, though refused, cleared it (seed 280).
#[test]
fn a_saved_idea_is_due_no_more() {
    replay(&[
        idea_at("/raw/ideas/0.md").into(),
        Action::ViewerInput { input: crate::caret::Input::Paste { text: "é".into() }, at: 2962 }.into(),
        Action::IdeasSave.sent_by(Origin::System),
        Action::RoutineArm { name: "routine-1".into(), on: true }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// Esc in the sidebar, opened over the new-task box, opened the closed conversation behind it with no pane
/// (seed 140, with the apps' makers).
#[test]
fn esc_in_the_sidebar_opens_no_closed_conversation() {
    let assign = Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign }.into(),
        Action::TaskTalk { id: 1 }.into(),
        Action::TalkStart.into(),
        Action::TalkToggle.into(),
        Action::FocusList.into(),
        Action::LeaveList.into(),
    ])
    .unwrap();
}

/// Esc in the sidebar, opened from the empty place a new tab left the conversation over, gave the keyboard to a
/// pane that was not on show (seed 229, with New project's maker).
#[test]
fn esc_in_the_sidebar_over_a_new_empty_tab_keeps_the_keyboard_on_show() {
    let assign = Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign }.into(),
        Action::TaskTalk { id: 1 }.into(),
        Action::NewEmptyTab.into(),
        Action::FocusList.into(),
        Action::LeaveList.into(),
    ])
    .unwrap();
}

/// A viewer's close asks about its unsaved text, which `check` did not know (seed 855, with the apps' makers).
#[test]
fn a_recovered_notes_close_asks_about_its_text() {
    let file = "/raw/ideas/0.md";
    replay(&[
        idea_at(file).into(),
        Action::ViewerRecovered { file: file.into(), text: "x".into(), stamp: None }.sent_by(Origin::System),
        Action::Close { pane: None }.into(),
    ])
    .unwrap();
}

/// An app made while another's first version is: the toast that says where it waits, which the run did not
/// know (seeds 243 and 1073).
#[test]
fn an_app_made_behind_another_says_where_it_waits() {
    let made = |id: &str| {
        let app = crate::applets::App { id: id.into(), name: id.into(), why: None, about: Default::default() };
        Action::AppletMade { app, start: crate::applets::Start::Words { words: id.into() } }.sent_by(Origin::System)
    };
    let on = Action::SetApplets { on: true, listed: vec![] }.sent_by(Origin::System);
    replay(&[on, made("wheel"), made("notes")]).unwrap();
}

/// A dismissed task's card clicked: its session was resumed, as only Resume and ⌘↵ may (seed 14).
#[test]
fn a_dismissed_tasks_card_starts_nothing() {
    let tasks = r#"[{"id":1,"title":"zoom","state":"captured","priority":3,"dismissed":true,"project":null,"agent":null,"paths":[],"skills":[],"created":null,"session":{"runner":"codex","id":"s1"},"title_generated":false,"materials":[],"refs":[]}]"#;
    replay(&[
        restore_tasks(tasks, 1).sent_by(Origin::System),
        Action::TaskCard { id: 1, ticket: None }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A new worktree's name was taken and its repository gone from the list by then: another was asked for there
/// (seed 231, with the ghost cursor's makers).
#[test]
fn a_taken_worktree_is_not_asked_again_of_a_repository_gone() {
    let repo = |name: &str| Repo { name: name.into(), path: format!("/code/{name}"), branch: None, worktrees: vec![] };
    let dirs = RepoDirs { dirs: vec![], fixed: false, worktrees: Some("/w".into()), clone: None };
    let made = "/w/app/steady-badger-codex";
    let own = Worktree { name: "app".into(), path: made.into(), branch: None, locked: false };
    let asked = "/w/app/swift-robin".to_string();
    replay(&[
        Action::SetRepoDirs { dirs }.sent_by(Origin::User),
        Action::WorktreeAdded {
            repo: "/code/app".into(),
            path: made.into(),
            asked: made.into(),
            fresh: true,
            repos: vec![Repo { worktrees: vec![own], ..repo("app") }],
        }
        .sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::CaptureStart {
            pane: None,
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        }
        .sent_by(Origin::User),
        Action::ComposeEnter.sent_by(Origin::User),
        Action::WorktreeFailed { asked, fresh: true, taken: true, repos: vec![repo("other")] }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A message's ended session opened: History took it in the order of the sessions at work, not newest
/// first (seed 93, with `ViewerRested`'s maker).
#[test]
fn a_messages_ended_session_joins_history_newest_first() {
    let found = |id: &str, active, last| Found {
        runner: "claude".into(),
        id: id.into(),
        cwd: "/code/app".into(),
        repo: "/code/app".into(),
        last_activity: Some(last),
        active,
        started: None,
        len: None,
        station: None,
        label: None,
        title: None,
        model: None,
        held: false,
        subagents: 0,
        sub_files: vec![],
    };
    let go = crate::model::call_rows::Go::Session {
        runner: "claude".into(),
        id: "s1".into(),
        found: Some(Box::new(found("s1", false, 201_000_000))),
    };
    replay(&[
        Action::SetHistory { on: true, listed: vec![found("s2", true, 1_000_000)] }.sent_by(Origin::System),
        Action::CallGo { go }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A snoozed task's conversation, its pane still open, focused: the drawer was on it, the space on no
/// task (seed 308, with `terminal_open`'s maker).
#[test]
fn a_snoozed_tasks_conversation_focused_is_in_front_again() {
    replay(&[
        Action::OpenCompose { text: "fix zoom >ap".into() }.sent_by(Origin::User),
        Action::ComposeEnter.sent_by(Origin::User),
        Action::TaskAwait { id: 1, until: None }.sent_by(Origin::User),
        Action::Focus { pane: 1 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 203, with `AskBarLooked`'s maker: Done taken back while a member's agent still stopped, its worktree
/// went once the agent did.
#[test]
fn seed_203_a_done_taken_back_keeps_a_members_worktree() {
    let path = "/w/app/steady-badger-claude".to_string();
    let app = |worktrees| Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees };
    let branch = Some("steady-badger-claude".into());
    let made = app(vec![Worktree { name: "app".into(), path: path.clone(), branch, locked: false }]);
    let dirs = RepoDirs { dirs: vec![], fixed: false, worktrees: Some("/w".into()), clone: None };
    replay(&[
        Action::SetRepoDirs { dirs }.sent_by(Origin::User),
        Action::SetRepos { repos: vec![app(vec![])] }.sent_by(Origin::User),
        restore_tasks(
            r#"[{"id":1,"title":"host","state":"triaged","priority":2,"repo":"/code/app","board":{"answered":false,
            "began":0,"ended":null,"members":[{"name":"claude","seat":"making","spent":0},{"name":"codex","seat":"making",
            "spent":0}],"no_builds":false,"phase":"filed","posts":[],"shared":false}}]"#,
            0,
        )
        .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::WorktreeAdded {
            repo: "/code/app".into(),
            path: path.clone(),
            asked: path,
            fresh: true,
            repos: vec![made],
        }
        .sent_by(Origin::User),
        Action::TaskDoneAsked { id: 1, running: vec![] }.sent_by(Origin::User),
        Action::TaskSetState { id: 1, state: State::Stale }.sent_by(Origin::User),
        Action::AgentExited { task: Subject::Task(2) }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 791: the last pane beside the inspector's closed, and its empty tab went with it, the inspector left behind.
#[test]
fn seed_791_the_inspector_goes_with_a_tab_that_went_after_it() {
    let app = Repo { name: "app".into(), path: "app".into(), branch: Some("main".into()), worktrees: vec![] };
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::PaneTabNew.sent_by(Origin::User),
        Action::WorktreeAdded {
            repo: "/code/canvas".into(),
            path: "app".into(),
            asked: "/tmp".into(),
            fresh: true,
            repos: vec![app],
        }
        .sent_by(Origin::User),
        Action::SelectTab { index: 2 }.sent_by(Origin::User),
        Action::InspectorOpen { pane: 2, app: "Notes".into() }.sent_by(Origin::User),
        Action::Close { pane: Some(1) }.sent_by(Origin::User),
        Action::Tick { now: 200000000 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 123: a device's message to a held task filled the user's empty tab with its conversation, focused.
#[test]
fn seed_123_a_remote_message_to_a_held_task_leaves_the_view_alone() {
    replay(&[
        Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::Triaged,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::NewEmptyTab.sent_by(Origin::User),
        Action::TaskAwait { id: 1, until: None }.sent_by(Origin::User),
        Action::RemoteMessage { task: 1, text: "rebase it".into() }.sent_by(Origin::Remote(
            crate::model::remote::Grants { read: true, answer: true, start: true, control: false },
        )),
    ])
    .unwrap();
}

/// Who sees a comment, said of a pane with none while a tab's name was typed, left the name being
/// typed: it is the comment being typed whose wait goes on (seed 1157, with `ViewerRecovered`'s maker).
#[test]
fn seed_1157_a_tabs_name_being_typed_ends_with_a_threads_act() {
    use crate::model::threads::{Audience, ThreadAct};
    replay(&[
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.into(),
        Action::TabEdit { tab: Some(1) }.into(),
        Action::Thread { pane: 1, thread: 2, act: ThreadAct::To(Audience::Pr) }.into(),
    ])
    .unwrap();
}

/// A recording started at the clock's last ms ends in its own step (seed 42, with the mode's maker).
#[test]
fn a_recording_at_the_clocks_end_starts_and_stops_at_once() {
    replay(&[
        Action::TaskAdd {
            title: "zoom".into(),
            priority: 9,
            state: State::Parked,
            tab: None,
            assign: Assign::default(),
        }
        .into(),
        Action::Adopt { kind: Kind::Terminal, beside: None, seen: None }.sent_by(Origin::Socket),
        Action::Tick { now: u64::MAX }.into(),
        Action::TaskCard { id: 1, ticket: None }.into(),
        Action::OpenPicker { axis: Axis::Down, new_tab: true, items: vec![PickItem::Terminal] }.into(),
        Action::PickerChoose { index: None }.sent_by(Origin::Socket),
        Action::PaneRecordStart { pane: 3, task: 1, ms: Some(0) }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// Tasks read back from disk replace a draft's sender, and its drafts with it (seed 864, with the
/// machine suggestion's makers).
#[test]
fn tasks_read_back_take_their_drafts_with_them() {
    let task = r#"[{"id":7,"title":"zoom","state":"triaged","priority":3,"dismissed":false,"project":null,"agent":null,"paths":[],"skills":[],"created":null,"session":null,"title_generated":false,"materials":[],"refs":[]}]"#;
    let given = crate::drafts::Given {
        to: Subject::Session { runner: "claude".into(), id: "none".into() },
        text: "the cause is X".into(),
        why: "it helps".into(),
    };
    replay(&[
        restore_tasks(task, 5).sent_by(Origin::User),
        Action::SessionSendDraft { from: 7, given: Box::new(given), title: None, at: 60000 }.sent_by(Origin::System),
        restore_tasks(task, 0).sent_by(Origin::System),
    ])
    .unwrap();
}

/// The user's app open with a rect of no size is refused, and keeps the inspector's filter (seed
/// 598, with the machine suggestion's makers).
#[test]
fn the_users_app_open_of_no_size_changes_nothing() {
    replay(&[
        Action::Open {
            kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .into(),
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.into(),
        Action::Open {
            kind: Kind::App {
                window: 2,
                title: "general".into(),
                bundle: Some("com.slack".into()),
                name: "Slack".into(),
            },
            axis: Axis::Down,
            beside: Some(1),
        }
        .into(),
        Action::Open {
            kind: Kind::App { window: 3, title: "w3".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .into(),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        Action::InspectorOpen { pane: 5, app: "Fixture".into() }.into(),
        Action::AppOpen { app: "slack".into(), region: Some(Region::Rect(Frame { x: 0.0, y: 0.0, w: 0.0, h: 480.0 })) }
            .into(),
    ])
    .unwrap();
}

/// The briefer's answer while its setting is off changes nothing (`briefing_allows`), so the user's
/// is no act of theirs: a mark's wait goes on, as under a feature off (seed 44, with Ask's slip maker).
#[test]
fn a_briefers_answer_with_briefs_off_leaves_a_marks_wait() {
    replay(&[
        Action::SettingsRead { text: r#"{"summarize": {"task_summaries": false}}"#.into(), written: true }.into(),
        Action::MarkPrefix.into(),
        Action::TaskSummarized { id: 1000000000, item: 31, answer: Ok("not a brief".into()) }.into(),
    ])
    .unwrap();
}

/// A routine run's `normal` verdict makes it done and sets it aside, as Done does: its workspace's
/// front goes with it (seed 703, with Ask's slip maker).
#[test]
fn a_routine_runs_normal_verdict_sets_it_aside_from_the_front() {
    let run = r#"[{"id":56,"title":"flicker","state":"needs_you","priority":0,"dismissed":false,"project":null,
        "repo":null,"agent":null,"paths":[],"resolved":[],"skills":[],"created":null,"session":null,
        "title_generated":false,"materials":[],"refs":[],"routine":"routine-0"}]"#;
    replay(&[
        restore_tasks(run, 100).sent_by(Origin::System),
        Action::OpenOwned { kind: Kind::Terminal, axis: Axis::Down, beside: None, cwd: None, owner: 56 }
            .sent_by(Origin::System),
        Action::RoutineVerdict { task: 56, text: Some(r#"{"level":"normal"}"#.into()), report: None }
            .sent_by(Origin::System),
    ])
    .unwrap();
}

/// TalkCycle with a new empty tab kept in front of a pane: that pane, stacked
/// behind, took the focus, a pane in no layout (seed 179, with a limit maker). Its tab in front does.
#[test]
fn talk_cycle_from_a_new_tab_focuses_a_pane_its_tab_holds() {
    let add = |title: &str, priority| Action::TaskAdd {
        title: title.into(),
        priority,
        state: State::Triaged,
        tab: None,
        assign: Assign::default(),
    };
    let card = Said::Permission {
        ticket: 1,
        tool: "AskUserQuestion".into(),
        label: "AskUserQuestion".into(),
        detail: Text::default(),
        len: 0,
        cut: false,
        claim: Text::default(),
        questions: vec![crate::ask::tests::question(2, false)],
    };
    replay(&[
        add("a", 2).into(),
        add("b", 1).into(),
        Action::TaskTalk { id: 2 }.into(),
        Action::TalkStart.into(),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents { task: Subject::Task(2), events: vec![Said::TurnStarted, card], at: 5 }
            .sent_by(Origin::System),
        Action::TaskGo { id: None }.into(),
        Action::OverlayDismiss.into(),
        set_features(&[]).sent_by(Origin::System),
        Action::NewEmptyTab.into(),
        Action::TalkCycle { delta: 1 }.into(),
    ])
    .unwrap();
}

/// An item of ‹'s list goes back to its space: a change of the tab on show the check did not allow
/// (xreview of #1171).
#[test]
fn an_item_of_the_back_list_changes_the_tab_on_show() {
    replay(&[
        Action::WorkbookNew { uid: "00000000000000e1".into() }.into(),
        Action::WorkbookNew { uid: "00000000000000e2".into() }.into(),
        Action::SpaceSelect { index: 0 }.into(),
        Action::SpaceSelect { index: 1 }.into(),
        Action::RowMenu { row: MenuOf::Back, dots: None, keys: false }.into(),
        Action::RowMenuChoose { index: Some(0) }.into(),
    ])
    .unwrap();
}

/// The user's click on a pull request's mark opens it in a web pane (#1208): the check allowed a
/// web pane only from a link (seed 704, with the limit's makers).
#[test]
fn a_users_pr_click_opens_a_web_pane() {
    use crate::prs::{Branch, Login, Named, Pr};
    let repo = Repo { name: "app".into(), path: "/code/app-2".into(), branch: Some("main".into()), worktrees: vec![] };
    let pr = Pr {
        author: None,
        files: None,
        number: 178,
        title: Some("/".into()),
        is_draft: true,
        head_ref_name: Some("main".into()),
        base_ref_name: None,
        mergeable: None,
        merge_state_status: None,
        review_decision: None,
        status_check_rollup: None,
        url: Some("https://github.com/o/r/pull/1".into()),
        head_repository_owner: Some(Login { login: "o".into() }),
        head_repository: Some(Named { name: "r".into() }),
        is_cross_repository: false,
        head_ref_oid: None,
        state: None,
    };
    let branch = Branch {
        path: "/code/app-2".into(),
        name: "main".into(),
        slug: Some("o/r".into()),
        tracked: false,
        upstream: None,
        oid: None,
        prs: None,
    };
    replay(&[
        Action::RepoAdd { dir: "/code/app-2".into(), found: vec![repo] }.into(),
        Action::SetPrs { repo: "/code/app-2".into(), prs: vec![pr], branches: vec![branch] }.sent_by(Origin::System),
        Action::PrOpen { path: "/code/app-2".into(), browser: false }.into(),
    ])
    .unwrap();
}

/// The transcript's mic stopped, as the shell reports it (#1150): said as a refusal of the shell's
/// step, which the toast never shows (seed 1851, with one more maker). It is a failure now.
#[test]
fn the_shells_mic_lost_says_the_transcript_hears_the_app_alone() {
    let app = Kind::App { window: 3, title: "w3".into(), bundle: None, name: "app".into() };
    replay(&[
        Action::Open { kind: app, axis: Axis::Right, beside: None }.into(),
        Action::ListenAvailable { on: true }.sent_by(Origin::System),
        Action::SettingsRead { text: "{\"opacity\": 0.1}".into(), written: false }.into(),
        Action::ListenStart { source: crate::listen::Source::Pane(1), mic: false, id: "t2".into(), at: 0 }.into(),
        Action::ListenMicLost { id: "t2".into(), why: crate::listen::MicLost::Changed, at: 1 }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A task's `OpenOwned` of an empty pane kept its folder, a terminal's, so the pane filled as a
/// terminal started there, not in its tab's checkout (seed 1689). Only a terminal takes it.
#[test]
fn an_owned_empty_pane_takes_no_folder() {
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Running, tab: None, assign: Assign::default() }
            .into(),
        Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::NeedsYou,
            tab: None,
            assign: Assign::default(),
        }
        .into(),
        Action::TaskFromLine {
            line: "fix zoom #canvas >app p1".into(),
            known: Known::default(),
            open: false,
            body: None,
            by: None,
        }
        .into(),
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.into(),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        Action::EditSettings { file: "/o/settings.json".into() }.into(),
        Action::TaskFromLine { line: "b".into(), known: Known::default(), open: false, body: None, by: None }.into(),
        Action::OpenOwned { kind: Kind::Empty, axis: Axis::Down, beside: None, cwd: Some("/w/x".into()), owner: 4 }
            .into(),
        Action::Fill { pane: 4, kind: Kind::Terminal }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// Import Sign-in opened again over its open dialog ends the old import before the new one lists:
/// the check took that end for one with the dialog left open (seed 525). It is the old one's.
#[test]
fn cookie_import_opened_again_ends_the_old_import_first() {
    replay(&[
        Action::OpenDiff { path: "/w/app/src/main.rs".into(), beside: None }.sent_by(Origin::Socket),
        Action::EditSettings { file: "/o/settings.json".into() }.into(),
        Action::WebNew { axis: Axis::Down }.into(),
        Action::CookieImportOpen { pane: 3 }.into(),
        Action::CookieImportOpen { pane: 3 }.into(),
    ])
    .unwrap();
}

/// With tabs in panes, the user's click on the rail cell of a conversation in its pane toggled it
/// closed and opened the box in the collapsed drawer (seed 341). The drawer stays collapsed.
#[test]
fn a_rail_click_on_a_conversation_in_its_pane_leaves_the_drawer_collapsed() {
    replay(&[
        set_features(&["place_box"]).sent_by(Origin::User),
        Action::TaskFromLine { line: "a".into(), known: Known::default(), open: true, body: None, by: None }.into(),
        Action::RailSelect { item: RailItem::Task { id: 1 } }.into(),
    ])
    .unwrap();
}

/// A repository named over `MAX_TAG` (its name 994 chars) completed after `>`: the check wanted it read
/// as the line's repository, but a name that long is no tag by rule (seed 70).
#[test]
fn a_repository_named_past_the_longest_tag_completes_as_title_text() {
    let repo = Repo { name: "q".repeat(994), path: "/code/app-2".into(), branch: None, worktrees: vec![] };
    replay(&[
        Action::SetRepos { repos: vec![repo] }.into(),
        Action::RepoNewTask { path: "/code/app-2".into(), axis: Axis::Right }.into(),
        Action::ComposeTag { mark: '>' }.sent_by(Origin::System),
        Action::ComposeComplete.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A pick in the ☕ menu writes the settings as `Awake` does: its check took only the direct action.
#[test]
fn a_pick_in_the_awake_menu_saves_it() {
    replay(&[
        Action::RowMenu { row: crate::row_menu::MenuOf::Awake, dots: None, keys: false }.into(),
        Action::RowMenuChoose { index: Some(2) }.into(),
    ])
    .unwrap();
}

/// A routine's report page, marked: recorded as a terminal, so the mark stood for a pane of
/// another kind (seed 931). A page is not marked.
#[test]
fn a_report_page_is_not_marked() {
    let task =
        r#"[{"id":1,"title":"r","state":"done","priority":1,"created":1,"routine":"routine-0","report":"html"}]"#;
    replay(&[
        restore_tasks(task, 1).sent_by(Origin::System),
        Action::PageOpen { page: crate::model::web::Page::Report { task: 1 } }.into(),
        Action::MarkAdd { of: MarkOf::Pane(None), name: None, key: Some('a'), uid: "u1".into(), cwds: vec![] }.into(),
    ])
    .unwrap();
}

/// A task's workspace whose tab a system's close took stayed listed with no tab once the task
/// was dismissed: unbound after the step's sweep of such workspaces (seed 669).
#[test]
fn a_dismissed_tasks_workspace_with_no_tab_goes() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::TaskFromLine { line: "@codex".into(), known: Known::default(), open: true, body: None, by: None }
            .sent_by(Origin::User),
        Action::AgentExited { task: Subject::Task(1) }.sent_by(Origin::User),
        Action::CloseTab { index: None }.sent_by(Origin::System),
        Action::RowDismiss { id: 1 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A ⌘E pick into a waiting slot was still pending when the slot filled; the next pane opened (an
/// explorer) took that pick as its own and ended the filled slot.
#[test]
fn seed_825_a_slot_filled_before_its_pick_opens_stays_a_slot() {
    let look = |windows: &str| {
        slot_windows(&format!(
            "{{\"bundle\":null,\"name\":\"app\",\"running\":true,\"windows\":[{windows}],\"displays\":[{{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}}],\"frontmost\":null}}"
        ))
    };
    let mut run = Run::default();
    let steps = [
        Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.into(),
        slot_make(1, 1, "{\"select\":{},\"pick\":\"any\",\"matching\":\"automatic\",\"absent\":\"wait\",\"closed\":\"keep\"}").into(),
        Action::SlotGiveBack { pane: 1 }.into(),
        look("").sent_by(Origin::System),
        look("{\"pid\":0,\"window\":2,\"title\":\"w2\",\"identifier\":null,\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false}").sent_by(Origin::System),
        Action::SetRepos { repos: vec![Repo { name: "Notes".into(), path: "/Users/me/My Notes".into(), branch: None, worktrees: vec![] }] }.sent_by(Origin::System),
        Action::OpenPicker { axis: Axis::Right, new_tab: false, items: vec![PickItem::Window { app: "app".into(), window: 1, title: "w1".into(), pane: None, frame: Frame { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, subrole: "".into() }] }.sent_by(Origin::System),
        // Its host is pending (`HostPicked`) when the slot's own window fills it.
        Action::PickerChoose { index: Some(0) }.into(),
        slot_hosted(1, "{\"type\":\"app\",\"window\":2,\"title\":\"w2\",\"name\":\"app\"}").sent_by(Origin::System),
        Action::ExplorerOpen { root: Some("/Users/me/My Notes".into()), axis: Axis::Right }.into(),
    ];
    steps.into_iter().try_for_each(|sent| run.step(sent)).unwrap();
    // Still the slot, its window in it; the explorer beside it.
    assert!(run.m.slots.contains_key(&1), "the slot ended");
    assert!(matches!(run.m.pane(1).map(|p| &p.kind), Some(Kind::App { window: 2, .. })), "the slot lost its window");
}

/// Tabs in panes turned on stacked the open conversation's new pane over the picture being
/// annotated: annotate mode stayed on, its picture hidden.
#[test]
fn seed_296_a_conversations_pane_over_the_annotated_picture_ends_the_markup() {
    replay(&[
        restore_layout("{\"version\":1,\"selected\":0,\"tabs\":[{\"title\":\"Tab 1\",\"focused\":1,\"layout\":{\"leaf\":1},\"panes\":[{\"id\":1,\"kind\":{\"type\":\"terminal\"}}]}]}", "[]", "\"/code/app\"", false).sent_by(Origin::User),
        Action::TaskFromLine { line: "a".into(), known: Known::default(), open: true, body: None, by: None }.sent_by(Origin::User),
        Action::CaptureStart { pane: None, draft: "d".into(), word: "k3f9a2c41b7d".into(), facts: vec![], images: true }
            .sent_by(Origin::User),
        set_features(&[]).sent_by(Origin::System),
    ])
    .unwrap();
}

/// A conversation's pane reopened it after an outside click folded the drawer, but not the drawer's state: the
/// next step, even a refused one, opened it.
#[test]
fn seed_703_a_refused_step_leaves_the_drawer_as_it_was() {
    replay(&[
        set_features(&["place_box"]).sent_by(Origin::User),
        Action::TaskAdd {
            title: "zoom".into(),
            priority: 200,
            state: State::Cleaned,
            tab: None,
            assign: Assign::default(),
        }
        .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::OverlayDismiss.sent_by(Origin::User),
        Action::TalkModel { model: "claude-haiku-5-5".into() }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// Slots off left a waiting slot's pane an empty pane a mark waits to fill; a new conversation
/// then filled it, still listed as waiting.
#[test]
fn seed_1497_a_conversation_leaves_a_waiting_pane_alone() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open {
            kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .sent_by(Origin::User),
        slot_make(
            2,
            1,
            "{\"select\":{},\"pick\":\"any\",\"matching\":\"automatic\",\"absent\":\"wait\",\"closed\":\"keep\"}",
        )
        .sent_by(Origin::User),
        Action::SlotGiveBack { pane: 2 }.sent_by(Origin::User),
        Action::OpenCompose { text: "fix zoom >ap".into() }.sent_by(Origin::User),
        Action::SetFeatures { features: Features::all() }.sent_by(Origin::System),
        Action::ComposeSubmit { open: true }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Restored tasks dropped an adopted session's task: its pane went empty, but the box missed the
/// arrival, so the next step, a refused one too, took it in (`place_seen`).
#[test]
fn seed_265_a_gone_tasks_pane_emptied_is_seen_by_the_place_box() {
    let found = Found {
        runner: "codex".into(),
        id: "s1".into(),
        cwd: "/code/app".into(),
        repo: "/code/app".into(),
        started: None,
        last_activity: None,
        len: None,
        active: true,
        station: None,
        label: None,
        title: None,
        model: None,
        held: false,
        subagents: 0,
        sub_files: vec![],
    };
    replay(&[
        Action::SetSessions { found: vec![found], day: 0 }.sent_by(Origin::System),
        set_features(&["place_box"]).sent_by(Origin::User),
        Action::SessionAdopt { runner: "codex".into(), id: "s1".into() }.sent_by(Origin::User),
        restore_tasks("[]", 0).sent_by(Origin::User),
        Action::ReorderCancel.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// A conversation's pane stacked over a terminal in visual mode left visual mode on the pane behind it.
#[test]
fn a_conversations_pane_stacked_over_a_terminal_in_visual_mode_ends_it() {
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::ToggleVisual.sent_by(Origin::User),
        set_features(&[]).sent_by(Origin::System),
    ])
    .unwrap();
}

/// Pane tabs turned on (decisions off) folded a live app pane's tab into the task's space, its
/// conversation's pane in front: the app kept the keyboard off screen.
#[test]
fn seed_1_parks_a_live_app_folded_away() {
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(2),
            events: vec![
                Said::TurnStarted,
                Said::Permission {
                    ticket: 1,
                    tool: "AskUserQuestion".into(),
                    label: "AskUserQuestion".into(),
                    detail: Text::new(&"x".repeat(0)),
                    len: 0,
                    cut: false,
                    claim: Text::new(&"x".repeat(0)),
                    questions: vec![crate::ask::tests::question(2, false)],
                },
            ],
            at: 5,
        }
        .sent_by(Origin::System),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::Open {
            kind: Kind::App { window: 9, title: "w9".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .sent_by(Origin::User),
        Action::Enter { pane: 2 }.sent_by(Origin::User),
        set_features(&["code_city", "city_goto", "routines", "place_box", "task_names", "task_summaries", "skills"])
            .sent_by(Origin::User),
    ])
    .unwrap();
}

/// A client closed a hidden pane of the chat the user typed in, another pane of it on show: it took the keys.
#[test]
fn seed_266_a_hidden_pane_of_the_chat_closed_keeps_its_keys() {
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(1),
            events: vec![
                Said::TurnStarted,
                Said::Permission {
                    ticket: 1,
                    tool: "AskUserQuestion".into(),
                    label: "AskUserQuestion".into(),
                    detail: Text::new(""),
                    len: 0,
                    cut: false,
                    claim: Text::new(""),
                    questions: vec![crate::ask::tests::question(2, false)],
                },
            ],
            at: 5,
        }
        .sent_by(Origin::System),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::Close { pane: Some(1) }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// A client closed the pane of the chat the user typed in: it took the keys from the chat.
#[test]
fn seed_237_a_client_leaves_the_chats_pane_open() {
    replay(&[
        set_features(&[]).sent_by(Origin::System),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::TaskFromLine { line: "deploy".into(), known: Known::default(), open: true, body: None, by: None }
            .sent_by(Origin::User),
        Action::Close { pane: Some(2) }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// Pane tabs turned on folded an empty tab on show behind the kept one, and the swap took the keys
/// from the chat typed in.
#[test]
fn seed_242_keeps_the_chats_keys() {
    let task = |title: &str, priority| Action::TaskAdd {
        title: title.into(),
        priority,
        state: State::Triaged,
        tab: None,
        assign: Assign::default(),
    };
    replay(&[
        task("a", 2).sent_by(Origin::User),
        task("b", 1).sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::NewTab.sent_by(Origin::User),
        Action::TaskCard { id: 2, ticket: Some(2) }.sent_by(Origin::User),
        set_features(&[]).sent_by(Origin::System),
    ])
    .unwrap();
}

/// A page's DevTools are not marked: kept as an empty pane, the mark stood for nothing.
#[test]
fn seed_1663_a_pages_devtools_are_not_marked() {
    replay(&[
        Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false }.sent_by(Origin::User),
        Action::WebTools { axis: Axis::Right }.sent_by(Origin::User),
        Action::MarkAdd { of: MarkOf::Pane(None), name: None, key: Some('c'), uid: "u1".into(), cwds: vec![] }
            .sent_by(Origin::System),
    ])
    .unwrap();
}

/// Filing with `place_box` on and no agent to start arrives at the task's empty tab: its box opens there.
#[test]
fn seed_1310_filing_arrives_at_an_empty_place_that_opens_its_box() {
    replay(&[
        Action::OpenCompose { text: "fix zoom >ap".into() }.sent_by(Origin::User),
        Action::SetAgents {
            claude: Some(vec![]),
            codex: Some(vec![]),
            default: Some(">\u{feff}\0\u{7f}".into()),
            effort: None,
            shows: View::Native,
        }
        .sent_by(Origin::Socket),
        set_features(&["place_box"]).sent_by(Origin::User),
        Action::ComposeSubmit { open: true }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A picture zoomed from a fit of 0 (a pane with no size yet) zoomed to 0, under `MIN_ZOOM`.
#[test]
fn seed_1010_a_picture_zoomed_from_no_size_stays_fitted() {
    let app = Kind::App { window: 9, title: "w9".into(), bundle: None, name: "app".into() };
    let picture = crate::viewer::Read::Picture { width: 640, height: 480, frames: 1, bytes: 1000 };
    replay(&[
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: app, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::Open { kind: Kind::Empty, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::OpenFile {
            path: "/w/notes.txt".into(),
            axis: Axis::Right,
            beside: Some(2),
            reuse: true,
            at: None,
            owner: None,
            tab: false,
        }
        .sent_by(Origin::User),
        Action::ViewerRead { pane: 4, path: "/w/notes.txt".into(), read: picture }.sent_by(Origin::System),
        Action::DropPane { source: 4, target: 3, zone: Zone::Center }.sent_by(Origin::User),
        Action::ViewerZoom { pane: None, step: crate::viewer::ZoomStep::By { factor: 1.1 }, fit: 0.0 }
            .sent_by(Origin::User),
    ])
    .unwrap();
}

/// An agent started at the clock's last millisecond: when its sent mood ends overflowed.
#[test]
fn seed_1782_an_agent_started_at_the_last_millisecond_ends_its_mood_in_range() {
    let known =
        Known { names: Names { agents: vec!["claude".into()], skills: vec![] }, paths: vec![], entries: vec![] };
    replay(&[
        Action::TaskFromLine { line: "fix".into(), known, open: true, body: None, by: None }.sent_by(Origin::User),
        Action::Tick { now: u64::MAX }.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 94 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Later on a task whose agent runs, then a report of done: the check took it for the user's
/// Done with its agent still at work.
#[test]
fn seed_1585_a_report_of_done_on_a_later_waits_for_its_agent() {
    replay(&[
        Action::OpenCompose { text: "fix zoom >ap".into() }.sent_by(Origin::User),
        Action::ComposeEnter.sent_by(Origin::User),
        Action::TaskAwait { id: 1, until: None }.sent_by(Origin::User),
        Action::TaskSetState { id: 1, state: State::Done }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 225: a device's send now of a queue a failed send left is a message sent, as the user's
/// Send all: its dial moves.
#[test]
fn seed_225_a_devices_send_now_moves_the_dial_as_a_message_sent() {
    let add = |title: &str, priority| {
        let assign = Assign::default();
        Action::TaskAdd { title: title.into(), priority, state: State::Triaged, tab: None, assign }
            .sent_by(Origin::User)
    };
    let device = crate::model::remote::Grants { read: true, answer: true, start: true, control: false };
    replay(&[
        add("a", 2),
        add("b", 1),
        Action::TaskTalk { id: 2 }.into(),
        Action::TalkStart.into(),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentSendFailed { task: Subject::Task(2), text: "and the docs".into(), images: vec![] }
            .sent_by(Origin::System),
        Action::RemoteSendNow { task: 2 }.sent_by(Origin::Remote(device)),
    ])
    .unwrap();
}

/// Done on a task put away with Later, its agent running: the snooze woke it once the agent
/// stopped, off the put-away list though done, its Done's Undo offered for a task not put away.
#[test]
fn seed_34_done_ends_a_later() {
    let add = |title: &str, priority| {
        let assign = Assign::default();
        Action::TaskAdd { title: title.into(), priority, state: State::Triaged, tab: None, assign }
            .sent_by(Origin::User)
    };
    replay(&[
        add("a", 2),
        add("b", 1),
        Action::TaskTalk { id: 2 }.into(),
        Action::TalkStart.into(),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::TaskAwait { id: 2, until: None }.into(),
        Action::TaskDone { id: 2 }.into(),
    ])
    .unwrap();
}

/// A link a web pane of another tab showed: the user's click brought that tab forward, as #656
/// means it to, and the check took it for a tab changed by itself.
#[test]
fn seed_1129_a_link_open_in_another_tabs_pane_shows_that_tab() {
    let found = |id: &str, last_activity, active| Found {
        runner: "claude".into(),
        id: id.into(),
        cwd: "/code/app".into(),
        repo: "/code/app".into(),
        started: Some(1),
        last_activity: Some(last_activity),
        len: None,
        active,
        station: None,
        label: None,
        title: None,
        model: None,
        held: false,
        subagents: 0,
        sub_files: vec![],
    };
    replay(&[
        Action::SetSessions { found: vec![found("s1", 999000, true), found("s2", 5, false)], day: 0 }.into(),
        Action::LinkOpen { url: "http://example.com".into(), pane: None, browser: false }.into(),
        Action::SessionAdopt { runner: "claude".into(), id: "s1".into() }.into(),
        Action::LinkOpen { url: "http://example.com".into(), pane: Some(3), browser: false }.into(),
    ])
    .unwrap();
}

/// `place_box` turned on over an empty tab: a client's refused step after it opened nothing.
#[test]
fn seed_1372_a_refused_step_opens_no_box_at_an_empty_place() {
    replay(&[
        Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false }.sent_by(Origin::User),
        Action::CloseTabAsked {
            index: None,
            running: vec![
                Running { pane: 1, program: None, background: false },
                Running { pane: 2, program: None, background: false },
            ],
        }
        .sent_by(Origin::System),
        Action::NewEmptyTab.sent_by(Origin::User),
        set_features(&["place_box"]).sent_by(Origin::User),
        Action::DictateCancel.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// An agent sent a message at the clock's end: when its `Sent` mood ends overflowed.
#[test]
fn seed_212_a_message_sent_at_the_clocks_end_does_not_overflow() {
    let known = Known {
        names: Names { agents: vec!["claude".into(), "codex".into()], skills: vec![] },
        paths: vec![],
        entries: vec!["~/My Notes/".into(), "/src/export".into()],
    };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskFromLine {
            line: "zoom  flicker  p0  $code-review".into(),
            known,
            open: true,
            body: None,
            by: None,
        }
        .sent_by(Origin::User),
        Action::Tick { now: u64::MAX }.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(3), session: None, at: 72 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Snooze on a task held from Tasks while its agent ran: it stayed parked, snoozed, never woke.
#[test]
fn seed_140_a_held_task_is_not_snoozed() {
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::TaskHold { id: 1 }.sent_by(Origin::User),
        Action::TaskAwait { id: 1, until: None }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A capture started over the new-task box with one long line: the bar's title kept the box's
/// field, 20,000 characters, not a title's 500 (only a box of several lines was made one).
#[test]
fn a_capture_over_a_long_line_cuts_it_to_a_title() {
    let long = "x".repeat(3504);
    replay(&[
        Action::OpenCompose { text: long }.sent_by(Origin::User),
        Action::CaptureStart {
            pane: None,
            draft: "u2".into(),
            word: "w0rdw0rdw0rd".into(),
            facts: Vec::new(),
            images: true,
        }
        .sent_by(Origin::User),
    ])
    .unwrap();
}

/// A terminal session opened in place (`terminal_tasks`), then the user's Resume: it went on in
/// a tab of its own, so a TalkStart changed the tab on show. Gone on with, it stays in place.
#[test]
fn resuming_a_session_opened_in_place_keeps_the_tab_on_show() {
    let idle = Found {
        runner: "claude".into(),
        id: "8f14e45f-ceea-467f-a8d3-0242ac130001".into(),
        cwd: "/code/app".into(),
        repo: "/code/app".into(),
        started: Some(1),
        len: None,
        last_activity: Some(5),
        active: false,
        station: None,
        label: None,
        title: None,
        model: None,
        held: false,
        subagents: 0,
        sub_files: Vec::new(),
    };
    replay(&[
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.into(),
        Action::SetSessions { found: vec![idle], day: 0 }.sent_by(Origin::System),
        Action::SessionOpen { runner: "claude".into(), id: "8f14e45f-ceea-467f-a8d3-0242ac130001".into() }.into(),
        Action::TalkStart.into(),
    ])
    .unwrap();
}

/// The status bar's "in a terminal" (`TerminalAgentGo`) goes to that agent's pane, in another
/// tab: the check had no place for it among the actions that select a tab.
#[test]
fn going_to_an_agent_in_a_terminal_selects_its_tab() {
    let session = |id: &str, last: u64, active: bool| Found {
        runner: "claude".into(),
        id: id.into(),
        cwd: "/code/app".into(),
        repo: "/code/app".into(),
        started: Some(1),
        len: None,
        last_activity: Some(last),
        active,
        station: None,
        label: None,
        title: None,
        model: None,
        held: false,
        subagents: 0,
        sub_files: Vec::new(),
    };
    let in_pane = |id: &str| InPane {
        pane: 1,
        runner: "claude".into(),
        id: id.into(),
        len: None,
        last_activity: None,
        waits_for: Some(WaitsFor::Turn),
        cwd: None,
        busy: false,
    };
    replay(&[
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.into(),
        Action::SetSessions { found: vec![session("s1", 999000, true), session("s2", 5, false)], day: 0 }.into(),
        Action::WorkbookNew { uid: "00000000000000a1".into() }.into(),
        Action::SessionsInPanes { found: vec![in_pane("\u{202e}abc\u{7f}/p"), in_pane("s1")] }.sent_by(Origin::Socket),
        Action::TerminalAgentGo.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// ⋯'s Clear slot on a filled slot is the user's Clear: the check took the menu's choice for a
/// slot ended some other way with its app in it (xreview, #416).
#[test]
fn a_menus_clear_slot_on_a_filled_slot_is_the_users_clear() {
    let app = Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() };
    replay(&[
        Action::Open { kind: app, axis: Axis::Right, beside: None }.into(),
        Action::SlotMake { pane: 1, pid: 0, slot: crate::slot::Slot::default() }.into(),
        Action::RowMenu { row: MenuOf::Pane(1), dots: None, keys: true }.into(),
        Action::RowMenuChoose { index: Some(1) }.into(),
    ])
    .unwrap();
}

/// A card's row (`TaskCard`) brings its card to the front, by design: the check took that new
/// order for a changed transcript.
#[test]
fn a_cards_row_brings_its_card_to_the_front_and_changes_nothing_else() {
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .into(),
        Action::TaskTalk { id: 1 }.into(),
        Action::TalkStart.into(),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(1),
            events: vec![
                Said::TurnStarted,
                Said::Permission {
                    ticket: 1,
                    tool: "AskUserQuestion".into(),
                    label: "AskUserQuestion".into(),
                    detail: Text::new(""),
                    len: 0,
                    cut: false,
                    claim: Text::new(""),
                    questions: vec![crate::ask::tests::question(2, false)],
                },
            ],
            at: 5,
        }
        .sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(1),
            events: vec![Said::Permission {
                ticket: 0,
                tool: "Bash".into(),
                label: "fix".into(),
                detail: Text::new(&"x".repeat(28)),
                len: 9,
                cut: false,
                claim: Text::new(""),
                questions: vec![],
            }],
            at: 0,
        }
        .sent_by(Origin::System),
        Action::TaskCard { id: 1, ticket: Some(0) }.into(),
    ])
    .unwrap();
}

/// ⇧↵ with a picker's list open took its row, as ↵ does, and the check took it for a lost task.
#[test]
fn seed_667_enter_in_a_pickers_list_takes_its_row() {
    replay(&[
        Action::OpenCompose { text: "deploy @codex-gpt-6-astra x".into() }.into(),
        Action::ComposePicker { mark: Some('@') }.sent_by(Origin::Socket),
        Action::ComposeSubmit { open: false }.into(),
    ])
    .unwrap();
}

/// ⇧Tab's step through the box's pickers added a huge `delta` and overflowed: one step, whatever it is.
#[test]
fn seed_255_a_picker_step_is_one_step() {
    replay(&[
        Action::OpenCompose { text: "fix".into() }.sent_by(Origin::Socket),
        Action::ComposePickerStep { delta: i32::MAX }.into(),
    ])
    .unwrap();
}

/// ⌘⇧N over the palette opened the quick box under it: it waits, as ⌘N's box does.
#[test]
fn seed_50_the_quick_box_waits_for_the_palette() {
    replay(&[
        set_features(&[]).sent_by(Origin::System),
        Action::PaletteFeatures.into(),
        Action::QuickOpen { now: u64::MAX, word: "w0rdw0rdw0rd".into(), transcript: None }.into(),
    ])
    .unwrap();
}

/// ⌘⇧N in visual mode opened the box under it: it waits, as ⌘N's box does.
#[test]
fn seed_249_the_quick_box_waits_for_visual_mode() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        set_features(&[]).sent_by(Origin::System),
        Action::ToggleVisual.into(),
        Action::QuickOpen { now: u64::MAX, word: "w0rdw0rdw0rd".into(), transcript: Some("/t/today.md".into()) }.into(),
    ])
    .unwrap();
}

/// Repos' overlay closed by a step kept its heads until the next step cleared them: a client's
/// refused action then changed the model. They go in the step that closes it.
#[test]
fn seed_527_heads_read_with_repos_closed_are_not_kept() {
    replay(&[
        Action::SetRepos {
            repos: vec![Repo {
                name: "app".into(),
                path: "/code/app".into(),
                branch: Some("main".into()),
                worktrees: vec![Worktree {
                    name: "app-2".into(),
                    path: "/code/app-2".into(),
                    branch: None,
                    locked: false,
                }],
            }],
        }
        .sent_by(Origin::User),
        set_features(&[]).sent_by(Origin::User),
        Action::FocusList.sent_by(Origin::User),
        Action::SetHeads { heads: vec![("/code/app".into(), 80), ("/code/app-2".into(), 240)], at: 988, calm: true }
            .sent_by(Origin::System),
        Action::Open { kind: Kind::Empty, axis: Axis::Down, beside: None }.sent_by(Origin::User),
        Action::CalendarRetry.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// A waiting session's pane in another tab: a click on its row (from a timer here) showed that
/// tab. A row's click stays in the tab on show; only ⌘J goes to another.
#[test]
fn seed_513_a_waiting_sessions_row_does_not_change_the_tab() {
    let at = |id: &str, waits_for, pane| InPane {
        pane,
        runner: "claude".into(),
        id: id.into(),
        len: None,
        last_activity: None,
        waits_for,
        cwd: None,
        busy: false,
    };
    let found = |id: &str, last_activity, active| Found {
        runner: "claude".into(),
        id: id.into(),
        cwd: "/code/app".into(),
        repo: "/code/app".into(),
        started: Some(1),
        len: None,
        last_activity,
        active,
        station: None,
        label: None,
        title: None,
        model: None,
        held: false,
        subagents: 0,
        sub_files: Vec::new(),
    };
    replay(&[
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::SetSessions { found: vec![found("s1", Some(999000), true), found("s2", Some(5), false)], day: 0 }
            .sent_by(Origin::User),
        Action::SelectTab { index: 1 }.sent_by(Origin::User),
        Action::SessionsInPanes {
            found: vec![at("s9", Some(WaitsFor::Input), 7), at("s2", Some(WaitsFor::Permission), 1)],
        }
        .sent_by(Origin::User),
        Action::SessionClick { runner: "claude".into(), id: "s2".into() }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A done task restored with its own worktree removed, its record from disk: opening it again
/// (its card) added it back on a branch git refuses. A record is checked before it is added back.
#[test]
fn seed_633_a_restored_worktree_record_is_checked_before_it_is_added_back() {
    replay(&[
        restore_tasks("[{\"id\":4294967295,\"title\":\"deploy\",\"state\":\"triaged\",\"priority\":1,\"snoozed_until\":200000000,\"dismissed\":true,\"project\":null,\"repo\":\"/code/canvas\",\"folder\":\"$s\",\"agent\":null,\"paths\":[\"............................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................................\",\"/Users/me/My Notes\"],\"resolved\":[\"/code/canvas\"],\"skills\":[\"deploy\",\"$s\"],\"created\":null,\"session\":null,\"title_generated\":true,\"materials\":[\"/etc/passwd\",\"1-w0rdw0rdw0rd/2.json\"],\"refs\":[],\"started_at\":0,\"work\":[{\"runner\":\"claude\",\"session\":\"\\\\ \",\"clock\":{\"ms\":0,\"last\":60000,\"day\":6000,\"day_ms\":0},\"tokens\":[{\"model\":\"claude-opus-5-5\",\"sub\":false,\"input\":18446744073709551615,\"output\":7,\"cached\":30000}],\"context\":null,\"window\":null}]},{\"id\":6,\"title\":\"fix\",\"state\":\"done\",\"priority\":9,\"snoozed_until\":null,\"dismissed\":false,\"project\":null,\"repo\":null,\"made\":{\"repo\":\"/Users/me/My Notes\",\"branch\":\"\u{200b}\\tq\",\"path\":\"/code/app-2/src\",\"asked\":\"/code/app-2/src\",\"root\":\"/w\",\"removed\":true},\"agent\":\"Claude Code\",\"paths\":[],\"resolved\":[],\"skills\":[],\"created\":null,\"session\":null,\"title_generated\":false,\"materials\":[],\"refs\":[],\"started_at\":0,\"finished_at\":1,\"work\":[{\"runner\":\"\u{feff}a\",\"session\":\"@z/p\",\"clock\":{\"ms\":0,\"last\":0,\"day\":60000,\"day_ms\":0},\"tokens\":[{\"model\":\"claude-haiku-5\",\"sub\":false,\"input\":40000,\"output\":18446744073709551615,\"cached\":0}],\"context\":6000,\"window\":null}],\"colour\":3,\"tabs\":[1]},{\"id\":1000000001,\"title\":\"\",\"state\":\"parked\",\"priority\":0,\"snoozed_until\":200000000,\"dismissed\":false,\"project\":\"My Project\",\"repo\":\"\",\"folder\":\"/tmp\",\"agent\":null,\"paths\":[\"@\"],\"resolved\":[\"/code/canvas\",\"/code/canvas\"],\"skills\":[],\"created\":null,\"session\":{\"runner\":\"claude\",\"id\":\"s2\",\"state\":null},\"title_generated\":false,\"materials\":[],\"refs\":[],\"work\":[{\"runner\":\"claude\",\"session\":\"\",\"clock\":{\"ms\":0,\"last\":1,\"day\":0,\"day_ms\":0},\"tokens\":[{\"model\":\"#123a\u{300}\u{301}\u{302}\\t@\",\"sub\":true,\"input\":0,\"output\":0,\"cached\":0},{\"model\":\"claude-haiku-5\",\"sub\":true,\"input\":40000,\"output\":0,\"cached\":0}],\"context\":null,\"window\":null},{\"runner\":\"claude\",\"session\":\"s3\",\"clock\":{\"ms\":6000,\"last\":6000,\"day\":1,\"day_ms\":5999},\"tokens\":[{\"model\":\"gpt-6-astra\",\"sub\":true,\"input\":0,\"output\":7,\"cached\":0},{\"model\":\"not a model\",\"sub\":true,\"input\":1,\"output\":7,\"cached\":0},{\"model\":\"not a model\",\"sub\":false,\"input\":40000,\"output\":7,\"cached\":30000}],\"context\":null,\"window\":null}],\"colour\":7}]", 5).sent_by(Origin::System),
        Action::TaskCard { id: 6, ticket: None }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The user's undo takes the tab of the workspace a "Close?" asks about: the question goes in
/// that step, not at a client's next one (it was dropped before the undo's tabs settled).
#[test]
fn seed_19637_a_close_question_goes_with_the_undo_not_a_clients_step() {
    let steps = [
        Action::TaskAdd {
            title: "a".into(),
            priority: 2,
            state: State::Running,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::NeedsYou,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskFromLine {
            line: "fix zoom #canvas >app p1".into(),
            known: Known { names: Names { agents: vec![], skills: vec![] }, paths: vec![], entries: vec![] },
            open: false,
            body: None,
            by: None,
        }
        .sent_by(Origin::User),
        Action::SpaceOpen { space: Owner::Task { id: 3 } }.sent_by(Origin::User),
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::RowDismiss { id: 3 }.sent_by(Origin::Socket),
        Action::CloseTabAsked {
            index: None,
            running: vec![
                Running { pane: 1, program: None, background: false },
                Running { pane: 3, program: None, background: false },
            ],
        }
        .sent_by(Origin::User),
        Action::TaskUndo.sent_by(Origin::User),
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::Socket),
    ];
    replay(&steps).unwrap();
    // Up after the tab's close was asked; gone with the undo, the user's own step.
    let mut run = Run::default();
    for (at, sent) in steps[..8].iter().enumerate() {
        run.step(sent.clone()).unwrap();
        assert_eq!(run.m.confirm.is_some(), at == 6, "step {at}");
    }
}

/// An agent's exit ends its turn: a turn started in the same batch, after the exit, starts none.
#[test]
fn seed_59164_a_turn_after_the_agent_exited_is_none() {
    replay(&[
        Action::TaskFromLine {
            line: "@claude @Claude Code #Ottospace".into(),
            known: Known {
                names: Names { agents: vec!["codex".into(), "codex-gpt-6-astra".into()], skills: vec![] },
                paths: vec![],
                entries: vec!["/src/export".into()],
            },
            open: true,
            body: None,
            by: None,
        }
        .sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: Some("".into()), at: 79 }.sent_by(Origin::User),
        Action::AgentEvents {
            task: Subject::Task(1),
            events: vec![Said::Exited { code: None, signal: None, details: true }, Said::TurnStarted],
            at: 5000,
        }
        .sent_by(Origin::System),
    ])
    .unwrap();
}

/// A task's runner restored as Codex while its Claude agent's btw is open: the btw goes, as it is
/// offered no more.
#[test]
fn seed_6864_a_btw_goes_once_its_task_names_a_runner_that_takes_none() {
    replay(&[
        Action::TaskAdd { title: "deploy".into(), priority: 1, state: State::Running, tab: None, assign: Assign { agent: Some("claude".into()), effort: None, paths: vec![], resolved: vec![], skills: vec![] } }.sent_by(Origin::User),
        Action::OpenCompose { text: "$>yǅ".into() }.sent_by(Origin::User),
        Action::ComposeEnter.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 40 }.sent_by(Origin::User),
        Action::BtwOpen.sent_by(Origin::User),
        restore_tasks("[{\"id\":2,\"title\":\"x\",\"state\":\"review\",\"priority\":200,\"snoozed_until\":null,\"dismissed\":false,\"project\":null,\"repo\":\"/code/app\",\"agent\":\"codex\",\"paths\":[],\"resolved\":[],\"skills\":[],\"created\":1,\"session\":null,\"title_generated\":false,\"materials\":[],\"refs\":[],\"work\":[]}]", 4294967295).sent_by(Origin::System),
    ])
    .unwrap();
}

/// A client's refused filter-off on a fresh model leaves the model as it was.
#[test]
fn seed_83240_a_refused_inspector_filter_changes_nothing() {
    replay(&[Action::InspectorFilter { on: false }.sent_by(Origin::Socket)]).unwrap();
}

/// git's answer to a + opens the checkout as the user's click would, but leaves the task in front
/// of a workspace as it was: only the user's step says who is in front. Fails on main too.
#[test]
fn seed_81412_a_worktree_answer_takes_no_task_from_the_front() {
    replay(&[
        Action::SetRepos { repos: vec![Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees: vec![Worktree { name: "app-2".into(), path: "/code/app-2".into(), branch: None, locked: false }] }] }.sent_by(Origin::User),
        Action::SetSessions { found: vec![Found { runner: "claude".into(), id: "s1".into(), cwd: "/code/app".into(), repo: "/code/app".into(), started: Some(1), len: None, last_activity: Some(999000), active: true, station: None, label: None, title: None, model: None, held: false, subagents: 0, sub_files: Vec::new() }, Found { runner: "claude".into(), id: "s2".into(), cwd: "/code/app".into(), repo: "/code/app".into(), started: Some(1), len: None, last_activity: Some(5), active: false, station: None, label: None, title: None, model: None, held: false, subagents: 0, sub_files: Vec::new() }], day: 0 }.sent_by(Origin::User),
        Action::SessionAdopt { runner: "claude".into(), id: "s1".into() }.sent_by(Origin::User),
        Action::TaskFromLine { line: "#\"\u{202e}abcمرحبا  $deploy  >canvas  $code-review".into(), known: Known { names: Names { agents: vec!["claude".into(), "claude".into()], skills: vec!["code-review".into(), "\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}\u{feff}".into()] }, paths: vec![], entries: vec!["~/My Notes/".into(), "~/My Notes/".into()] }, open: true, body: None, by: None }.sent_by(Origin::User),
        Action::RepoClick { path: "/code/app-2".into(), axis: Axis::Right }.sent_by(Origin::User),
        Action::WorktreeAdded { repo: "relative".into(), path: "/code/app".into(), asked: "/code/app-2".into(), fresh: true, repos: vec![Repo { name: "canvas".into(), path: "relative".into(), branch: None, worktrees: vec![Worktree { name: "canvas".into(), path: "/code/app".into(), branch: None, locked: false }] }, Repo { name: "app".into(), path: "/tmp".into(), branch: Some("main".into()), worktrees: vec![] }, Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees: vec![Worktree { name: "canvas".into(), path: "/Users/me/My Notes".into(), branch: None, locked: false }, Worktree { name: "$#".into(), path: "İ#".into(), branch: Some("fix/zoom".into()), locked: false }] }] }.sent_by(Origin::System),
    ])
    .unwrap();
}

fn by(origin: Origin, action: Action) -> Envelope {
    action.sent_by(origin)
}

fn split(axis: Axis, kind: Kind) -> Envelope {
    Action::Split { axis, kind }.into()
}

/// A task's read of an app pane lights the dial's Apps station (`app_used`): the check let only
/// the agent's events move a dial (seed 501).
#[test]
fn an_app_read_moves_the_dial() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        Action::CaptureStart {
            pane: None,
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        }
        .into(),
        Action::ComposeSubmit { open: true }.into(),
        by(Origin::System, Action::AgentStarted { task: Subject::Task(1), session: Some("--resume".into()), at: 66 }),
        by(
            Origin::System,
            Action::AppUsed { task: 1, pane: 4, what: AppUse::Read, refused: Some("".into()), at: 6002 },
        ),
    ])
    .unwrap();
}

/// × on a closed temporary workspace's offer closed its panes in the dismissal itself: a
/// dismissal changes nothing else, and only time ends one (seed 908).
#[test]
fn dismissing_a_closed_workspaces_offer_closes_no_pane_itself() {
    let app = Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() };
    replay(&[
        split(Axis::Right, Kind::Terminal),
        Action::Open { kind: app, axis: Axis::Right, beside: None }.into(),
        Action::SpaceHide { index: None }.into(),
        Action::NoticeDismiss { notice: crate::notice::Kind::Undo, text: "Workspace closed".into() }.into(),
    ])
    .unwrap();
}

/// A task filed in a workspace it then made its own, with a default worktree, works there: the
/// rule took only a joined workspace as sharing its repository (seed 1664).
#[test]
fn a_task_that_makes_a_workspace_its_own_shares_its_default() {
    let tree = |name: &str, path: &str| Worktree { name: name.into(), path: path.into(), branch: None, locked: false };
    let repo = Repo { name: "app".into(), path: "".into(), branch: None, worktrees: vec![tree("$", "/code/app-2")] };
    replay(&[
        Action::WorktreeAdded {
            repo: "relative".into(),
            path: "/code/app-2".into(),
            asked: "/code/app-2".into(),
            fresh: false,
            repos: vec![repo],
        }
        .into(),
        Action::OpenCompose { text: "fix #2048".into() }.into(),
        Action::ComposeSubmit { open: true }.into(),
    ])
    .unwrap();
}

/// A client's flags turned transcripts off and ended the user's (seed 534 of the long run). Only
/// ottospace reads the flags, from settings.json.
#[test]
fn a_clients_flags_are_refused() {
    let app = Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() };
    replay(&[
        Action::Open { kind: app, axis: Axis::Right, beside: None }.into(),
        by(Origin::System, Action::ListenFixture),
        Action::ListenToggle { id: "t1".into(), at: 0 }.into(),
        set_features(&["routines"]).sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// A permission in the same batch as its agent's exit put a card up with no agent to answer it.
#[test]
fn a_permission_after_its_agent_exited_puts_up_no_card() {
    let permission = Said::Permission {
        ticket: 0,
        tool: "Bash".into(),
        label: "deploy".into(),
        detail: Text::new("xxxxxx"),
        len: 9,
        cut: true,
        claim: Text::new(""),
        questions: Vec::new(),
    };
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        Action::CaptureStart {
            pane: None,
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        }
        .into(),
        Action::ComposeEnter.into(),
        by(Origin::System, Action::AgentStarted { task: Subject::Task(1), session: None, at: 49 }),
        by(
            Origin::System,
            Action::AgentEvents {
                task: Subject::Task(1),
                events: vec![
                    Said::Exited { code: None, signal: None, details: false },
                    Said::MessageElsewhere,
                    permission,
                ],
                at: 5000,
            },
        ),
    ])
    .unwrap();
}

/// A tab opened by ottospace took the keys from a put-away task's conversation, and closed it (seed 1175).
#[test]
fn a_tab_opened_by_another_leaves_the_chat_typed_in() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        Action::CaptureStart {
            pane: None,
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        }
        .into(),
        restore_tasks("[]", 1000000000).into(),
        Action::ComposeEnter.into(),
        Action::TaskAwait { id: 1000000001, until: None }.into(),
        Action::FocusCycle { delta: 1 }.into(),
        by(Origin::System, Action::NewEmptyTab),
    ])
    .unwrap();
}

/// A notice logged ends no mode, whoever sends it (seed 426).
#[test]
fn a_notice_said_ends_no_sneak_mode() {
    let frame = Frame { x: 0.0, y: 0.0, w: 20.0, h: 20.0 };
    let target = Target { beside: false, frame, source: Source::Own { id: "c0".into() }, clip: None, key: None };
    let notice = crate::notice::Notice { kind: crate::notice::Kind::Told, text: "p1".into() };
    replay(&[Action::Sneak { targets: vec![target] }.into(), by(Origin::User, Action::NoticeSaid { notice, at: 1 })])
        .unwrap();
}

/// Key counts read back from keys.json are the user's again; a client's count adds nothing.
#[test]
fn key_counts_read_back_and_a_clients_count_adds_nothing() {
    let read = r#"{"version":1,"keys":{"copy":{"score":4,"at":1000,"known":false}}}"#;
    replay(&[
        by(Origin::System, restore_key_use(read)),
        by(Origin::Socket, Action::KeyUsed { binding: Binding::Copy, at: 1000 }),
        Action::KeyUsed { binding: Binding::Copy, at: 1000 }.into(),
    ])
    .unwrap();
}

/// ← from the right rail's cell of the conversation on show gave the keyboard to the drawer
/// under the inspector, which still covered it.
#[test]
fn back_from_the_rail_under_the_inspector_shows_the_conversation() {
    let slack =
        Kind::App { window: 7, title: "general".into(), bundle: Some("com.slack".into()), name: "Slack".into() };
    replay(&[
        Action::Open { kind: slack, axis: Axis::Right, beside: None }.into(),
        by(Origin::System, Action::OpenCompose { text: "flicker".into() }),
        Action::ComposeSubmit { open: true }.into(),
        Action::FocusDir { dir: Dir::Right }.into(),
        Action::InspectorOpen { pane: 1, app: "Slack".into() }.into(),
        Action::FocusDir { dir: Dir::Left }.into(),
    ])
    .unwrap();
}

/// An app's tree arrived after the user's first letter, and a new app label went on with it: the
/// user's next letter pressed an element they never saw labelled. (Found by review.)
#[test]
fn an_app_label_drawn_after_the_first_letter_is_not_pressed_by_the_second() {
    let own = |id: &str, x: f64| Target {
        beside: false,
        frame: Frame { x, y: 0., w: 20., h: 20. },
        source: Source::Own { id: id.into() },
        clip: None,
        key: None,
    };
    // 17 controls take one letter each; the ×'s two-letter label starts with the 18th, `o`.
    let mut targets: Vec<Target> = (0..17).map(|i| own(&format!("c{i}"), i as f64 * 30.)).collect();
    targets.push(own("close:1", 600.));
    let button = |x: f64| crate::ax::Node {
        role: "AXButton".into(),
        actions: vec!["AXPress".into()],
        frame: Some(Frame { x, y: 60., w: 30., h: 20. }),
        ..Default::default()
    };
    let root =
        crate::ax::Node { role: "AXWindow".into(), children: vec![button(10.), button(50.)], ..Default::default() };
    let window = Frame { x: 0., y: 0., w: 400., h: 300. };
    let read = sneak_apps::AppRead { window, crop: 0., content: window, root };
    replay(&[
        split(Axis::Right, Kind::Empty),
        Action::Sneak { targets }.into(),
        Action::SneakType { text: "o".into() }.into(),
        by(Origin::System, Action::SneakApp { pane: 1, read: Some(read) }),
        Action::SneakType { text: "s".into() }.into(),
    ])
    .unwrap();
}

/// An app's control had a one-letter label (`s`): one stray key pressed it. (Found by review.)
#[test]
fn one_key_never_presses_in_an_app() {
    let own = Target {
        beside: false,
        frame: Frame { x: 0., y: 0., w: 20., h: 20. },
        source: Source::Own { id: "c0".into() },
        clip: None,
        key: None,
    };
    let button = crate::ax::Node {
        role: "AXButton".into(),
        actions: vec!["AXPress".into()],
        frame: Some(Frame { x: 10., y: 60., w: 30., h: 20. }),
        ..Default::default()
    };
    let root = crate::ax::Node { role: "AXWindow".into(), children: vec![button], ..Default::default() };
    let window = Frame { x: 0., y: 0., w: 400., h: 300. };
    let read = sneak_apps::AppRead { window, crop: 0., content: window, root };
    replay(&[
        split(Axis::Right, Kind::Empty),
        Action::Sneak { targets: vec![own] }.into(),
        by(Origin::System, Action::SneakApp { pane: 1, read: Some(read) }),
        Action::SneakType { text: "s".into() }.into(),
    ])
    .unwrap();
}

/// A listed directory with no text was removed: the change to the settings named nothing.
#[test]
fn a_directory_with_no_text_is_not_removed() {
    replay(&[
        Action::SetRepoDirs {
            dirs: RepoDirs { dirs: vec![RepoDir::new("", "")], fixed: false, worktrees: None, clone: None },
        }
        .sent_by(Origin::Socket),
        Action::RepoRemove { path: "".into() }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// `Open` beside an empty pane of a background tab filled it and focused it: the tab on show
/// then focused a pane it did not hold. The pane's tab now comes forward.
#[test]
fn open_into_an_empty_pane_of_a_background_tab_brings_its_tab_forward() {
    replay(&[
        split(Axis::Right, Kind::Empty),
        Action::NewTab.into(),
        terminal().into(),
        Action::Open { kind: Kind::Terminal, axis: Axis::Down, beside: Some(1) }.into(),
    ])
    .unwrap();
}

/// A terminal took a fit from `PaneWants`, and `Fit` then moved the splits around it.
#[test]
fn only_an_app_pane_takes_a_fit() {
    replay(&[
        terminal().into(),
        Action::PaneWants { pane: 1, content: [400., 600.], outer: [406., 638.], window: [520., 600.] }.into(),
    ])
    .unwrap();
}

/// A measure with a whole size that is no number made `Fit` set a split's ratio to NaN.
#[test]
fn a_fit_from_a_measure_that_is_no_number_moves_nothing() {
    replay(&[
        split(Axis::Right, Kind::Terminal),
        Action::Open { kind: app(1), axis: Axis::Right, beside: None }.into(),
        Action::PaneWants { pane: 2, content: [520., 232.], outer: [f32::INFINITY, 406.], window: [-5., 400.] }.into(),
        Action::Fit { pane: Some(2) }.into(),
    ])
    .unwrap();
}

/// `RestoreTasks` left a tab, and the bar, on a task that was no longer there.
#[test]
fn a_tab_of_a_task_that_is_not_restored_is_a_tab_of_no_task() {
    let add = Action::TaskAdd {
        title: "a".into(),
        priority: 3,
        state: State::Running,
        tab: Some(1),
        assign: Assign::default(),
    };
    replay(&[add.into(), by(Origin::System, Action::RestoreTasks { tasks: Vec::new(), floor: 0 })]).unwrap();
}

/// `ListMove` and `ListSection` added `delta` as an i32: i32::MAX from the socket overflowed.
#[test]
fn a_list_move_by_any_i32_does_not_overflow() {
    replay(&[
        Action::ToggleSection { section: Section::Tasks }.into(),
        Action::FocusList.into(),
        Action::ListMove { delta: 1 }.into(),
        by(Origin::Socket, Action::ListMove { delta: i32::MAX }),
        by(Origin::Socket, Action::ListSection { delta: i32::MAX }),
        by(Origin::Socket, Action::ListSection { delta: i32::MIN }),
    ])
    .unwrap();
}

/// A frame that drew none of the labelled controls left sneak mode on with nothing to type.
#[test]
fn sneak_mode_ends_when_no_labelled_control_is_drawn() {
    replay(&[
        Action::Sneak { targets: controls(2) }.into(),
        by(Origin::System, Action::SneakDrawn { targets: Vec::new() }),
    ])
    .unwrap();
}

/// "Add and start" by the user in visual mode changed tabs under the visual cursor: `TaskOpen`
/// alone would have waited.
#[test]
fn add_and_start_waits_where_opening_a_task_waits() {
    replay(&[
        terminal().into(),
        Action::ToggleVisual.into(),
        Action::TaskFromLine { line: "x".into(), known: Known::default(), open: true, body: None, by: None }.into(),
    ])
    .unwrap();
}

/// A pane mark went on standing for a pane that was closed.
#[test]
fn a_mark_does_not_stand_for_a_closed_pane() {
    replay(&[terminal().into(), mark(MarkOf::Pane(None), 'a', "u1").into(), Action::Close { pane: None }.into()])
        .unwrap();
}

/// `MarkBind` bound any mark to any pane: a tab mark then stood for the tab with the pane's
/// id, and a terminal's mark for an app pane.
#[test]
fn a_mark_is_bound_only_to_a_pane_of_its_kind() {
    replay(&[
        terminal().into(),
        Action::Open { kind: slack(7), axis: Axis::Right, beside: None }.into(),
        mark(MarkOf::Pane(None), 'b', "u2").into(),
        mark(MarkOf::Tab(None), 'c', "u3").into(),
        terminal().into(),
        by(Origin::System, Action::MarkBind { mark: 2, pane: 3 }),
        by(Origin::System, Action::MarkBind { mark: 1, pane: 3 }),
    ])
    .unwrap();
}

/// A tab mark that was removed kept its tab's id; the tab closed; `MarkUndo` put back a mark of
/// a tab that was gone. With one tab it was worse: the tab made next has its id.
#[test]
fn a_removed_mark_put_back_does_not_stand_for_a_tab_closed_since() {
    let steps = [
        terminal().into(),
        mark(MarkOf::Tab(None), 'a', "u1").into(),
        by(Origin::Socket, Action::MarkRemove { mark: MarkRef::Place(0) }),
        by(Origin::System, Action::CloseTab { index: None }),
        Action::NewTab.into(),
        Action::MarkUndo.into(),
    ];
    replay(&[vec![Action::NewTab.into()], steps.to_vec()].concat()).unwrap();
    let mut m = Model::default();
    steps.into_iter().for_each(|step| drop(m.update(step)));
    assert_eq!((m.tabs[0].id, m.marks.list[0].live, m.mark_rows()[0].open), (1, None, false));
}

/// Two marks restored under one `uid` both took the id of the mark that had it.
#[test]
fn two_restored_marks_with_one_uid_get_two_ids() {
    let shell = r#"{"id":"u1","name":"a","target":{"pane":{"kind":{"type":"terminal"}}}}"#;
    replay(&[
        terminal().into(),
        mark(MarkOf::Pane(None), 'a', "u1").into(),
        by(Origin::System, restore_marks(&format!("[{shell},{shell}]"), "{}")),
    ])
    .unwrap();
}

/// A restored mark kept the pane its `uid` stood for, though the file now says it is an app's.
#[test]
fn a_restored_mark_of_another_kind_stands_for_nothing() {
    let safari =
        r#"[{"id":"u1","name":"x","target":{"pane":{"kind":{"type":"app","name":"Safari","title":"general"}}}}]"#;
    replay(&[
        terminal().into(),
        mark(MarkOf::Pane(None), 'a', "u1").into(),
        by(Origin::Socket, restore_marks(safari, "{}")),
    ])
    .unwrap();
}

/// `RestoreMarks` without the mark whose name was being typed left the wait on a mark that was gone.
#[test]
fn a_mark_that_is_not_restored_no_longer_waits_for_its_name() {
    let other = r#"[{"id":"u4","name":"deploy","target":{"tab":{"title":"t","layout":null,"panes":[]}}}]"#;
    replay(&[
        terminal().into(),
        mark(MarkOf::Pane(None), 'a', "u1").into(),
        by(Origin::Socket, Action::MarkEdit { mark: MarkRef::Id(1), field: marks::Field::Name }),
        by(Origin::System, restore_marks(other, "{}")),
    ])
    .unwrap();
}

/// The second mark of a name of `MAX_NAME` characters was named with " 2" after them: 42.
#[test]
fn a_numbered_mark_name_is_no_longer_than_a_name_may_be() {
    let named = |uid: &str| Action::MarkAdd {
        of: MarkOf::Pane(None),
        name: Some("a".repeat(marks::MAX_NAME)),
        key: None,
        uid: uid.into(),
        cwds: Vec::new(),
    };
    replay(&[terminal().into(), named("u1").into(), split(Axis::Down, Kind::Terminal), named("u2").into()]).unwrap();
}

/// Keys this build does not know are written back from every level of `marks.json`: the file,
/// a mark, a tab, a pane, an app. (`check_file` holds the same of every model a run reaches.)
#[test]
fn marks_json_keeps_the_keys_it_does_not_know() {
    let text = r#"{"version": 1, "file": 1, "marks": [
        {"id": "u1", "name": "a", "mark": 2, "target": {"pane": {"kind": {"type": "app", "name": "Slack", "title": "", "app": 3}, "pane": 4}}},
        {"id": "u2", "name": "b", "target": {"tab": {"title": "t", "tab": 5, "layout": {"leaf": 1},
            "panes": [{"id": 1, "kind": {"type": "terminal"}, "pane": 6}]}}}]}"#;
    let loaded = marks::parse(text).unwrap();
    let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    assert_eq!(json(&marks::write(&loaded.marks, &loaded.extra)), json(text));
}

/// The second half of 12: a pane's id and a tab's count from 1 alike, and a mark restored as
/// the other sort of mark kept the number: pane 1's mark, now a tab's, was open on tab 1.
#[test]
fn a_restored_mark_of_the_other_sort_does_not_keep_an_id_that_happens_to_exist() {
    let tab = r#"[{"id":"u1","name":"x","target":{"tab":{"title":"t","layout":{"leaf":1},"panes":[{"id":1,"kind":{"type":"terminal"}}]}}}]"#;
    let pane = r#"[{"id":"u1","name":"x","target":{"pane":{"kind":{"type":"terminal"}}}}]"#;
    for (of, file) in [(MarkOf::Pane(None), tab), (MarkOf::Tab(None), pane)] {
        // Pane 1 is a terminal in tab 1, so either id would pass for the other.
        let steps = [terminal().into(), mark(of, 'a', "u1").into(), by(Origin::System, restore_marks(file, "{}"))];
        replay(&steps).unwrap();
        let mut m = Model::default();
        steps.into_iter().for_each(|step| drop(m.update(step)));
        assert_eq!((m.marks.list[0].live, m.mark_rows()[0].open), (None, false), "{file}");
    }
}

/// A mark made here was one `marks::parse` skips at the next start, and a file with a skipped
/// mark is never written again. A title is now cut to what the file takes; an app with no name
/// and a directory that is not absolute are not marked, and `mark_refusal` says why.
#[test]
fn a_mark_made_here_reads_back() {
    let app = |title: &str, name: &str| Kind::App { window: 1, title: title.into(), bundle: None, name: name.into() };
    let marked = |kind: Kind, cwd: &str| {
        let mut m = Model::default();
        m.update(Action::Open { kind, axis: Axis::Right, beside: None });
        let add = |of| Action::MarkAdd { of, name: None, key: None, uid: String::new(), cwds: vec![(1, cwd.into())] };
        m.update(add(MarkOf::Pane(None)));
        m.update(add(MarkOf::Tab(None)));
        check_file(&m).unwrap();
        m
    };
    // Cut: 600 characters to 512, and a line break out.
    let title = |m: &Model| match &m.marks.list[0].target {
        marks::Target::Pane(PaneRecord { kind: RecordKind::App { title, .. }, .. }) => title.clone(),
        other => panic!("{other:?}"),
    };
    let long = marked(app(&"t".repeat(600), "Safari"), "/");
    assert_eq!((long.marks.list.len(), title(&long).len()), (2, 512));
    assert_eq!(title(&marked(app("a\nb", "Safari"), "/")), "ab");
    // Refused, pane and tab both.
    let nameless = marked(app("t", ""), "/");
    assert_eq!(nameless.marks.list, []);
    assert_eq!(nameless.mark_refusal(MarkOf::Pane(None)), Some("pane 1 cannot be marked: its app has no name".into()));
    assert_eq!(nameless.mark_refusal(MarkOf::Tab(None)), Some("tab 1 cannot be marked: its app has no name".into()));
    assert_eq!(marked(Kind::Terminal, "relative").marks.list, []);
    // An open mark's title follows its window, cut the same way.
    let mut m = marked(app("t", "Safari"), "/");
    m.update(Action::Titles { titles: vec![(1, "n\n".repeat(600))] });
    m.update(Action::MarkGo { mark: MarkRef::Place(0), axis: Axis::Right });
    assert_eq!(title(&m), "n".repeat(512));
    check_file(&m).unwrap();
}

/// ⌘/ twice over the new-task box (once is its tags). No slip: the picker closes for the key
/// reference, the box stays open under it. Its line is kept and nothing edits it there (the shell
/// sends the reference its keys), and Esc gives the box the keyboard back.
#[test]
fn the_new_task_box_keeps_its_line_under_the_key_reference() {
    let mut m = Model::default();
    m.update(Action::OpenCompose { text: "fix".into() });
    m.update(Action::ToggleKeys);
    assert_eq!((m.keys, m.compose_hint().is_some()), (false, true));
    m.update(Action::ToggleKeys);
    assert_eq!((m.keys, m.mode(), m.field().is_none()), (true, Mode::Compose, true));
    m.update(Action::FieldEdit { edit: Edit::Insert("x".into()) });
    m.update(Action::CloseKeys);
    assert_eq!((m.keys, m.field().map(|(of, field)| (of, field.text()))), (false, Some(("compose", "fix"))));
    check(&m).unwrap();
}

/// Found by the long random run: thirteen panes in a row, evened out, and one closed. The
/// ratios `Equalize` gave thirteen left a side of twelve less than its least share.
#[test]
fn a_pane_closed_from_a_long_even_row_leaves_every_side_its_share() {
    let app = |window: u32, name: &str| Kind::App { window, title: "w1".into(), bundle: None, name: name.into() };
    replay(&[
        Action::Open { kind: app(1, "app"), axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: app(2, "Slack"), axis: Axis::Down, beside: Some(1) }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::Socket),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: Some(2) }.sent_by(Origin::System),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: Some(7) }.sent_by(Origin::User),
        Action::Open { kind: app(2, "Safari"), axis: Axis::Right, beside: Some(3) }.sent_by(Origin::User),
        Action::DropPane { source: 1, target: 3, zone: Zone::Left }.sent_by(Origin::Socket),
        Action::Adopt { kind: app(3, "Slack"), beside: Some(5), seen: None }.sent_by(Origin::User),
        Action::Adopt { kind: Kind::Empty, beside: Some(9), seen: None }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::Open { kind: Kind::Empty, axis: Axis::Right, beside: Some(1) }.sent_by(Origin::Socket),
        Action::Equalize.sent_by(Origin::System),
        Action::Close { pane: None }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// Found by the long random run: a repository whose name holds a control character was
/// offered, and taken it read as another name. It is not offered.
#[test]
fn a_name_the_line_cannot_hold_is_not_offered() {
    let repo = |name: &str| Repo { name: name.into(), path: format!("/code/{name}"), branch: None, worktrees: vec![] };
    let mut m = Model::default();
    m.update(Action::SetRepos { repos: vec![repo("a\u{7f}"), repo("app")] });
    m.update(Action::OpenCompose { text: "fix >".into() });
    let names: Vec<String> = m.dropdown().unwrap().rows.into_iter().map(|row| row.name).collect();
    assert_eq!(names, ["app"]);
    m.update(Action::ComposeComplete);
    assert_eq!(m.draft(m.compose_line().unwrap()).repo.as_deref(), Some("app"));
    check(&m).unwrap();
}

/// Annotate mode ended (its pane's tab left the stage) with the button still down on the
/// picture: the drag went on under no mode.
#[test]
fn a_drag_on_a_picture_ends_with_annotate_mode() {
    let press = Action::AnnotatePress { at: [0.75, 0.5], shift: true, alt: false, size: [800.0, f64::NAN] };
    replay(&[
        Action::TaskAdd {
            title: "zoom".into(),
            priority: 1,
            state: State::Cleaned,
            tab: Some(1),
            assign: Assign::default(),
        }
        .into(),
        split(Axis::Down, Kind::Terminal),
        capture(None).into(),
        by(Origin::Socket, press),
        by(Origin::System, Action::CloseTab { index: None }),
    ])
    .unwrap();
}

fn capture(pane: Option<PaneId>) -> Action {
    Action::CaptureStart { pane, draft: "u2".into(), word: "k3f9a2c41b7d".into(), facts: vec![], images: false }
}

/// ↵ in annotate mode gave the draft's title the keyboard while another pane's app was live.
#[test]
fn the_drafts_title_takes_the_keyboard_from_a_live_app() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        capture(None).into(),
        Action::Open { kind: slack(4), axis: Axis::Down, beside: None }.into(),
        by(Origin::Socket, Action::Enter { pane: 2 }),
        by(Origin::System, Action::AnnotateLeave { title: true }),
    ])
    .unwrap();
}

/// The way back entered its app under the key reference, and with a row of the list selected.
#[test]
fn the_way_back_to_an_app_waits_and_leaves_the_list_as_entering_it_does() {
    let live = [Action::Open { kind: slack(1), axis: Axis::Right, beside: None }, Action::Enter { pane: 1 }];
    let live = || live.iter().cloned().map(Envelope::from);
    let under =
        |over: Envelope| live().chain([capture(None).into(), over, Action::CaptureBack.into()]).collect::<Vec<_>>();
    replay(&under(by(Origin::Socket, Action::ToggleKeys))).unwrap();
    replay(&under(Action::FocusList.into())).unwrap();
}

/// "Add and start" on the draft in the bar changed tabs under visual mode's cursor.
#[test]
fn add_and_start_from_the_bar_waits_where_opening_a_task_waits() {
    replay(&[
        terminal().into(),
        capture(Some(99)).into(),
        Action::FieldEdit { edit: Edit::Insert("fix".into()) }.into(),
        Action::Focus { pane: 1 }.into(),
        Action::ToggleVisual.into(),
        Action::ComposeSubmit { open: true }.into(),
    ])
    .unwrap();
}

// Known, and left: a decision to make, not a slip.

/// A key this build does not know beside a terminal's or an empty pane's `type` is dropped: only
/// an app's `kind` keeps its own. Every other level of the file keeps them.
#[test]
#[ignore = "a decision: `RecordKind::Terminal` and `Empty` get a place for unknown keys, or the format says they have none"]
fn marks_json_keeps_an_unknown_key_of_a_terminals_kind() {
    let text = r#"{"version": 1, "marks": [{"id": "u1", "name": "a", "target": {"pane": {"kind": {"type": "terminal", "future": 7}}}}]}"#;
    let loaded = marks::parse(text).unwrap();
    assert!(marks::write(&loaded.marks, &loaded.extra).contains("future"));
}

/// A system `CloseTab` took the capture's pane off show, which ends annotate mode and keeps the
/// note being typed: the check took that for a change to the drawings. A note being typed is one.
#[test]
fn closing_a_tab_by_the_system_leaves_a_drafts_title_and_drawings_as_they_are() {
    replay(&[
        Action::Open {
            kind: Kind::App { window: 9, title: "w9".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .sent_by(Origin::User),
        Action::Adopt {
            kind: Kind::App {
                window: 3,
                title: "general".into(),
                bundle: Some("com.safari".into()),
                name: "Slack".into(),
            },
            beside: None,
            seen: None,
        }
        .sent_by(Origin::Socket),
        Action::CaptureStart {
            pane: Some(2),
            draft: "".into(),
            word: "w0rdw0rdw0rd".into(),
            facts: vec![],
            images: false,
        }
        .sent_by(Origin::User),
        Action::AnnotatePress { at: [0.5, 0.75], shift: true, alt: true, size: [800.0, f32::NAN as _] }
            .sent_by(Origin::User),
        Action::AnnotateRelease { at: [f32::NAN as _, 0.75] }.sent_by(Origin::User),
        Action::FieldEdit { edit: Edit::Insert("x\t$,\t  ".into()) }.sent_by(Origin::User),
        Action::CloseTab { index: Some(0) }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// Seed 2563: a settings entry that did not resolve (`""`) was removed as a repository's
/// directory, and the settings were to be written for a change that names nothing.
#[test]
fn a_repository_is_never_removed_by_a_path_that_is_no_directory() {
    replay(&[
        Action::SetRepoDirs {
            dirs: RepoDirs {
                dirs: vec![RepoDir::new("", ""), RepoDir::new("  S'", "  S'")],
                fixed: false,
                worktrees: None,
                clone: None,
            },
        }
        .sent_by(Origin::User),
        Action::RepoRemove { path: "".into() }.sent_by(Origin::User),
    ])
    .unwrap();
}

#[test]
fn a_layout_restored_over_an_emptied_tab_leaves_no_workbook_standing_for_it() {
    replay(&[
        Action::NewTab.sent_by(Origin::User),
        Action::Open { kind: Kind::App { window: 3, title: "w3".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::SelectTab { index: 0 }.sent_by(Origin::User),
        Action::CloseTab { index: None }.sent_by(Origin::User),
        Action::Close { pane: None }.sent_by(Origin::User),
        restore_layout("{\"version\":1,\"selected\":2,\"section\":\"repos\",\"drawer\":{\"task\":1,\"open\":false,\"width\":480.0,\"wide\":false},\"tabs\":[{\"title\":\"Tab 2\",\"layout\":null,\"panes\":[],\"workbook\":{\"id\":\"00000000000000a2\",\"tab\":0}},{\"title\":\"Tab 1\",\"layout\":null,\"panes\":[]}]}", "[\"/Users/me/My Notes\",\"relative\"]", "null", false).sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 1618: a layout restored after the user had opened the drawer's task listed the task twice
/// on the right rail.
#[test]
fn a_restored_drawer_task_is_on_the_rail_once() {
    replay(&[
        by(Origin::System, Action::OpenCompose { text: "flicker".into() }),
        Action::ComposeSubmit { open: true }.into(),
        restore_layout(
            r#"{"version":1,"selected":null,"section":null,"drawer":{"task":1,"open":false,"width":480.0,"wide":false},"tabs":[{"title":"Tab 1","layout":null,"panes":[]}]}"#,
            "[]",
            "\"/code/app\"",
            true,
        )
        .sent_by(Origin::System),
    ])
    .unwrap();
}

/// Seed 1209: a feature turned off under the open palette took rows from under its highlight.
#[test]
fn the_palettes_highlight_stays_on_a_row_when_a_feature_goes() {
    replay(&[
        Action::PaletteOpen.into(),
        Action::PaletteMove { delta: -1 }.into(),
        by(Origin::System, set_features(&[])),
    ])
    .unwrap();
}

/// Seed 29399: a dismissal taken back put the task's tab back in its space, and the drawer's
/// open-or-closed was noted only on the next step, a refused one.
#[test]
fn a_space_back_from_an_undo_notes_its_drawer_in_the_same_step() {
    let task = Action::TaskAdd {
        title: "x".into(),
        priority: 1,
        state: State::Captured,
        tab: None,
        assign: Assign::default(),
    };
    replay(&[
        by(Origin::Socket, task),
        by(Origin::Socket, Action::TaskGo { id: Some(1) }),
        Action::TalkToggle.into(),
        Action::RowDismiss { id: 1 }.into(),
        Action::TaskUndo.into(),
        by(Origin::System, Action::TaskStop { id: Subject::Task(1) }),
    ])
    .unwrap();
}

/// Seed 21259: the user's keys over the right rail show a cell's conversation, and so its space.
#[test]
fn a_rail_cell_reached_by_keys_shows_its_space() {
    let task = Action::TaskAdd {
        title: "x".into(),
        priority: 1,
        state: State::Captured,
        tab: None,
        assign: Assign::default(),
    };
    replay(&[
        task.into(),
        Action::TaskTalk { id: 1 }.into(),
        by(Origin::System, Action::NewEmptyTab),
        Action::FocusDir { dir: Dir::Right }.into(),
        Action::FocusDir { dir: Dir::Left }.into(),
    ])
    .unwrap();
}

/// Seed 1247 (long run): the drawer's native agent ended while it had the keyboard; its composer
/// can go on with it (#130), so the keyboard may stay. The check asked for a running agent.
#[test]
fn an_ended_agent_lets_the_keyboard_go() {
    let none = || Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let known = Known { names: Names { agents: vec![], skills: vec![] }, paths: vec![], entries: vec![] };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Running, tab: None, assign: none() }.into(),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::NeedsYou, tab: None, assign: none() }.into(),
        Action::TaskFromLine { line: "fix zoom #canvas >app p1".into(), known, open: false, body: None, by: None }
            .into(),
        Action::SpaceOpen { space: Owner::Task { id: 3 } }.into(),
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.into(),
        Action::NewTab.into(),
        Action::CycleTab { delta: 2 }.into(),
        Action::TaskTalk { id: 1 }.into(),
        Action::MovePane { pane: None, tab: 1 }.into(),
        Action::TalkStart.into(),
        Action::AgentStarted {
            task: Subject::Task(3),
            session: Some("8f14e45f-ceea-467f-a8d3-0242ac130003".into()),
            at: 32,
        }
        .into(),
        by(Origin::System, Action::AgentExited { task: Subject::Task(3) }),
    ])
    .unwrap();
}

/// ↵ on a meeting row is that row's Join: the user's opens its link, if `joinable` allows one;
/// a client's or the system's opens nothing, nor does ↵ on a meeting with no allowed link.
#[test]
fn enter_on_a_meeting_row_is_the_users_join_alone() {
    let days =
        [0, 0, 0, 0, 0, 0, 0, 0, 86400000, 172800000, 259200000, 345600000, 432000000, 518400000, 604800000, 691200000];
    let on_row = |link: Option<&str>| {
        let mut m = Model::default();
        let set = Action::SetCalendar { on: true, notify: true, links_only: false, hide_free: false, colors: vec![] };
        m.update(set);
        let event = Event {
            id: 1,
            start: 0,
            end: 1_800_000,
            all_day: false,
            title: "standup".into(),
            location: String::new(),
            link: link.map(str::to_string),
            show: Show::Busy,
        };
        let read = Action::CalendarRead { events: Some(vec![event]), days, at: 1_000, held_from: 0 };
        m.update(read.sent_by(Origin::System));
        m.update(Action::FocusList);
        m.update(Action::CalendarDay { step: DayStep::Today });
        let row = m.list.and_then(|at| m.list_rows().into_iter().nth(at));
        assert_eq!((m.sidebar(), row), (Some(Section::Calendar), Some(ListRow::Meeting(1))));
        m
    };
    let enter = Action::ListChoose { axis: Axis::Right };
    for origin in [Origin::Socket, Origin::System] {
        let mut m = on_row(Some("https://example.zoom.us/j/1"));
        assert_eq!(m.refusal(&enter, origin), Some(calendar::USERS_ALONE));
        assert_eq!(m.update(enter.clone().sent_by(origin)), [], "{origin:?}");
    }
    let opened = on_row(Some("https://example.zoom.us/j/1")).update(enter.clone());
    assert_eq!(opened, [Effect::OpenLink { url: "https://example.zoom.us/j/1".into() }]);
    for link in [None, Some("http://example.zoom.us/j/1"), Some("javascript:alert(1)")] {
        assert_eq!(on_row(link).update(enter.clone()), [], "{link:?}");
    }
}

/// Seed 30549: the user's ↵ on a meeting row opened its link, and the rule allowed only the Join
/// button's `CalendarJoin`. ↵ on the selected row is its Join (the row shows Join): the rule was wrong.
#[test]
fn seed_30549_the_users_enter_on_a_meeting_row_is_its_join() {
    let meeting = |id, start, end, title: &str, location: String, show| Event {
        id,
        start,
        end,
        all_day: false,
        title: title.into(),
        location,
        link: Some("https://example.zoom.us/j/1".into()),
        show,
    };
    replay(&[
        Action::SetCalendar { on: true, notify: true, links_only: true, hide_free: false, colors: vec![] }
            .sent_by(Origin::User),
        Action::CalendarRead {
            events: Some(vec![
                meeting(2, 600000, 2400000, "", "مرحبا/🏳\u{fe0f}\u{200d}🌈#123".into(), Show::Tentative),
                meeting(3, 0, 1800000, "#x../..$", "a".repeat(1139), Show::Away),
            ]),
            days: [
                0, 0, 0, 0, 0, 0, 0, 0, 86400000, 172800000, 259200000, 345600000, 432000000, 518400000, 604800000,
                691200000,
            ],
            at: u64::MAX,
            held_from: 0,
        }
        .sent_by(Origin::User),
        Action::FocusList.sent_by(Origin::Socket),
        Action::CalendarDay { step: DayStep::Today }.sent_by(Origin::System),
        Action::ListChoose { axis: Axis::Right }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 953: a list read again without the repository closed the branch being typed for it, and
/// the rule kept every wait but the user's own. The field has nowhere to go: the rule was wrong.
#[test]
fn seed_953_a_branch_being_typed_goes_with_its_repository() {
    replay(&[
        Action::SetRepos {
            repos: vec![Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] }],
        }
        .sent_by(Origin::System),
        Action::SetRepoDirs {
            dirs: RepoDirs { dirs: vec![], fixed: false, worktrees: Some("/w".into()), clone: None },
        }
        .sent_by(Origin::User),
        Action::WorktreeEdit { repo: "/code/app".into() }.sent_by(Origin::User),
        Action::SetRepos { repos: vec![] }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// Seed 1392: the user's + on a repository under a mark's wait for a letter started the typing
/// of a branch, and the rule took it for a wait that had not ended. It is a wait of its own,
/// as a workbook's name is: the rule was wrong.
#[test]
fn seed_1392_a_branch_typed_under_a_marks_wait_is_its_own_wait() {
    replay(&[
        Action::SetRepoDirs {
            dirs: RepoDirs { dirs: vec![], fixed: false, worktrees: Some("/w".into()), clone: None },
        }
        .sent_by(Origin::User),
        Action::SetRepos {
            repos: vec![Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] }],
        }
        .sent_by(Origin::User),
        Action::MarkPrefix.sent_by(Origin::Socket),
        Action::WorktreeEdit { repo: "/code/app".into() }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 39158: the rule was wrong, not the model. A client's ⌘/ over the inspector's filter
/// takes the keyboard; the user's edit then reaches no field and, as any move of theirs, ends
/// the filter. The rule read the closed field as a changed one.
#[test]
fn an_edit_with_no_field_ends_the_inspectors_filter_and_types_nothing() {
    let app = |window, title: &str, axis, beside| Action::Open {
        kind: Kind::App { window, title: title.into(), bundle: None, name: "app".into() },
        axis,
        beside,
    };
    replay(&[
        app(1, "w1", Axis::Right, None).into(),
        split(Axis::Right, Kind::Terminal),
        app(2, "w2", Axis::Down, Some(1)).into(),
        app(3, "w3", Axis::Right, None).into(),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        Action::InspectorOpen { pane: 5, app: "Fixture".into() }.into(),
        Action::InspectorFilter { on: true }.into(),
        by(Origin::Socket, Action::ToggleKeys),
        Action::FieldEdit { edit: Edit::Unmark }.into(),
    ])
    .unwrap();
}

/// xreview, #1350: a task in its own workspace shares the folder of the one it was started from. The
/// rule took a shared folder for a joined workspace: the rule was wrong.
#[test]
fn a_task_in_its_own_workspace_shares_the_folder_it_was_started_from() {
    let app = repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: Vec::new() };
    let mut run = Run::default();
    for sent in [
        Action::SetRepos { repos: vec![app] }.sent_by(Origin::System),
        Action::RepoClick { path: "/code/app".into(), axis: Axis::Right }.sent_by(Origin::User),
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.into(),
        Action::OpenCompose { text: "fix".into() }.into(),
        Action::ComposeSubmit { open: true }.into(),
    ] {
        run.step(sent).unwrap();
    }
    let task = &run.m.tasks.list[0];
    assert_eq!((task.repo.as_deref(), run.m.workbooks.bound_to(task.id)), (Some("/code/app"), None));
}

/// Seed 1088: tasks read again without a workspace's own task; a task that had joined
/// it is its heir and takes its kept workspace's link, as built ("Several tasks in one
/// workspace"). The rule took that for a new binding: the rule was wrong.
#[test]
fn seed_1088_a_workspaces_heir_takes_its_link() {
    let mut run = Run::default();
    for sent in [
        Action::Open { kind: slack(9), axis: Axis::Right, beside: None }.into(),
        Action::OpenCompose { text: "first".into() }.into(),
        Action::ComposeWorktree { new: Some(false) }.sent_by(Origin::User),
        Action::ComposeEnter.into(),
        Action::OpenCompose { text: "second".into() }.into(),
        Action::ComposeWorktree { new: Some(false) }.sent_by(Origin::User),
        Action::ComposeEnter.into(),
    ] {
        run.step(sent).unwrap();
    }
    let uid = |m: &Model, task: TaskId| {
        m.workbooks.bound_to(task).and_then(|id| m.workbooks.get(id)).map(|book| book.uid.clone())
    };
    let kept = uid(&run.m, 1);
    run.step(by(Origin::System, restore_tasks(r#"[{"id":2,"title":"second","state":"parked","priority":3}]"#, 0)))
        .unwrap();
    // The heir keeps the workspace itself, not a new one.
    assert!(kept.is_some() && uid(&run.m, 2) == kept, "task 2 took {:?}, not {kept:?}", uid(&run.m, 2));
}

/// Seed 356: the user's ↵ in a kept workspace of a default worktree started a task that took the
/// workspace over and works in its default, as the rule before it asks; this rule gave the
/// workspace's place only to a task that joined a task's. Bound to it, it joined: the rule was wrong.
#[test]
fn seed_356_a_task_that_takes_over_a_workspace_works_in_its_default() {
    replay(&[
        Action::Open {
            kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: Some(1),
        }
        .sent_by(Origin::User),
        Action::NewTab.sent_by(Origin::User),
        Action::SetRepos {
            repos: vec![Repo {
                name: "2048".into(),
                path: "ß.İ".into(),
                branch: None,
                worktrees: vec![Worktree { name: "canvas".into(), path: "/tmp".into(), branch: None, locked: false }],
            }],
        }
        .sent_by(Origin::Socket),
        Action::RepoClick { path: "/tmp".into(), axis: Axis::Down }.sent_by(Origin::User),
        Action::OpenCompose { text: "#SS>y\u{202e}abc >İa\u{300}\u{301}\u{302}\\ #2048".into() }.sent_by(Origin::User),
        Action::ComposeRef { target: Pointed::Tab(3) }.sent_by(Origin::System),
        Action::ComposeSubmit { open: true }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A capture's ↵ starts task 2 in task 1's workspace; dismissing task 1 leaves task 2 its heir,
/// with the link. The same rule took that for a new binding.
#[test]
fn a_dismissed_tasks_heir_takes_its_link() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::CaptureStart {
            pane: None,
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        }
        .sent_by(Origin::User),
        Action::TaskFromLine {
            line: "#canvas flicker ../..e\u{301}İ>y p0 @~/>/p@".into(),
            known: Known {
                names: Names {
                    agents: vec!["codex-gpt-6-astra".into(), "claude".into(), "codex-gpt-6-astra".into()],
                    skills: vec!["\u{feff}".into(), "code-review".into(), "a\u{7f}".into()],
                },
                paths: vec![PathFound {
                    typed: "../..e\u{301}İ>y".into(),
                    resolved: "/code/app../..e\u{301}İ>y".into(),
                }],
                entries: vec!["/src/".into()],
            },
            open: true,
            body: None,
            by: None,
        }
        .sent_by(Origin::User),
        Action::AgentExited { task: Subject::Task(1) }.sent_by(Origin::System),
        Action::ComposeEnter.sent_by(Origin::User),
        Action::TaskDismiss { id: 1 }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A live slot whose window went gives the keyboard back as the shell is told: the model let go
/// of it with no `Parked` (seed 1835).
#[test]
fn a_live_slots_window_going_parks_it() {
    let app = Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() };
    let any = r#"{"select":{},"pick":"any","matching":"manual","absent":"wait","closed":"keep"}"#;
    replay(&[
        split(Axis::Right, Kind::Terminal),
        Action::Open { kind: app, axis: Axis::Right, beside: None }.into(),
        slot_make(2, 1, any).into(),
        Action::Enter { pane: 2 }.into(),
        by(Origin::System, Action::WindowGone { pane: 2, app_running: true, at: 1, was: None }),
    ])
    .unwrap();
}

/// Yes to "Close this workspace?" hides it as its × does, and the tab on show moves on (seed 729).
#[test]
fn yes_to_closing_a_workspace_moves_the_tab_on_show() {
    let running = (1..=2).map(|pane| Running { pane, program: None, background: false }).collect();
    replay(&[
        split(Axis::Right, Kind::Terminal),
        Action::SpaceHideAsked { index: None, running }.into(),
        Action::QuitConfirm.into(),
    ])
    .unwrap();
}

#[test]
fn seed_983_a_clients_hide_leaves_the_close_question_to_the_user() {
    let running = |pane| Running { pane, program: None, background: false };
    replay(&[
        by(Origin::User, Action::Open { kind: slack(3), axis: Axis::Right, beside: None }),
        by(Origin::User, Action::SpaceHideAsked { index: Some(0), running: (1..5).map(running).collect() }),
        by(Origin::Socket, Action::SpaceHide { index: None }),
    ])
    .unwrap();
}

/// The user's pick in the transcript's picker starts one: the check allowed only ListenStart and
/// ListenToggle (seed 316).
#[test]
fn seed_316_the_users_pick_in_the_transcripts_picker_starts_one() {
    let zoom = |pid, playing| crate::listen::SoundApp {
        pid,
        name: "Zoom".into(),
        bundle: None,
        windows: vec![],
        window_ids: vec![],
        playing,
    };
    replay(&[
        by(Origin::System, Action::ListenFixture),
        Action::ListenPicker { apps: vec![zoom(10, false), zoom(11, false), zoom(10, true)], id: "".into(), at: 1 }
            .into(),
        Action::PickerChoose { index: Some(0) }.into(),
    ])
    .unwrap();
}

/// The system's `OpenFile` beside a pane of a closing workspace split it there, and the Undo would
/// have brought back a pane the user never had (seed 835, once #234's viewer joined the makers).
/// Nobody but the user opens a pane in one.
#[test]
fn seed_835_nothing_opens_in_a_closing_workspace() {
    let assign = || Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let known = Known { names: Names { agents: vec![], skills: vec![] }, paths: vec![], entries: vec![] };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Running, tab: None, assign: assign() }.into(),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::NeedsYou, tab: None, assign: assign() }.into(),
        Action::TaskFromLine { line: "fix zoom #canvas >app p1".into(), known, open: false, body: None, by: None }
            .into(),
        Action::SpaceOpen { space: Owner::Task { id: 3 } }.into(),
        split(Axis::Down, Kind::Terminal),
        Action::SelectTab { index: 1 }.into(),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        restore_tasks("[]", 4294967295).sent_by(Origin::System),
        Action::SpaceHideAsked { index: Some(0), running: vec![] }.into(),
        by(
            Origin::System,
            Action::OpenFile {
                path: "/w/app/src/main.rs".into(),
                axis: Axis::Right,
                beside: Some(2),
                reuse: true,
                at: None,
                owner: None,
                tab: false,
            },
        ),
    ])
    .unwrap();
}

/// The user's ⌘⇧R with no conversation shows the transcript in its pane's tab, as `ListenShow`
/// does: the check let only `ListenShow` change the tab on show (seed 1254).
#[test]
fn seed_1254_the_users_talk_toggle_shows_the_transcripts_tab() {
    let app = Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() };
    replay(&[
        split(Axis::Right, Kind::Terminal),
        split(Axis::Down, Kind::Terminal),
        Action::Open { kind: app, axis: Axis::Right, beside: Some(1) }.into(),
        Action::NewTab.into(),
        split(Axis::Right, Kind::Terminal),
        split(Axis::Down, Kind::Empty),
        Action::CaptureStart {
            pane: None,
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        }
        .into(),
        Action::Fill { pane: 5, kind: Kind::Terminal }.into(),
        by(Origin::System, Action::ListenFixture),
        Action::ListenToggle { id: "\"@".into(), at: 200000000 }.into(),
        by(Origin::System, Action::Focus { pane: 2 }),
        Action::TalkToggle.into(),
    ])
    .unwrap();
}

/// The system's drop of a pane on the empty pane of a closing workspace put it there, and the
/// Undo would have brought back a pane the user never had (seed 977 of the long run).
#[test]
fn seed_977_no_pane_is_dropped_into_a_closing_workspace() {
    let wt = |name: &str, path: &str, branch: Option<&str>| Worktree {
        name: name.into(),
        path: path.into(),
        branch: branch.map(Into::into),
        locked: false,
    };
    let repos = vec![
        Repo {
            name: "canvas".into(),
            path: "/code/app-2".into(),
            branch: Some("main".into()),
            worktrees: vec![wt("../..,>#123", "/tmp", Some("fix/zoom")), wt("canvas", "İ\\", Some("main"))],
        },
        Repo {
            name: "app".into(),
            path: "/code/canvas".into(),
            branch: Some("fix/zoom".into()),
            worktrees: vec![wt("Ottospace", "\\$", None), wt("Ottospace", "/code/app-2", None)],
        },
    ];
    let missing = vec![Need::Dir("/code/app".into()), Need::App { bundle: None, name: "Safari".into() }];
    let readme = Kind::File { path: "/w/app/README.md".into() };
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        Action::Open { kind: slack(7), axis: Axis::Right, beside: None }.into(),
        Action::MarkAdd {
            of: MarkOf::Tab(None),
            name: None,
            key: Some('c'),
            uid: "u3".into(),
            cwds: vec![(1, "/code/app".into())],
        }
        .into(),
        Action::NewTab.into(),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        Action::CloseTab { index: Some(0) }.into(),
        Action::MarkGo { mark: MarkRef::Key('c'), axis: Axis::Right }.into(),
        Action::CloseTab { index: None }.into(),
        Action::MarksChecked { missing }.into(),
        by(Origin::System, Action::MarkGo { mark: MarkRef::Key('c'), axis: Axis::Down }),
        Action::Adopt { kind: Kind::Terminal, beside: Some(6), seen: None }.into(),
        Action::SpaceHide { index: None }.into(),
        by(Origin::System, Action::SetRepos { repos }),
        by(Origin::System, Action::Open { kind: readme, axis: Axis::Down, beside: None }),
        Action::OpenRepo { path: "/code/canvas".into(), axis: Axis::Down }.into(),
        by(Origin::System, Action::DropPane { source: 10, target: 6, zone: Zone::Center }),
    ])
    .unwrap();
}

/// The owner's lost Zoom slots: the user's ⌘E of its own app's window into a waiting slot fills
/// it and it stays a slot (it ended it, and the app's quit then closed the plain pane).
#[test]
fn the_users_pick_of_its_apps_window_fills_a_slot() {
    let app = |window| Kind::App { window, title: format!("{HOSTED} w1"), bundle: None, name: "app".into() };
    let pick = PickItem::Window {
        app: "app".into(),
        window: 2,
        title: format!("{PICKED} w1"),
        pane: None,
        frame: Default::default(),
        subrole: String::new(),
    };
    replay(&[
        Action::Open { kind: app(1), axis: Axis::Right, beside: None }.sent_by(Origin::User),
        slot_make(1, 1, "{\"select\":{}}").sent_by(Origin::User),
        Action::WindowGone { pane: 1, app_running: true, at: 0, was: None }.sent_by(Origin::System),
        Action::OpenPicker { axis: Axis::Right, new_tab: false, items: vec![pick] }.sent_by(Origin::User),
        Action::PickerChoose { index: Some(0) }.sent_by(Origin::User),
        Action::Open { kind: app(2), axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::WindowGone { pane: 1, app_running: false, at: 0, was: None }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// The user's slot in a workspace they closed went with its pane when the Undo ran out, at a
/// client's `Tick`: the check took that for a client clearing it (seed 3520). Time ends one.
#[test]
fn seed_3520_a_closed_workspace_ending_takes_its_slots() {
    replay(&[
        adopt(
            "{\"type\":\"app\",\"window\":12,\"title\":\"SLOTSEEN general\",\"name\":\"\u{7f}~/\u{feff}\"}",
            Some(1),
            "{\"pid\":2,\"window\":12,\"title\":\"SLOTSEEN general\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0}}",
        )
        .sent_by(Origin::User),
        Action::SpaceHide { index: None }.sent_by(Origin::User),
        slot_make(
            1,
            0,
            "{\"select\":{\"title\":\"other\",\"identifier\":\"*\"},\"pick\":{\"display\":2},\"matching\":\"manual\",\"absent\":\"wait\",\"closed\":\"keep\"}",
        )
        .sent_by(Origin::User),
        Action::Tick { now: 60000 }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// The system's drop of a pane of a closing workspace on a pane elsewhere swapped them, and the
/// Undo would have brought back a pane the user never had there (seed 4049): the mirror of seed
/// 977. Nobody but the user moves a pane out of one.
#[test]
fn seed_4049_no_pane_is_dropped_out_of_a_closing_workspace() {
    let app = |window, title: &str| Kind::App { window, title: title.into(), bundle: None, name: "app".into() };
    let repo = |name: &str, path: &str, worktrees| Repo {
        name: name.into(),
        path: path.into(),
        branch: Some("main".into()),
        worktrees,
    };
    let wt = Worktree { name: "canvas".into(), path: "@z".into(), branch: Some("fix/zoom".into()), locked: false };
    let repos = vec![repo("Ottospace", "/code/canvas", vec![]), repo("Ottospace", "İ>y", vec![wt])];
    replay(&[
        Action::Open { kind: app(1, "w1"), axis: Axis::Right, beside: None }.into(),
        split(Axis::Right, Kind::Terminal),
        Action::Open { kind: slack(2), axis: Axis::Down, beside: Some(1) }.into(),
        Action::Open { kind: app(3, "w3"), axis: Axis::Right, beside: None }.into(),
        Action::WorktreeAdded {
            repo: "/code/app".into(),
            path: "/code/app-2".into(),
            asked: "/code/app-2".into(),
            fresh: true,
            repos,
        }
        .into(),
        by(Origin::Socket, Action::Split { axis: Axis::Right, kind: Kind::Empty }),
        Action::SpaceHide { index: None }.into(),
        Action::OpenRepo { path: "İ>y".into(), axis: Axis::Right }.into(),
        Action::WorkbookUndo.into(),
        Action::SpaceOpen { space: Owner::Workbook { id: 2 } }.into(),
        by(Origin::System, Action::RepoClick { path: "/code/canvas".into(), axis: Axis::Right }),
        Action::SpaceHide { index: None }.into(),
        by(Origin::System, Action::DropPane { source: 7, target: 3, zone: Zone::Center }),
    ])
    .unwrap();
}

/// The user's transcript of a pane in a workspace they closed ended with its pane when the Undo
/// ran out, at a client's `Tick`: the check took that for a client ending it (seeds 54461 and
/// 23315). Time ends one, as a slot's (seed 3520).
#[test]
fn seed_54461_a_closed_workspace_ending_ends_its_panes_transcript() {
    let app = Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() };
    replay(&[
        by(Origin::System, Action::Open { kind: app, axis: Axis::Right, beside: Some(7) }),
        by(Origin::System, Action::ListenFixture),
        Action::ListenToggle { id: "t1".into(), at: 6000 }.into(),
        Action::SpaceHide { index: None }.into(),
        by(Origin::Socket, Action::Tick { now: u64::MAX }),
    ])
    .unwrap();
}

#[test]
fn seed_23315_a_closed_workspace_ending_ends_its_panes_transcript() {
    let app = Kind::App { window: 0, title: "general".into(), bundle: None, name: "\t".into() };
    replay(&[
        by(Origin::System, Action::Adopt { kind: app, beside: None, seen: None }),
        Action::EditSettings { file: "/o/settings.json".into() }.into(),
        Action::Adopt { kind: Kind::Terminal, beside: Some(4), seen: None }.into(),
        Action::ToggleKeys.into(),
        by(Origin::System, Action::ListenFixture),
        Action::ListenStart { source: crate::listen::Source::Pane(3), mic: false, id: "t2".into(), at: 0 }.into(),
        by(Origin::System, Action::ToggleKeys),
        Action::SpaceHide { index: Some(0) }.into(),
        by(Origin::Socket, Action::Tick { now: 60000 }),
    ])
    .unwrap();
}

/// A client dismissed the task on show while the user wrote a new one: the drawer followed the
/// space to its next conversation and put the box aside (seed 158804). Only the user's change
/// takes the box.
#[test]
fn seed_158804_a_clients_dismissal_leaves_the_new_task_box() {
    let none = || Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let known = Known { names: Names { agents: vec![], skills: vec![] }, paths: vec![], entries: vec![] };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Running, tab: None, assign: none() }.into(),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::NeedsYou, tab: None, assign: none() }.into(),
        Action::TaskFromLine { line: "fix zoom #canvas >app p1".into(), known, open: false, body: None, by: None }
            .into(),
        Action::SpaceOpen { space: Owner::Task { id: 3 } }.into(),
        Action::TaskGo { id: Some(2) }.into(),
        Action::Adopt { kind: Kind::Terminal, beside: Some(u32::MAX), seen: None }.into(),
        Action::OpenCompose { text: "fix".into() }.into(),
        by(Origin::Socket, Action::RowDismiss { id: 2 }),
    ])
    .unwrap();
}

/// A failed worktree's answer carries the repositories read again, as `SetRepos` does: a task
/// follows its agent to where its session said. The check let only `SetRepos` and `WorktreeAdded`
/// move one (seeds 53188 and 146342).
#[test]
fn seed_53188_a_failed_worktrees_list_moves_a_task_with_its_agent() {
    let found = |id: &str, last_activity, active| Found {
        runner: "claude".into(),
        id: id.into(),
        cwd: "/code/app".into(),
        repo: "/code/app".into(),
        started: Some(1),
        len: None,
        last_activity,
        active,
        station: None,
        label: None,
        title: None,
        model: None,
        held: false,
        subagents: 0,
        sub_files: Vec::new(),
    };
    let work = r#"{"runner":"claude","session":"s2","clock":{"ms":0,"last":1,"day":6001,"day_ms":0},"tokens":[],"context":null,"window":null}"#;
    let worktree = |name: &str, path: &str| Worktree {
        name: name.into(),
        path: path.into(),
        branch: Some("main".into()),
        locked: false,
    };
    let repo = Repo {
        name: "".into(),
        path: "/tmp".into(),
        branch: Some("fix/zoom".into()),
        worktrees: vec![worktree("a", ""), worktree("app", "/code/app")],
    };
    replay(&[
        Action::SetSessions { found: vec![found("s1", Some(999000), true), found("s2", Some(5), false)], day: 0 }
            .into(),
        by(Origin::System, Action::SessionAdopt { runner: "claude".into(), id: "s2".into() }),
        session_work(work, Some("\r\n \0")).into(),
        Action::WorktreeFailed { asked: "/code/app".into(), fresh: true, taken: false, repos: vec![repo] }.into(),
    ])
    .unwrap();
}

/// A user's `^reference` to an app pane copies its title, the shell's: the maker gave an adopted
/// pane the look's title, so the check took the copy for the look leaking (seeds 9000, 26837,
/// 63117, 129547, 150260, 150464, 155817).
#[test]
fn seed_150464_a_reference_copies_a_panes_title_not_the_look() {
    let seen = r#"{"pid":0,"window":2,"title":"SLOTSEEN w1","identifier":"slotseen.other","subrole":"AXStandardWindow","frame":{"x":0.0,"y":0.0,"w":800.0,"h":600.0}}"#;
    replay(&[
        split(Axis::Right, Kind::Terminal),
        Action::Open {
            kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .into(),
        adopt(r#"{"type":"app","window":2,"title":"w1","name":"app"}"#, None, seen).into(),
        by(Origin::Socket, Action::OpenCompose { text: "flicker".into() }),
        by(Origin::System, Action::ComposeRef { target: Pointed::Pane(3) }),
        Action::ComposeSubmit { open: true }.into(),
    ])
    .unwrap();
}

/// An app pane with a mark, emptied because its window went while another of its app was offered
/// there: the mark still stood for the pane, which the rule took for gone. It keeps the place.
#[test]
fn seed_373_a_pane_emptied_for_an_offer_keeps_its_mark_while_it_waits() {
    let seen = r#"{"pid":0,"window":10,"title":"OFFEREDTITLE ","identifier":"slotseen.other","subrole":"AXStandardWindow","frame":{"x":2000.0,"y":0.0,"w":400.0,"h":300.0}}"#;
    replay(&[
        split(Axis::Down, Kind::Terminal),
        Action::Open {
            kind: Kind::App { window: 9, title: "w9".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .into(),
        Action::MarkToggle { of: MarkOf::Pane(None), uid: "u1".into(), cwds: vec![] }.into(),
        by(Origin::System, window_offered(2, seen, "no slot for this window")),
        by(Origin::System, Action::WindowGone { pane: 2, app_running: true, at: 201000000, was: None }),
    ])
    .unwrap();
}

/// The box sent while its editor (⌃G) still runs: the editor, on no box, kept the drawer from
/// folding, so a system's pane that brought a conversation's space up left its drawer open.
#[test]
fn seed_4313_an_editor_on_a_sent_box_keeps_no_drawer_open() {
    replay(&[
        Action::OpenCompose { text: "fix zoom >ap".into() }.into(),
        Action::EditorOpen.into(),
        Action::ComposeEnter.into(),
        Action::NewTab.into(),
        Action::SelectTab { index: 2 }.into(),
        set_features(&[]).into(),
        by(
            Origin::System,
            Action::Open {
                kind: Kind::App { window: 1, title: "general".into(), bundle: None, name: "Slack".into() },
                axis: Axis::Right,
                beside: Some(4294967295),
            },
        ),
    ])
    .unwrap();
}

/// The sidebar overlay opened over a viewer with `g` typed: its list took the keyboard after the
/// step settled the viewers, so the count stayed. It is dropped.
#[test]
fn seed_26930_a_viewers_count_goes_when_the_sidebar_overlay_takes_the_keyboard() {
    replay(&[
        set_features(&[]).into(),
        by(
            Origin::Socket,
            Action::OpenFile {
                path: "/w/app/src/main.rs".into(),
                axis: Axis::Right,
                beside: None,
                reuse: false,
                at: Some(crate::viewer::Lines { first: 351, last: 111 }),
                owner: None,
                tab: false,
            },
        ),
        by(Origin::Socket, Action::ViewerKey { key: "g".into() }),
        Action::ToggleSection { section: Section::Marks }.into(),
    ])
    .unwrap();
}

/// A restore emptied a workspace whose drawer was folded: clearing the fold showed the
/// fresh start's box. It stays folded, for ⌘⇧R.
#[test]
fn seed_47738_a_restore_opens_no_fresh_start_box() {
    replay(&[
        Action::OpenCompose { text: "$deploy x >>مرحبا\\/".into() }.into(),
        Action::ComposeSubmit { open: true }.into(),
        Action::SpaceHideAsked {
            index: None,
            running: vec![
                Running { pane: 2, program: None, background: false },
                Running { pane: 3, program: None, background: false },
            ],
        }
        .into(),
        set_features(&[]).into(),
        by(Origin::System, Action::NewTab),
        by(Origin::System, restore_tasks("[]", 0)),
    ])
    .unwrap();
}

/// The user's "New window" for a new tab, from a tab not Home's: the window came and its new tab
/// was on show, as the pick asked. The check let only a new tab made from Home do so.
#[test]
fn seed_33152_a_new_window_for_a_new_tab_shows_its_tab() {
    let sketch = || "Sketch".to_string();
    replay(&[
        Action::OpenPicker {
            axis: Axis::Right,
            new_tab: true,
            items: vec![PickItem::Terminal, PickItem::App { name: sketch() }, PickItem::Terminal],
        }
        .into(),
        Action::Adopt { kind: Kind::Terminal, beside: Some(0), seen: None }.sent_by(Origin::Socket),
        Action::PickerWindows {
            app: sketch(),
            bundle: Some("com.slack".into()),
            menu_item: true,
            windows: vec![PickWindow { window: 3, title: "general".into(), ..Default::default() }],
        }
        .sent_by(Origin::System),
        Action::PickerChoose { index: None }.into(),
        Action::NewWindowCame {
            kind: Kind::App {
                window: 41,
                title: "w1".into(),
                bundle: Some("com.safari".into()),
                name: "Safari".into(),
            },
        }
        .into(),
    ])
    .unwrap();
}

/// A client's Adopt with no pane beside it, while a temporary workspace closes: its pane went
/// into the closing workspace's tab.
#[test]
fn seed_3397_a_clients_adopt_adds_nothing_to_a_closing_workspace() {
    replay(&[
        Action::TaskAdd {
            title: "a".into(),
            priority: 2,
            state: State::Running,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::NeedsYou,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskFromLine {
            line: "fix zoom #canvas >app p1".into(),
            known: Known { names: Names { agents: vec![], skills: vec![] }, paths: vec![], entries: vec![] },
            open: false,
            body: None,
            by: None,
        }
        .sent_by(Origin::User),
        Action::SpaceOpen { space: Owner::Task { id: 3 } }.sent_by(Origin::User),
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::SelectTab { index: 1 }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::DropPane { source: 2, target: 1, zone: Zone::Center }.sent_by(Origin::User),
        Action::SpaceHide { index: None }.sent_by(Origin::User),
        Action::SetDisplays {
            displays: vec![
                Display {
                    uid: "d1".into(),
                    frame: Frame { x: 0.0, y: 0.0, w: 1728.0, h: 1117.0 },
                    scale: 2.0,
                    visible: None,
                },
                Display {
                    uid: "d2".into(),
                    frame: Frame { x: 1728.0, y: 0.0, w: 1728.0, h: 1117.0 },
                    scale: 2.0,
                    visible: None,
                },
            ],
            main: Some("d1".into()),
        }
        .sent_by(Origin::User),
        Action::NewEmptyTab.sent_by(Origin::System),
        Action::Close { pane: Some(3) }.sent_by(Origin::Socket),
        Action::SpaceHide { index: None }.sent_by(Origin::User),
        Action::Open { kind: Kind::Empty, axis: Axis::Right, beside: Some(1) }.sent_by(Origin::User),
        Action::Adopt { kind: Kind::Empty, beside: None, seen: None }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// The user's click on the shown Transcript, after the shell put a task's chat in front: it
/// collapses the drawer.
#[test]
fn seed_10915_the_users_click_on_the_shown_transcript_collapses_the_drawer() {
    replay(&[
        restore_tasks("[{\"id\":1000000000,\"title\":\"zoom\",\"state\":\"triaged\",\"priority\":9,\"snoozed_until\":null,\"dismissed\":true,\"project\":\"app\",\"repo\":\"/code/app\",\"worktree\":\"/code/app\",\"agent\":\"İ#.\u{200b}\",\"paths\":[\"/code/app\"],\"resolved\":[\"/code/canvas\",\"S../..\"],\"skills\":[],\"created\":1006001,\"session\":null,\"title_generated\":false,\"materials\":[\"/etc/passwd\",\"1-w0rdw0rdw0rd/2.json\"],\"refs\":[],\"started_at\":1006001,\"work\":[{\"runner\":\"codex\",\"session\":\"8f14e45f-ceea-467f-a8d3-0242ac130004\",\"clock\":{\"ms\":0,\"last\":1066000,\"day\":1066000,\"day_ms\":0},\"tokens\":[{\"model\":\"claude-haiku-5\",\"sub\":false,\"input\":0,\"output\":0,\"cached\":0},{\"model\":\"not a model\",\"sub\":false,\"input\":1,\"output\":7,\"cached\":30000},{\"model\":\"claude-opus-5-5\",\"sub\":true,\"input\":40000,\"output\":18446744073709551615,\"cached\":30000}],\"context\":null,\"window\":null},{\"runner\":\"claude\",\"session\":\"s1\",\"clock\":{\"ms\":0,\"last\":1012000,\"day\":1006001,\"day_ms\":0},\"tokens\":[{\"model\":\"\\t@zS\",\"sub\":false,\"input\":0,\"output\":7,\"cached\":30000},{\"model\":\"not a model\",\"sub\":false,\"input\":1,\"output\":0,\"cached\":30000}],\"context\":null,\"window\":1006000}],\"colour\":0,\"tabs\":[1]},{\"id\":0,\"title\":\"                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         \",\"state\":\"review\",\"priority\":0,\"snoozed_until\":null,\"dismissed\":false,\"project\":null,\"repo\":null,\"folder\":\"/code/app-2\",\"made\":{\"repo\":\"/tmp\",\"branch\":\"x\",\"path\":\"/code/app-2\",\"asked\":\"/code/app-2\",\"root\":\"/w\",\"removed\":false},\"agent\":null,\"paths\":[],\"resolved\":[],\"skills\":[\"deploy\",\"/p/p@z\"],\"created\":201006000,\"session\":null,\"title_generated\":true,\"materials\":[\"/etc/passwd\"],\"note\":\"1-k3f9a2c41b7d\",\"refs\":[],\"started_at\":1006000,\"work\":[{\"runner\":\"claude\",\"session\":\"مرحبا\\\\   ,\",\"clock\":{\"ms\":0,\"last\":18446744073709551615,\"day\":18446744073709551615,\"day_ms\":0},\"tokens\":[],\"context\":null,\"window\":null},{\"runner\":\"claude\",\"session\":\"s2\",\"clock\":{\"ms\":0,\"last\":null,\"day\":0,\"day_ms\":0},\"tokens\":[{\"model\":\"not a model\",\"sub\":false,\"input\":40000,\"output\":0,\"cached\":0},{\"model\":\"claude-opus-5-5\",\"sub\":false,\"input\":40000,\"output\":7,\"cached\":30000},{\"model\":\"claude-opus-5-5\",\"sub\":false,\"input\":18446744073709551615,\"output\":18446744073709551615,\"cached\":0}],\"context\":1066000,\"window\":null}],\"colour\":3},{\"id\":1,\"title\":\"zoom\",\"state\":\"stale\",\"priority\":1,\"snoozed_until\":1066000,\"dismissed\":false,\"project\":\"app\",\"repo\":\"@z\u{7f}./\",\"folder\":\"/code/app\",\"worktree\":\"/code/app\",\"agent\":\"qe\u{301}\",\"paths\":[\"@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\",\"/code/app\"],\"resolved\":[\"/code/app-2\"],\"skills\":[\"$İ\",\"deploy\"],\"created\":null,\"session\":null,\"title_generated\":true,\"materials\":[\"1-k3f9a2c41b7d/1.json\"],\"refs\":[],\"started_at\":1012000,\"colour\":255}]", 4294967295).sent_by(Origin::User),
        Action::ListenAvailable { on: true }.sent_by(Origin::System),
        Action::RailSelect { item: RailItem::Transcript }.sent_by(Origin::User),
        Action::TaskGo { id: Some(1) }.sent_by(Origin::System),
        Action::RailSelect { item: RailItem::Transcript }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A pen round over a line a client wrote, then the user's picker: it waits while the box's pen
/// marks up, so Esc's way back to the box finds no picker over it.
#[test]
fn seed_42928_the_picker_waits_for_the_boxs_pen() {
    let facts = vec![
        Facts {
            pane: 2,
            cwd: Some("@\"".into()),
            program: Some("flicker".into()),
            title: Some(" ".into()),
            ignored: false,
        },
        Facts { pane: 5, cwd: Some("/tmp".into()), program: Some("flicker".into()), title: None, ignored: false },
    ];
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::OpenCompose { text: " q".into() }.sent_by(Origin::Socket),
        Action::ComposePen.sent_by(Origin::User),
        Action::CaptureStart { pane: None, draft: "u2".into(), word: "w0rdw0rdw0rd".into(), facts, images: true }
            .sent_by(Origin::User),
        Action::OpenPicker {
            axis: Axis::Right,
            new_tab: false,
            items: vec![PickItem::Closed { name: "Safari".into(), path: "/code/app-2".into() }],
        }
        .sent_by(Origin::User),
        Action::AnnotateLeave { title: false }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The box's pen marks up a pane whose tab the system then puts away: the round ends, and the
/// box, back, keeps the keyboard; sneak mode does not come on under it.
#[test]
fn seed_42928_a_pen_round_ends_with_its_tab_put_away() {
    let facts = vec![
        Facts {
            pane: 2,
            cwd: Some("@\"".into()),
            program: Some("flicker".into()),
            title: Some(" ".into()),
            ignored: false,
        },
        Facts { pane: 5, cwd: Some("/tmp".into()), program: Some("flicker".into()), title: None, ignored: false },
    ];
    let slack =
        Kind::App { window: 7, title: "general".into(), bundle: Some("com.slack".into()), name: "Slack".into() };
    let target = Target {
        beside: false,
        frame: Frame { x: 0.0, y: 20.0, w: -4.0, h: 0.0 },
        source: Source::Own { id: "rail:apps".into() },
        clip: None,
        key: None,
    };
    replay(&[
        Action::Open { kind: slack, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::NewTab.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::OpenCompose { text: " q".into() }.sent_by(Origin::Socket),
        Action::ComposePen.sent_by(Origin::User),
        Action::CaptureStart { pane: None, draft: "u2".into(), word: "w0rdw0rdw0rd".into(), facts, images: true }
            .sent_by(Origin::User),
        Action::SelectVisibleTab { index: 0 }.sent_by(Origin::System),
        Action::AnnotatePress { at: [0.0, 0.25], shift: false, alt: true, size: [800.0, 1200.0] }.sent_by(Origin::User),
        Action::Sneak { targets: vec![target] }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A worktree's delete question over a split, then a terminal adopted: the question asked about nothing.
#[test]
fn seed_47160_a_delete_question_is_about_its_worktree() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open {
            kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: Some(1),
        }
        .sent_by(Origin::User),
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Split { axis: Axis::Down, kind: Kind::Empty }.sent_by(Origin::User),
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::WorktreeAdded {
            repo: "/code/app".into(),
            path: "/code/app-2".into(),
            asked: "/code/app".into(),
            fresh: false,
            repos: vec![
                Repo {
                    name: "app".into(),
                    path: "relative".into(),
                    branch: Some("fix/zoom".into()),
                    worktrees: vec![],
                },
                Repo {
                    name: "canvas".into(),
                    path: "/tmp".into(),
                    branch: Some("fix/zoom".into()),
                    worktrees: vec![
                        Worktree {
                            name: "My Project".into(),
                            path: "/Users/me/My Notes".into(),
                            branch: None,
                            locked: false,
                        },
                        Worktree { name: "2048".into(), path: "/code/app-2".into(), branch: None, locked: false },
                    ],
                },
                Repo {
                    name: "2048".into(),
                    path: "/code/app".into(),
                    branch: Some("main".into()),
                    worktrees: vec![Worktree {
                        name: "My Project".into(),
                        path: "".into(),
                        branch: Some("main".into()),
                        locked: false,
                    }],
                },
            ],
        }
        .sent_by(Origin::User),
        Action::Close { pane: Some(8) }.sent_by(Origin::System),
        Action::WorktreeDelete { path: "/code/app-2".into() }.sent_by(Origin::User),
        Action::Adopt { kind: Kind::Terminal, beside: None, seen: None }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The box opened in one workspace, its line taken by a capture's draft, then ↵ in a workspace
/// of a default: the draft is filed, the bar goes, and the task joined the box's first workspace.
#[test]
fn seed_42535_a_drafts_task_starts_where_the_user_is() {
    let notes = || "/Users/me/My Notes".to_string();
    replay(&[
        Action::Open {
            kind: Kind::App { window: 3, title: "w3".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .into(),
        Action::SetRepos {
            repos: vec![Repo {
                name: "canvas".into(),
                path: notes(),
                branch: None,
                worktrees: vec![Worktree {
                    name: "Ottospace".into(),
                    path: "/pp1/p".into(),
                    branch: None,
                    locked: false,
                }],
            }],
        }
        .sent_by(Origin::System),
        Action::OpenCompose { text: "e\u{301}שלום\\مرحبا >app \\  @\0".into() }.into(),
        Action::CaptureStart {
            pane: Some(4),
            draft: "ß\"/src/export,p1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        }
        .into(),
        Action::OpenRepo { path: notes(), axis: Axis::Down }.into(),
        Action::ComposeSubmit { open: true }.into(),
    ])
    .unwrap();
}

/// A read of sessions may write the hidden list, whoever sent that read: the read decides, not its
/// sender.
#[test]
fn seed_2522_a_read_of_sessions_writes_a_hide_that_is_over() {
    let waits = InPane {
        pane: 2,
        runner: "claude".into(),
        id: "s1".into(),
        len: None,
        last_activity: Some(1),
        waits_for: Some(WaitsFor::Turn),
        cwd: Some("/code/canvas".into()),
        busy: false,
    };
    let s2 = Hidden { runner: "claude".into(), id: "s2".into(), since: Some(201_060_000), worked: false, len: None };
    let hidden =
        vec![Hidden { runner: "claude".into(), id: "s1".into(), since: None, worked: true, len: None }, s2.clone()];
    let steps = [
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::SessionsInPanes { found: vec![waits] }.sent_by(Origin::User),
        Action::Tick { now: 1_000_000 }.sent_by(Origin::System),
        Action::SetHiddenSessions { hidden }.sent_by(Origin::System),
        Action::SetSessions { found: Vec::new(), day: 0 }.sent_by(Origin::User),
    ];
    replay(&steps).unwrap();
    // The read writes the list once, without the hide that is over and with the other one.
    let mut m = Model::default();
    let mut effects = Vec::new();
    for step in steps {
        effects = m.update(step);
    }
    // Today (the owner's "hide doesn't work"): a hide kept from before its time was known starts
    // its least time at this read, written with the other one.
    let s1 = Hidden { runner: "claude".into(), id: "s1".into(), since: Some(1_000_000), worked: true, len: None };
    assert_eq!(effects, [Effect::SaveHiddenSessions { hidden: vec![s1, s2] }]);
}

/// Go to's ↵ on a checkout: its Repos row's click selects the space made for it.
#[test]
fn seed_240_go_tos_choice_selects_the_places_tab() {
    let worktree = Worktree { name: "My Project".into(), path: "/code/app-2".into(), branch: None, locked: false };
    let repos =
        vec![Repo { name: "canvas".into(), path: "/code/app-2".into(), branch: None, worktrees: vec![worktree] }];
    replay(&[
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::SetRepos { repos }.sent_by(Origin::System),
        Action::PaletteGoTo.sent_by(Origin::User),
        Action::PaletteChoose { index: None }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A Done's worktree, its git answers late (xreview of #274): Undo while git removes it (the
/// default falls back, then the worktree is added back), Done while git makes it (removed once
/// made), and a dirty one kept after an Undo (no notice for an act not the user's).
mod done_worktree_races {
    use super::*;

    const ROOT: &str = "/home/.ottospace/worktrees";
    const WT: &str = "/home/.ottospace/worktrees/app/swift-robin";

    fn app(trees: &[&str]) -> Vec<crate::repos::Repo> {
        let tree = |p: &&str| Worktree {
            name: "swift-robin".into(),
            path: p.to_string(),
            branch: Some("swift-robin".into()),
            locked: false,
        };
        let worktrees = trees.iter().map(tree).collect();
        vec![crate::repos::Repo {
            name: "app".into(),
            path: "/code/app".into(),
            branch: Some("main".into()),
            worktrees,
        }]
    }

    fn added() -> Envelope {
        let repos = app(&[WT]);
        Action::WorktreeAdded { repo: "/code/app".into(), path: WT.into(), asked: WT.into(), fresh: true, repos }
            .sent_by(Origin::System)
    }

    /// A task started in a new worktree of `app` the box asks for; git's answer `made` or not yet.
    fn started(made: bool) -> Vec<Envelope> {
        let dirs = RepoDirs { worktrees: Some(ROOT.into()), ..Default::default() };
        let mut steps = vec![
            Action::SetRepos { repos: app(&[]) }.sent_by(Origin::System),
            Action::SetRepoDirs { dirs }.sent_by(Origin::System),
            Action::RepoClick { path: "/code/app".into(), axis: Axis::Right }.sent_by(Origin::User),
            Action::OpenCompose { text: "fix login".into() }.sent_by(Origin::User),
            Action::ComposeWorktree { new: Some(true) }.sent_by(Origin::User),
            Action::ComposeEnter.sent_by(Origin::User),
        ];
        steps.extend(made.then(added));
        steps
    }

    fn removed(kept: Option<&str>) -> Envelope {
        Action::WorktreeRemoved { task: Some(1), path: WT.into(), kept: kept.map(String::from), changes: 0 }
            .sent_by(Origin::System)
    }

    #[test]
    fn undo_while_git_removes_it() {
        let mut steps = started(true);
        steps.extend([Action::TaskDone { id: 1 }.sent_by(Origin::User), Action::DoneUndo.sent_by(Origin::User)]);
        steps.push(removed(None));
        replay(&steps).unwrap();
    }

    #[test]
    fn done_while_git_makes_it() {
        let mut steps = started(false);
        steps.extend([Action::TaskDone { id: 1 }.sent_by(Origin::User), added()]);
        replay(&steps).unwrap();
    }

    #[test]
    fn kept_after_an_undo() {
        let mut steps = started(true);
        steps.extend([Action::TaskDone { id: 1 }.sent_by(Origin::User), Action::DoneUndo.sent_by(Origin::User)]);
        steps.push(removed(Some("Kept the worktree: 1 uncommitted change")));
        replay(&steps).unwrap();
    }
}

/// Seed 1151: a Slack slot was offered a window of a second look that named it by name alone,
/// while its look (by bundle) did not list that window.
#[test]
fn seed_1151_a_slot_offers_only_from_its_own_look() {
    replay(&[
            Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
            Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
            Action::Open { kind: Kind::App { window: 2, title: "general".into(), bundle: Some("com.slack".into()), name: "Slack".into() }, axis: Axis::Down, beside: Some(1) }.sent_by(Origin::User),
            Action::WindowGone { pane: 3, app_running: false, at: 200000000, was: None }.sent_by(Origin::System),
            slot_windows("{\"bundle\":\"com.slack\",\"name\":\"שלום\\\"@z\",\"running\":true,\"windows\":[{\"pid\":2,\"window\":12,\"title\":\"SLOTSEEN İ\",\"identifier\":null,\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":true},{\"pid\":1,\"window\":1,\"title\":\"SLOTSEEN general\",\"identifier\":null,\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":null}").sent_by(Origin::System),
            slot_windows("{\"bundle\":null,\"name\":\"Slack\",\"running\":true,\"windows\":[{\"pid\":1,\"window\":10,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false},{\"pid\":2,\"window\":11,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":10}").sent_by(Origin::System),
        ])
        .unwrap();
}

/// Seed 2900 of the long run: a client's click on a row of an explorer in a hidden tab focused it,
/// bringing that tab up. A click lands only on a pane on show.
#[test]
fn seed_2900_a_click_on_an_explorer_in_a_hidden_tab_does_nothing() {
    replay(&[
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::WorktreeAdded {
            repo: "/tmp".into(),
            path: "/code/app-2".into(),
            asked: "relative".into(),
            fresh: true,
            repos: vec![Repo {
                name: "Ottospace".into(),
                path: "e\u{301}".into(),
                branch: Some("fix/zoom".into()),
                worktrees: vec![Worktree {
                    name: "My Project".into(),
                    path: "/code/app/.claude/worktrees/agent-x".into(),
                    branch: None,
                    locked: false,
                }],
            }],
        }
        .sent_by(Origin::User),
        Action::ExplorerOpen { root: Some("/code/app/.claude/worktrees/agent-x".into()), axis: Axis::Down }
            .sent_by(Origin::User),
        Action::ExplorerListed {
            pane: 3,
            dir: "".into(),
            entries: Some(vec![
                crate::explorer::Entry { name: "README.md".into(), dir: false, link: true, ignored: false },
                crate::explorer::Entry { name: "main.rs".into(), dir: true, link: false, ignored: false },
                crate::explorer::Entry { name: ".git".into(), dir: true, link: false, ignored: true },
                crate::explorer::Entry { name: "README.md".into(), dir: false, link: true, ignored: false },
            ]),
            cut: true,
        }
        .sent_by(Origin::User),
        Action::NewEmptyTab.sent_by(Origin::System),
        Action::ExplorerClick { pane: 3, row: 1 }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// Seed 97 of the long run (base 806e6224): two apps' looks each listed window 12 (made-up ids
/// repeat across apps; macOS's are global), and a slot of each offered it. One id, one slot.
#[test]
fn seed_97_one_window_id_is_offered_by_one_slot_across_looks() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        slot_make(2, 1, "{\"select\":{},\"pick\":\"any\",\"matching\":\"automatic\",\"absent\":\"wait\",\"closed\":\"keep\"}").sent_by(Origin::User),
        Action::SlotGiveBack { pane: 2 }.sent_by(Origin::User),
        adopt("{\"type\":\"app\",\"window\":10,\"title\":\"HOSTEDTITLE general\",\"name\":\"\"}", None, "{\"pid\":1,\"window\":10,\"title\":\"SLOTSEEN general\",\"identifier\":null,\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false}").sent_by(Origin::User),
        slot_make(3, 0, "{\"select\":{},\"pick\":{\"display\":2},\"matching\":\"manual\",\"absent\":\"wait\",\"closed\":\"keep\"}").sent_by(Origin::User),
        Action::SlotGiveBack { pane: 3 }.sent_by(Origin::User),
        slot_windows("{\"bundle\":null,\"name\":\"app\",\"running\":true,\"windows\":[{\"pid\":0,\"window\":12,\"title\":\"SLOTSEEN general\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":null}").sent_by(Origin::System),
        slot_windows("{\"bundle\":null,\"name\":\"\",\"running\":true,\"windows\":[{\"pid\":0,\"window\":12,\"title\":\"SLOTSEEN @z~/\",\"identifier\":null,\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false},{\"pid\":2,\"window\":1,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":null}").sent_by(Origin::System),
    ])
        .unwrap();
}

/// Seed 2652 of the long run (main 22e07af2): a window offered by two slots, [2, 2].
#[test]
fn seed_2652_one_window_is_offered_by_one_slot() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        slot_make(2, 1, "{\"select\":{},\"pick\":\"any\",\"matching\":\"automatic\",\"absent\":\"wait\",\"closed\":\"keep\"}").sent_by(Origin::User),
        Action::SlotGiveBack { pane: 2 }.sent_by(Origin::User),
        Action::Open { kind: Kind::App { window: 9, title: "w9".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        adopt("{\"type\":\"app\",\"window\":12,\"title\":\"HOSTEDTITLE w1\",\"name\":\"Slides\"}", None, "{\"pid\":1,\"window\":12,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":true}").sent_by(Origin::User),
        Action::Open { kind: Kind::File { path: "/w/x.png".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::System),
        adopt("{\"type\":\"app\",\"window\":11,\"title\":\"HOSTEDTITLE w1\",\"name\":\"Slides\"}", Some(2), "{\"pid\":1,\"window\":11,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false}").sent_by(Origin::User),
        Action::WindowGone { pane: 6, app_running: false, at: 200000000, was: None }.sent_by(Origin::System),
        slot_windows("{\"bundle\":null,\"name\":\"Slides\",\"running\":true,\"windows\":[{\"pid\":1,\"window\":2,\"title\":\"SLOTSEEN w1\",\"identifier\":null,\"subrole\":\"AXDialog\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false},{\"pid\":0,\"window\":1,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":true}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":2}").sent_by(Origin::System),
        slot_windows("{\"bundle\":null,\"name\":\"app\",\"running\":true,\"windows\":[{\"pid\":2,\"window\":10,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":false},{\"pid\":1,\"window\":2,\"title\":\"SLOTSEEN general\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":2}").sent_by(Origin::System),
    ])
        .unwrap();
}

/// Seed 4087 of the long run (main 06e36bcc): × on a draft with a capture asks; ⇧↵ over the agent
/// picker's list discarded the draft, though ↵ there takes the row and the hint says so.
#[test]
fn seed_4087_shift_enter_over_a_picker_takes_its_row_while_asked() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::CaptureStart {
            pane: None,
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        }
        .sent_by(Origin::User),
        Action::CaptureStart {
            pane: Some(3),
            draft: "u3".into(),
            word: "مرحبا/../..$".into(),
            facts: vec![],
            images: true,
        }
        .sent_by(Origin::User),
        Action::ComposePickerStep { delta: -2147483648 }.sent_by(Origin::User),
        Action::CloseCompose.sent_by(Origin::User),
        Action::ComposeSubmit { open: false }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 13700 of the long run (main 3cb3d6d6): a paste of an image the box already held, refused
/// while the quit question had the keys, dropped its file.
#[test]
fn seed_13700_a_refused_paste_of_a_held_image_keeps_its_file() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::OpenCompose { text: "".into() }.sent_by(Origin::Socket),
        Action::ImagePaste { id: "0000000000000001".into(), kind: "jpeg".into() }.sent_by(Origin::User),
        Action::QuitAsked {
            running: vec![
                Running { pane: 5, program: Some("\u{200b}".into()), background: false },
                Running { pane: 2, program: None, background: false },
            ],
        }
        .sent_by(Origin::System),
        Action::ImagePaste { id: "0000000000000001".into(), kind: "jpeg".into() }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The slot dialog's title words over an open editor: the words have the keys, not the editor.
#[test]
fn seed_1133_a_slot_dialogs_title_words_take_the_keys_from_the_editor() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::OpenCompose { text: "fix zoom >ap".into() }.sent_by(Origin::User),
        Action::EditorOpen.sent_by(Origin::User),
        slot_dialog_open(2, "{\"bundle\":null,\"name\":\"app\",\"running\":true,\"windows\":[{\"pid\":2,\"window\":10,\"title\":\"PICKEDTITLE a\u{200b}@z'\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":10}").sent_by(Origin::User),
        Action::SlotDialogSet { choice: crate::model::slots::Choice::Test(crate::slot::Test::StartsWith) }.sent_by(Origin::User),
    ])
    .unwrap();
}

#[test]
fn seed_1812_a_swap_moves_no_window_another_pane_holds() {
    replay(&[
            Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
            Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
            slot_make(2, 1, "{\"select\":{},\"pick\":\"any\",\"matching\":\"automatic\",\"absent\":\"wait\",\"closed\":\"keep\"}").sent_by(Origin::User),
            Action::SlotGiveBack { pane: 2 }.sent_by(Origin::User),
            Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
            Action::NewEmptyTab.sent_by(Origin::Socket),
            adopt("{\"type\":\"app\",\"window\":1,\"title\":\"HOSTEDTITLE $$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$\",\"name\":\"app\"}", Some(1), "{\"pid\":0,\"window\":1,\"title\":\"SLOTSEEN $$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$$\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false}").sent_by(Origin::System),
            Action::Focus { pane: 2 }.sent_by(Origin::User),
            adopt("{\"type\":\"app\",\"window\":1,\"title\":\"HOSTEDTITLE \\u001b[31m$\\t\",\"name\":\"app\"}", None, "{\"pid\":0,\"window\":1,\"title\":\"SLOTSEEN \\u001b[31m$\\t\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":false}").sent_by(Origin::System),
            slot_make(6, 0, "{\"select\":{\"title\":\"*w1\",\"identifier\":\"*.main\"},\"pick\":\"any\",\"matching\":\"manual\",\"absent\":\"wait\",\"closed\":\"keep\"}").sent_by(Origin::User),
            Action::SlotSwap { pane: 6, with: 2 }.sent_by(Origin::User),
        ])
        .unwrap();
}

/// A session looked at in place (`terminal_tasks`), the flag turned off, then Resume: it went
/// on in a tab of its own, changing the tab on show.
#[test]
fn seed_65_resuming_a_session_looked_at_before_its_flag_went_off_keeps_the_tab() {
    replay(&[
        Action::SetSessions {
            found: vec![
                Found {
                    runner: "claude".into(),
                    id: "s1".into(),
                    cwd: "/code/app".into(),
                    repo: "/code/app".into(),
                    started: Some(1),
                    last_activity: Some(999000),
                    len: None,
                    active: true,
                    station: None,
                    label: None,
                    title: None,
                    model: None,
                    held: false,
                    subagents: 0,
                    sub_files: vec![],
                },
                Found {
                    runner: "claude".into(),
                    id: "s2".into(),
                    cwd: "/code/app".into(),
                    repo: "/code/app".into(),
                    started: Some(1),
                    last_activity: Some(5),
                    len: None,
                    active: false,
                    station: None,
                    label: None,
                    title: None,
                    model: None,
                    held: false,
                    subagents: 0,
                    sub_files: vec![],
                },
            ],
            day: 0,
        }
        .sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::SessionOpen { runner: "claude".into(), id: "s1".into() }.sent_by(Origin::User),
        set_features(&["routines", "place_box"]).sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The user's hide of a workspace with a new line in the box, an older one put aside: the new one
/// is put aside over it, then the empty place arrived at opens its box with it.
#[test]
fn seed_26_a_later_line_put_aside_may_be_back_in_the_place_box() {
    replay(&[
        Action::TaskAdd {
            title: "a".into(),
            priority: 2,
            state: State::Triaged,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::Triaged,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(2),
            events: vec![
                Said::TurnStarted,
                Said::Permission {
                    ticket: 1,
                    tool: "AskUserQuestion".into(),
                    label: "AskUserQuestion".into(),
                    detail: Text::new(&"x".repeat(0)),
                    len: 0,
                    cut: false,
                    claim: Text::new(&"x".repeat(0)),
                    questions: vec![crate::ask::tests::question(2, false)],
                },
            ],
            at: 5,
        }
        .sent_by(Origin::System),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::OpenCompose { text: "x".into() }.sent_by(Origin::User),
        set_features(&["place_box"]).sent_by(Origin::System),
        Action::Focus { pane: 3 }.sent_by(Origin::User),
        Action::OpenCompose { text: "#/pß @ p0 $".into() }.sent_by(Origin::User),
        Action::SpaceHideAsked {
            index: None,
            running: vec![
                Running { pane: 1, program: None, background: false },
                Running { pane: 2, program: None, background: false },
                Running { pane: 5, program: None, background: false },
                Running { pane: 6, program: None, background: false },
            ],
        }
        .sent_by(Origin::User),
    ])
    .unwrap();
}

/// A transcript on show, then Esc closes the sidebar overlay: the keyboard goes back to the chat,
/// and the transcript stayed over it.
#[test]
fn seed_1559_closing_the_sidebar_overlay_back_to_the_chat_hides_the_transcript() {
    replay(&[
        Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Down, beside: None }.sent_by(Origin::Socket),
        by(Origin::System, Action::ListenFixture),
        Action::TaskFromLine { line: "deploy\t>Ottospace\t#x/pİ/".into(), known: Known { names: Names { agents: vec![], skills: vec!["code-review".into(), "$s\u{202e}abc\u{1b}[31m\u{1b}[31m".into()] }, paths: vec![], entries: vec!["qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq".into(), "".into(), "/src/".into()] }, open: true, body: None, by: None }.sent_by(Origin::User),
        Action::ListenToggle { id: "t2".into(), at: 60000 }.sent_by(Origin::User),
        Action::LeaveList.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A file opened beside a pane's tab kept behind: it went in no tree and its tab
/// focused a pane it did not hold. The tab is shown first.
#[test]
fn seed_13_a_file_opened_beside_a_tab_kept_behind_shows_that_tab_first() {
    let assign = || Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Triaged, tab: None, assign: assign() }
            .sent_by(Origin::User),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: assign() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(2),
            events: vec![
                Said::TurnStarted,
                Said::Permission {
                    ticket: 1,
                    tool: "AskUserQuestion".into(),
                    label: "AskUserQuestion".into(),
                    detail: Text::new(""),
                    len: 0,
                    cut: false,
                    claim: Text::new(""),
                    questions: vec![crate::ask::tests::question(2, false)],
                },
            ],
            at: 5,
        }
        .sent_by(Origin::System),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: Some(4294967295) }.sent_by(Origin::User),
        Action::PaneTabNew.sent_by(Origin::System),
        Action::Focus { pane: 2 }.sent_by(Origin::User),
        Action::OpenFile {
            path: "/w/notes.txt".into(),
            axis: Axis::Down,
            beside: Some(3),
            reuse: true,
            at: None,
            owner: None,
            tab: false,
        }
        .sent_by(Origin::User),
    ])
    .unwrap();
}

/// A restored tab's app pane, waiting for its window, went behind a new tab; then a diff opened
/// into it. A window is hosted only into an empty pane.
#[test]
fn seed_1061_a_pane_kept_behind_and_filled_since_asks_for_no_window() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::Open {
            kind: Kind::App {
                window: 7,
                title: "general".into(),
                bundle: Some("com.slack".into()),
                name: "Slack".into(),
            },
            axis: Axis::Right,
            beside: None,
        }
        .sent_by(Origin::User),
        Action::MarkAdd {
            of: MarkOf::Tab(None),
            name: None,
            key: Some('c'),
            uid: "u3".into(),
            cwds: vec![(1, "/code/app".into())],
        }
        .sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::CloseTab { index: Some(0) }.sent_by(Origin::User),
        Action::MarkGo { mark: MarkRef::Key('c'), axis: Axis::Right }.sent_by(Origin::User),
        Action::PaneTabNew.sent_by(Origin::User),
        Action::OpenDiff { path: "/w/app/src/main.rs".into(), beside: Some(5) }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Tabs in panes turned on folds a client's new tab away: the slot's tab is on show again, and
/// the slot offers its window the same step (`settle_one_layout` settles slots once more).
#[test]
fn seed_398_a_tab_folded_into_view_lets_its_slot_offer() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        slot_make(2, 1, "{\"select\":{},\"pick\":\"any\",\"matching\":\"automatic\",\"absent\":\"wait\",\"closed\":\"keep\"}").sent_by(Origin::User),
        Action::SlotGiveBack { pane: 2 }.sent_by(Origin::User),
        Action::NewTab.sent_by(Origin::Socket),
        slot_windows("{\"bundle\":null,\"name\":\"app\",\"running\":true,\"windows\":[{\"pid\":2,\"window\":2,\"title\":\"SLOTSEEN general\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false},{\"pid\":0,\"window\":10,\"title\":\"SLOTSEEN general\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":true},{\"pid\":1,\"window\":2,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.other\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":true}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":null}").sent_by(Origin::System),
        set_features(&["place_box", "task_names"]).sent_by(Origin::User),
    ])
    .unwrap();
}

/// With the box at an empty place's foot: the user's later line put aside over the one kept, and
/// taken back by the new workspace's empty place in the same step. The check took it for a loss.
#[test]
fn seed_1104_a_later_line_put_aside_and_taken_back_in_one_step() {
    replay(&[
        Action::Open {
            kind: Kind::App { window: 9, title: "w9".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .sent_by(Origin::User),
        set_features(&["routines", "place_box"]).sent_by(Origin::User),
        Action::OpenCompose { text: ">app\t$deploy\tzoom\t@claude".into() }.sent_by(Origin::User),
        Action::TabEdit { tab: None }.sent_by(Origin::User),
        Action::OpenCompose { text: "##x#".into() }.sent_by(Origin::User),
        Action::WorkbookNew { uid: "00000000000000a2".into() }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The flag turned on with the inspector open in the drawer, then a conversation's keys: with
/// tabs in panes the inspector is a pane and covers no drawer, so the conversation may have them.
#[test]
fn seed_267_with_tabs_in_panes_the_inspector_covers_no_conversation() {
    replay(&[
        Action::TaskAdd {
            title: "a".into(),
            priority: 2,
            state: State::Triaged,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::Triaged,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(2),
            events: vec![
                Said::TurnStarted,
                Said::Permission {
                    ticket: 1,
                    tool: "AskUserQuestion".into(),
                    label: "AskUserQuestion".into(),
                    detail: Text::new(&"x".repeat(0)),
                    len: 0,
                    cut: false,
                    claim: Text::new(&"x".repeat(0)),
                    questions: vec![crate::ask::tests::question(2, false)],
                },
            ],
            at: 5,
        }
        .sent_by(Origin::System),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::InspectorOpen { pane: 2, app: "Fixture".into() }.sent_by(Origin::User),
        set_features(&["routines", "task_names"]).sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The inspector opened on its own pane: an inspector's pane reads no window, so
/// nothing changes; the open one keeps its pane.
#[test]
fn seed_1835_the_inspector_is_not_opened_on_its_own_pane() {
    replay(&[
        set_features(&[]).sent_by(Origin::User),
        Action::NewEmptyTab.sent_by(Origin::Socket),
        Action::InspectorOpen { pane: 2, app: "".into() }.sent_by(Origin::User),
        Action::InspectorOpen { pane: 3, app: "".into() }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The inspector opened before tabs in panes turned on, then a mark on the pane that shows it:
/// the inspector's pane was marked, a mark for no kind of pane.
#[test]
fn seed_231_the_inspectors_pane_is_not_marked() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::InspectorOpen { pane: 1, app: "Fixture".into() }.sent_by(Origin::User),
        set_features(&["routines", "task_summaries"]).sent_by(Origin::User),
        Action::MarkAdd {
            of: MarkOf::Pane(Some(2)),
            name: None,
            key: None,
            uid: "".into(),
            cwds: vec![(1, "relative".into())],
        }
        .sent_by(Origin::User),
    ])
    .unwrap();
}

/// The inspector's pane moved to a workspace whose conversation then stacked over it: its rows
/// kept the keys in a pane off show.
#[test]
fn seed_124_the_inspector_hidden_behind_a_conversation_gives_the_keys_back() {
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(2),
            events: vec![
                Said::TurnStarted,
                Said::Permission {
                    ticket: 1,
                    tool: "AskUserQuestion".into(),
                    label: "AskUserQuestion".into(),
                    detail: Text::new(&"x".repeat(0)),
                    len: 0,
                    cut: false,
                    claim: Text::new(&"x".repeat(0)),
                    questions: vec![crate::ask::tests::question(2, false)],
                },
            ],
            at: 5,
        }
        .sent_by(Origin::System),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::InspectorOpen { pane: 2, app: "Fixture".into() }.sent_by(Origin::User),
        set_features(&["place_box", "skills"]).sent_by(Origin::User),
        Action::MovePane { pane: None, tab: 1 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A user's session read, answering the resume a done task's card asked for, put the agent's events
/// it carried in the conversation: only the shell's runner reports them.
#[test]
fn a_users_session_read_reports_no_agents_events() {
    let id = "8f14e45f-ceea-467f-a8d3-0242ac130004";
    replay(&[
        restore_tasks(&format!("[{{\"id\":1,\"title\":\"fix\",\"state\":\"done\",\"priority\":1,\"folder\":\"/tmp\",\"session\":{{\"runner\":\"claude\",\"id\":\"{id}\",\"state\":null}}}}]"), 1).sent_by(Origin::System),
        Action::TaskCard { id: 1, ticket: None }.into(),
        Action::SessionRead { runner: "claude".into(), id: id.into(), found: None, past: vec![Said::TurnStarted] }.into(),
    ])
    .unwrap();
}

/// Seed 43: a capture's box, kept open across a workspace switch, held the user's click on a
/// rail icon back: the bar changes beside it, the captures stay.
#[test]
fn seed_43_a_rail_click_beside_a_captures_box_opens_the_section() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open {
            kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: Some(1),
        }
        .sent_by(Origin::User),
        set_features(&[]).sent_by(Origin::User),
        Action::CaptureStart {
            pane: Some(3),
            draft: "u1".into(),
            word: "w0rdw0rdw0rd".into(),
            facts: vec![],
            images: false,
        }
        .sent_by(Origin::User),
        Action::SpaceOpen { space: Owner::Home }.sent_by(Origin::System),
        Action::ToggleSection { section: Section::Marks }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 1977: a window gone, reported of a pane that is no app's (its id now a task's
/// conversation), closed that pane and took the keys from the chat.
#[test]
fn seed_1977_a_window_gone_closes_no_conversation() {
    let gone = crate::slot::Seen {
        pid: 2,
        window: 12,
        title: "SLOTSEEN general".into(),
        identifier: None,
        subrole: "AXDialog".into(),
        frame: Frame { x: 2000.0, y: 0.0, w: 400.0, h: 300.0 },
        sheet: false,
    };
    replay(&[
        Action::Open {
            kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .sent_by(Origin::User),
        set_features(&[]).sent_by(Origin::User),
        Action::TaskFromLine { line: "fix".into(), known: Known::default(), open: true, body: None, by: None }
            .sent_by(Origin::User),
        Action::WindowGone { pane: 2, app_running: true, at: 60000, was: Some(gone) }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// There is no drawer: a client's step at the fresh start folds no box away.
#[test]
fn seed_1253_with_tabs_in_panes_a_clients_step_at_the_fresh_start_folds_nothing() {
    replay(&[
        set_features(&["task_summaries"]).sent_by(Origin::User),
        Action::DictateCardKey { enter: true }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// Seed 1839: a slot given back, its tab closed and a session opened left it hidden with an offer.
#[test]
fn seed_1839_a_hidden_slot_offers_nothing() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        slot_make(2, 1, "{\"select\":{},\"pick\":\"any\",\"matching\":\"manual\",\"absent\":\"wait\",\"closed\":\"keep\"}").sent_by(Origin::User),
        Action::SpaceOpen { space: Owner::Home }.sent_by(Origin::User),
        slot_windows("{\"bundle\":null,\"name\":\"app\",\"running\":true,\"windows\":[{\"pid\":0,\"window\":12,\"title\":\"SLOTSEEN general\",\"identifier\":null,\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":false},{\"pid\":0,\"window\":1,\"title\":\"SLOTSEEN general\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":false},{\"pid\":1,\"window\":10,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":2000.0,\"y\":0.0,\"w\":400.0,\"h\":300.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":12}").sent_by(Origin::System),
        set_features(&["place_box", "task_names", "suggested_reply"]).sent_by(Origin::User),
        Action::Adopt { kind: Kind::File { path: "/w/app/README.md".into() }, beside: None, seen: None }.sent_by(Origin::User),
        Action::SetSessions { found: vec![Found { runner: "claude".into(), id: "s3".into(), cwd: "relative".into(), repo: "/code/app".into(), started: Some(18446744073709551615), last_activity: Some(1), len: None, active: true, station: None, label: None, title: Some("\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}".into()), model: None, held: true, subagents: 1, sub_files: vec![",$s".into()] }, Found { runner: "codex".into(), id: "8f14e45f-ceea-467f-a8d3-0242ac130004".into(), cwd: "relative".into(), repo: "../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..../..".into(), started: Some(60000), last_activity: Some(1), len: Some(2), active: true, station: None, label: Some("#x\u{200b}".into()), title: Some("#tag >repo @agent p0\nnext line\u{202e}".into()), model: Some("not a model".into()), held: false, subagents: 0, sub_files: vec![",~/İ".into()] }, Found { runner: "codex".into(), id: "s3".into(), cwd: "مرحبا".into(), repo: "relative".into(), started: None, last_activity: None, len: None, active: false, station: None, label: Some("cargo test".into()), title: Some("p1".into()), model: None, held: true, subagents: 2, sub_files: vec!["docs/a.md".into(), "$".into()] }, Found { runner: "claude".into(), id: "s2".into(), cwd: "/tmp".into(), repo: "/code/canvas".into(), started: Some(0), last_activity: Some(0), len: None, active: true, station: None, label: None, title: None, model: None, held: false, subagents: 1, sub_files: vec!["docs/a.md".into()] }], day: 1 }.sent_by(Origin::Socket),
        Action::SlotGiveBack { pane: 2 }.sent_by(Origin::User),
        Action::CloseTab { index: None }.sent_by(Origin::User),
        Action::SessionOpen { runner: "claude".into(), id: "s2".into() }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 959: a task's workspace, its last tab closed, lost its task to a restore and went, as one
/// left with no task and no tab does; the check took that for a client closing it.
#[test]
fn seed_959_a_workspace_whose_task_a_restore_drops_goes_with_no_tab() {
    replay(&[
        Action::NewTab.sent_by(Origin::User),
        Action::TaskFromLine {
            line: "fix #Ottospace".into(),
            known: Known::default(),
            open: true,
            body: None,
            by: None,
        }
        .sent_by(Origin::User),
        Action::CloseTabAsked { index: None, running: vec![Running { pane: 1, program: None, background: false }] }
            .sent_by(Origin::User),
        restore_tasks("[]", 0).sent_by(Origin::System),
    ])
    .unwrap();
}

/// Seed 1383: the inspector of a pane waiting to be filled, with tabs in panes, took that empty
/// pane itself (`Inspector { of: 2 }` as pane 2), which still waited; it now opens beside it.
#[test]
fn seed_1383_an_empty_panes_inspector_opens_beside_it() {
    let mut run = Run::default();
    for sent in [
        Action::Open { kind: slack(7), axis: Axis::Right, beside: None }.into(),
        mark(MarkOf::Tab(None), 'c', "u3").into(),
        Action::CloseTab { index: Some(0) }.into(),
        Action::MarkGo { mark: MarkRef::Key('c'), axis: Axis::Right }.into(),
        set_features(&[]).into(),
        // The box the empty pane's arrival opened put aside: the inspector is the user's.
        Action::ComposeEscape.into(),
        Action::InspectorOpen { pane: 2, app: "Slack".into() }.into(),
    ] {
        run.step(sent).unwrap();
    }
    // Pane 2 still empty, waiting for its mark; its inspector a pane of its own.
    let kind = |id: u32| run.m.pane(id).map(|pane| pane.kind.clone());
    assert_eq!(kind(2), Some(Kind::Empty));
    let inspector = run.m.panes.iter().find(|pane| pane.kind == Kind::Inspector { of: 2 }).map(|pane| pane.id);
    assert!(inspector.is_some_and(|id| id != 2), "no inspector of pane 2 beside it: {inspector:?}");
}

/// Seed 408: a session looked at over Home, Home off the row, had no agent chip: it named no place.
#[test]
fn seed_408_a_session_over_home_has_its_agent_chip() {
    let found = |id: &str, last| Found {
        runner: "claude".into(),
        id: id.into(),
        cwd: "/code/app".into(),
        repo: "/code/app".into(),
        started: Some(1),
        last_activity: Some(last),
        len: None,
        active: id == "s1",
        station: None,
        label: None,
        title: None,
        model: None,
        held: false,
        subagents: 0,
        sub_files: vec![],
    };
    replay(&[
        Action::SetSessions { found: vec![found("s1", 999000), found("s2", 5)], day: 0 }.sent_by(Origin::User),
        Action::SessionOpen { runner: "claude".into(), id: "s2".into() }.sent_by(Origin::User),
        Action::SessionHide { runner: "claude".into(), id: "s2".into() }.sent_by(Origin::User),
    ])
    .unwrap();
}
/// Seed 4: a device's answer to a card reaches the agent, though its drawer is not shown.
#[test]
fn a_devices_answer_reaches_the_agent_of_a_card_not_shown() {
    let device = Origin::Remote(crate::model::remote::Grants { read: true, answer: true, start: true, control: false });
    let assign = || Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let question = vec![crate::ask::tests::question(2, false)];
    let empty = || Text::new("");
    let asks = Said::Permission {
        ticket: 1,
        tool: "AskUserQuestion".into(),
        label: "AskUserQuestion".into(),
        detail: empty(),
        len: 0,
        cut: false,
        claim: empty(),
        questions: question,
    };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Triaged, tab: None, assign: assign() }
            .sent_by(Origin::User),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: assign() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents { task: Subject::Task(2), events: vec![Said::TurnStarted, asks], at: 5 }
            .sent_by(Origin::System),
        Action::RemoteAnswer { task: 2, ticket: 1, run: 1, answers: vec![vec![1]] }.sent_by(device),
    ])
    .unwrap();
}

/// A device without `control` tells an agent in Claude's bypass mode nothing: the rule's own case.
#[test]
fn a_device_without_control_tells_an_agent_asking_nothing_nothing() {
    let device = Origin::Remote(crate::model::remote::Grants { read: true, answer: true, start: true, control: false });
    let assign = Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let mode = Said::Started { session: None, model: None, mode: Some(crate::routines::BYPASS.into()) };
    let idle = Said::TurnFinished { outcome: Outcome::Completed };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Triaged, tab: None, assign }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents { task: Subject::Task(1), events: vec![mode, idle], at: 2 }.sent_by(Origin::System),
        Action::RemoteMessage { task: 1, text: "push it".into() }.sent_by(device),
    ])
    .unwrap();
}

/// A device's message to a task whose session is read before it resumes: the read is the device's ask.
#[test]
fn a_devices_message_may_wait_on_the_read_its_tasks_resume_needs() {
    let device = Origin::Remote(crate::model::remote::Grants { read: true, answer: true, start: true, control: true });
    replay(&[
        restore_tasks(
            r#"[{"id":55,"title":"flicker","state":"needs_you","priority":0,"snoozed_until":null,"dismissed":false,"project":null,"repo":null,"agent":"Claude Code","paths":["/tmp","/code/canvas"],"resolved":["/code/app-2","/Users/me/My Notes"],"skills":["code-review"],"created":1,"session":{"runner":"claude","id":"8f14e45f-ceea-467f-a8d3-0242ac130004","state":"running"},"title_generated":false,"materials":[],"note":"1-k3f9a2c41b7d","refs":[],"work":[{"runner":"claude","session":"s1","clock":{"ms":0,"last":null,"day":0,"day_ms":0},"tokens":[],"context":null,"window":null}],"routine":"routine-1","routine_draft":true,"verdict":{"level":"critical","headline":"no valid verdict: look at its run"},"tabs":[1]}]"#,
            1000000000,
        )
        .sent_by(Origin::System),
        Action::RemoteMessage { task: 55, text: "rebase it".into() }.sent_by(device),
    ])
    .unwrap();
}

/// Seed 209: a device's message queued while a turn runs goes once it is over.
#[test]
fn seed_209_a_devices_queued_message_goes_at_the_turns_end() {
    replay(&[
        Action::TaskAdd {
            title: "a".into(),
            priority: 2,
            state: State::Triaged,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::Triaged,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::RemoteMessage { task: 2, text: "go on".into() }.sent_by(Origin::Remote(crate::model::remote::Grants {
            read: true,
            answer: true,
            start: true,
            control: true,
        })),
        Action::AgentEvents {
            task: Subject::Task(2),
            events: vec![Said::TurnFinished { outcome: Outcome::Interrupted }],
            at: 1,
        }
        .sent_by(Origin::System),
    ])
    .unwrap();
}

/// A device without `control` queues while a turn runs; the agent then asks nothing: its message waits.
#[test]
fn a_devices_queued_message_waits_once_its_agent_asks_nothing() {
    let device = Origin::Remote(crate::model::remote::Grants { read: true, answer: true, start: true, control: false });
    let assign = Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let mode = Said::Started { session: None, model: None, mode: Some(crate::routines::BYPASS.into()) };
    let idle = Said::TurnFinished { outcome: Outcome::Completed };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Triaged, tab: None, assign }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents { task: Subject::Task(1), events: vec![Said::TurnStarted], at: 2 }.sent_by(Origin::System),
        Action::RemoteMessage { task: 1, text: "push it".into() }.sent_by(device),
        Action::AgentEvents { task: Subject::Task(1), events: vec![mode, idle], at: 3 }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A client's line put aside, the view moved, a client's box filed by the user: the empty place
/// reopens its box with the line put aside, not empty.
#[test]
fn seed_1522_the_box_filed_reopens_with_the_line_put_aside() {
    replay(&[
        Action::OpenCompose { text: "#canvas  @codex".into() }.sent_by(Origin::Socket),
        Action::TalkCycle { delta: 1 }.sent_by(Origin::User),
        Action::OpenCompose { text: "P9 x".into() }.sent_by(Origin::Socket),
        Action::SetAgents {
            claude: Some(vec!["claude".into()]),
            codex: Some(vec![]),
            default: Some("ap1p1".into()),
            effort: None,
            shows: View::Terminal,
        }
        .sent_by(Origin::System),
        set_features(&["place_box", "task_summaries", "skills", "changes", "remote", "agents"]).sent_by(Origin::System),
        Action::ComposeSubmit { open: true }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// With tabs in panes, the user's new task in an empty workspace opened its city beside its
/// conversation (`city_beside_task`, #1090): taken for a pane moved by binding (seed 568).
#[test]
fn a_new_tasks_city_beside_its_conversation_is_no_pane_moved() {
    let repos = vec![Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] }];
    let added = Action::WorktreeAdded {
        repo: "/code/app".into(),
        path: "/code/app-2".into(),
        asked: "/code/app".into(),
        fresh: true,
        repos,
    };
    replay(&[
        added.into(),
        set_features(&[]).into(),
        Action::RepoClick { path: "/code/app".into(), axis: Axis::Right }.into(),
        Action::TaskFromLine { line: "x".into(), known: Known::default(), open: true, body: None, by: None }.into(),
    ])
    .unwrap();
}

/// A task from the line in a listed repository, beside a file pane, opens its city beside its
/// conversation (`city_beside_task`): the check took the city for a pane moved (seed 1745).
#[test]
fn a_task_beside_a_file_opens_its_city_and_moves_nothing() {
    replay(&[
        Action::OpenDiff { path: "/w/app/README.md".into(), beside: None }.into(),
        Action::SetRepos {
            repos: vec![Repo { name: "canvas".into(), path: "/code/canvas".into(), branch: None, worktrees: vec![] }],
        }
        .sent_by(Origin::System),
        set_features(&[]).sent_by(Origin::System),
        Action::TaskFromLine { line: ">canvas x".into(), known: Known::default(), open: true, body: None, by: None }
            .into(),
    ])
    .unwrap();
}

/// A past session's row, active, as History lists it.
fn past_session() -> Action {
    let found = Found {
        runner: "claude".into(),
        id: "s2".into(),
        cwd: "/code/app-2".into(),
        repo: "/tmp".into(),
        started: None,
        last_activity: None,
        len: Some(2),
        active: true,
        station: None,
        label: None,
        title: Some("Fix the form".into()),
        model: None,
        held: false,
        subagents: 0,
        sub_files: vec![],
    };
    Action::SetHistory { on: true, listed: vec![found] }
}

/// A client's or a timer's `HistoryOpen` took the new-task box, or the chat typed in, from the
/// user (seed 39). Only the user's click or ↵ opens a past session.
#[test]
fn seed_39_only_the_user_opens_a_past_session() {
    let open = || Action::HistoryOpen { runner: "claude".into(), id: "s2".into() };
    replay(&[
        Action::OpenCompose { text: "fix zoom >ap".into() }.into(),
        past_session().into(),
        open().sent_by(Origin::Socket),
    ])
    .unwrap();
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .into(),
        Action::TaskTalk { id: 1 }.into(),
        Action::TalkStart.into(),
        past_session().into(),
        open().sent_by(Origin::System),
    ])
    .unwrap();
    // Nor a client's ↵ on its row in History.
    let mut m = Model::default();
    m.update(past_session().sent_by(Origin::System));
    m.update(Action::ToggleSection { section: Section::History }.sent_by(Origin::User));
    m.list = Some(0);
    let choose = Action::ListChoose { axis: Axis::Right };
    assert_eq!(m.refusal(&choose, Origin::Socket), Some(crate::history::USERS_ALONE));
    assert_eq!(m.refusal(&choose, Origin::User), None);
}

/// A terminal filled into an empty pane a task's decision made in its own folder kept that folder:
/// the check took it for a terminal started where it names none (seed 270). The fill names none.
#[test]
fn seed_270_a_filled_empty_pane_keeps_its_folder() {
    replay(&[
        Action::OpenOwned {
            kind: Kind::Empty,
            axis: Axis::Down,
            beside: None,
            cwd: Some("/Users/me/My Notes".into()),
            owner: 1,
        }
        .into(),
        Action::Fill { pane: 2, kind: Kind::Terminal }.into(),
    ])
    .unwrap();
}

/// An `Open` onto a focused empty pane a task's agent opened in its folder fills it there, as a
/// `Fill` does: the check knew only `Fill` (seed 840).
#[test]
fn a_continue_of_a_running_agent_starts_the_next_runner_once_it_exits() {
    let assign = Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let add = Action::TaskAdd { title: "a".into(), priority: 1, state: State::Triaged, tab: None, assign };
    let given = crate::handoff::Given { summary: "done".into(), ..Default::default() };
    replay(&[
        add.sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::TaskHandoff { id: 1, given: Box::new(given), at: 1 }.sent_by(Origin::Socket),
        Action::HandoffContinue { id: 1, agent: None }.sent_by(Origin::User),
        Action::AgentExited { task: Subject::Task(1) }.sent_by(Origin::System),
    ])
    .unwrap();
}

#[test]
fn seed_162_a_continue_while_its_agent_ends_switches_nothing() {
    let none = || Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let add = |title: &str, priority| Action::TaskAdd {
        title: title.into(),
        priority,
        state: State::Triaged,
        tab: None,
        assign: none(),
    };
    replay(&[
        add("a", 2).sent_by(Origin::User),
        add("b", 1).sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::TaskDone { id: 2 }.sent_by(Origin::User),
        Action::TaskHandoff {
            id: 2,
            given: Box::new(crate::handoff::Given { summary: "done".into(), ..Default::default() }),
            at: 1,
        }
        .sent_by(Origin::User),
        Action::HandoffContinue { id: 2, agent: None }.sent_by(Origin::User),
    ])
    .unwrap();
}

#[test]
fn seed_840_an_open_onto_an_owned_empty_pane_keeps_its_folder() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.into(),
        Action::TaskFromLine { line: "flicker".into(), known: Known::default(), open: false, body: None, by: None }
            .into(),
        Action::OpenOwned {
            kind: Kind::Empty,
            axis: Axis::Down,
            beside: None,
            cwd: Some("/code/canvas".into()),
            owner: 1,
        }
        .into(),
        Action::Focus { pane: 2 }.into(),
        Action::Open { kind: Kind::Terminal, axis: Axis::Down, beside: None }.into(),
    ])
    .unwrap();
}

/// Ask's messages to the task shown pass every rule: the user's own words sent at once by the
/// dispatcher's answer, its own words on the user's ↵, and a snooze.
#[test]
fn asks_message_and_snooze_reach_the_task_shown() {
    let mut run = Run::default();
    let said = |run: &Run| run.m.ask_bar().and_then(|bar| bar.said.clone());
    let routed = |id, answer: &str| {
        Action::AskBarRouted { id, answer: Ok(answer.into()), given: Default::default() }.sent_by(Origin::System)
    };
    // Its turn over: a message is sent at once.
    let idle = || {
        let events = vec![Said::TurnFinished { outcome: Outcome::Completed }];
        Action::AgentEvents { task: Subject::Task(1), events, at: 2 }.sent_by(Origin::System)
    };
    for step in [
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .into(),
        Action::TaskTalk { id: 1 }.into(),
        Action::TalkStart.into(),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        idle(),
        Action::AskBarOpen.into(),
        Action::AskBarSubmit { text: "what is next?".into() }.into(),
        routed(1, r#"{"do":"message","task":1,"text":"what is next?"}"#),
    ] {
        run.step(step).unwrap();
    }
    assert_eq!(said(&run).as_deref(), Some("Sent to b"));
    run.step(idle()).unwrap();
    run.step(Action::AskBarSubmit { text: "tell it to hurry".into() }.into()).unwrap();
    run.step(routed(2, r#"{"do":"message","task":1,"text":"Hurry up."}"#)).unwrap();
    assert_eq!(said(&run), None);
    run.step(Action::AskBarConfirm.into()).unwrap();
    assert_eq!(said(&run).as_deref(), Some("Sent to b"));
    run.step(Action::AskBarSubmit { text: "snooze it for an hour".into() }.into()).unwrap();
    run.step(routed(3, r#"{"do":"snooze","task":1,"minutes":60}"#)).unwrap();
    run.step(Action::AskBarConfirm.into()).unwrap();
    assert_eq!(said(&run).as_deref(), Some("Snoozed b"));
}

/// With tabs in panes, a transcript over the left rail leaves the agent chip: only the drawer's
/// hides it (#1115). The check counted the left one too.
#[test]
fn seed_1962_a_left_transcript_leaves_the_agent_chip() {
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Running, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskAdd {
            title: "b".into(),
            priority: 1,
            state: State::NeedsYou,
            tab: None,
            assign: Assign::default(),
        }
        .sent_by(Origin::User),
        Action::TaskFromLine {
            line: "fix zoom #canvas >app p1".into(),
            known: Known::default(),
            open: false,
            body: None,
            by: None,
        }
        .sent_by(Origin::User),
        Action::SpaceOpen { space: Owner::Task { id: 3 } }.sent_by(Origin::User),
        set_features(&[
            "routines",
            "place_box",
            "parakeet",
            "remote",
            "agents",
            "later",
            "awake",
            "cookie_import",
            "history",
        ])
        .sent_by(Origin::System),
        Action::ListenFixture.sent_by(Origin::System),
        Action::TalkCycle { delta: 2147483647 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A device's message to an idle agent is sent, as the user's: its dial moves (seed 152).
#[test]
fn seed_152_a_devices_message_moves_the_dial() {
    let device = Origin::Remote(crate::model::remote::Grants { read: true, answer: true, start: true, control: false });
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 2 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(2),
            events: vec![
                Said::TurnFinished { outcome: Outcome::Interrupted },
                Said::TextDelta { text: Text::new("xx") },
            ],
            at: 0,
        }
        .sent_by(Origin::System),
        Action::RemoteMessage { task: 2, text: "rebase it\nthen test".into() }.sent_by(device),
    ])
    .unwrap();
}

/// Ask's line timed at the clock's end: its close time saturates (seed 1864).
#[test]
fn seed_1864_an_asks_line_timed_at_the_clocks_end() {
    replay(&[
        Action::AskBarSubmit { text: "undo".into() }.sent_by(Origin::User),
        Action::Tick { now: u64::MAX }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A window picked at the clock's last tick overflowed its time.
#[test]
fn a_window_picked_at_the_last_tick_overflows_nothing() {
    let windows = ["w1", "w1", "general"].iter().zip([1, 3, 3]).map(|(title, window)| PickWindow {
        window,
        title: (*title).into(),
        frame: Frame { x: 0.0, y: 0.0, w: 0.0, h: 0.0 },
        subrole: "".into(),
    });
    replay(&[
        Action::OpenPicker {
            axis: Axis::Right,
            new_tab: false,
            items: vec![PickItem::Terminal, PickItem::App { name: "Slack".into() }],
        }
        .sent_by(Origin::User),
        Action::PickerWindows {
            app: "Slack".into(),
            bundle: Some("".into()),
            menu_item: true,
            windows: windows.collect(),
        }
        .sent_by(Origin::User),
        Action::Tick { now: u64::MAX }.sent_by(Origin::Socket),
        Action::PickerChoose { index: Some(0) }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// #1208: the user's click on a pull request opens it in a web pane, as a link's does.
#[test]
fn a_users_pr_click_may_open_a_web_pane() {
    use crate::prs::{Branch, Login, Named, Pr};
    let pr = Pr {
        author: None,
        files: None,
        number: 58,
        title: Some("#x".into()),
        is_draft: true,
        head_ref_name: Some("(no branch)".into()),
        base_ref_name: None,
        mergeable: None,
        merge_state_status: None,
        review_decision: None,
        status_check_rollup: None,
        url: Some("https://github.com/o/r/pull/1".into()),
        head_repository_owner: Some(Login { login: "o".into() }),
        head_repository: Some(Named { name: "r".into() }),
        is_cross_repository: false,
        head_ref_oid: None,
        state: None,
    };
    let branch = Branch {
        path: "relative".into(),
        name: "(no branch)".into(),
        slug: Some("o/r".into()),
        tracked: false,
        upstream: None,
        oid: None,
        prs: None,
    };
    let repo = Repo { name: "app".into(), path: "relative".into(), branch: None, worktrees: vec![] };
    replay(&[
        Action::WorktreeFailed { asked: "/code/canvas".into(), fresh: true, taken: true, repos: vec![repo] }
            .sent_by(Origin::System),
        Action::SetPrs { repo: "relative".into(), prs: vec![pr], branches: vec![branch] }.sent_by(Origin::User),
        Action::PrOpen { path: "relative".into(), browser: false }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Esc over more said to an ask that waits: that ask alone is asked again.
#[test]
fn seed_275_esc_over_an_ask_that_waits_asks_it_again() {
    replay(&[
        Action::AskBarSubmit { text: "zoom left".into() }.sent_by(Origin::User),
        Action::SayToggle { id: "d2".into(), at: 1000001 }.sent_by(Origin::User),
        Action::AskBarKey { enter: false, chord: false }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A dispatcher's answer from any origin but the socket's may tell its failure, as the model
/// refuses only the socket's (`SHELLS_ALONE`) (seed 791).
#[test]
fn seed_791_a_routed_failure_is_told() {
    replay(&[
        Action::AskBarSubmit { text: "tile slack and zoom".into() }.sent_by(Origin::User),
        Action::SayToggle { id: "d".into(), at: 60000 }.sent_by(Origin::User),
        Action::AskBarRouted { id: 1, answer: Err("it took too long".into()), given: Default::default() }
            .sent_by(Origin::User),
    ])
    .unwrap();
}

/// Pinned, the drawer's transcript went to the left rail as tabs in panes turned on: the check
/// allowed only the way back (#1115 narrowed it; a stacked PR's seeds, after #1283).
#[test]
fn tabs_in_panes_on_moves_the_pinned_transcript_left() {
    replay(&[
        Action::ListenFixture.sent_by(Origin::System),
        Action::Adopt { kind: Kind::Empty, beside: None, seen: None }.sent_by(Origin::User),
        Action::TalkToggle.sent_by(Origin::User),
        Action::SidebarPin.sent_by(Origin::User),
        set_features(&[]).sent_by(Origin::System),
    ])
    .unwrap();
}

/// A client's day step opened the Calendar in the pinned transcript's place, then closed it as
/// opened by the way: the transcript was gone with it (seed 1857).
#[test]
fn seed_1857_a_clients_day_step_leaves_the_pinned_transcript() {
    replay(&[
        Action::ListenFixture.sent_by(Origin::System),
        Action::SidebarPin.sent_by(Origin::User),
        Action::RailSelect { item: RailItem::Transcript }.sent_by(Origin::User),
        Action::SetCalendar { on: true, notify: false, links_only: false, hide_free: true, colors: vec![] }
            .sent_by(Origin::User),
        Action::CalendarDay { step: crate::calendar::DayStep::Today }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// A slot's dialog by title, its window's title longer than a filter: the check held the field to
/// one, but its words are the title whole, as a kept pattern is (seed 1426, after `ModelsRead`).
#[test]
fn a_slots_words_are_its_windows_title_whole() {
    let title = "#123".repeat(60);
    let look = serde_json::json!({"bundle": null, "name": "app", "running": true, "windows": [{"pid": 1, "window": 1,
        "title": title, "identifier": null, "subrole": "AXDialog", "frame": {"x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0},
        "sheet": false}], "displays": [{"x": 0.0, "y": 0.0, "w": 1920.0, "h": 1080.0}], "frontmost": null});
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open {
            kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() },
            axis: Axis::Right,
            beside: None,
        }
        .sent_by(Origin::User),
        slot_dialog_open(2, &look.to_string()).sent_by(Origin::User),
        Action::SlotDialogSet { choice: crate::model::slots::Choice::By(crate::model::slots::By::Title) }
            .sent_by(Origin::User),
    ])
    .unwrap();
}

/// A user's place of a window in an unsized rect, while a mark waited: refused, yet the user's move
/// had ended the wait (seed 1822, after `ModelsRead`). The user's own is a step that does nothing.
#[test]
fn a_users_unsized_place_is_a_step_that_does_nothing() {
    replay(&[
        Action::MarkPrefix.sent_by(Origin::User),
        Action::WindowPlace {
            window: 2,
            display: Some(0),
            region: Region::Rect(Frame { x: 0.0, y: 0.0, w: 0.0, h: 480.0 }),
        }
        .sent_by(Origin::User),
    ])
    .unwrap();
}

/// The user's AppOpen of no size is refused: it ended sneak mode all the same.
/// A proposal unanswered in time goes to Needs you by a tick, and the user told.
#[test]
fn seed_262_a_tick_keeps_an_unanswered_proposal_with_its_notice() {
    let assign = || Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 2, state: State::Triaged, tab: None, assign: assign() }
            .sent_by(Origin::User),
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: assign() }
            .sent_by(Origin::User),
        Action::AskBarSubmit { text: "open slack".into() }.sent_by(Origin::User),
        Action::AskBarRouted {
            id: 1,
            answer: Ok("{\"do\":\"message\",\"task\":2,\"text\":\"what is next?\"}".into()),
            given: Default::default(),
        }
        .sent_by(Origin::User),
        Action::Tick { now: u64::MAX }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

#[test]
fn seed_1136_a_refused_app_open_of_the_users_ends_no_sneak_mode() {
    replay(&[
        Action::SneakEnter {
            targets: vec![
                Target {
                    beside: false,
                    frame: Frame { x: f32::INFINITY as _, y: 30.0, w: 20.0, h: f32::INFINITY as _ },
                    source: Source::Own { id: "@zǅ/src/export,".into() },
                    clip: None,
                    key: None,
                },
                Target {
                    beside: false,
                    frame: Frame { x: 150.0, y: 0.0, w: 20.0, h: 150.0 },
                    source: Source::Own { id: "compose-start".into() },
                    clip: None,
                    key: None,
                },
                Target {
                    beside: false,
                    frame: Frame { x: 30.0, y: 20.0, w: 30.0, h: 150.0 },
                    source: Source::Own { id: "pane:1".into() },
                    clip: None,
                    key: None,
                },
                Target {
                    beside: false,
                    frame: Frame { x: -4.0, y: 20.0, w: 0.0, h: f32::NAN as _ },
                    source: Source::Own { id: "rail:apps".into() },
                    clip: None,
                    key: None,
                },
                Target {
                    beside: false,
                    frame: Frame { x: 150.0, y: f32::NAN as _, w: f32::NAN as _, h: -4.0 },
                    source: Source::Own { id: "$s/\r\n>".into() },
                    clip: None,
                    key: Some(Shortcut::Drawn),
                },
                Target {
                    beside: false,
                    frame: Frame { x: 30.0, y: 20.0, w: 30.0, h: 150.0 },
                    source: Source::Own { id: "tab:1".into() },
                    clip: None,
                    key: None,
                },
            ],
        }
        .sent_by(Origin::Socket),
        Action::AppOpen {
            app: "us.zoom.xos".into(),
            region: Some(Region::Rect(Frame { x: 0.0, y: 0.0, w: 0.0, h: 480.0 })),
        }
        .sent_by(Origin::User),
    ])
    .unwrap();
}

/// A client's click on another task's space: that space's conversation pane
/// showed, its talk open, which the rule took for the agent chip's toggle (seed 3). Only a click
/// on the selected space toggles.
#[test]
fn a_clients_click_on_another_tasks_space_shows_its_conversation() {
    let add = |title: &str, priority| Action::TaskAdd {
        title: title.into(),
        priority,
        state: State::Triaged,
        tab: None,
        assign: Assign::default(),
    };
    let card = Said::Permission {
        ticket: 1,
        tool: "AskUserQuestion".into(),
        label: "AskUserQuestion".into(),
        detail: Text::default(),
        len: 0,
        cut: false,
        claim: Text::default(),
        questions: vec![crate::ask::tests::question(2, false)],
    };
    replay(&[
        add("a", 2).into(),
        add("b", 1).into(),
        Action::TaskTalk { id: 1 }.into(),
        Action::TaskTalk { id: 2 }.into(),
        Action::TalkStart.into(),
        Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents { task: Subject::Task(2), events: vec![Said::TurnStarted, card], at: 5 }
            .sent_by(Origin::System),
        Action::TaskGo { id: None }.into(),
        Action::SpaceClick { index: 1 }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// A task from the line in a workspace whose app pane, its window too wide, was stacked behind
/// Settings: the task's conversation stacked over them, and the app pane let its size hint go,
/// which the rule took for a pane moved (seed 1683).
#[test]
fn a_task_over_a_stack_moves_no_pane_when_a_size_hint_goes() {
    let app = Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() };
    let skill = |name: &str, runner| SkillName { name: name.into(), runner };
    let known = Known {
        names: Names {
            agents: vec![],
            skills: vec![
                skill("@z/src/export", crate::skills::Group::Agents),
                skill("deploy", crate::skills::Group::Claude),
            ],
        },
        paths: vec![],
        entries: vec![],
    };
    replay(&[
        Action::Open { kind: app, axis: Axis::Right, beside: None }.into(),
        Action::PaneWants { pane: 1, content: [400.0, 600.0], outer: [406.0, 638.0], window: [520.0, 600.0] }.into(),
        Action::EditSettings { file: "/o/settings.json".into() }.into(),
        Action::TaskFromLine {
            line: "flicker  >app  $deploy  /src/My\\ Dir/".into(),
            known,
            open: true,
            body: None,
            by: Some(1),
        }
        .into(),
    ])
    .unwrap();
}

/// A client's close of one of two panes showing the conversation typed in left it collapsed, the
/// keys gone with it: the other pane still holds it (seed 266, with the `@` dropdown's maker).
#[test]
fn closing_one_of_two_panes_of_the_chat_typed_in_keeps_its_keys() {
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents {
            task: Subject::Task(1),
            events: vec![
                Said::TurnStarted,
                Said::Permission {
                    ticket: 1,
                    tool: "AskUserQuestion".into(),
                    label: "AskUserQuestion".into(),
                    detail: Text::new(&"x".repeat(0)),
                    len: 0,
                    cut: false,
                    claim: Text::new(&"x".repeat(0)),
                    questions: vec![crate::ask::tests::question(2, false)],
                },
            ],
            at: 5,
        }
        .sent_by(Origin::System),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::Close { pane: Some(1) }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// The user's `AppOpen` with a rect of no size was refused before the user's move ended a mark's
/// wait: the user's own is never refused, it opens the app placed nowhere.
#[test]
fn the_users_app_open_of_no_size_ends_a_marks_wait() {
    replay(&[
        Action::WebNew { axis: Axis::Down }.sent_by(Origin::User),
        Action::AppOpen { app: "slack".into(), region: Some(Region::Rect(Frame { x: 0.0, y: 0.0, w: 0.0, h: 480.0 })) }
            .sent_by(Origin::User),
    ])
    .unwrap();
}

/// Continue on a done task's handoff starts no agent.
#[test]
fn seed_870_a_continue_on_a_done_task_starts_nothing() {
    let assign = Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let given = crate::handoff::Given { summary: "done".into(), ..Default::default() };
    replay(&[
        Action::TaskAdd { title: "a".into(), priority: 1, state: State::Running, tab: None, assign }
            .sent_by(Origin::User),
        Action::TaskDone { id: 1 }.sent_by(Origin::User),
        Action::TaskHandoff { id: 1, given: Box::new(given), at: 0 }.sent_by(Origin::User),
        Action::HandoffContinue { id: 1, agent: None }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// A capture's title written in the user's editor is theirs, though its save is the shell's report.
#[test]
fn seed_351_a_captures_title_from_the_users_editor_is_theirs() {
    replay(&[
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::CaptureStart {
            pane: None,
            draft: "d1".into(),
            word: "k3f9a2c41b7d".into(),
            facts: vec![],
            images: true,
        }
        .sent_by(Origin::User),
        Action::SpaceHideAsked { index: None, running: vec![] }.sent_by(Origin::Socket),
        Action::EditorOpen.sent_by(Origin::User),
        Action::EditorOpen.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 196: a system's close of a hidden tab holding a pane of the shown chat took its keys: the
/// tab on show was asked for before the closed tab's place was taken out of `active`.
#[test]
fn seed_196_a_hidden_tabs_chat_pane_closed_keeps_the_keys() {
    let permission = Said::Permission {
        ticket: 1,
        tool: "AskUserQuestion".into(),
        label: "AskUserQuestion".into(),
        detail: Text::new(""),
        len: 0,
        cut: false,
        claim: Text::new(""),
        questions: vec![crate::ask::tests::question(2, false)],
    };
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign: Assign::default() }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents { task: Subject::Task(1), events: vec![Said::TurnStarted, permission], at: 5 }
            .sent_by(Origin::System),
        Action::TaskGo { id: None }.sent_by(Origin::User),
        Action::TalkToggle.sent_by(Origin::User),
        Action::CloseTab { index: Some(0) }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A worker's task read again as its agent starts here with the flag off is this Mac's (seed 38, with the
/// providers' makers).
#[test]
fn seed_38_a_task_started_here_with_the_flag_off_is_this_macs() {
    replay(&[
        Action::OpenCompose { text: "fix zoom".into() }.sent_by(Origin::User),
        Action::ComposeSubmit { open: true }.sent_by(Origin::User),
        restore_tasks("[{\"id\":1,\"title\":\"deploy\",\"state\":\"done\",\"priority\":2,\"machine\":1}]", 0)
            .sent_by(Origin::System),
        set_features(&["whisper"]).sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: Some("".into()), at: 61 }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A done task's conversation, still open, stays on show while the user is in its pane.
#[test]
fn seed_1346_a_done_tasks_pane_is_gone_back_to() {
    replay(&[
        Action::TaskFromLine {
            line: "fix zoom #canvas >app p1".into(),
            known: Known { names: Names { agents: vec![], skills: vec![] }, paths: vec![], entries: vec![] },
            open: false,
            body: None,
            by: None,
        }
        .sent_by(Origin::User),
        Action::TaskGo { id: Some(1) }.sent_by(Origin::Socket),
        Action::TalkToggle.sent_by(Origin::User),
        Action::TaskDone { id: 1 }.sent_by(Origin::User),
        Action::FocusCycle { delta: -1 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// The user in the pane of a snoozed task's conversation: it stays the one shown (`follow_space`), in
/// front of nothing (seed 1035, with the profile rules' makers).
#[test]
fn seed_1035_a_snoozed_tasks_chat_pane_focused_is_the_one_shown() {
    let task = |id: u32| Action::TaskAdd {
        title: format!("{id}"),
        priority: 1,
        state: State::Triaged,
        tab: None,
        assign: Assign::default(),
    };
    replay(&[
        task(1).sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::TaskAwait { id: 1, until: None }.sent_by(Origin::User),
        Action::FocusCycle { delta: -1 }.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 135 of a call: a client's focus brought a pane whose inspector had waited behind it, whose
/// pane then took the keys from the chat. It waits on until the user leaves the chat.
#[test]
fn an_inspector_that_waited_takes_no_keys_from_the_chat_at_a_clients_focus() {
    let talked = |id| [Action::TaskTalk { id }.into(), Action::TalkStart.into()];
    let task = |title: &str, member_of: &str| {
        format!(
            r#"{{"id":{},"title":"{title}","state":"running","priority":2,{member_of}"dismissed":false,"started_at":1}}"#,
            if member_of.is_empty() { 1 } else { 2 }
        )
    };
    let call = format!("[{},{}]", task("host", ""), task("ana", r#""member_of":1,"#));
    let mut steps: Vec<Envelope> = vec![filed("host").into(), filed("ana").into()];
    steps.extend([1, 2].into_iter().flat_map(talked));
    steps.extend([
        restore_tasks(&call, 0).into(),
        Action::InspectorOpen { pane: 2, app: "app".into() }.into(),
        Action::PaneTabAt { index: 1 }.into(),
        Action::Focus { pane: 2 }.sent_by(Origin::Socket),
    ]);
    replay(&steps).unwrap();
    // Nor at the user's next key there.
    let mut m = Model::default();
    steps.push(Action::FieldEdit { edit: crate::edit::Edit::Insert("h".into()) }.into());
    steps.into_iter().for_each(|step| drop(m.update(step)));
    assert!(m.talk.as_ref().is_some_and(|talk| talk.keys) && m.inspector.as_ref().is_some_and(|i| !i.filtering));
}

/// A slot's pane behind the inspector's, which then closes: the slot offers its window at once.
#[test]
fn seed_1510_a_slot_behind_the_inspectors_pane_offers_once_it_closes() {
    replay(&[
        Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User),
        Action::Open { kind: Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() }, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::InspectorOpen { pane: 3, app: "Fixture".into() }.sent_by(Origin::User),
        slot_windows("{\"bundle\":null,\"name\":\"app\",\"running\":false,\"windows\":[{\"pid\":2,\"window\":1,\"title\":\"SLOTSEEN w1\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":false},{\"pid\":1,\"window\":10,\"title\":\"SLOTSEEN general\",\"identifier\":null,\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":false},{\"pid\":0,\"window\":12,\"title\":\"SLOTSEEN general\",\"identifier\":null,\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":null}").sent_by(Origin::System),
        Action::WindowGone { pane: 2, app_running: true, at: 18446744073709551615, was: Some(crate::slot::Seen { pid: 2, window: 12, title: "SLOTSEEN general".into(), identifier: None, subrole: "AXStandardWindow".into(), frame: Frame { x: 2000.0, y: 0.0, w: 400.0, h: 300.0 }, sheet: false }) }.sent_by(Origin::System),
        slot_windows("{\"bundle\":null,\"name\":\"app\",\"running\":true,\"windows\":[{\"pid\":1,\"window\":12,\"title\":\"SLOTSEEN general\",\"identifier\":\"slotseen.main\",\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":60.0,\"h\":40.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":12}").sent_by(Origin::System),
        Action::DropPane { source: 4, target: 2, zone: Zone::Center }.sent_by(Origin::System),
        slot_windows("{\"bundle\":null,\"name\":\"app\",\"running\":true,\"windows\":[{\"pid\":2,\"window\":11,\"title\":\"SLOTSEEN general\",\"identifier\":null,\"subrole\":\"AXStandardWindow\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false},{\"pid\":0,\"window\":10,\"title\":\"SLOTSEEN שלום'مرحبا\",\"identifier\":null,\"subrole\":\"AXDialog\",\"frame\":{\"x\":0.0,\"y\":0.0,\"w\":800.0,\"h\":600.0},\"sheet\":false}],\"displays\":[{\"x\":0.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0},{\"x\":1920.0,\"y\":0.0,\"w\":1920.0,\"h\":1080.0}],\"frontmost\":11}").sent_by(Origin::System),
        Action::InspectorClose.sent_by(Origin::User),
    ])
    .unwrap();
}

/// Seed 1159: a run folded away proposes a setting: ⌘J goes to it, folded or not.
#[test]
fn seed_1159_cmd_j_goes_to_a_folded_run_that_asks() {
    let run = |id| {
        let state = if id == 56 { "running" } else { "needs_you" };
        format!(r#"{{"id":{id},"title":"x","state":"{state}","priority":2,"dismissed":false,"routine":"routine-0"}}"#)
    };
    let runs = format!("[{}]", (50..=56).map(run).collect::<Vec<_>>().join(","));
    let propose = Action::SettingPropose {
        task: 56,
        key: "tasks_view".into(),
        value: "\"project\"".into(),
        why: "why".into(),
        current: None,
        now: 1,
    };
    let steps: Vec<Envelope> = vec![restore_tasks(&runs, 0).into(), propose.sent_by(Origin::Socket)];
    replay(&steps).unwrap();
    let mut m = Model::default();
    steps.into_iter().for_each(|step| drop(m.update(step)));
    assert_eq!((m.runs_hidden().contains(&56), m.next_task()), (true, Some(56)));
}

/// Seed 457: a client's go to a closed tab's mark opened its page again. Only the user's does.
#[test]
fn seed_457_a_clients_go_to_a_closed_tabs_mark_opens_no_page() {
    let go = |origin| Action::MarkGo { mark: MarkRef::Id(1), axis: Axis::Down }.sent_by(origin);
    let steps = [
        Action::OpenDiff { path: "/w/app/shot.png".into(), beside: None }.sent_by(Origin::User),
        Action::OpenPage { path: "/w/notes.txt".into(), beside: None, owner: None, tab: false }.sent_by(Origin::User),
        Action::MarkToggle {
            of: MarkOf::Tab(None),
            uid: "👨\u{200d}👩\u{200d}👧\u{200d}👦/src/export,\u{1b}[31m.".into(),
            cwds: vec![],
        }
        .sent_by(Origin::System),
        Action::CloseTab { index: None }.sent_by(Origin::System),
    ];
    replay(&[&steps[..], &[go(Origin::Socket)]].concat()).unwrap();
    replay(&[&steps[..], &[go(Origin::User)]].concat()).unwrap();
}

/// Seed 245: a task saved from a box in a worktree, for later or for a time, keeps the repository its new
/// worktree is made of. Started, or saved for "this checkout", it is in that worktree.
#[test]
fn seed_245_a_task_saved_in_a_worktree_keeps_its_repository() {
    let host = r#"[{"id":1,"title":"host","state":"triaged","priority":2,"dismissed":false,"repo":"/code/app"}]"#;
    let worktree =
        Worktree { name: "2048".into(), path: "/code/app".into(), branch: Some("fix/zoom".into()), locked: false };
    let repo = Repo { name: "Ottospace".into(), path: "/tmp".into(), branch: None, worktrees: vec![worktree] };
    let dirs = RepoDirs { dirs: vec![], fixed: false, worktrees: Some("/w".into()), clone: None };
    let steps: Vec<Envelope> = vec![
        Action::SetRepoDirs { dirs }.sent_by(Origin::User),
        restore_tasks(host, 0).into(),
        Action::SetLaterArms { arms: vec![] }.sent_by(Origin::System),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::OpenCompose { text: "fix zoom".into() }.sent_by(Origin::User),
        Action::WorktreeAdded {
            repo: "/w/a".into(),
            path: "/w/b".into(),
            asked: "/w/b".into(),
            fresh: false,
            repos: vec![repo],
        }
        .sent_by(Origin::System),
    ];
    let here = Action::ComposeWorktree { new: Some(false) };
    let hour = Action::ComposePick { mark: '~', name: Some("in 1 hour".into()) };
    let cases = [
        (None, false, "/tmp", Some("/tmp")),
        (Some(hour), false, "/tmp", Some("/tmp")),
        (Some(here), false, "/code/app", None),
        (None, true, "/code/app", Some("/tmp")),
    ];
    for (choice, open, repo, made) in cases {
        let mut steps = steps.clone();
        let case = format!("{choice:?}, open {open}");
        steps.extend(choice.map(|choice| choice.sent_by(Origin::User)));
        steps.push(Action::ComposeSubmit { open }.sent_by(Origin::User));
        replay(&steps).unwrap_or_else(|e| panic!("{case}: {e}"));
        let mut m = Model::default();
        steps.into_iter().for_each(|step| drop(m.update(step)));
        let task = m.tasks.list.last().expect("filed");
        assert_eq!(
            (task.repo.as_deref(), task.new_worktree().map(|new| new.repo.as_str())),
            (Some(repo), made),
            "{case}"
        );
    }
}

/// Seed 283: a snooze's Undo was still offered once its call's last member exited, which reports on the task.
#[test]
fn a_calls_end_takes_back_the_offer_to_undo() {
    let mut run = Run::default();
    let (_, setup) = CALLS.iter().find(|(name, _)| *name == "apart").unwrap();
    for make in setup.iter() {
        let action = make(&run.m);
        run.step(action.sent_by(Origin::User)).unwrap();
    }
    run.step(Action::AgentExited { task: Subject::Task(3) }.sent_by(Origin::System)).unwrap();
    run.step(Action::RowSnooze { id: 1, until: 1 }.sent_by(Origin::User)).unwrap();
    assert!(run.m.undo_offer.is_some());
    run.step(Action::AgentExited { task: Subject::Task(2) }.sent_by(Origin::System)).unwrap();
    assert_eq!(run.m.undo_offer, None);
}

/// A client's refused ask leaves Zen as it is.
#[test]
fn seed_577_a_refused_action_leaves_zen_as_it_is() {
    replay(&[
        Action::Adopt { kind: Kind::File { path: "/w/app/src/main.rs".into() }, beside: Some(3), seen: None }
            .sent_by(Origin::System),
        Action::Zen.sent_by(Origin::User),
        Action::NewTab.sent_by(Origin::System),
        Action::ListenOpenPast { name: None }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

#[test]
fn seed_186_a_question_with_no_options_takes_no_keys_from_the_editor() {
    replay(&[
        Action::TaskAdd {
            title: "ana".into(),
            priority: 2,
            state: State::Triaged,
            tab: None,
            assign: Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] },
        }
        .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::EditorOpen.sent_by(Origin::User),
        Action::AgentEvents {
            task: Subject::Task(1),
            events: vec![Said::Permission {
                ticket: 1,
                tool: "Agent".into(),
                label: "flicker".into(),
                detail: Text::new(&"x".repeat(1)),
                len: 9,
                cut: true,
                claim: Text::new(&"x".repeat(0)),
                questions: vec![crate::ask::tests::question(0, false)],
            }],
            at: 5000,
        }
        .sent_by(Origin::System),
    ])
    .unwrap();
}

/// A workspace gone with its task and another made in one step, both of the made-up uid: the rule
/// took them for one whose default moved (seed 257, once `CaptureEdit` went).
#[test]
fn a_workspace_made_as_another_goes_is_not_that_one() {
    let app = Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees: vec![] };
    let dirs = RepoDirs { dirs: vec![], fixed: false, worktrees: Some("/w".into()), clone: None };
    let task = r#"[{"id":1,"title":"host","state":"triaged","priority":2,"repo":"/code/app"}]"#;
    let start = Action::CaptureStart {
        pane: None,
        draft: "d1".into(),
        word: "k3f9a2c41b7d".into(),
        facts: vec![],
        images: true,
    };
    replay(&[
        Action::SetRepoDirs { dirs }.sent_by(Origin::User),
        Action::SetRepos { repos: vec![app] }.sent_by(Origin::User),
        restore_tasks(task, 1).sent_by(Origin::System),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        start.sent_by(Origin::User),
        Action::ComposeEnter.sent_by(Origin::User),
        Action::CloseTabAsked { index: None, running: vec![] }.sent_by(Origin::User),
        Action::RestoreTasks { tasks: vec![], floor: 7 }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A sleeping task is listed as an open one: the check left it out of its count (seed 293).
#[test]
fn a_sleeping_task_is_an_open_one_of_its_project() {
    let assign = Assign { agent: None, effort: None, paths: vec![], resolved: vec![], skills: vec![] };
    let wakes = Said::Wakes { slot: "cron".into(), at: 535653, reason: Text::new("made-up") };
    let events =
        vec![wakes, Said::TurnFinished { outcome: Outcome::Interrupted }, Said::PermissionClosed { ticket: 2 }];
    replay(&[
        Action::TaskAdd { title: "b".into(), priority: 1, state: State::Triaged, tab: None, assign }
            .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(1), session: None, at: 1 }.sent_by(Origin::System),
        Action::AgentEvents { task: Subject::Task(1), events, at: 5000 }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A member with the card on show ended: the composer went to one that takes no words, after the keyboard was settled.
#[test]
fn a_call_members_end_leaves_no_keyboard_behind() {
    replay(&[
        Action::SetRepoDirs { dirs: RepoDirs { dirs: vec![], fixed: false, worktrees: Some("/w".into()), clone: None } }.sent_by(Origin::User),
        Action::SetRepos { repos: vec![Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees: vec![] }] }.sent_by(Origin::User),
        restore_tasks("[{\"id\":1,\"title\":\"host\",\"state\":\"triaged\",\"priority\":2,\"dismissed\":false,\"project\":null,\"repo\":\"/code/app\",\"agent\":null,\"paths\":[],\"resolved\":[],\"skills\":[],\"board\":{\"phase\":\"filed\",\"members\":[{\"name\":\"claude\",\"seat\":\"making\",\"spent\":0},{\"name\":\"codex\",\"seat\":\"making\",\"spent\":0}],\"posts\":[],\"no_builds\":false,\"shared\":false,\"began\":0,\"ended\":null,\"answered\":false},\"created\":null,\"session\":null,\"title_generated\":false,\"materials\":[],\"refs\":[],\"colour\":0}]", 0).sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::TalkStart.sent_by(Origin::User),
        Action::WorktreeAdded { repo: "/code/app".into(), path: "/w/app/steady-badger-codex".into(), asked: "/w/app/steady-badger-codex".into(), fresh: true, repos: vec![Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees: vec![Worktree { name: "app".into(), path: "/w/app/steady-badger-claude".into(), branch: Some("steady-badger-claude".into()), locked: false }, Worktree { name: "app".into(), path: "/w/app/steady-badger-codex".into(), branch: Some("steady-badger-codex".into()), locked: false }] }] }.sent_by(Origin::User),
        Action::AgentStarted { task: Subject::Task(3), session: None, at: 1 }.sent_by(Origin::System),
        Action::TaskCard { id: 3, ticket: Some(1) }.sent_by(Origin::User),
        Action::AgentExited { task: Subject::Task(3) }.sent_by(Origin::System),
    ])
    .unwrap();
}

/// A client's ⌘L in zen gave the keyboard to a conversation in a tab behind the zen pane (seed 164, with
/// `ReviewHead`'s maker).
#[test]
fn a_clients_talk_keys_leave_the_keyboard_on_the_zen_pane() {
    replay(&[
        Action::TaskAdd {
            title: "ana".into(),
            priority: 2,
            state: State::Triaged,
            tab: None,
            assign: Assign::default(),
        }
        .sent_by(Origin::User),
        Action::TaskTalk { id: 1 }.sent_by(Origin::User),
        Action::Zen.sent_by(Origin::User),
        Action::NewTab.sent_by(Origin::User),
        Action::CloseCompose.sent_by(Origin::System),
        Action::TalkKeys { on: true }.sent_by(Origin::Socket),
    ])
    .unwrap();
}

/// An app entered while its capture was marked, that capture then removed: the box took the keys, the app still live
/// (seed 80).
#[test]
fn a_box_whose_last_capture_goes_takes_the_keys_from_the_live_app() {
    let window = Kind::App { window: 3, title: "w3".into(), bundle: None, name: "app".into() };
    let word = "k3f9a2c41b7d".into();
    replay(&[
        Action::Open { kind: window, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None }.sent_by(Origin::User),
        Action::CaptureStart { pane: None, draft: "d1".into(), word, facts: vec![], images: true }
            .sent_by(Origin::User),
        Action::Enter { pane: 1 }.sent_by(Origin::User),
        Action::CaptureRemove { material: 1 }.sent_by(Origin::User),
    ])
    .unwrap();
}
