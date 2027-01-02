//! The status bar's segments after the mode and around the messages: where you are, what's next, who's
//! working. What they say and which shrink first are the core's (`ottospace_core::status_bar`);
//! here the focused folder's branch and changes are read, off the main thread, and drawn.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use gpui::{AnyView, Context, Div, FontWeight, Rems, Stateful, TextRun, Window, div, prelude::*, px, rems, svg};
use ottospace_core::activity::{Level, ago};
use ottospace_core::awake::{Hold, Mode, Power};
use ottospace_core::features::Feature;
use ottospace_core::full_speed::{Heard, Pace, Watch};
use ottospace_core::limits::{Bar, Shown};
use ottospace_core::load::{Heat, cores_text, ram_text};
use ottospace_core::model::Owner;
use ottospace_core::model::language::{Doing, Status, Step};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::status_bar::{
    self, Agents, Fit, Heavy, Holder, LimitsForm, Meeting, Part, Place, Root, Usage, Widths,
};
use ottospace_core::tasks::Group;
use ottospace_core::transcript::clean;
use ottospace_core::{Action, Kind, theme};

use crate::look::rgb;
use crate::{Mark, Tooltip, Workspace, cut_text, mark, now_ms};

/// How long `git status` may take.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Between segments (`gap_3`), and an icon with its gap.
pub(crate) const GAP: f32 = 12.;
pub(crate) const ICON: f32 = 12. + 6.;

/// A folder's checkout: the branch, and whether it has changes not committed.
#[derive(Clone, Debug, PartialEq)]
pub struct Checkout {
    pub branch: Option<String>,
    pub dirty: bool,
}

/// Reads the focused folder's checkout on a thread of its own: when the folder changes, or the
/// program in front of its shell does (a `git commit` that ended). No timer of its own.
pub struct Reader {
    jobs: Sender<(String, Vec<String>)>,
    reads: Receiver<(String, Option<Checkout>)>,
    asked: Option<(String, Vec<String>, Option<String>, u32)>,
    held: Option<(String, Option<Checkout>)>,
}

impl Reader {
    pub fn new() -> Self {
        let (jobs, reads) = crate::child::newest(|(dir, roots): (String, Vec<String>)| {
            let read = read(Path::new(&dir), &roots);
            (dir, read)
        });
        Self { jobs, reads, asked: None, held: None }
    }

    /// Asks for `dir`'s checkout if it, `roots` (`status_bar::reads_changes`), `program` or the
    /// focused `pane` changed since the last ask.
    pub fn ask(&mut self, dir: Option<&str>, roots: Vec<String>, program: Option<String>, pane: u32) {
        let key = dir.map(|dir| (dir.to_string(), roots, program, pane));
        if key != self.asked {
            if let Some((dir, roots, ..)) = &key {
                let _ = self.jobs.send((dir.clone(), roots.clone()));
            }
            self.asked = key;
        }
    }

    /// The next `ask` reads again: the lists were read again.
    pub fn forget(&mut self) {
        self.asked = None;
    }

    /// Takes the reads that came. True if what is held changed.
    pub fn take(&mut self) -> bool {
        let before = self.held.clone();
        self.held = self.reads.try_iter().last().or(self.held.take());
        self.held != before
    }

    /// `dir`'s checkout, as last read. `None`: not read yet, or no checkout.
    pub fn of(&self, dir: &str) -> Option<&Checkout> {
        self.held.as_ref().filter(|(at, _)| at == dir).and_then(|(_, checkout)| checkout.as_ref())
    }
}

/// `dir`'s checkout: the branch from git's own files (as the Repos section reads it), and
/// `git status` (hardened: `child::git_read`) only if its top folder, resolved, is one of `roots`
/// (`status_bar::reads_changes`). `None`: in no checkout.
fn read(dir: &Path, roots: &[String]) -> Option<Checkout> {
    let (top, branch) = crate::repos::checkout_of(dir)?;
    // Resolved: a link into a listed folder that leads to another is that other one.
    let top = top.canonicalize().ok().and_then(|top| top.to_str().map(str::to_string));
    let Some(top) = top.filter(|top| status_bar::reads_changes(top, roots)) else {
        return Some(Checkout { branch, dirty: false });
    };
    let mut status = crate::child::git_read(Path::new(&top));
    status.args(["status", "--porcelain", "--untracked-files=normal", "--ignore-submodules=dirty"]);
    // One line is enough to know: what follows is not read.
    let said = crate::child::run(status, TIMEOUT, 256).ok();
    Some(Checkout { branch, dirty: said.is_some_and(|said| !said.out.trim().is_empty()) })
}

/// How often the Mac's load is sampled.
const USAGE_EVERY: Duration = Duration::from_secs(2);

/// What a sample says: the Mac's load, and the spaces using the most memory, CPU and network.
type Sample = (Usage, Vec<Heavy>, Vec<Heavy>, Vec<Heavy>);

/// Samples the Mac's load (not in a test run: `system`) and weighs each agent's and terminal's
/// processes (`roots`) on a thread of its own, and wakes the loop only when what the bar shows
/// changed, or the power source, read here too: macOS can take seconds to answer. Dropped, the
/// thread ends at its next sample.
pub struct UsageReader {
    reads: Receiver<Sample>,
    /// The power source and the battery's charge, sent when either changed; none in a test run.
    pub(crate) power: Receiver<(Power, Option<u8>)>,
    /// The processes to weigh, and to slow: set from the main thread.
    roots: std::sync::Arc<std::sync::Mutex<Vec<Root>>>,
    /// Whether the network is read (`network_usage`): set from the main thread.
    network: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Whether a live item is given the load (`own_status.rs`): each change is sent, not only what the bar shows.
    pub(crate) whole: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Whether what a closed terminal or agent left running stays slowed (a call is on): set from the main thread.
    slow: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Whether a call is on, sent on a change; none in a test run.
    pub(crate) call: Receiver<bool>,
    /// Whose agents' commands load the Mac, sent on a change (`full_speed`).
    pub(crate) work: Receiver<Heard>,
    /// How many processes are slowed.
    slowed: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    _alive: Sender<()>,
}

impl UsageReader {
    pub fn new(system: bool) -> Self {
        let (alive, stop) = std::sync::mpsc::channel::<()>();
        let (done, reads) = std::sync::mpsc::channel();
        let (powered, power) = std::sync::mpsc::channel();
        let roots = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Root>::new()));
        let weighing = roots.clone();
        let network = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let networked = network.clone();
        let whole = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let wholly = whole.clone();
        let slow = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let slowing = slow.clone();
        let slowed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = slowed.clone();
        let (heard, call) = std::sync::mpsc::channel();
        let (weighed, work) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut last_power = None;
            let mut read_power = move || {
                let now = (ottospace_mac::power::source(), ottospace_mac::power::battery());
                if last_power != Some(now) {
                    last_power = Some(now);
                    let _ = powered.send(now);
                    ottospace_mac::wake::nudge();
                }
            };
            let mut sampler = ottospace_mac::usage::Sampler::default();
            // The power source at once. The CPU's baseline: the first sample sent says it, so the
            // segment does not widen after.
            if system {
                read_power();
                sampler.sample();
            }
            let mut shares = ottospace_mac::process::Shares::default();
            let cores = std::thread::available_parallelism().map_or(1, usize::from);
            let mut moved = ottospace_mac::network::Sampler::default();
            let mut sent = None;
            let (mut watch, mut last_work) = (Watch::default(), Heard::default());
            let (mut last_call, mut giving) = (false, crate::call_mode::GivesWay::default());
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = stop.recv_timeout(USAGE_EVERY) {
                if system {
                    read_power();
                }
                if system && let Some(now) = crate::call_mode::hear().filter(|now| *now != last_call) {
                    last_call = now;
                    let _ = heard.send(now);
                    ottospace_mac::wake::nudge();
                }
                let mut usage = if system { sampler.sample() } else { Usage::default() };
                let roots = weighing.lock().map(|roots| roots.clone()).unwrap_or_default();
                let pids: Vec<(i32, bool)> = roots.iter().map(|root| (root.pid, root.slow)).collect();
                let count = giving.sweep(&pids, slowing.load(std::sync::atomic::Ordering::Relaxed));
                counted.store(count, std::sync::atomic::Ordering::Relaxed);
                let now = ottospace_mac::process::ticks();
                let trees: Vec<_> = roots.iter().map(|root| ottospace_mac::process::tree(root.pid)).collect();
                let cpu = shares.since(now, cores, &trees);
                let load = if system { usage.cpu } else { test_usage().cpu };
                let work = watch.look(&crate::call_mode::loads(&roots, &trees, &cpu), load);
                if last_work != work {
                    last_work = work.clone();
                    let _ = weighed.send(work);
                    ottospace_mac::wake::nudge();
                }
                let spaces: Vec<Owner> = roots.into_iter().map(|root| root.space).collect();
                // A test run reaches no network: its terminals' loopback counts, the Mac's rates do not.
                let rates = if networked.load(std::sync::atomic::Ordering::Relaxed) {
                    moved.sample(!system)
                } else {
                    moved = Default::default();
                    Default::default()
                };
                usage.network = rates.mac.filter(|_| system);
                let rate = |p: &ottospace_mac::process::Proc| {
                    Some((p.name.clone(), rates.processes.get(&p.pid).copied().filter(|n| *n > 0)?))
                };
                let moving = trees.iter().map(|tree| tree.iter().filter_map(rate).collect());
                let moving: Vec<_> = spaces.iter().cloned().zip(moving).collect();
                let weigh = |p: ottospace_mac::process::Proc| (p.name, p.bytes);
                let bytes = trees.into_iter().map(|tree| tree.into_iter().map(weigh).collect());
                let bytes: Vec<_> = spaces.iter().cloned().zip(bytes).collect();
                let cpu: Vec<_> = spaces.into_iter().zip(cpu).collect();
                let heavy = status_bar::heaviest(&bytes, status_bar::HEAVY);
                let busy = status_bar::heaviest(&cpu, status_bar::BUSY);
                let moving = status_bar::heaviest(&moving, status_bar::MOVING);
                // Only what is shown changing is sent: the bar's text and dots, the hover's spaces, sizes and programs.
                let lines = |list: &[Heavy], said: fn(u64) -> String| {
                    list.iter().map(|h| (h.space.clone(), said(h.amount), h.programs.clone())).collect::<Vec<_>>()
                };
                let lines = (
                    lines(&heavy, status_bar::bytes_text),
                    lines(&busy, |share| status_bar::percent(share).to_string()),
                    lines(&moving, status_bar::rate_text),
                );
                // The hover's rates are finer than the bar's.
                let rates = usage.network.map(|(down, up)| [down, up].map(status_bar::rate_text));
                let whole = wholly.load(std::sync::atomic::Ordering::Relaxed).then(|| usage.clone());
                let shown = Some((usage.parts(), rates, usage.memory, heats(&usage.cores), lines, whole));
                if sent != shown {
                    sent = shown;
                    if done.send((usage, heavy, busy, moving)).is_err() {
                        return;
                    }
                    // A routine result: the loop runs once, nothing said to have happened.
                    ottospace_mac::wake::nudge();
                }
            }
        });
        Self { reads, power, roots, network, whole, slow, call, work, slowed, _alive: alive }
    }
}

/// A test run's stand-in for the Mac's load: `OTTOSPACE_SYSTEM_USAGE` (made-up JSON, `Usage`'s
/// fields), else none read. A test run never samples the real Mac.
fn test_usage() -> Usage {
    let json = std::env::var("OTTOSPACE_SYSTEM_USAGE").ok();
    json.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default()
}

/// A line's width in points at the bar's size, as drawn.
pub(crate) fn width(window: &Window, text: &str) -> f32 {
    width_at(window, text, rems(0.75))
}

/// A line's width in points at `size`, as drawn.
pub(crate) fn width_at(window: &Window, text: &str, size: Rems) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let style = window.text_style();
    let run = TextRun {
        len: text.len(),
        font: style.font(),
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let size = size.to_pixels(window.rem_size());
    f32::from(window.text_system().shape_line(text.to_string().into(), size, &[run], None).width)
}

/// The segments to draw, shortened to fit.
pub struct Segments {
    /// Those of `config.ts`, left of the load.
    pub items: Vec<Stateful<Div>>,
    pub limits: Option<Stateful<Div>>,
    pub usage: Option<Stateful<Div>>,
    pub place: Option<Stateful<Div>>,
    pub language: Option<Stateful<Div>>,
    pub meeting: Option<Stateful<Div>>,
    pub pages: Option<Stateful<Div>>,
    pub agents: Stateful<Div>,
    pub notices: Stateful<Div>,
    pub awake: Stateful<Div>,
    pub call: Stateful<Div>,
    pub apps: Stateful<Div>,
    pub fit: Fit,
}

impl Workspace {
    /// Where the focused pane is (`status_bar::place`).
    pub(crate) fn status_place(&self) -> Option<Place> {
        let pane = self.model.status_pane();
        // On a machine: its name, no folder of this Mac's.
        if let Some(machine) = pane.and_then(|p| self.model.shell_title(p.id)) {
            return Some(Place::App(machine));
        }
        let cwd = pane.filter(|p| p.kind == Kind::Terminal).and_then(|p| self.terminals.get(&p.id)?.cwd());
        status_bar::place(pane, cwd.as_deref())
    }

    /// Asks for the focused folder's checkout, on the titles' cadence; redraws when one came.
    pub(crate) fn read_status_checkout(&mut self, cx: &mut Context<Self>) {
        let folder = match self.status_place() {
            Some(Place::Folder(dir)) => Some(dir),
            _ => None,
        };
        let pane = self.model.status_pane().map_or(0, |p| p.id);
        let program = self.terminals.get(&pane).and_then(|t| t.foreground_command());
        self.status_git.ask(folder.as_deref(), self.model.checkout_roots(), program, pane);
        if self.status_git.take() {
            cx.notify();
        }
    }

    /// Starts the sampler; takes its samples. A test run reads its stand-in instead. Redraws when
    /// what is drawn changed.
    pub(crate) fn read_status_usage(&mut self, cx: &mut Context<Self>) {
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        let reader = self.usage_reader.get_or_insert_with(|| UsageReader::new(!test));
        let network = self.model.features.on(Feature::NetworkUsage);
        reader.network.store(network, std::sync::atomic::Ordering::Relaxed);
        let read = reader.reads.try_iter().last();
        let mut changed = read.is_some();
        if let Some((usage, heavy, busy, moving)) = read {
            (self.status_usage, self.status_heavy, self.status_busy) = (usage, heavy, busy);
            self.status_moving = moving;
        }
        // A test run never samples the real Mac's load: its stand-in.
        if test {
            let mut made_up = test_usage();
            made_up.network = made_up.network.filter(|_| network);
            changed |= self.status_usage != made_up;
            self.status_usage = made_up;
        }
        // Turned off since that sample: not shown.
        if !network && (self.status_usage.network.take().is_some() | !self.status_moving.is_empty()) {
            self.status_moving.clear();
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// Hands the sampler each live terminal's and agent's process, by the space it counts toward.
    /// An exited one is left out: its pid may be another process's by now.
    pub(crate) fn weigh_status_roots(&self) {
        let Some(reader) = &self.usage_reader else { return };
        let live = self.terminals.iter().filter(|(_, terminal)| !terminal.exited());
        let panes = live.map(|(pane, terminal)| (Holder::Pane(*pane), terminal.pid()));
        let agents = self.drawer.agents.iter().filter(|(_, agent)| !agent.terminal.exited());
        let agents = agents.map(|(of, agent)| (Holder::Agent(of.clone()), agent.terminal.pid()));
        let natives = self.drawer.native.iter().filter(|(_, native)| !native.reaped());
        let natives = natives.filter_map(|(of, native)| Some((Holder::Agent(of.clone()), native.pid()?)));
        let roots = self.model.holder_spaces(panes.chain(agents).chain(natives).collect());
        if let Ok(mut held) = reader.roots.lock() {
            *held = roots;
        }
        reader.slow.store(self.model.call_mode.on(), std::sync::atomic::Ordering::Relaxed);
    }

    /// The meeting the bar names now.
    pub(crate) fn status_meeting(&self) -> Option<Meeting> {
        status_bar::meeting(&self.model.calendar, now_ms())
    }

    /// The folder's text, branch and changes: `(text, branch, dirty)`.
    fn folder_parts(&self, dir: &str, name_only: bool) -> (String, Option<String>, bool) {
        let home = std::env::var("HOME").ok();
        let text = status_bar::folder_text(dir, home.as_deref(), name_only);
        let checkout = self.status_git.of(dir);
        (text, checkout.and_then(|c| c.branch.clone()), checkout.is_some_and(|c| c.dirty))
    }

    /// The place as one line, for the state and its width: `~/code/app · main ●`.
    fn place_line(&self, place: &Place, name_only: bool) -> String {
        match place {
            Place::App(name) => name.clone(),
            Place::Folder(dir) => {
                let (text, branch, dirty) = self.folder_parts(dir, name_only);
                let branch = branch.map(|b| format!(" · {b}")).unwrap_or_default();
                format!("{text}{branch}{}", if dirty { " ●" } else { "" })
            }
        }
    }

    /// The meeting's line with its Join: `Team sync now · Join`.
    fn meeting_line(meeting: &Meeting, short: bool) -> String {
        meeting.text(short) + if meeting.join { " · Join" } else { "" }
    }

    /// The segments, shortened to the room the bar leaves them beside `middle` points of its own.
    pub(crate) fn status_segments(&self, middle: f32, window: &Window, cx: &mut Context<Self>) -> Segments {
        let (place, meeting, agents) = (self.status_place(), self.status_meeting(), self.model.agents());
        let icon = |on: bool| if on { ICON } else { 0. };
        let place_width = |name_only: bool| {
            place.as_ref().map_or(0., |p| {
                let folder = matches!(p, Place::Folder(_));
                // The folder's icon, and the branch's when there is one.
                let branch =
                    matches!(p, Place::Folder(dir) if self.status_git.of(dir).is_some_and(|c| c.branch.is_some()));
                width(window, &self.place_line(p, name_only)) + icon(folder) + icon(branch)
            })
        };
        let meeting_width =
            |short: bool| meeting.as_ref().map_or(0., |m| width(window, &Self::meeting_line(m, short)) + ICON);
        // As drawn: each figure, a dot between, 6 points either side of each dot; and its gap.
        // The network, the last of the parts, is measured apart: it may be left out alone.
        let mut parts = self.status_usage.parts();
        let network = self.status_usage.network.and_then(|_| parts.pop());
        let usage_width = match parts.len() {
            0 => 0.,
            n => {
                let figures: f32 = parts.iter().map(|(text, _)| width(window, text)).sum();
                figures + (n - 1) as f32 * (width(window, "·") + 12.) + GAP
            }
        };
        let network_width = network.map_or(0., |(text, _)| width(window, &text) + width(window, "·") + 12.);
        let cores_width = if usage_width > 0. { dots_width(&self.status_usage.cores) } else { 0. };
        // ☕, and a timed On's time left beside it, which may be left out.
        let left = self.awake_left();
        let awake_left = left.as_ref().map_or(0., |text| width(window, text) + 6.);
        let limits = self.model.limits_shown(now_ms());
        // As `limits_segment` draws them, and their gap.
        let limits_width = |form: LimitsForm| {
            limits.as_ref().map_or(0., |shown| {
                let bars = limit_bars(shown, form);
                let track = if form == LimitsForm::Bars { LIMIT_TRACK + 6. } else { 0. };
                let each = |bar: &&Bar| width(window, &bar.name) + 6. + track + width(window, &limit_figure(bar));
                let machine = limits_machine(shown, form).map_or(0., |name| width(window, name) + GAP);
                machine + bars.iter().map(each).sum::<f32>() + bars.len() as f32 * GAP
            })
        };
        let widths = Widths {
            awake_left,
            usage: usage_width,
            cores: cores_width,
            network: network_width,
            items: self.item_widths(window),
            built_in: self.model.status_items(now_ms()).last().is_some_and(|place| place.built_in),
            folder: place_width(false),
            folder_name: place_width(true),
            meeting: meeting_width(false),
            meeting_short: meeting_width(true),
            agents: width(window, &agents.text(false)),
            agents_short: width(window, &agents.text(true)),
            limits: limits_width(LimitsForm::Bars),
            limits_figures: limits_width(LimitsForm::Figures),
            limits_fuller: limits_width(LimitsForm::Fuller),
        };
        // The bar's padding, the gaps between what it holds and the line before the agents.
        let shown = 6 + usize::from(place.is_some()) + usize::from(meeting.is_some()) + 1;
        // The pages agents use behind: never left out, so its room is taken first.
        let pages = self.pages_text();
        let middle = middle + pages.as_ref().map_or(0., |text| width(window, text) + ICON + GAP);
        // The file's language server: as `pages`.
        let language = self.model.language_status();
        let middle = middle + language.as_ref().map_or(0., |s| width(window, &s.text()).min(LANGUAGE) + GAP);
        // The load's gap is in its width: it may be left out. So is the time left; the bell, the
        // phone, the cup and the robot are not.
        let room = f32::from(window.viewport_size().width) - 16. - GAP * (shown - 1) as f32 - 1. - middle - 48.;
        let fit = status_bar::fit(room, widths);
        Segments {
            items: self.item_segments(fit.items_hidden, window, cx),
            limits: limits.map(|shown| self.limits_segment(&shown, fit.limits)),
            usage: (usage_width > 0. && !fit.usage_hidden).then(|| self.usage_segment(&fit)),
            place: place.map(|place| self.place_segment(&place, fit.folder_name, cx)),
            language: language.map(|status| self.language_segment(status, cx)),
            meeting: meeting.map(|meeting| self.meeting_segment(&meeting, fit.meeting_short, cx)),
            pages: pages.map(|text| self.pages_segment(text, cx)),
            agents: self.agents_segment(agents, fit.agents_short, cx),
            notices: self.notices_segment(cx),
            awake: self.awake_segment(left.filter(|_| !fit.awake_left_hidden), cx),
            call: self.call_segment(cx),
            apps: self.apps_segment(cx),
            fit,
        }
    }

    /// The focused file's language server and what it is at: `TypeScript`, `TypeScript: starting…`. One that is
    /// off or stopped starts at a click.
    fn language_segment(&self, status: Status, cx: &mut Context<Self>) -> Stateful<Div> {
        let (color, tip) = match &status {
            Status::Off(why) => (theme::MUTED, format!("TypeScript's language server is off: {why}")),
            Status::Placing => (theme::MUTED, "Reading this file".into()),
            Status::Runs(Doing::Ready) => (theme::MUTED, "TypeScript's language server is ready".into()),
            Status::Runs(_) => (theme::WARNING, "TypeScript's language server: answers may take a while".into()),
            Status::Finds(_) => (theme::MUTED, "In this file\nClick to go to the next · F8".into()),
            Status::Stopped(why) => (theme::ERROR, format!("TypeScript's language server stopped: {}", clean(why))),
        };
        let starts = status.starts();
        let tip = if starts { format!("{tip}\nClick to start it") } else { tip };
        div()
            .id("status-language")
            .relative()
            .flex_none()
            .max_w(px(LANGUAGE))
            .text_color(rgb(color))
            .child(cut_text(status.text()))
            .child(mark(&self.marks, Mark::StatusLanguage))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .when(starts || matches!(status, Status::Finds(_)), |d| {
                d.cursor_pointer()
                    .child(self.controls.mark("status:language"))
                    .on_click(cx.listener(|this, _, window, cx| this.click_status("language", window, cx)))
            })
    }

    /// The load's figures the bar has room for.
    fn usage_drawn(&self, fit: &Fit) -> Usage {
        let network = self.status_usage.network.filter(|_| !fit.network_hidden);
        Usage { network, ..self.status_usage.clone() }
    }

    fn place_segment(&self, place: &Place, name_only: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let segment = div().id("status-place").relative().flex().items_center().gap(px(6.)).min_w_0();
        let segment = segment.child(mark(&self.marks, Mark::StatusPlace));
        match place {
            Place::App(name) => segment.child(cut_text(name.clone())),
            Place::Folder(dir) => {
                let (text, branch, dirty) = self.folder_parts(dir, name_only);
                let tip = |_: &mut Window, cx: &mut gpui::App| {
                    AnyView::from(cx.new(|_| Tooltip("Copy the folder's path".into())))
                };
                segment
                    .cursor_pointer()
                    .child(icon("icons/folder.svg"))
                    .child(cut_text(text))
                    // A long branch is cut too: the segment shrinks whole (`status_bar::fit`).
                    .children(branch.map(|branch| {
                        let part = div().min_w_0().flex().items_center().gap(px(6.));
                        part.child(div().flex_none().text_color(rgb(theme::BORDER_STRONG)).child("·"))
                            .child(icon("icons/repos.svg"))
                            .child(cut_text(branch))
                    }))
                    .when(dirty, |d| d.child(div().flex_none().text_color(rgb(theme::MODIFIED)).child("●")))
                    .tooltip(tip)
                    .child(self.controls.mark("status:place"))
                    // The path drawn: a folder changed since is not the one clicked.
                    .on_click(cx.listener({
                        let path = dir.clone();
                        move |this, _, window, cx| this.copy_status_path(path.clone(), window, cx)
                    }))
            }
        }
    }

    /// The shown conversation's usage limits: `5h ▓▓░│░ 38%`, the tick at the time gone.
    fn limits_segment(&self, shown: &Shown, form: LimitsForm) -> Stateful<Div> {
        let bars = limit_bars(shown, form).into_iter().map(|bar| {
            let color = rgb(theme::level(bar.level()));
            let track = (form == LimitsForm::Bars).then(|| {
                let fill = LIMIT_TRACK * f32::from(bar.used.unwrap_or(0)) / 100.;
                let tick = bar.passed.map(|passed| {
                    let left = (LIMIT_TRACK * passed - 1.).clamp(0., LIMIT_TRACK - 2.);
                    div().absolute().left(px(left)).top(px(-3.)).w(px(2.)).h(px(12.)).bg(rgb(theme::TEXT))
                });
                let track = div().relative().flex_none().w(px(LIMIT_TRACK)).h(px(6.)).rounded(px(3.));
                track
                    .bg(rgb(theme::BORDER_STRONG))
                    .child(div().h_full().w(px(fill)).rounded(px(3.)).bg(color))
                    .children(tick)
            });
            let line = div().flex_none().flex().items_center().gap(px(6.)).text_color(color);
            line.child(bar.name.clone()).children(track).child(limit_figure(bar))
        });
        let tip = limits_tip(shown);
        div()
            .id("status-limits")
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(GAP))
            .when(shown.stale, |segment| segment.opacity(0.5))
            .children(
                limits_machine(shown, form)
                    .map(|name| div().flex_none().text_color(rgb(theme::TEXT)).child(name.to_string())),
            )
            .children(bars)
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .child(mark(&self.marks, Mark::StatusLimits))
    }

    /// `CPU 23% ●●●● · GPU 8% · Mem 22.4/36 GB · 412 GB free · ↓ 1.2 ↑ 0.3 MB/s`, muted; a figure running high
    /// in amber, full in red. A dot for each core, by how pegged it is.
    fn usage_segment(&self, fit: &Fit) -> Stateful<Div> {
        let mut dots = Some(&self.status_usage.cores).filter(|c| !fit.cores_hidden && dots_width(c) > 0.);
        let parts = self.usage_drawn(fit).parts().into_iter().enumerate().flat_map(|(n, (text, load))| {
            let color = theme::level(load);
            let dot = (n > 0).then(|| div().text_color(rgb(theme::BORDER_STRONG)).child("·"));
            // Beside the CPU's figure, the first.
            let cores = dots.take().and_then(|c| core_dots(c));
            dot.into_iter().chain([div().text_color(rgb(color)).child(text)]).chain(cores)
        });
        let (busiest, heaviest) =
            (self.model.busy_lines(&self.status_busy), self.model.heavy_lines(&self.status_heavy));
        let moving = self.model.moving_lines(&self.status_moving);
        let tip = usage_tip(&self.status_usage, &busiest, &heaviest, &moving);
        div()
            .id("status-usage")
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(parts)
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .child(mark(&self.marks, Mark::StatusUsage))
    }

    fn meeting_segment(&self, meeting: &Meeting, short: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let running = meeting.in_min.is_none();
        let join = meeting.join.then(|| {
            div()
                .id("status-join")
                .relative()
                .cursor_pointer()
                .text_color(rgb(theme::TEXT))
                .font_weight(FontWeight::MEDIUM)
                .child("Join")
                .child(self.controls.mark("status:join"))
                .on_click({
                    // The meeting drawn: another that runs by the click is not joined.
                    let id = meeting.id;
                    cx.listener(move |this, _, window, cx| {
                        this.dispatch(Action::CalendarJoin { id }, this.input, window, cx);
                        cx.notify();
                    })
                })
        });
        div()
            .id("status-meeting")
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .when(running, |d| d.text_color(rgb(theme::TEXT)).font_weight(FontWeight::MEDIUM))
            .child(icon("icons/calendar.svg"))
            .child(meeting.text(short))
            .when(join.is_some(), |d| d.child(div().text_color(rgb(theme::BORDER_STRONG)).child("·")))
            .children(join)
            .child(mark(&self.marks, Mark::StatusMeeting))
    }

    fn agents_segment(&self, agents: Agents, short: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let parts = agents.parts(short).into_iter().map(|(text, part)| {
            let color = match part {
                Part::NeedsYou => theme::task(Group::NeedsYou),
                Part::Working | Part::Terminal => theme::task(Group::Running),
                Part::Quiet | Part::Queued | Part::None => theme::MUTED,
            };
            let div = div().flex_none().text_color(rgb(color)).child(text);
            match part {
                // Its hover lists them; a click goes to the first, not to what needs you.
                Part::Terminal => {
                    let tip = format!("In a terminal:\n{}", self.model.in_terminal_names().join("\n"));
                    div.id("status-terminal")
                        .relative()
                        .child(self.controls.mark("status:terminal"))
                        .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
                        // On the press: its outside press closes Tasks, and the session's card is
                        // gone at the next read, before a release would find it.
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.click_status("terminal", window, cx)
                            }),
                        )
                        .into_any_element()
                }
                Part::Queued => div
                    .id("status-queued")
                    .relative()
                    .child(self.controls.mark("status:queued"))
                    .hover(|d| d.text_color(rgb(theme::TEXT)))
                    .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("Task limits: how many run at once".into()))))
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.click_status("queued", window, cx)
                    }))
                    .into_any_element(),
                _ => div.into_any_element(),
            }
        });
        // `● 2 working · ● 1 needs you`: a dot between the two, as `Agents::text`.
        let parts = parts.enumerate().flat_map(|(n, part)| {
            let dot = (n > 0 && !short)
                .then(|| div().flex_none().text_color(rgb(theme::BORDER_STRONG)).child("·").into_any_element());
            dot.into_iter().chain([part])
        });
        let tip = match agents == Agents::default() {
            true => "Task limits: how many run at once".to_string(),
            false => {
                format!("{} · ⌘J goes to the next that needs you · right-click: task limits", agents.text(false))
            }
        };
        let segment = div()
            .id("status-agents")
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(parts)
            .child(mark(&self.marks, Mark::StatusAgents))
            .children(self.all_clear_words());
        // With none at all there is no next to go to: a click opens the limits, as the right one does.
        let click = if agents == Agents::default() { "queued" } else { "agents" };
        segment
            .child(self.controls.mark("status:agents"))
            .cursor_pointer()
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .on_click(cx.listener(move |this, _, window, cx| this.click_status(click, window, cx)))
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, _, window, cx| this.click_status("queued", window, cx)),
            )
    }

    /// How many pages agents use off show: `1 page behind`.
    fn pages_text(&self) -> Option<String> {
        match self.model.pages_behind().len() {
            0 => None,
            1 => Some("1 page behind".into()),
            n => Some(format!("{n} pages behind")),
        }
    }

    /// The robot in See and act's amber: agents use pages off show. A click goes to the last used
    /// one, where its robot turns them off.
    fn pages_segment(&self, text: String, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut tasks: Vec<String> = (self.model.pages_behind().into_iter())
            .flat_map(|(_, tasks)| tasks)
            .map(|task| self.model.space_title(&self.model.task_space(task)))
            .collect();
        tasks.sort();
        tasks.dedup();
        let tip = format!(
            "An agent is using a web page not on show: {}\nClick to go there; its robot turns agents off",
            tasks.join(", ")
        );
        div()
            .id("status-pages")
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .text_color(rgb(theme::AGENT_ACT))
            .child(svg().path("icons/robot.svg").size(px(12.)).flex_none().text_color(rgb(theme::AGENT_ACT)))
            .child(text)
            .child(self.controls.mark("status:pages"))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .on_click(cx.listener(|this, _, window, cx| this.click_status("pages", window, cx)))
    }

    /// A timed On's time left, as the bar says it: `3h 12m`.
    pub(crate) fn awake_left(&self) -> Option<String> {
        self.model.awake.left(now_ms()).map(ottospace_core::calendar::span)
    }

    /// ☕: lit while it holds, grey in Auto holding none, crossed out when Off; a timed On's time
    /// left before it. A click opens its menu, anchored on the cup alone: a minute's new width moves
    /// the time left, never the cup, so the open menu stays.
    fn awake_segment(&self, left: Option<String>, cx: &mut Context<Self>) -> Stateful<Div> {
        let state = &self.model.awake;
        let color = if state.held == Hold::None { theme::MUTED } else { theme::APP };
        let path = if state.mode == Mode::Off { "icons/coffee-off.svg" } else { "icons/coffee.svg" };
        div()
            .id("status-awake")
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .text_color(rgb(color))
            .children(left)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(svg().path(path).size(px(12.)).text_color(rgb(color)))
                    .child(self.controls.mark("status:awake")),
            )
            .on_click(cx.listener(|this, _, window, cx| this.click_status("awake", window, cx)))
    }

    /// The phone: lit while agents' commands give way to a call, grey in Auto with none, crossed out
    /// when Off. A click opens its menu.
    fn call_segment(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let call = self.model.call_mode;
        let slowed = self.model.paced().iter().filter(|(_, pace)| *pace == Pace::Slowed).count();
        let color = if call.on() || slowed > 0 { theme::APP } else { theme::MUTED };
        let off = call.mode == ottospace_core::call_mode::Mode::Off;
        let path = if off { "icons/phone-off.svg" } else { "icons/phone.svg" };
        let tip = match slowed {
            _ if call.on() => "Call mode: agents' commands run slower".to_string(),
            0 => "Call mode".into(),
            n => format!("Call mode: {n} slowed"),
        };
        div()
            .id("status-call")
            .relative()
            .flex_none()
            .cursor_pointer()
            .child(svg().path(path).size(px(12.)).text_color(rgb(color)))
            .child(self.controls.mark("status:call"))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .on_click(cx.listener(|this, _, window, cx| this.click_status("call", window, cx)))
    }

    /// The bell: the notices said before. No badge: it asks for nothing. Dimmed while there are none.
    fn notices_segment(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let none = self.model.notice_log.past().next().is_none();
        div()
            .id("status-notices")
            .relative()
            .flex_none()
            .cursor_pointer()
            .when(none, |d| d.opacity(0.45))
            .child(svg().path("icons/bell.svg").size(px(12.)).text_color(rgb(theme::MUTED)))
            .child(self.controls.mark("status:notices"))
            .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("Past notices".into()))))
            .on_click(cx.listener(|this, _, window, cx| this.click_status("notices", window, cx)))
    }

    /// The robot: the apps agents may use on the desktop. Lit while any is granted; a click opens
    /// their levels.
    fn apps_segment(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let color = if self.model.desktop_granted() == 0 { theme::MUTED } else { theme::APP };
        div()
            .id("status-apps")
            .relative()
            .flex_none()
            .cursor_pointer()
            .child(svg().path("icons/robot.svg").size(px(12.)).text_color(rgb(color)))
            .child(self.controls.mark("status:apps"))
            .on_click(cx.listener(|this, _, window, cx| this.click_status("apps", window, cx)))
    }

    /// A click on a segment, or its sneak label: the folder's path is copied (the user's alone),
    /// the meeting joined (the user's alone), the next task that needs you shown (as ⌘J).
    pub(crate) fn click_status(&mut self, name: &str, window: &Window, cx: &mut Context<Self>) {
        match name {
            "place" => {
                if let Some(Place::Folder(path)) = self.status_place() {
                    self.copy_status_path(path, window, cx);
                }
            }
            "join" => {
                if let Some(id) = self.status_meeting().filter(|m| m.join).map(|m| m.id) {
                    self.dispatch(Action::CalendarJoin { id }, self.input, window, cx);
                }
            }
            "language" => {
                let step = match self.model.language_status() {
                    Some(Status::Finds(_)) => Step::Problem { delta: 1 },
                    Some(status) if status.starts() => Step::Start,
                    _ => return,
                };
                // The keyboard may be in the sidebar or a conversation: the word asked about is the file's.
                if let Some(pane) = self.model.status_pane().map(|pane| pane.id) {
                    self.dispatch(Action::Focus { pane }, self.input, window, cx);
                }
                self.dispatch(Action::Language(step), self.input, window, cx);
            }
            "agents" => self.next_task(window, cx),
            "pages" => {
                if let Some((pane, _)) = self.model.pages_behind().into_iter().next() {
                    self.dispatch(Action::Focus { pane }, self.input, window, cx);
                }
            }
            "terminal" => drop(self.dispatch(Action::TerminalAgentGo, self.input, window, cx)),
            "awake" => {
                // The core's clock as of now: its rows' time left, and an On's end, count from it.
                self.dispatch(Action::Tick { now: now_ms() }, ottospace_core::Origin::System, window, cx);
                self.open_row_menu(MenuOf::Awake, false, window, cx)
            }
            "call" => self.open_row_menu(MenuOf::CallMode, false, window, cx),
            "queued" => self.open_row_menu(MenuOf::Limits, false, window, cx),
            "notices" => self.show_notices(false, window, cx),
            "apps" => self.open_row_menu(MenuOf::DesktopApps, false, window, cx),
            _ if let Some(at) = name.strip_prefix("item-").and_then(|at| at.parse().ok()) => {
                self.click_status_item(at, window, cx)
            }
            _ => {}
        }
        cx.notify();
    }

    fn copy_status_path(&mut self, path: String, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::CopyPath { path }, self.input, window, cx);
        cx.notify();
    }

    /// The bar's segments in the state: where each is drawn (the mode's block while a mode is on,
    /// else the dimmed NORMAL as `resting`);
    /// the place's and the agents' text.
    /// The meeting's title is never here: only whether it shows, and where.
    pub(crate) fn status_snapshot(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let drawn = |m: Mark| marks.get(&m).copied().map(crate::rect);
        let place = self.status_place();
        let fit = self.status_fit.get();
        let join = self.controls.bounds("status:join").map(crate::rect);
        let agents = self.model.agents();
        // How much of the user's plan is used is no other program's to read.
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        serde_json::json!({
            "mode": drawn(Mark::StatusMode),
            "resting": drawn(Mark::StatusResting),
            "place": place.map(|p| serde_json::json!({ "text": self.place_line(&p, fit.folder_name), "rect": drawn(Mark::StatusPlace) })),
            // Its words only in a test run: some are the server's own.
            "language": self.model.language_status().map(|status| serde_json::json!({
                "state": match status {
                    Status::Placing => "placing",
                    Status::Off(_) => "off",
                    Status::Runs(Doing::Starting) => "starting",
                    Status::Runs(Doing::Working(_)) => "working",
                    Status::Runs(Doing::Ready) | Status::Finds(_) => "ready",
                    Status::Stopped(_) => "stopped",
                },
                "text": test.then(|| status.text()),
                "rect": drawn(Mark::StatusLanguage),
            })),
            "meeting": self.status_meeting().map(|_| serde_json::json!({ "rect": drawn(Mark::StatusMeeting), "join": join })),
            "agents": {
                "text": agents.text(fit.agents_short),
                "rect": drawn(Mark::StatusAgents),
                "working": agents.working,
                "in_terminal": agents.in_terminal,
                "background": agents.background,
                "queued": agents.queued,
                "needs_you": agents.needs_you,
                "terminal": self.controls.bounds("status:terminal").map(crate::rect),
            },
            // The pages agents use off show: their panes, the last used first.
            "pages": Some(self.model.pages_behind()).filter(|pages| !pages.is_empty()).map(|pages| serde_json::json!({
                "panes": pages.iter().map(|(pane, _)| pane).collect::<Vec<_>>(),
                "rect": self.controls.bounds("status:pages").map(crate::rect),
            })),
            "limits": self.model.limits_shown(now_ms()).filter(|_| test).map(|shown| serde_json::json!({
                "text": limit_bars(&shown, fit.limits).iter().map(|b| format!("{} {}", b.name, limit_figure(b))).collect::<Vec<_>>().join(" · "),
                "machine": limits_machine(&shown, fit.limits),
                "bars": fit.limits == LimitsForm::Bars,
                "stale": shown.stale,
                "rect": drawn(Mark::StatusLimits),
            })),
            "usage": drawn(Mark::StatusUsage).map(|rect| serde_json::json!({
                "text": self.usage_drawn(&fit).text(),
                "cores": (!fit.cores_hidden).then(|| heats(&self.status_usage.cores)),
                "rect": rect,
                "heaviest": self.model.heavy_lines(&self.status_heavy),
                "busiest": self.model.busy_lines(&self.status_busy),
                "moving": self.model.moving_lines(&self.status_moving),
            })),
            // The robot: the apps agents may use, and how many are granted See or Act.
            "apps": {
                "rect": self.controls.bounds("status:apps").map(crate::rect),
                "granted": self.model.desktop_granted(),
            },
            // The bell, in a test run: how many past notices there are, never their words.
            "notices": test.then(|| serde_json::json!({
                "rect": self.controls.bounds("status:notices").map(crate::rect),
                "count": self.model.notice_log.past().count(),
            })),
            // Stay awake's ☕: what holds, and a timed On's time left as drawn.
            "awake": serde_json::json!({
                "rect": self.controls.bounds("status:awake").map(crate::rect),
                "mode": match self.model.awake.mode { Mode::Off => "off", Mode::Auto => "auto", Mode::On { .. } => "on" },
                "held": match self.model.awake.held { Hold::None => "none", Hold::System => "system", Hold::Unlocked => "unlocked" },
                "left": self.awake_left().filter(|_| !fit.awake_left_hidden),
            }),
            // Call mode: `on` while agents' commands give way, and how many processes do.
            "call": serde_json::json!({
                "rect": self.controls.bounds("status:call").map(crate::rect),
                "mode": self.model.call_mode.mode,
                "on": self.model.call_mode.on(),
                "paced": self.model.paced().into_iter().map(|(_, pace)| pace).collect::<Vec<_>>(),
                "slowed": self.usage_reader.as_ref().map_or(0, |r| r.slowed.load(std::sync::atomic::Ordering::Relaxed)),
            }),
            "shrink": fit.steps(),
        })
    }
}

/// The language server's widest, in points: its own words may be long.
const LANGUAGE: f32 = 220.;

/// A limit's bar, in points.
const LIMIT_TRACK: f32 = 56.;

fn limit_bars(shown: &Shown, form: LimitsForm) -> Vec<&Bar> {
    match form {
        LimitsForm::Fuller => shown.fuller().into_iter().collect(),
        _ => shown.bars.iter().collect(),
    }
}

/// The worker's name before its bars; a narrow bar leaves it to the hover.
fn limits_machine(shown: &Shown, form: LimitsForm) -> Option<&str> {
    shown.machine.as_deref().filter(|_| form != LimitsForm::Fuller)
}

/// `38%`; from amber on, when it starts again too: `92% · 1:30 PM`.
fn limit_figure(bar: &Bar) -> String {
    match bar.resets.filter(|_| bar.level() != Level::Calm) {
        Some(at) => format!("{} · {}", bar.figure(), crate::finish::resume_time(at)),
        None => bar.figure(),
    }
}

/// The limits' hover: whose, each window's pace and reset, and how old the reading is.
fn limits_tip(shown: &Shown) -> String {
    let line = |bar: &Bar| {
        let pace = match bar.passed {
            Some(_) if bar.ahead() => ", ahead of pace",
            Some(_) => ", on pace",
            None => "",
        };
        let resets = bar.resets.map_or(String::new(), |at| format!(" · resets {}", crate::finish::resume_time(at)));
        match bar.used {
            Some(used) => format!("{}: {used}% used{pace}{resets}", bar.name),
            None => format!("{}: not read yet", bar.name),
        }
    };
    let read = shown.at.map(|at| format!("Read {}", ago(at, now_ms())));
    let on = shown.machine.as_ref().map_or(String::new(), |name| format!(" on {name}"));
    let head = format!("{}'s usage limits{on}", shown.runner);
    let older = shown.older.then(|| "Its worker is an older version: update it to read them".to_string());
    [head].into_iter().chain(older).chain(shown.bars.iter().map(line)).chain(read).collect::<Vec<_>>().join("\n")
}

/// A core's dot and the gap after it, in points.
const DOT: f32 = 4.;
const DOT_GAP: f32 = 2.;

/// How many rows the bar draws `n` cores in: two past ten, so they stay narrow.
fn dot_rows(n: usize) -> usize {
    if n > 10 { 2 } else { 1 }
}

/// The dots' width in the bar with the gap before them; none read: 0.
fn dots_width(cores: &[u8]) -> f32 {
    match cores.len().div_ceil(dot_rows(cores.len())) {
        0 => 0.,
        wide => wide as f32 * (DOT + DOT_GAP) - DOT_GAP + 6.,
    }
}

/// A dot for each core, or another's share of 100, coloured by how pegged it is; none of none.
pub(crate) fn core_dots(cores: &[u8]) -> Option<Div> {
    let dot = |c: &u8| div().size(px(DOT)).flex_none().rounded_full().bg(rgb(theme::heat(Heat::of(*c))));
    let row = |row: &[u8]| div().flex().gap(px(DOT_GAP)).children(row.iter().map(dot));
    let rows = cores.chunks(cores.len().div_ceil(dot_rows(cores.len())).max(1)).map(row);
    (!cores.is_empty()).then(|| div().flex_none().flex().flex_col().gap(px(DOT_GAP)).children(rows))
}

/// Each core's dot in a word, for the state and to see one change.
pub(crate) fn heats(cores: &[u8]) -> Vec<&'static str> {
    cores.iter().map(|c| Heat::of(*c).word()).collect()
}

/// The load's hover: each figure named in full, the busiest tasks under CPU, the heaviest under
/// Memory, the disk's size with its room, the tasks moving the most under Network.
fn usage_tip(usage: &Usage, busiest: &[String], heaviest: &[String], moving: &[String]) -> String {
    let share = |name: &str, n: Option<u8>| n.map(|n| format!("{name} {n}% used"));
    let disk = usage.disk.map(|(free, total)| {
        format!("Startup disk {} free of {}", status_bar::bytes_text(free), status_bar::bytes_text(total))
    });
    let network = usage
        .network
        .map(|(down, up)| format!("Network {} down · {} up", status_bar::rate_text(down), status_bar::rate_text(up)));
    // A figure's tasks, only under its own line.
    let tasks = |said: bool, lines: &[String]| {
        let lines = if said { lines } else { &[] };
        lines.iter().map(|line| Some(format!("  {line}"))).collect::<Vec<_>>()
    };
    let more = |line: Option<String>, more: Option<String>| {
        line.map(|l| l + &more.map_or(String::new(), |m| format!(" · {m}")))
    };
    let cores = (!usage.cores.is_empty()).then(|| cores_text(usage.cores.len()));
    let lines = [
        vec![more(share("CPU", usage.cpu), cores)],
        tasks(usage.cpu.is_some(), busiest),
        vec![share("GPU", usage.gpu), more(share("Memory", usage.memory), usage.ram.map(ram_text))],
        tasks(usage.memory.is_some(), heaviest),
        vec![disk, network],
        tasks(usage.network.is_some(), moving),
    ];
    lines.into_iter().flatten().flatten().collect::<Vec<_>>().join("\n")
}

fn icon(path: &'static str) -> gpui::Svg {
    svg().path(path).size(px(12.)).flex_none().text_color(rgb(theme::MUTED))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::process::{Command, Stdio};

    #[test]
    fn the_hover_lists_the_busiest_tasks_under_cpu_and_the_heaviest_under_memory() {
        let disk = Some((4e11 as u64, 1e12 as u64));
        let usage = Usage { cpu: Some(5), memory: Some(91), disk, ..Usage::default() };
        let heaviest = ["Fix the form 28 GB · tsc ×5".to_string()];
        let busiest = ["Port the parser 4% · rustc ×2, node".to_string()];
        let tip = "CPU 5% used\n  Port the parser 4% · rustc ×2, node\nMemory 91% used\n  Fix the form 28 GB · tsc ×5\nStartup disk 400 GB free of 1.0 TB";
        assert_eq!(usage_tip(&usage, &busiest, &heaviest, &[]), tip);
        let moving = ["Fix the form 1.5 MB/s · claude".to_string()];
        assert_eq!(usage_tip(&usage, &busiest, &heaviest, &moving), tip, "no Network line, no tasks");
        let online = Usage { network: Some((1_240_000, 300_000)), ..usage.clone() };
        let said = format!("{tip}\nNetwork 1.2 MB/s down · 300 KB/s up\n  Fix the form 1.5 MB/s · claude");
        assert_eq!(usage_tip(&online, &busiest, &heaviest, &moving), said);
        let sized = Usage { cores: vec![5; 10], ram: Some((33 << 30, 36 << 30)), ..usage.clone() };
        let said = usage_tip(&sized, &[], &[], &[]);
        assert!(said.starts_with("CPU 5% used · 10 cores\nMemory 91% used · 33.0/36 GB\n"), "{said}");
        let unread = Usage { memory: None, ..usage };
        assert!(!usage_tip(&unread, &[], &heaviest, &[]).contains("Fix"), "no Memory line, no tasks");
    }

    /// A repository with a file not committed, whose own config names an fsmonitor that leaves
    /// `marker` when it runs, and a clean filter that does too.
    fn hostile(at: &Path, marker: &Path) {
        std::fs::create_dir_all(at).unwrap();
        let git = |args: &[&str]| {
            let mut git = Command::new("git");
            git.arg("-C").arg(at).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            assert!(git.stdin(Stdio::null()).status().unwrap().success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "develop"]);
        let script = at.join("monitor.sh");
        std::fs::write(&script, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        git(&["config", "core.fsmonitor", script.to_str().unwrap()]);
        git(&["config", "filter.evil.clean", script.to_str().unwrap()]);
        std::fs::write(at.join(".gitattributes"), "* filter=evil\n").unwrap();
        std::fs::create_dir_all(at.join("src")).unwrap();
    }

    #[test]
    fn a_status_runs_none_of_the_repositorys_programs_and_none_runs_outside_repos() {
        let scratch = Scratch::dir(&format!("ottospace-status-git-{}", std::process::id()));
        let (repo, marker) = (scratch.as_ref().join("repo"), scratch.as_ref().join("ran"));
        hostile(&repo, &marker);
        // A plain status runs it: what the test guards against is there.
        let plain = Command::new("git").arg("-C").arg(&repo).arg("status").stdout(Stdio::null()).status().unwrap();
        assert!(plain.success() && marker.exists(), "git ran no fsmonitor: the test proves nothing");
        std::fs::remove_file(&marker).unwrap();
        let develop = |dirty| Some(Checkout { branch: Some("develop".into()), dirty });
        // Outside Repos: the branch, from HEAD, and no git at all.
        assert_eq!(read(&repo, &[]), develop(false));
        // Inside: the status, hardened. It sees the changes and runs nothing of the repository's.
        let roots = [repo.canonicalize().unwrap().to_string_lossy().into_owned()];
        assert_eq!((read(&repo, &roots), read(&repo.join("src"), &roots)), (develop(true), develop(true)));
        assert!(!marker.exists(), "the repository's fsmonitor ran");
    }

    #[test]
    fn a_repository_nested_in_a_listed_one_or_a_link_out_of_it_runs_no_git() {
        let scratch = Scratch::dir(&format!("ottospace-status-nested-{}", std::process::id()));
        let (repo, marker) = (scratch.as_ref().join("repo"), scratch.as_ref().join("ran"));
        hostile(&repo, &scratch.as_ref().join("listed-ran"));
        // A clone inside the listed repository, and a link in it to one outside.
        let (nested, outside) = (repo.join("vendor/evil"), scratch.as_ref().join("outside"));
        hostile(&nested, &marker);
        hostile(&outside, &marker);
        std::os::unix::fs::symlink(&outside, repo.join("link")).unwrap();
        let roots = [repo.canonicalize().unwrap().to_string_lossy().into_owned()];
        let develop = Some(Checkout { branch: Some("develop".into()), dirty: false });
        assert_eq!((read(&nested, &roots), read(&repo.join("link"), &roots)), (develop.clone(), develop));
        assert!(!marker.exists(), "git ran in a repository not listed");
    }
}
