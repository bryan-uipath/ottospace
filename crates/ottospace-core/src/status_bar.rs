//! The status bar's segments, left to right: where you are (the focused pane's folder and
//! branch, or its app), the mode and messages, what's next (the meeting soon or on now), and
//! who's working (agents in every workspace). What each says, and which shrink first when the
//! window is narrow.

use crate::activity::Level;
use crate::calendar::{Calendar, Stage};
use crate::model::doing::Doing;
use crate::model::{Kind, Model, Owner, Pane, PaneId};
use crate::talk::Subject;

/// Why a client's click on the folder copies nothing: the clipboard is the user's.
pub const USERS_COPY: &str = "only the user's click copies the folder's path";
/// A meeting shows from this long before its start.
pub const MEETING_FROM: u64 = 30 * 60_000;
/// The narrowest the folder is cut to before the meeting and the agents shorten.
pub const FOLDER_MIN: f32 = 80.;

/// What the focused pane is: a folder (a terminal's, a file's), or an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Folder(String),
    App(String),
}

impl Model {
    /// The pane the bar names: the focused one, while a tab shows (not Home).
    pub fn status_pane(&self) -> Option<&Pane> {
        self.layout.as_ref()?;
        self.pane(self.focused?)
    }
}

/// Where the focused `pane` is. `cwd`: its terminal's directory now, as the shell read it. An
/// empty pane, or a terminal whose directory is not known: nowhere.
pub fn place(pane: Option<&Pane>, cwd: Option<&str>) -> Option<Place> {
    match &pane?.kind {
        Kind::Terminal => cwd.map(|cwd| Place::Folder(cwd.to_string())),
        Kind::File { path } => {
            let dir = std::path::Path::new(path).parent()?.to_str()?;
            Some(Place::Folder(dir.to_string()))
        }
        Kind::Explorer { root } | Kind::Review { root } => Some(Place::Folder(root.clone())),
        Kind::App { name, .. } | Kind::Slot { name, .. } => Some(Place::App(name.clone())),
        Kind::Empty
        | Kind::Web { .. }
        | Kind::WebTools { .. }
        | Kind::Page { .. }
        | Kind::Conversation { .. }
        | Kind::Inspector { .. }
        | Kind::City => None,
    }
}

/// A folder as the bar says it: under `home` with `~` (`~/code/app`), or with `name_only` its
/// last part (`app`; `~` for home itself).
pub fn folder_text(path: &str, home: Option<&str>, name_only: bool) -> String {
    let path = match path.trim_end_matches('/') {
        "" => "/",
        trimmed => trimmed,
    };
    let home = home.map(|h| h.trim_end_matches('/')).filter(|h| !h.is_empty());
    let under = home.and_then(|home| path.strip_prefix(home)).filter(|rest| rest.is_empty() || rest.starts_with('/'));
    if name_only {
        return match under {
            Some("") => "~".into(),
            _ if path == "/" => path.into(),
            _ => crate::repos::name_of(path),
        };
    }
    match under {
        Some(rest) => format!("~{rest}"),
        None => path.to_string(),
    }
}

/// The meeting the bar names: from `MEETING_FROM` before its start, and while it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meeting {
    pub id: u64,
    pub title: String,
    /// Minutes to its start, rounded up; `None`: it runs.
    pub in_min: Option<u64>,
    /// It runs and has a link to join.
    pub join: bool,
}

impl Meeting {
    /// `Team sync in 12 min`, `Team sync now`; `short`: `12 min`, `now`. Join is drawn apart.
    pub fn text(&self, short: bool) -> String {
        let when = match self.in_min {
            Some(n) => format!("{n} min"),
            None => "now".into(),
        };
        match (short, self.in_min) {
            (true, _) => when,
            (false, Some(_)) => format!("{} in {when}", self.title),
            (false, None) => format!("{} {when}", self.title),
        }
    }
}

/// The meeting at `now`: the one the band's now card names (`Calendar::next`), if it runs or
/// starts within `MEETING_FROM`.
pub fn meeting(calendar: &Calendar, now: u64) -> Option<Meeting> {
    // `next` looks past midnight only `APPROACHING` ahead: a meeting at 00:15 counts from 23:45.
    let after = || {
        let soon = |e: &&crate::calendar::Event| !e.all_day && e.start > now && e.start - now <= MEETING_FROM;
        calendar.events.iter().find(soon).map(|e| (e, crate::calendar::stage(e, now)))
    };
    let (event, stage) = calendar.next(now).or_else(after).filter(|_| calendar.on)?;
    let in_min = match stage {
        Stage::Running => None,
        _ if event.start.saturating_sub(now) <= MEETING_FROM => Some(event.start.saturating_sub(now).div_ceil(60_000)),
        _ => return None,
    };
    let join = in_min.is_none() && event.link.as_deref().is_some_and(crate::calendar::joinable);
    Some(Meeting { id: event.id, title: event.title.clone(), in_min, join })
}

/// Agents in every workspace, as `doing::Doing` says, and the tasks in line. `working` counts the
/// sessions at work in a terminal too (`in_terminal`), no task's: each agent is counted once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Agents {
    pub working: usize,
    pub in_terminal: usize,
    pub background: usize,
    pub queued: usize,
    pub needs_you: usize,
}

/// What a part of the agents says: how it is coloured, and where a click on it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Working,
    /// Agents in a terminal: a click goes to the first one.
    Terminal,
    /// At rest while a command of theirs runs: nothing for the user.
    Quiet,
    /// In line: a click opens the task limits (`row_menu::MenuOf::Limits`).
    Queued,
    NeedsYou,
    /// `No agents`.
    None,
}

/// Whether the bar may run `git status` in the checkout whose top folder is `top` (resolved):
/// only if it is one the user listed in Repos, or a worktree of one (`roots`, resolved). Not a
/// repository nested inside one, nor a link to another: a repository's own config and
/// attributes can run programs (`core.fsmonitor`, filters). Elsewhere the branch alone, from `HEAD`.
pub fn reads_changes(top: &str, roots: &[String]) -> bool {
    roots.iter().any(|root| root == top)
}

impl Model {
    /// The folders `reads_changes` allows: each listed repository's and worktree's.
    pub fn checkout_roots(&self) -> Vec<String> {
        self.repo_names().map(|(_, path)| path.to_string()).collect()
    }

    pub fn agents(&self) -> Agents {
        // The terminal sessions listed with the tasks, as their cards say: an ended one, nowhere.
        let cards = self.session_cards();
        let count = |state| cards.iter().filter(|c| c.state == state).count();
        let (waiting, in_terminal) =
            (count(crate::sessions::CardState::NeedsYou), count(crate::sessions::CardState::Running));
        let mut agents = Agents { working: in_terminal, in_terminal, needs_you: waiting, ..Agents::default() };
        for doing in self.tasks.list.iter().filter_map(|task| self.doing(task)) {
            *match doing {
                Doing::Working => &mut agents.working,
                Doing::Background => &mut agents.background,
                Doing::Queued => &mut agents.queued,
                Doing::NeedsYou => &mut agents.needs_you,
            } += 1;
        }
        agents
    }

    /// The agents in a terminal, as their hover lists them: `Fix the form · claude`, else the
    /// repository's name for the title.
    pub fn in_terminal_names(&self) -> Vec<String> {
        let running = self.session_cards().into_iter().filter(|c| c.state == crate::sessions::CardState::Running);
        running.map(|c| format!("{} · {}", c.row.title(), c.row.runner)).collect()
    }
}

impl Agents {
    /// Its parts: `● 2 working`, `● 1 needs you` (short: `● 2`, `● 1`); none counted: `No
    /// agents`. Agents in a terminal are named only beside a task's: `● 3 working`, `1 in a
    /// terminal`; or alone: `● 1 working in a terminal`. Short, the total alone.
    pub fn parts(&self, short: bool) -> Vec<(String, Part)> {
        let part = |n: usize, word: &str, part: Part| {
            let text = if short { format!("● {n}") } else { format!("● {n} {word}") };
            (n > 0).then_some((text, part))
        };
        let tasks = self.working - self.in_terminal;
        let working = match (tasks, self.in_terminal) {
            (_, 0) => part(self.working, "working", Part::Working),
            (0, _) => part(self.working, "working in a terminal", Part::Terminal),
            _ => part(self.working, "working", Part::Working),
        };
        let terminal = (!short && tasks > 0 && self.in_terminal > 0)
            .then(|| (format!("{} in a terminal", self.in_terminal), Part::Terminal));
        // Short, only where nothing else is: `● 2 ● 1` are those at work and those that need the user.
        let told = !short || self.working + self.needs_you == 0;
        let quiet = |n: usize, word: &str, part: Part| (told && n > 0).then(|| (format!("{n} {word}"), part));
        let background = quiet(self.background, "in background", Part::Quiet);
        let queued = quiet(self.queued, "queued", Part::Queued);
        let needs_you = part(self.needs_you, "needs you", Part::NeedsYou);
        let parts: Vec<_> = [working, terminal, background, queued, needs_you].into_iter().flatten().collect();
        match parts.is_empty() {
            true => vec![("No agents".into(), Part::None)],
            false => parts,
        }
    }

    /// The parts as one line: `● 2 working · ● 1 needs you`, `● 2 ● 1`.
    pub fn text(&self, short: bool) -> String {
        let parts: Vec<String> = self.parts(short).into_iter().map(|(text, _)| text).collect();
        parts.join(if short { " " } else { " · " })
    }
}

/// The Mac's load as last sampled (`system_usage`): each share in whole percent, the startup
/// disk's room in bytes. `None`: not read.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct Usage {
    pub cpu: Option<u8>,
    /// Each core's share busy; empty: not read.
    pub cores: Vec<u8>,
    pub gpu: Option<u8>,
    pub memory: Option<u8>,
    /// Memory used and all there is, in bytes.
    pub ram: Option<(u64, u64)>,
    /// Free for important use, as Finder says it, and the disk's size.
    pub disk: Option<(u64, u64)>,
    /// Received and sent, in bytes a second (`network_usage`).
    pub network: Option<(u64, u64)>,
}

/// How full a share `used` is, as a figure is coloured: calm, amber from 85% (a disk: under 15%
/// free), red from 95% (under 5%).
pub(crate) fn load(used: u8) -> Level {
    match used {
        95.. => Level::Red,
        85.. => Level::Amber,
        _ => Level::Calm,
    }
}

/// Bytes as the bar says them, in Finder's units (1 GB = 10⁹): `412 GB`, `7.5 GB`, `1.2 TB`.
pub fn bytes_text(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    match gb {
        _ if gb >= 1_000. => format!("{:.1} TB", gb / 1_000.),
        _ if gb >= 10. => format!("{gb:.0} GB"),
        _ => format!("{gb:.1} GB"),
    }
}

/// Bytes a second as the hover says them: `40 KB/s`, `1.5 MB/s`, `24 MB/s`.
pub fn rate_text(bytes: u64) -> String {
    match bytes {
        // To the nearest 10 KB: a trickle does not redraw at each look.
        ..995_000 => format!("{} KB/s", (bytes + 5_000) / 10_000 * 10),
        _ => format!("{} MB/s", megabytes(bytes)),
    }
}

/// `0.3`, `24`.
fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 9.95 { format!("{mb:.0}") } else { format!("{mb:.1}") }
}

impl Usage {
    /// Its parts, each with its load: `CPU 23%`, `GPU 8%`, `Mem 22.4/36 GB` (its size
    /// not read: `Mem 61%`), `412 GB free`, `↓ 1.2 ↑ 0.3 MB/s`. A figure not read is left out.
    pub fn parts(&self) -> Vec<(String, Level)> {
        let share = |label: &str, used: Option<u8>| used.map(|n| (format!("{label} {n}%"), load(n)));
        let disk = self.disk.map(|(free, total)| {
            // From the bytes used, not the free share rounded: 84.9% used is calm. No size: full.
            let used = (u128::from(total - free.min(total)) * 100).checked_div(u128::from(total)).unwrap_or(100);
            (format!("{} free", bytes_text(free)), load(used as u8))
        });
        let memory = match (self.memory, self.ram) {
            (Some(n), Some(ram)) => Some((format!("Mem {}", crate::load::ram_text(ram)), load(n))),
            (n, _) => share("Mem", n),
        };
        // Never coloured: how much is too much is not known.
        let network =
            self.network.map(|(down, up)| (format!("↓ {} ↑ {} MB/s", megabytes(down), megabytes(up)), Level::Calm));
        [share("CPU", self.cpu), share("GPU", self.gpu), memory, disk, network].into_iter().flatten().collect()
    }

    /// The parts as one line: `CPU 23% · GPU 8% · Mem 22.4/36 GB · 412 GB free`. Nothing read: empty.
    pub fn text(&self) -> String {
        self.parts().into_iter().map(|(text, _)| text).collect::<Vec<_>>().join(" · ")
    }
}

/// Who holds a tree of processes the Mem hover weighs: a pane's terminal, or a conversation's agent
/// (the drawer's terminal or a native one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
    Pane(PaneId),
    Agent(Subject),
}

/// A tree of processes to weigh, by its root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub space: Owner,
    /// Whose work it is (`Model::holder_work`), and whether what its agents run runs slower now.
    pub work: Owner,
    pub slow: bool,
    pub pid: i32,
}

/// A space whose processes use the most memory, CPU or network: their total (bytes, millionths of
/// the Mac's CPU, or bytes a second), and its largest programs, each with how many of it run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heavy {
    pub space: Owner,
    pub amount: u64,
    pub programs: Vec<(String, usize)>,
}

/// The most spaces the Mem hover names, and the least memory one needs to be named: an idle shell is not.
pub const HEAVIEST: usize = 3;
pub const HEAVY: u64 = 100_000_000;
/// The least CPU a space needs to be named, in millionths of the Mac's: 2%.
pub const BUSY: u64 = 20_000;
/// The least a space receives and sends to be named, in bytes a second: an idle connection is not.
pub const MOVING: u64 = 10_000;
/// The most programs named for a space: its largest, and those using at least a tenth of what it does.
const PROGRAMS: usize = 3;

/// The spaces using the most, most first, from each root's processes (name, amount) by its space:
/// a space's panes and agents add up. Under `least` none is named (`HEAVY`, `BUSY`, `MOVING`).
pub fn heaviest(trees: &[(Owner, Vec<(String, u64)>)], least: u64) -> Vec<Heavy> {
    let mut spaces: Vec<(&Owner, Vec<(&str, u64, usize)>)> = Vec::new();
    for (space, procs) in trees {
        let at = match spaces.iter().position(|(of, _)| *of == space) {
            Some(at) => at,
            None => {
                spaces.push((space, Vec::new()));
                spaces.len() - 1
            }
        };
        // By program: its bytes added up, and how many of it run.
        let programs = &mut spaces[at].1;
        for (name, bytes) in procs {
            match programs.iter_mut().find(|(n, _, _)| n == name) {
                Some((_, sum, count)) => (*sum, *count) = (*sum + bytes, *count + 1),
                None => programs.push((name, *bytes, 1)),
            }
        }
    }
    let mut heavy: Vec<Heavy> = spaces
        .into_iter()
        .map(|(space, mut programs)| {
            let amount = programs.iter().map(|(_, amount, _)| amount).sum::<u64>();
            programs.sort_by(|a, b| b.1.cmp(&a.1));
            let large = programs.iter().enumerate().filter(|(at, (_, n, _))| *at == 0 || *n >= amount / 10);
            let programs = large.take(PROGRAMS).map(|(_, (name, _, count))| (name.to_string(), *count)).collect();
            Heavy { space: space.clone(), amount, programs }
        })
        .filter(|heavy| heavy.amount >= least)
        .collect();
    heavy.sort_by(|a, b| b.amount.cmp(&a.amount));
    heavy.truncate(HEAVIEST);
    heavy
}

/// Millionths of the Mac's CPU as the hover says them: whole percents.
pub fn percent(millionths: u64) -> u64 {
    (millionths + 5_000) / 10_000
}

impl Model {
    /// The space each holder's processes count toward: a pane's tab's; a conversation's, a joined
    /// task's workspace; and whose work they are (`holder_work`). A pane in no tab is left out.
    pub fn holder_spaces(&self, holders: Vec<(Holder, i32)>) -> Vec<Root> {
        let tabs: Vec<(&Owner, Vec<PaneId>)> = self.tabs.iter().map(|tab| &tab.space).zip(self.tab_panes()).collect();
        let space = |holder: &Holder| match holder {
            Holder::Pane(pane) => tabs.iter().find(|(_, panes)| panes.contains(pane)).map(|(of, _)| (*of).clone()),
            Holder::Agent(subject) => Some(self.subject_space(subject)),
        };
        let root = |(holder, pid): (Holder, i32)| {
            let space = space(&holder)?;
            let work = self.holder_work(&holder, &space);
            Some(Root { slow: self.gives_way(&work), space, work, pid })
        };
        holders.into_iter().filter_map(root).collect()
    }

    /// The hover's lines under Memory: `Fix the form 28 GB · tsc ×5, node`.
    pub fn heavy_lines(&self, heavy: &[Heavy]) -> Vec<String> {
        self.use_lines(heavy, bytes_text)
    }

    /// The hover's lines under CPU, each a share of the whole Mac's: `Fix the form 34% · tsc ×5`.
    pub fn busy_lines(&self, busy: &[Heavy]) -> Vec<String> {
        self.use_lines(busy, |millionths| format!("{}%", percent(millionths)))
    }

    /// The Mac's load as a live item of `config.ts` is given it: `Load` in `taloplex.ts`. What is not read is null.
    pub fn load_json(&self, usage: &Usage, busy: &[Heavy]) -> serde_json::Value {
        let pair = |of: Option<(u64, u64)>, a: &str, b: &str| of.map(|(x, y)| serde_json::json!({ a: x, b: y }));
        let busiest = busy.iter().map(|h| (self.space_title(&h.space), percent(h.amount)));
        let busiest: Vec<_> = busiest.map(|(name, cpu)| serde_json::json!({ "name": name, "cpu": cpu })).collect();
        serde_json::json!({
            "cpu": usage.cpu, "cores": usage.cores, "gpu": usage.gpu, "memory": usage.memory,
            "ram": pair(usage.ram, "used", "size"), "disk": pair(usage.disk, "free", "size"),
            "network": pair(usage.network, "down", "up"), "busiest": busiest,
        })
    }

    /// The hover's lines under Network, received and sent together: `Fix the form 1.5 MB/s · claude`.
    pub fn moving_lines(&self, moving: &[Heavy]) -> Vec<String> {
        self.use_lines(moving, rate_text)
    }

    fn use_lines(&self, heavy: &[Heavy], said: impl Fn(u64) -> String) -> Vec<String> {
        let program = |(name, count): &(String, usize)| match count {
            1 => name.clone(),
            n => format!("{name} ×{n}"),
        };
        let line = |h: &Heavy| {
            let programs = h.programs.iter().map(program).collect::<Vec<_>>().join(", ");
            format!("{} {} · {programs}", self.space_title(&h.space), said(h.amount))
        };
        heavy.iter().map(line).collect()
    }
}

/// Each segment's width drawn whole and shortened, in points. One not shown: 0 and 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Widths {
    /// A timed On's time left beside the ☕ (`awake`); the ☕ itself never goes.
    pub awake_left: f32,
    /// The Mac's load (`Usage`), with its gap, less its cores' dots and its network.
    pub usage: f32,
    /// The network's figures, with the dot before them.
    pub network: f32,
    /// The cores' dots beside the CPU's figure.
    pub cores: f32,
    /// The places of `config.ts`'s items, each with its gap, in the file's order, then of the built-in one.
    pub items: [f32; crate::model::own_status::PLACES],
    /// The last of them is the built-in one.
    pub built_in: bool,
    pub folder: f32,
    /// The folder's name alone, with its branch.
    pub folder_name: f32,
    pub meeting: f32,
    pub meeting_short: f32,
    pub agents: f32,
    pub agents_short: f32,
    /// The conversation's usage limits (`limits`), with their gap: bars and figures, figures
    /// alone, the fuller window's figure alone.
    pub limits: f32,
    pub limits_figures: f32,
    pub limits_fuller: f32,
}

/// The usage limits as drawn: they shorten, and never go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LimitsForm {
    #[default]
    Bars,
    Figures,
    Fuller,
}

/// How the segments are drawn in the room the bar has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fit {
    /// The ☕'s time left is left out: the first to go.
    pub awake_left_hidden: bool,
    /// The cores' dots are left out: next.
    pub cores_hidden: bool,
    /// The network's figures are left out: then.
    pub network_hidden: bool,
    /// The rest of the Mac's load is left out: then.
    pub usage_hidden: bool,
    /// How many of `config.ts`'s items are left out, whole, the last of the file first: then. The built-in one goes before all else.
    pub items_hidden: usize,
    /// The usage limits' bars go next, then the emptier window.
    pub limits: LimitsForm,
    /// The folder's name alone; cut further by the bar if still too wide.
    pub folder_name: bool,
    pub meeting_short: bool,
    pub agents_short: bool,
}

impl Fit {
    /// How many steps it took: 0: all whole.
    pub fn steps(&self) -> usize {
        let steps = [
            self.awake_left_hidden,
            self.cores_hidden,
            self.network_hidden,
            self.usage_hidden,
            self.folder_name,
            self.meeting_short,
            self.agents_short,
        ];
        steps.iter().filter(|s| **s).count() + self.items_hidden + self.limits as usize
    }
}

/// The shortening that fits `room` (the bar less its middle and gaps): the built-in item left out
/// first, as it says what the load does, then the Mac's load (its cores' dots, then its network, before its other figures), then `config.ts`'s items, then the usage limits' bars and their emptier window, then the folder (its name alone, then cut to `FOLDER_MIN`), then the meeting (`12 min`),
/// then the agents (`● 2 ● 1`).
pub fn fit(room: f32, w: Widths) -> Fit {
    let whole = w.folder + w.meeting + w.agents + w.limits + w.items.iter().sum::<f32>();
    let last = w.items.iter().rposition(|width| *width > 0.);
    let without = |last: usize| {
        let mut items = w.items;
        items[last] = 0.;
        let less = fit(room, Widths { items, built_in: false, ..w });
        Fit { items_hidden: less.items_hidden + 1, ..less }
    };
    if w.built_in
        && whole + w.usage + w.network + w.cores + w.awake_left > room
        && let Some(last) = last
    {
        return without(last);
    }
    if w.awake_left > 0. && whole + w.usage + w.network + w.cores + w.awake_left > room {
        return Fit { awake_left_hidden: true, ..fit(room, Widths { awake_left: 0., ..w }) };
    }
    if w.cores > 0. && whole + w.usage + w.network + w.cores > room {
        return Fit { cores_hidden: true, ..fit(room, Widths { cores: 0., ..w }) };
    }
    if w.network > 0. && whole + w.usage + w.network > room {
        return Fit { network_hidden: true, ..fit(room, Widths { network: 0., ..w }) };
    }
    if w.usage > 0. && whole + w.usage > room {
        return Fit { usage_hidden: true, ..fit(room, Widths { usage: 0., ..w }) };
    }
    // The user asked for these, so the load goes before them; what is left of them fits whole.
    if whole > room
        && let Some(last) = last
    {
        return without(last);
    }
    if w.limits > 0. {
        // Their room is taken first: what is left is the others' to shorten in.
        let others = w.folder + w.meeting + w.agents;
        let (limits, width) = match () {
            _ if others + w.limits <= room => (LimitsForm::Bars, w.limits),
            _ if others + w.limits_figures <= room => (LimitsForm::Figures, w.limits_figures),
            _ => (LimitsForm::Fuller, w.limits_fuller),
        };
        return Fit { limits, ..fit(room - width, Widths { limits: 0., ..w }) };
    }
    let fits = |folder: f32, meeting: f32, agents: f32| folder + meeting + agents <= room;
    let cut = w.folder_name.min(FOLDER_MIN);
    match () {
        _ if fits(w.folder, w.meeting, w.agents) => Fit::default(),
        _ if fits(cut, w.meeting, w.agents) => Fit { folder_name: true, ..Fit::default() },
        _ if fits(cut, w.meeting_short, w.agents) => Fit { folder_name: true, meeting_short: true, ..Fit::default() },
        _ => Fit { folder_name: true, meeting_short: true, agents_short: true, ..Fit::default() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{BACK, DAYS, Event};
    use crate::model::Action;
    use crate::tasks::Assign;
    use crate::tasks::State;

    const M: u64 = 60_000;
    /// 09:00 of a day, in ms.
    const NINE: u64 = 1_794_560_400_000;

    fn pane(kind: Kind) -> Pane {
        Pane { id: 1, kind, cwd: None, fit: None, owned: false }
    }

    #[test]
    fn a_terminal_is_its_folder_a_file_its_folder_an_app_its_name_and_an_empty_pane_nowhere() {
        let terminal = pane(Kind::Terminal);
        assert_eq!(place(Some(&terminal), Some("/code/app")), Some(Place::Folder("/code/app".into())));
        assert_eq!(place(Some(&terminal), None), None, "its directory not read yet");
        let file = pane(Kind::File { path: "/code/app/README.md".into() });
        assert_eq!(place(Some(&file), Some("/elsewhere")), Some(Place::Folder("/code/app".into())));
        let app = Kind::App { window: 7, title: "Inbox".into(), bundle: None, name: "Zoom Workplace".into() };
        assert_eq!(place(Some(&pane(app)), None), Some(Place::App("Zoom Workplace".into())));
        let slot = Kind::Slot { name: "Slack".into(), bundle: None };
        assert_eq!(place(Some(&pane(slot)), None), Some(Place::App("Slack".into())));
        assert_eq!(place(Some(&pane(Kind::Empty)), Some("/code")), None);
        assert_eq!(place(None, Some("/code")), None);
    }

    #[test]
    fn the_bar_names_the_focused_pane_and_nothing_on_home() {
        let mut m = Model::default();
        assert_eq!(m.status_pane(), None, "Home");
        m.update(Action::Split { axis: crate::Axis::Right, kind: Kind::Terminal });
        let focused = m.focused;
        assert_eq!(m.status_pane().map(|p| p.id), focused);
        m.update(Action::Close { pane: None });
        m.update(Action::Close { pane: None });
        assert_eq!((m.layout.is_none(), m.status_pane()), (true, None));
    }

    #[test]
    fn only_the_users_click_copies_the_folder() {
        use crate::model::{Effect, Origin};
        let mut m = Model::default();
        let copy = || Action::CopyPath { path: "/code/app".into() };
        assert_eq!(m.update(copy().sent_by(Origin::User)), [Effect::Clip { text: "/code/app".into() }]);
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&copy(), origin), Some(USERS_COPY));
            assert_eq!(m.update(copy().sent_by(origin)), []);
        }
    }

    #[test]
    fn changes_are_read_only_in_a_checkout_listed_in_repos() {
        use crate::repos::{Repo, Worktree};
        let mut m = Model::default();
        let worktree = Worktree { name: "app-2".into(), path: "/code/app-2".into(), branch: None, locked: false };
        let repo = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![worktree] };
        m.update(Action::SetRepos { repos: vec![repo] });
        let roots = m.checkout_roots();
        assert!(reads_changes("/code/app", &roots) && reads_changes("/code/app-2", &roots));
        // A repository nested in a listed one has a top of its own: not listed.
        for elsewhere in ["/code/app/vendor/evil", "/code/application", "/code", "/tmp/cloned", "/code/app/../evil"] {
            assert!(!reads_changes(elsewhere, &roots), "{elsewhere}");
        }
    }

    #[test]
    fn a_folder_under_home_starts_with_a_tilde_and_its_short_form_is_its_name() {
        let home = Some("/Users/me");
        assert_eq!(folder_text("/Users/me/code/app", home, false), "~/code/app");
        assert_eq!(folder_text("/Users/me/code/app/", home, true), "app");
        assert_eq!(folder_text("/Users/me", home, false), "~");
        assert_eq!(folder_text("/Users/me", home, true), "~");
        assert_eq!(folder_text("/Users/meg/x", home, false), "/Users/meg/x", "not under home");
        assert_eq!(folder_text("/tmp", None, false), "/tmp");
        assert_eq!(folder_text("/", home, true), "/");
    }

    fn event(id: u64, start: u64, minutes: u64, link: Option<&str>) -> Event {
        Event {
            id,
            start,
            end: start + minutes * M,
            all_day: false,
            title: "Team sync".into(),
            location: String::new(),
            link: link.map(str::to_string),
            show: crate::ics::Show::Busy,
        }
    }

    fn calendar(events: Vec<Event>) -> Calendar {
        let days: [u64; DAYS] =
            std::array::from_fn(|n| NINE - 9 * 60 * M + (n as u64) * 24 * 60 * M - BACK as u64 * 24 * 60 * M);
        let mut c = Calendar::default();
        c.on = true;
        c.read(Some(events), days, NINE - 60 * M);
        c
    }

    #[test]
    fn a_meeting_shows_from_30_minutes_before_then_now_with_join_while_it_runs() {
        let link = Some("https://example.zoom.us/j/1");
        let c = calendar(vec![event(1, NINE, 30, link)]);
        let at = |now: u64| meeting(&c, now).map(|m| (m.text(false), m.text(true), m.join));
        assert_eq!(at(NINE - 31 * M), None, "too far");
        assert_eq!(at(NINE - 30 * M), Some(("Team sync in 30 min".into(), "30 min".into(), false)));
        assert_eq!(at(NINE - 12 * M + 1), Some(("Team sync in 12 min".into(), "12 min".into(), false)), "rounded up");
        assert_eq!(at(NINE - 1), Some(("Team sync in 1 min".into(), "1 min".into(), false)));
        assert_eq!(at(NINE), Some(("Team sync now".into(), "now".into(), true)));
        assert_eq!(at(NINE + 30 * M), None, "over");
        // No link, nothing to join; a calendar turned off, nothing at all.
        let plain = calendar(vec![event(1, NINE, 30, None)]);
        assert_eq!(meeting(&plain, NINE).map(|m| m.join), Some(false));
        let mut off = c.clone();
        off.on = false;
        assert_eq!(meeting(&off, NINE), None);
    }

    #[test]
    fn the_next_one_soon_wins_over_one_that_runs_as_on_the_bands_card() {
        let c = calendar(vec![event(1, NINE, 60, None), event(2, NINE + 30 * M, 30, None)]);
        assert_eq!(meeting(&c, NINE + 10 * M).map(|m| (m.id, m.in_min)), Some((1, None)), "20 min off: the one on");
        assert_eq!(meeting(&c, NINE + 22 * M).map(|m| (m.id, m.in_min)), Some((2, Some(8))));
        // Past midnight, from 30 minutes before: the day's list ends at midnight.
        let midnight = NINE + 15 * 60 * M;
        let late = calendar(vec![event(4, midnight + 15 * M, 30, None)]);
        assert_eq!(meeting(&late, midnight - 5 * M).map(|m| m.in_min), Some(Some(20)));
        assert_eq!(meeting(&late, midnight - 16 * M), None);
        let all_day = Event { all_day: true, ..event(3, NINE, 60, None) };
        assert_eq!(meeting(&calendar(vec![all_day]), NINE + M), None, "an all-day entry is no meeting");
    }

    #[test]
    fn agents_are_the_tasks_that_run_and_that_need_you_in_every_workspace() {
        let mut m = Model::default();
        assert_eq!(m.agents(), Agents::default());
        for (title, state) in [("a", State::Running), ("b", State::Running), ("c", State::NeedsYou), ("d", State::Done)]
        {
            let add = Action::TaskAdd { title: title.into(), priority: 1, state, tab: None, assign: Assign::default() };
            m.update(add.sent_by(crate::model::Origin::Socket));
        }
        assert_eq!(m.agents(), Agents { working: 2, in_terminal: 0, needs_you: 1, ..Agents::default() });
    }

    #[test]
    fn the_agents_say_how_many_run_and_wait_or_that_there_are_none() {
        let both = Agents { working: 2, in_terminal: 0, needs_you: 1, ..Agents::default() };
        assert_eq!(both.text(false), "● 2 working · ● 1 needs you");
        assert_eq!(both.text(true), "● 2 ● 1");
        assert_eq!(both.parts(true), [("● 2".into(), Part::Working), ("● 1".into(), Part::NeedsYou)]);
        assert_eq!(
            Agents { working: 0, in_terminal: 0, needs_you: 3, ..Agents::default() }.text(false),
            "● 3 needs you"
        );
        let builds = Agents { background: 1, ..Agents::default() };
        assert_eq!(builds.text(true), "1 in background", "not No agents");
        assert_eq!(Agents::default().parts(false), [("No agents".into(), Part::None)]);
    }

    #[test]
    fn agents_in_a_terminal_are_named_apart_only_beside_a_tasks() {
        let split = Agents { working: 3, in_terminal: 1, needs_you: 1, ..Agents::default() };
        assert_eq!(split.text(false), "● 3 working · 1 in a terminal · ● 1 needs you");
        assert_eq!(split.parts(false)[1], ("1 in a terminal".into(), Part::Terminal));
        assert_eq!(split.text(true), "● 3 ● 1", "short: the total");
        let alone = Agents { working: 1, in_terminal: 1, needs_you: 0, ..Agents::default() };
        assert_eq!(alone.parts(false), [("● 1 working in a terminal".into(), Part::Terminal)]);
        assert_eq!(alone.text(true), "● 1");
    }

    const WIDE: Widths = Widths {
        awake_left: 0.,
        usage: 0.,
        cores: 0.,
        network: 0.,
        items: [0.; 5],
        built_in: false,
        folder: 200.,
        folder_name: 120.,
        meeting: 150.,
        meeting_short: 50.,
        agents: 180.,
        agents_short: 60.,
        limits: 0.,
        limits_figures: 0.,
        limits_fuller: 0.,
    };

    #[test]
    fn the_folder_shortens_first_then_the_meeting_then_the_agents() {
        let at = |room: f32| fit(room, WIDE).steps();
        assert_eq!(at(530.), 0, "all whole");
        assert_eq!(at(529.), 1, "the folder's name alone");
        // Its name is cut down to FOLDER_MIN before the meeting shortens.
        assert_eq!(at(FOLDER_MIN + 150. + 180.), 1);
        assert_eq!(at(FOLDER_MIN + 150. + 180. - 1.), 2, "then `12 min`");
        assert_eq!(at(FOLDER_MIN + 50. + 180.), 2);
        assert_eq!(at(FOLDER_MIN + 50. + 180. - 1.), 3, "then `● 2 ● 1`");
        assert_eq!(
            fit(0., WIDE),
            Fit {
                folder_name: true,
                meeting_short: true,
                agents_short: true,
                usage_hidden: false,
                items_hidden: 0,
                limits: LimitsForm::Bars,
                cores_hidden: false,
                network_hidden: false,
                awake_left_hidden: false
            }
        );
    }

    #[test]
    fn items_go_after_the_load_whole_and_the_last_first() {
        let w = Widths { usage: 100., items: [80., 90., 0., 0., 0.], ..WIDE };
        let at = |room: f32| fit(room, w);
        assert_eq!(at(800.), Fit::default());
        assert_eq!(at(799.), Fit { usage_hidden: true, ..Fit::default() });
        assert_eq!(at(699.), Fit { usage_hidden: true, items_hidden: 1, ..Fit::default() });
        assert_eq!(at(609.), Fit { usage_hidden: true, items_hidden: 2, ..Fit::default() });
        assert!(at(529.).folder_name && at(529.).items_hidden == 2, "then the folder");
        let ours = Widths { built_in: true, ..w };
        assert_eq!(fit(800., ours), Fit::default());
        assert_eq!(fit(799., ours), Fit { items_hidden: 1, ..Fit::default() }, "the built-in one before the load");
        assert_eq!(fit(699., ours), Fit { usage_hidden: true, items_hidden: 1, ..Fit::default() });
        let limited = Widths { limits: 100., limits_figures: 50., limits_fuller: 20., ..w };
        assert_eq!((fit(800., limited).limits, fit(800., limited).items_hidden), (LimitsForm::Bars, 0));
        assert_eq!((fit(620., limited).limits, fit(620., limited).items_hidden), (LimitsForm::Figures, 2));
    }

    #[test]
    fn a_segment_not_shown_takes_no_room() {
        let no_meeting = Widths { meeting: 0., meeting_short: 0., ..WIDE };
        assert_eq!(fit(380., no_meeting).steps(), 0);
        // A short name is not cut further: what is left goes to the others.
        let short = Widths { folder: 60., folder_name: 30., ..WIDE };
        assert_eq!(fit(30. + 150. + 180., short), Fit { folder_name: true, ..Fit::default() });
        assert_eq!(fit(1_000., Widths::default()), Fit::default());
    }

    #[test]
    fn the_macs_load_says_each_figure_read_and_colours_it_by_how_full() {
        let usage = Usage {
            cpu: Some(23),
            gpu: Some(8),
            memory: Some(61),
            disk: Some((412_300_000_000, 994_000_000_000)),
            ..Usage::default()
        };
        assert_eq!(usage.text(), "CPU 23% · GPU 8% · Mem 61% · 412 GB free");
        assert!(usage.parts().iter().all(|(_, load)| *load == Level::Calm));
        let busy = Usage {
            cpu: Some(85),
            memory: Some(95),
            disk: Some((40_000_000_000, 1_000_000_000_000)),
            ..Usage::default()
        };
        assert_eq!(busy.text(), "CPU 85% · Mem 95% · 40 GB free", "a GPU not read is left out");
        let loads: Vec<Level> = busy.parts().into_iter().map(|(_, load)| load).collect();
        assert_eq!(loads, [Level::Amber, Level::Red, Level::Red], "4% free is full");
        assert_eq!(Usage { disk: Some((0, 0)), ..Usage::default() }.parts()[0].1, Level::Red, "no size: full");
        let at = |free: u64| Usage { disk: Some((free, 1_000)), ..Usage::default() }.parts()[0].1;
        assert_eq!((at(151), at(150), at(51), at(50)), (Level::Calm, Level::Amber, Level::Amber, Level::Red));
        assert_eq!(Usage { disk: Some((u64::MAX, u64::MAX)), ..Usage::default() }.parts()[0].1, Level::Calm);
        assert_eq!(Usage::default().text(), "");
        let sized = Usage { memory: Some(95), ram: Some((34 << 30, 36 << 30)), ..Usage::default() };
        assert_eq!(sized.parts(), [("Mem 34.0/36 GB".to_string(), Level::Red)], "coloured by its share");
    }

    #[test]
    fn bytes_are_said_in_finders_units() {
        assert_eq!(bytes_text(7_450_000_000), "7.5 GB");
        assert_eq!(bytes_text(412_300_000_000), "412 GB");
        assert_eq!(bytes_text(1_234_000_000_000), "1.2 TB");
    }

    #[test]
    fn the_mem_hover_names_the_heaviest_spaces_by_their_largest_program() {
        let mut m = Model::default();
        for title in ["Fix the form", "Migrate", "Docs", "Idle"] {
            let add = Action::TaskAdd {
                title: title.into(),
                priority: 1,
                state: State::Running,
                tab: None,
                assign: Assign::default(),
            };
            m.update(add.sent_by(crate::model::Origin::Socket));
        }
        let ids: Vec<_> = m.tasks.list.iter().map(|task| task.id).collect();
        let gb = |n: f64| (n * 1e9) as u64;
        let procs = |list: &[(&str, f64)]| list.iter().map(|(name, n)| (name.to_string(), gb(*n))).collect::<Vec<_>>();
        let task = |n: usize| Owner::Task { id: ids[n] };
        let trees = [
            (task(0), procs(&[("claude", 0.4), ("tsc", 6.), ("tsc", 7.)])),
            // A space's terminal and agent add up, past the least as well: 2 × 60 MB.
            (task(1), procs(&[("claude", 0.06)])),
            (task(1), procs(&[("rustc", 0.06), ("zsh", 0.01)])),
            (task(2), procs(&[("node", 0.11)])),
            (task(3), procs(&[("zsh", 0.01)])),
        ];
        let heavy = heaviest(&trees, HEAVY);
        assert_eq!(
            m.heavy_lines(&heavy),
            ["Fix the form 13 GB · tsc ×2", "Migrate 0.1 GB · claude, rustc", "Docs 0.1 GB · node"],
            "the three heaviest; Idle under {HEAVY} bytes"
        );
        assert_eq!(heaviest(&trees[3..], HEAVY).len(), 1, "an idle shell is not named");
        assert_eq!(heaviest(&[], HEAVY), vec![]);
        // CPU, in millionths of the Mac's: 34.6% and 1%.
        let cpu = |list: &[(&str, u64)]| list.iter().map(|(name, n)| (name.to_string(), *n)).collect::<Vec<_>>();
        let trees = [
            (task(0), cpu(&[("tsc", 200_000), ("tsc", 100_000), ("node", 40_000), ("zsh", 6_000)])),
            (task(1), cpu(&[("claude", 10_000)])),
        ];
        assert_eq!(m.busy_lines(&heaviest(&trees, BUSY)), ["Fix the form 35% · tsc ×2, node"], "Migrate is idle");
        // Many small programs, none a tenth: the largest is named all the same.
        let many: Vec<_> = (0..16).map(|n| (format!("test-{n}"), 20_000 + n)).collect();
        assert_eq!(m.busy_lines(&heaviest(&[(task(0), many)], BUSY)), ["Fix the form 32% · test-15"]);
    }

    #[test]
    fn a_joined_tasks_agent_counts_toward_its_workspace_and_a_pane_toward_its_tab() {
        let mut m = Model::default();
        m.update(Action::Split { axis: crate::Axis::Right, kind: Kind::Terminal });
        let pane = m.focused.expect("a pane");
        let tab = m.tabs.iter().find(|t| Some(t.id) == m.tab_of(pane)).map(|t| t.space.clone());
        let session = Subject::Session { runner: "claude".into(), id: "s".into() };
        let holders = vec![(Holder::Pane(pane), 10), (Holder::Pane(9_999), 11), (Holder::Agent(session.clone()), 12)];
        let spaces = |m: &Model, holders| {
            m.holder_spaces(holders).into_iter().map(|root| (root.space, root.pid)).collect::<Vec<_>>()
        };
        assert_eq!(
            spaces(&m, holders),
            vec![(tab.clone().expect("its tab"), 10), (Owner::of(&session), 12)],
            "a pane gone since is left out"
        );
        // A task joined to the pane's workspace: its agent counts there too.
        let tab = tab.expect("its tab");
        let space = m.spaces.iter_mut().find(|space| space.of == tab).expect("the tab's space");
        space.joined.push(7);
        assert_eq!(spaces(&m, vec![(Holder::Agent(Subject::Task(7)), 13)]), vec![(tab, 13)]);
    }

    #[test]
    fn the_macs_load_is_left_out_before_anything_shortens() {
        let with = Widths { usage: 100., ..WIDE };
        assert_eq!(fit(630., with), Fit::default(), "all whole");
        assert_eq!(fit(629., with), Fit { usage_hidden: true, ..Fit::default() }, "the load goes first");
        assert_eq!(fit(529., with), Fit { usage_hidden: true, folder_name: true, ..Fit::default() });
        assert_eq!(fit(629., with).steps(), 1);
    }

    #[test]
    fn the_usage_limits_shorten_after_the_load_goes_and_never_go() {
        let with = Widths { usage: 100., limits: 200., limits_figures: 100., limits_fuller: 50., ..WIDE };
        assert_eq!(fit(830., with), Fit::default(), "all whole");
        let load = Fit { usage_hidden: true, ..Fit::default() };
        assert_eq!(fit(829., with), load, "the load goes first");
        assert_eq!(fit(729., with), Fit { limits: LimitsForm::Figures, ..load });
        assert_eq!(fit(629., with), Fit { limits: LimitsForm::Fuller, ..load });
        let folder = Fit { limits: LimitsForm::Fuller, folder_name: true, ..load };
        assert_eq!(fit(579., with), folder, "then the folder");
        assert_eq!(fit(0., with).steps(), 6);
    }

    #[test]
    fn the_cores_dots_go_before_the_loads_figures() {
        let with = Widths { cores: 60., usage: 100., ..WIDE };
        assert_eq!(fit(690., with), Fit::default(), "all whole");
        assert_eq!(fit(689., with), Fit { cores_hidden: true, ..Fit::default() });
        assert_eq!(fit(629., with), Fit { cores_hidden: true, usage_hidden: true, ..Fit::default() });
    }

    #[test]
    fn the_network_goes_after_the_cores_dots_and_before_the_rest_of_the_load() {
        let with = Widths { cores: 60., network: 90., usage: 100., ..WIDE };
        assert_eq!(fit(780., with), Fit::default(), "all whole");
        let cores = Fit { cores_hidden: true, ..Fit::default() };
        assert_eq!(fit(779., with), cores);
        assert_eq!(fit(719., with), Fit { network_hidden: true, ..cores });
        assert_eq!(fit(629., with), Fit { network_hidden: true, usage_hidden: true, ..cores });
    }

    #[test]
    fn the_network_is_said_both_ways_and_its_tasks_by_what_they_move() {
        let usage = |down, up| Usage { network: Some((down, up)), ..Usage::default() };
        assert_eq!(usage(1_240_000, 300_000).parts(), [("↓ 1.2 ↑ 0.3 MB/s".to_string(), Level::Calm)]);
        assert_eq!(usage(0, 240_000_000).text(), "↓ 0.0 ↑ 240 MB/s");
        let said = [0, 14_000, 994_999, 995_000, 9_940_000, 9_960_000].map(rate_text);
        assert_eq!(said, ["0 KB/s", "10 KB/s", "990 KB/s", "1.0 MB/s", "9.9 MB/s", "10 MB/s"]);
        let m = Model::default();
        let session = |id: &str| Owner::of(&Subject::Session { runner: "claude".into(), id: id.into() });
        let trees = [
            (session("a"), vec![("claude".to_string(), 1_400_000), ("node".to_string(), 200_000)]),
            (session("b"), vec![("claude".to_string(), MOVING - 1)]),
        ];
        let lines = m.moving_lines(&heaviest(&trees, MOVING));
        assert!(lines.len() == 1 && lines[0].ends_with(" 1.6 MB/s · claude, node"), "an idle one is not: {lines:?}");
    }

    #[test]
    fn the_time_left_beside_the_cup_goes_before_the_load() {
        let with = Widths { awake_left: 40., usage: 100., ..WIDE };
        assert_eq!(fit(670., with), Fit::default(), "all whole");
        assert_eq!(fit(669., with), Fit { awake_left_hidden: true, ..Fit::default() }, "the time left goes first");
        let both = Fit { awake_left_hidden: true, usage_hidden: true, ..Fit::default() };
        assert_eq!(fit(629., with), both, "then the load");
    }
}
