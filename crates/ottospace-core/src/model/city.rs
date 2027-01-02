//! The code city behind an empty place (`atlas`): which empty places are on
//! show, which folder each is the map of, and which files are lit. The shell reads the folders'
//! files and draws.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::PaneId;
use crate::activity::{FileAct, Pulse, Station};
use crate::city_shell;
use crate::glance::{Glance, Words};
use crate::layout::Axis;
use crate::model::city_card;
use crate::model::rail_review::Page;
use crate::model::spaces::Owner;
use crate::model::{Action, Effect, Model, Origin};
use crate::runner::{RunnerId, Support};
use crate::space::View;
use crate::talk::{self, Subject};
use crate::tasks::{Caller, TaskId};
use crate::transcript::{Event, Transcript};

/// A file an agent is at, as its call names it (the last two parts of its path), and the
/// identity colour of the agent's task.
#[derive(Clone, Debug, PartialEq)]
pub struct Lit<'a> {
    pub label: &'a str,
    pub colour: Option<u8>,
    /// Its call runs still. Ended, the file may be new: the shell reads the files again.
    pub running: bool,
    /// The checkout its agent works in: the city's own, or a worktree of its repository.
    pub from: &'a str,
}

/// An agent working now in the city's checkout: whose, its task's identity colour (none for a
/// session no task has), and the file it is at (`Activity::at`; none: a shell line, between calls).
#[derive(Clone, Debug, PartialEq)]
pub struct Agent<'a> {
    pub who: Who<'a>,
    pub colour: Option<u8>,
    pub at: Option<&'a str>,
    /// What its call does to that file (`Transcript::work`): the rows on its roof.
    pub work: Option<crate::transcript::Work>,
    /// At no file: the checkout's paths its running shell line names (`city_shell::paths`) or its search
    /// covers, files or folders, relative to it; the shell takes the first that is in the city.
    pub near: Vec<String>,
    /// The files it was last at, the newest first: at none of the city's, it stays at the first that is,
    /// its light low.
    pub last: Vec<&'a str>,
    /// A call of it runs now (for a session read from its file: a call it started has not ended).
    pub busy: bool,
    /// The sub-agents it runs now (a chat's `Agent`/`Task` calls not ended; none known for a
    /// session read from its file).
    pub subagents: usize,
    /// The station of the call it runs now: its icon at the agent's, as on the dial.
    pub station: Option<Station>,
    /// What that call does, if on files (none: not known).
    pub act: Option<FileAct>,
    /// What that call does to its file (`edits x.rs`), else as the sidebar says it (`talk::call_line` of a chat's `live_label`, a session's
    /// `Found::doing`); while it needs the person, what it asks: agent text, drawn only, never in the state.
    pub line: Option<String>,
    /// The lines its edit adds and removes, where `line` says that edit.
    pub edited: Option<(usize, usize)>,
    /// A session's, read from its file as a chat's while a city follows it (`follows`), caught up.
    pub followed: bool,
    /// The share of its context window used and its level, as the dial says it (none: not known).
    pub context: Option<(f32, crate::activity::Level)>,
    /// What it does between calls: thinks, talks, a message just sent to it (`Transcript::mood`).
    pub mood: Option<crate::transcript::Mood>,
    /// When the message its `Mood::Sent` shows was sent: a new one plays its ring again.
    pub sent_at: Option<u64>,
    /// The sub-agents it runs, each a small icon tied to it: a chat's with its newest call; a
    /// session read from its file, one at each file its sub-agents are at (`Found::sub_files`).
    pub subs: Vec<crate::transcript::SubAgent<'a>>,
    /// It needs the person, as `needs_you` counts it (its task under Needs you, not snoozed; a
    /// session no task has, its card's): drawn with its radar, over the file it was last at.
    pub needs: bool,
    /// Its turn is over and it needs nothing: dimmed, over the file it was last at.
    pub over: bool,
    /// The checkout it works in: the city's own, or a worktree of its repository (`city_dirs`).
    pub from: &'a str,
}

impl<'a> Agent<'a> {
    /// One that waits on the person (or whose turn is over): no call, mood or sub-agent, over the file it was last at.
    fn waiting(who: Who<'a>, colour: Option<u8>, last: Vec<&'a str>, line: Option<String>, from: &'a str) -> Self {
        Agent {
            who,
            colour,
            at: last.first().copied(),
            work: None,
            near: Vec::new(),
            last,
            busy: false,
            subagents: 0,
            station: None,
            act: None,
            line,
            edited: None,
            followed: false,
            context: None,
            mood: None,
            sent_at: None,
            subs: Vec::new(),
            needs: true,
            over: false,
            from,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Who<'a> {
    Task(TaskId),
    /// A session no task has, at work (a `claude` the user runs in a terminal): its runner's
    /// name, its id and its title, as read from its file (`SetSessions`).
    Session {
        runner: &'a str,
        id: &'a str,
        title: Option<&'a str>,
    },
    /// An agent CLI one of our terminal panes runs, known by its process alone (`PaneAgents`): no
    /// file of it read, so nothing of what it does; its runner's name.
    Pane {
        pane: PaneId,
        runner: &'a str,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct City<'a> {
    /// The checkout it is the map of.
    pub dir: &'a str,
    pub lit: Vec<Lit<'a>>,
    /// Its agents that work now, by task, then the sessions no task has: each floats over its
    /// file, or at the city's edge.
    pub agents: Vec<Agent<'a>>,
    /// Where the user turned, moved and zoomed its camera (the fitted view until they do).
    pub view: View,
    /// What its working agents read and searched lately, oldest first: the shell plays each once.
    pub glimpses: Vec<Glimpse>,
    /// Its checkout's change from its base (`review`): each changed file, by its path from the
    /// checkout's top, and its kind. Its buildings light by kind (a removed file has none), the
    /// rest dim to glass.
    pub changes: &'a [crate::review::File],
    /// The file a review list of its checkout on its tab has its cursor on: its beam.
    pub cursor: Option<&'a str>,
    /// The repository's open pull requests whose files are read, the newest first, `MAX_PRS` at most (`city_prs`):
    /// on its own folder alone.
    pub prs: Vec<&'a crate::prs::Pr>,
    /// Go-to's matches in its checkout (`city_goto`), by path from its top: lit while ⌘P lists them.
    pub goto: GotoLit<'a>,
}

/// How far the review of a change's files is, by path: whether the user ticked it, its change the same since,
/// and its open comments. Of those read or commented on alone.
pub type Reviewed = HashMap<String, (bool, usize)>;

/// The files go-to lights, best first (`GOTO_LIT` at most), and its highlighted row's, brighter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GotoLit<'a> {
    pub files: Vec<&'a str>,
    pub selected: Option<&'a str>,
}

/// The most agents whose turn is over a city draws: the newest tasks' that have a building there.
pub const MAX_OVER: usize = 4;

/// The most pull requests a city draws: more would hide it.
pub const MAX_PRS: usize = 24;

/// The most of go-to's matches a city lights: the rest are too far down the list to matter.
pub const GOTO_LIT: usize = 50;

/// A read or a search of an agent, as the city's places: `scope` the files or folders it covers
/// (a search's empty scope: the whole checkout), `found` the files a search's result names. Its
/// `id` is its task's and its call's: the same glimpse keeps it as more is known.
#[derive(Clone, Debug, PartialEq)]
pub struct Glimpse {
    pub id: String,
    pub search: bool,
    pub scope: Vec<String>,
    pub found: Vec<String>,
    pub colour: Option<u8>,
}

/// `glance` in the checkout `dir`; none for a read of no file there, or a search elsewhere (a
/// `cd` out of the checkout, or operands all outside it). A search with no operands covers where
/// it ran: the whole checkout, or the folder its `cd` went to. Its result is read from there.
fn glimpse(who: &str, colour: Option<u8>, glance: &Glance, dir: &str, from: &str) -> Option<Glimpse> {
    let mut base = from.to_string();
    let scope = match &glance.words {
        Words::Path(path) => vec![city_shell::path(path, dir, from)?],
        Words::Stage { cds, operands } => {
            for cd in cds {
                base = city_shell::path(cd, dir, &base)?;
            }
            let inside: Vec<String> = operands.iter().filter_map(|word| city_shell::path(word, dir, &base)).collect();
            if !operands.is_empty() && inside.is_empty() {
                return None;
            }
            if operands.is_empty() { vec![base.clone()] } else { inside }
        }
        Words::All => Vec::new(),
    };
    let scope: Vec<String> = scope.into_iter().filter(|path| !path.is_empty()).collect();
    if !glance.search && scope.is_empty() {
        return None;
    }
    let found = glance.found.iter().filter_map(|word| city_shell::path(word, dir, &base)).filter(|p| !p.is_empty());
    let (id, search) = (format!("{who}:{}", glance.id), glance.search);
    Some(Glimpse { id, search, scope, found: found.collect(), colour })
}

/// Where an agent at no one file stands, by `Agent::near`: the folders its own search covers (`rg x src`
/// too), else the paths its shell `line`, run in `from`, names.
fn stands_near(t: &Transcript, now: u64, line: Option<&str>, dir: &str, from: &str) -> Vec<String> {
    let search = t.own_glance(now).filter(|glance| glance.search);
    let scope = search.and_then(|glance| glimpse("", None, glance, dir, from)).map(|glimpse| glimpse.scope);
    let paths = || line.map(|line| crate::city_shell::paths_from(line, dir, from));
    scope.filter(|scope| !scope.is_empty()).or_else(paths).unwrap_or_default()
}

/// An agent's call in a line, on `station`: its own, never a sub-agent's (that is its icon's to say),
/// or how many it runs. One on a file says what it does there (`edits dialog.rs`), a moment past its end
/// too, and the lines an edit adds and removes. A shell's is its command (`gist::command`).
fn says(
    t: &Transcript,
    station: Option<Station>,
    subagents: usize,
    now: u64,
) -> (Option<String>, Option<(usize, usize)>) {
    let on_file = match station {
        Some(Station::Files) => t.on_file(false, now),
        None if subagents == 0 => t.on_file(true, now),
        _ => None,
    };
    if let Some((act, label, edited)) = on_file {
        let name = crate::records::directory_name(label).unwrap_or_default();
        return (talk::call_line(&format!("{} {name}", act.verb())), edited);
    }
    let command = |line: Option<&str>| talk::call_line(&crate::gist::command(line?));
    let own = t.own_call();
    let line = match station {
        Some(Station::Agents) | None if subagents > 0 => {
            Some(format!("{subagents} sub-agent{}", if subagents == 1 { "" } else { "s" }))
        }
        _ if subagents > 0 => own.and_then(|(_, label, line)| command(line).or_else(|| talk::call_line(label))),
        _ => command(own.and_then(|(.., line)| line)).or_else(|| t.live_label().and_then(talk::call_line)),
    };
    (line, None)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// Its place among the file's changes (`Patch::hunks`).
    pub row: u32,
    pub base: String,
    pub head: String,
}

/// A step of the city's camera, the user's pointer's (the shell translates it).
#[derive(Clone, Debug, PartialEq)]
pub enum CameraStep {
    Frame(View),
    Tour,
    Visit {
        caller: Caller,
        view: View,
        trail: Vec<(String, usize)>,
    },
    /// An agent's request to frame `path` in a city not yet the agents' to guide: an offer on it,
    /// which the user's `Tour` grants (the shell then plays it) and `Decline` ends.
    Ask {
        caller: Caller,
        path: String,
        trail: String,
    },
    Decline,
    Follow,
    Tracked {
        stamp: u64,
        view: Option<View>,
    },
    /// The shell's answer to `city_stop_due`: where its building is seen from; none: it has none, the camera stays.
    Stop {
        view: Option<View>,
    },
    /// Turned, in degrees (`View::orbited`).
    Orbit {
        yaw: f32,
        pitch: f32,
    },
    /// The point looked at moved over the plan, in plan units, and the picture slid up by `up`,
    /// a share of its height, as far as the place's picture, framed at `lower` (`Fit::lower`), goes.
    Pan {
        dx: f32,
        dz: f32,
        up: f32,
        lower: f32,
    },
    /// Nearer by `factor` (under 1: in, keeping `about`, a point in plan units from the city's middle,
    /// its height second; over 1: out, back to that middle).
    Zoom {
        factor: f32,
        about: [f32; 3],
    },
    /// To a waiting agent, its card's room beside it: not the user's own move, so a review's tour goes on.
    Card(View),
    /// A drag began: Esc puts the camera back to here (`Cancel`).
    Grab,
    /// The drag ended where it is.
    Let,
    Cancel,
    /// The fitted view again (a double click on the ground).
    Reset,
    /// One frame of a spin (the developer's timed turn): `SPIN_DEGREES` round, level.
    Spin,
}

/// A spin turns the camera once round, a frame a step, between a `Grab` and a `Cancel` (which
/// puts it back): `SPIN_STEPS` of `SPIN_DEGREES`, as a steady drag would.
pub const SPIN_STEPS: usize = 240;
pub const SPIN_DEGREES: f32 = 360. / SPIN_STEPS as f32;

/// Only the user's pointer moves a city's camera: a client's drag is refused.
pub(crate) const USERS_ALONE: &str = "only the user's pointer moves the city's camera";
pub(crate) const OPEN_USERS: &str = "only the user's click opens a file, a folder or a diff from the city";

/// Each place's camera (a tab, or an empty pane, showing a city), each checkout's last one used,
/// and the drag in flight with the view it started from.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cameras {
    /// By folder: the view last used in any place of the checkout. A place with no camera of its
    /// own starts from it; it is kept in the layout file (`layout.json`'s `cameras`).
    pub(crate) views: BTreeMap<String, View>,
    /// By place and the checkout it shows: its own, once the user moved it or another place of
    /// its checkout on show. Two places of one checkout (two panes) turn
    /// apart; a tab reused for another checkout starts afresh. Dropped with its tab or pane.
    places: BTreeMap<(At, String), View>,
    /// A drag in flight: its place and checkout, and both cameras before it (Esc puts both back).
    grab: Option<Grab>,
    follow: Option<Follow>,
    tour: Option<Tour>,
    /// The offer on each city: the first asked for, until the user answers it.
    asked: BTreeMap<At, Asked>,
    /// Where the user said not now, and when.
    declined: BTreeMap<At, u64>,
}

/// The city that follows a terminal, the terminal last followed (kept while a chat or a viewer has
/// the keyboard), and where it was when last framed (the shell's stamp).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Follow {
    at: At,
    terminal: Option<PaneId>,
    stamp: Option<u64>,
}

/// What an agent asked to show (`CameraStep::Ask`).
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub caller: Caller,
    pub path: String,
    pub trail: String,
}

/// The longest path and trail an agent may ask for, in bytes, and the most files of a trail.
pub const TOUR_PATH: usize = 1024;
pub const TOUR_TRAIL: usize = 4096;
pub const TOUR_STOPS: usize = 8;

/// How long a city makes no new offer once the user said not now, ms.
const DECLINED: u64 = 10 * 60_000;

#[derive(Clone, Debug, PartialEq)]
struct Tour {
    at: At,
    tab: u32,
    dir: String,
    from: View,
    trail: Vec<(String, usize)>,
    /// The user's tour of a review (`model/tour.rs`), not an agent's: none guides the city then.
    stop: Option<Stop>,
}

/// The stop of a review's tour the user went to, `n` from 0.
#[derive(Clone, Debug, PartialEq)]
struct Stop {
    of: super::tour::Of,
    n: usize,
    /// The shell answered (`CameraStep::Stop`).
    framed: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Grab {
    place: (At, String),
    from: View,
    folder_was: Option<View>,
    /// The review's tour the drag takes the camera from: Esc gives it back.
    tour: Option<Tour>,
}

/// An empty place on show: a tab with no pane (by its id), or an empty pane; or the side rail's code
/// panel, whose city is the tab's on show, whatever that holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum At {
    Tab(u32),
    Pane(PaneId),
    Rail,
    /// The Curtain: a listed repository's own city (`Model::curtain_city`), of the agents alone.
    Curtain,
}

/// A session's call's station, as its reader names it (a quiet one running sub-agents: `agents`).
fn station_of(s: &crate::sessions::Found) -> Option<Station> {
    s.station.as_deref().and_then(Station::named)
}

/// Its call as its Sessions row says it (`Found::doing`).
fn line_of(s: &crate::sessions::Found) -> Option<String> {
    s.doing().as_deref().and_then(talk::call_line)
}

/// The file a session at work is at: its label, while its station is files.
/// `cwd`, a folder at or below `dir`, relative to it ("": `dir` itself or not below it).
fn below(cwd: &str, dir: &str) -> String {
    let rest = cwd.strip_prefix(dir.trim_end_matches('/')).filter(|rest| rest.is_empty() || rest.starts_with('/'));
    rest.map(|rest| rest.trim_start_matches('/').to_string()).unwrap_or_default()
}

/// A session's sub-agents as read (`Found::sub_files`): one at each file they are at.
fn sub_files(s: &crate::sessions::Found) -> Vec<crate::transcript::SubAgent<'_>> {
    (s.sub_files.iter())
        .map(|label| crate::transcript::SubAgent {
            id: label,
            station: Some(Station::Files),
            act: None,
            at: Some(label.as_str()),
            work: None,
        })
        .collect()
}

fn file_of(s: &crate::sessions::Found) -> Option<&str> {
    s.label.as_deref().filter(|_| station_of(s) == Some(Station::Files))
}

impl Model {
    /// The empty places on show: the tab if it has no pane, else its empty panes and city panes; then the
    /// side rail's code backdrop.
    pub fn empty_places(&self) -> Vec<At> {
        // Over the panes, it is the one drawn.
        if self.code_here() {
            return vec![At::Rail];
        }
        let Some(tab) = self.tabs.get(self.active) else { return Vec::new() };
        let mut places: Vec<At> = match &self.layout {
            None => vec![At::Tab(tab.id)],
            Some(tree) => tree.leaves().into_iter().filter(|id| self.is_empty_pane(*id)).map(At::Pane).collect(),
        };
        places.extend(self.side_rail_code_frame().map(|_| At::Rail));
        places.extend(self.curtain_dir().map(|_| At::Curtain));
        places
    }

    /// An empty pane, or a city pane: either draws its tab's folder's city.
    fn is_empty_pane(&self, id: PaneId) -> bool {
        self.pane(id).is_some_and(|pane| matches!(pane.kind, crate::Kind::Empty | crate::Kind::City))
    }

    /// The tab on show shows a city pane (one kept behind in a stack does not count).
    pub(crate) fn city_pane_shown(&self) -> bool {
        self.shown_panes().into_iter().any(|id| self.pane(id).is_some_and(|pane| pane.kind == crate::Kind::City))
    }

    /// The tab on show draws its city in a pane: a city pane, or an empty one not offering a window
    /// nor too small for a city (`CitySmall`).
    fn city_shown(&self) -> bool {
        self.shown_panes().into_iter().any(|id| self.pane_draws_city(id))
    }

    fn pane_draws_city(&self, id: PaneId) -> bool {
        match self.pane(id).map(|pane| &pane.kind) {
            Some(crate::Kind::City) => true,
            Some(crate::Kind::Empty) => !self.offer_waits(id) && !self.city_small.contains(&id),
            _ => false,
        }
    }

    /// The empty panes the shell last said are too small for a city.
    pub fn city_small(&self) -> &[PaneId] {
        &self.city_small
    }

    /// The palette's Code City: a city pane of the checkout on show, beside the focused pane.
    pub(super) fn city_pane(&mut self, axis: Axis, effects: &mut Vec<Effect>) {
        if self
            .checkout_to_open(None, "No checkout on show: open one from Repos or ⌘P, then Code City", effects)
            .is_some()
        {
            self.open(crate::Kind::City, axis, None, effects);
        }
    }

    /// The folder an empty place is the map of, the nearest that has one: its pane's (an empty
    /// pane keeps none), its tab's (opened in a checkout, `open_repo`), its space's (a task's
    /// checkout, a workspace's default). Only a checkout listed in Repos. Home has none. The side rail's
    /// display is never left empty for want of one (`rail_kept`), and has the user's pick first (`rail_places`).
    pub fn empty_folder(&self, at: At) -> Option<&str> {
        if at == At::Curtain {
            return self.curtain_dir();
        }
        let own = self.own_folder(at);
        if at == At::Rail { self.rail_picked().or(own).or_else(|| self.rail_kept()) } else { own }
    }

    pub(super) fn own_folder(&self, at: At) -> Option<&str> {
        let tab_id = self.tab_at(at)?;
        self.tab_folder(self.tabs.iter().find(|tab| tab.id == tab_id)?)
    }

    /// The listed checkout `tab` is about.
    pub(super) fn tab_folder<'a>(&'a self, tab: &'a super::Tab) -> Option<&'a str> {
        let own = tab.folder.as_deref().filter(|path| self.repo_listed(path));
        own.or_else(|| match &tab.space {
            Owner::Task { id } => self.task_worktree(*id),
            Owner::Home => None,
            of => self.space_worktree(of),
        })
    }

    /// The city an empty place draws: the map of its folder. Lit: the files
    /// the agents are at now (`Activity::files`), each in its task's colour: in a task's space
    /// its tasks' (its own and those that joined it); elsewhere every task that works in that
    /// folder (`task_worktree`, as the Repos section's dots); everywhere, the sessions no task has.
    pub fn city_at(&self, at: At) -> Option<City<'_>> {
        let empty = match at {
            At::Tab(id) => self.tabs.iter().position(|tab| tab.id == id).is_some_and(|i| self.tree_at(i).is_none()),
            At::Pane(id) => self.is_empty_pane(id),
            At::Rail => self.code_open(),
            At::Curtain => self.curtain_dir().is_some(),
        };
        if !empty {
            return None;
        }
        self.city_of(at)
    }

    /// The city of pane `pane`'s folder, as an empty place would draw it, whatever the pane holds:
    /// for a test run's city under a terminal (`city_under`, `city_live_layer`).
    pub fn city_under(&self, pane: crate::PaneId) -> Option<City<'_>> {
        self.city_of(At::Pane(pane))
    }

    /// The main window's tab whose city is drawn behind its panes (`city_behind`): one with
    /// panes, a folder, and a pane that lets the city show (`see_through` under 1).
    /// None while the side rail's display shows its city: one on screen is enough.
    pub fn behind_tab(&self) -> Option<u32> {
        self.behind_but_for_rail().filter(|_| !self.rail_city_shown() && !self.code_here())
    }

    fn behind_but_for_rail(&self) -> Option<u32> {
        let tree = self.layout.as_ref()?;
        let tab = self.tabs.get(self.active)?.id;
        self.empty_folder(At::Tab(tab))?;
        // A city in a pane on show is the tab's city: none a second time behind. Under a light theme the city
        // is still dark: words over it would not be read.
        if self.city_shown() || self.theme_light() {
            return None;
        }
        tree.leaves().into_iter().any(|id| self.see_through(id) < 1.).then_some(tab)
    }

    /// Whether the side rail's display shows its city, whole or as the files' map, no app's window over it.
    fn rail_city_shown(&self) -> bool {
        self.side_rail_code_seen() && matches!(self.rail_page(), Some(Page::City | Page::Files { map: true }))
    }

    /// The opacity a pane's kind asks for over a city: a terminal's, an explorer's, a viewer's and a
    /// conversation's as set, every other 1 (an app pane is another app's window: nothing of ours is under it).
    fn see_through(&self, id: PaneId) -> f32 {
        match self.pane(id).map(|pane| &pane.kind) {
            Some(
                crate::Kind::Terminal
                | crate::Kind::Explorer { .. }
                | crate::Kind::File { .. }
                | crate::Kind::Conversation { .. }
                // A routine's report: one in its stylesheet (`routines::REPORT_CSS`) is drawn clear.
                | crate::Kind::Page { page: crate::model::web::Page::Report { .. } },
            ) => self.opacity,
            _ => 1.,
        }
    }

    /// The city behind the main window's tab's panes, as its empty tab would draw it, and where.
    pub fn city_behind(&self) -> Option<(At, City<'_>)> {
        let at = At::Tab(self.behind_tab()?);
        Some((at, self.city_of(at)?))
    }

    /// The panes of the tab whose city is behind them that let it show, with their opacity.
    pub fn see_through_panes(&self) -> Vec<(PaneId, f32)> {
        let Some(tree) = self.behind_tab().and_then(|_| self.layout.as_ref()) else { return Vec::new() };
        tree.leaves().into_iter().map(|id| (id, self.see_through(id))).filter(|(_, o)| *o < 1.).collect()
    }

    /// How opaque pane `id`'s background is: under 1 only over the city behind its tab.
    pub fn pane_opacity(&self, id: PaneId) -> f32 {
        let behind = self.behind_tab().is_some_and(|tab| self.tab_of(id) == Some(tab));
        if behind { self.see_through(id) } else { 1. }
    }

    /// The task whose space `at`'s tab is in, if one's.
    pub(super) fn city_task(&self, at: At) -> Option<TaskId> {
        let tab = self.tab_at(at).and_then(|id| self.tabs.iter().find(|tab| tab.id == id))?;
        // A city picked, or kept from another workspace, is not this one's task's.
        self.own_folder(at).filter(|own| self.empty_folder(at) == Some(*own)).and(tab.space.task())
    }

    /// The checkouts whose agents `at`'s city of `dir` shows: `dir`, and on a repository's own folder each of
    /// its worktrees too (a file there is a building here by its name). A task's space: `dir` alone.
    fn city_dirs<'a>(&'a self, at: At, dir: &'a str) -> Vec<&'a str> {
        let repo = self.repos.iter().find(|repo| repo.path == dir).filter(|_| self.city_task(at).is_none());
        repo.map_or_else(|| vec![dir], |repo| super::worktrees::paths(repo).collect())
    }

    pub(super) fn city_of(&self, at: At) -> Option<City<'_>> {
        Some(self.city_in(at, self.empty_folder(at)?))
    }

    /// The city of `dir`, as `at` would draw it.
    pub fn city_in<'a>(&'a self, at: At, dir: &'a str) -> City<'a> {
        let own = self.city_task(at);
        let dirs = self.city_dirs(at, dir);
        // A task's space: its own task, and those that joined it working in this checkout (one
        // may name another, `tidy >web`); elsewhere, every task of `dirs`.
        let members = own.map(|id| self.members(&Owner::Task { id }));
        // The checkout a task of this city works in; none for another's.
        let works = |task: TaskId| {
            let from = self.task_worktree(task).filter(|from| dirs.contains(from));
            match &members {
                Some(_) if Some(task) == own => Some(self.task_worktree(task).unwrap_or(dir)),
                Some(members) => from.filter(|_| members.contains(&task)),
                None => from,
            }
        };
        let chats = self.chats.iter().filter_map(|chat| {
            let task = chat.subject.task()?;
            // Never a call's member: it is on no city, as on no list.
            Some((task, self.tasks.live(task)?.colour, &chat.transcript, works(task)?))
        });
        let chats: Vec<_> = chats.collect();
        let now = self.now;
        let lit = (chats.iter()).flat_map(|(_, colour, transcript, from)| {
            let held = transcript.files_held(now).into_iter();
            held.map(move |(label, running)| Lit { label, colour: *colour, running, from })
        });
        let working = chats.iter().filter(|(.., transcript, _)| transcript.pulse() == Pulse::Running);
        let mut tasks: Vec<(TaskId, Agent)> = (working)
            .map(|(task, colour, transcript, from)| {
                let subs = transcript.sub_agents(now);
                let (at, shell, station, act) = if subs.is_empty() {
                    (
                        transcript.file_at(),
                        transcript.shell_line(),
                        transcript.calling_station(),
                        transcript.calling_act(),
                    )
                } else {
                    // Its sub-agents' calls are their own icons': it goes by its own alone.
                    let own = transcript.own_call();
                    let at = own.filter(|(station, ..)| *station == Station::Files).map(|(_, label, _)| label);
                    (at, own.and_then(|(.., shell)| shell), own.map(|(station, ..)| station), transcript.own_act())
                };
                let near = stands_near(transcript, now, shell.filter(|_| at.is_none()), from, "");
                // At no file and no path named: over the file it just left, a while (not while sub-agents run).
                let held = transcript.file_held(now).filter(|_| near.is_empty() && subs.is_empty());
                let at = at.or(held);
                let work = at.and_then(|at| transcript.work(at, now, |by| subs.is_empty() || by.is_none()));
                let (busy, subagents) = (transcript.calling(), subs.len());
                let (line, edited) = says(transcript, station, subagents, now);
                let who = Who::Task(*task);
                let (context, mood, followed) = (transcript.context_used(), transcript.mood(now), false);
                (
                    *task,
                    Agent {
                        who,
                        colour: *colour,
                        at,
                        work,
                        near,
                        last: transcript.files_last(),
                        busy,
                        subagents,
                        station,
                        act,
                        line,
                        edited,
                        followed,
                        context,
                        mood,
                        sent_at: transcript.sent_at(),
                        subs,
                        needs: false,
                        over: false,
                        from,
                    },
                )
            })
            .collect();
        // A task whose agent runs in a terminal has no
        // live chat: its session at work (its file read, as a terminal's is) stands for it. A live
        // chat decides for its own task (idle or asking: no badge, though its file was just written).
        // The sessions drawn here (by a task, or as one no task has): a pane's agent that is one of
        // them shows by it, not twice.
        // Each with the checkout it works in.
        let mut drawn: Vec<(&crate::sessions::Found, &str)> = Vec::new();
        let in_terminal = (self.at_work.iter()).filter_map(|s| {
            let task = self.tasks.adopter(&s.runner, &s.id).filter(|task| task.member_of.is_none())?;
            let from = works(task.id)?;
            let chatted = self.chat(&Subject::Task(task.id)).is_some_and(|chat| chat.transcript.live);
            (!chatted).then(|| (task.id, self.session_agent(s, Who::Task(task.id), task.colour, from), s))
        });
        let in_terminal: Vec<(TaskId, Agent)> = (in_terminal.collect::<Vec<_>>().into_iter())
            .map(|(task, agent, s)| {
                drawn.push((s, agent.from));
                (task, agent)
            })
            .collect();
        tasks.extend(in_terminal);
        // Those that need the person, as `needs_you` counts them: a task of this checkout under
        // Needs you, not snoozed, drawn at work or not, over the file it was last at.
        let waiting: Vec<(TaskId, Agent)> = (self.tasks.list.iter())
            // Few wait: asked first, as where a task works looks through every checkout.
            .filter(|t| self.task_waits(t.id) && !tasks.iter().any(|(id, _)| *id == t.id))
            .filter_map(|t| {
                let from = works(t.id)?;
                Some((t.id, Agent::waiting(Who::Task(t.id), t.colour, self.task_files_last(t.id), None, from)))
            })
            .collect();
        tasks.extend(waiting);
        for (task, agent) in &mut tasks {
            agent.needs = self.task_waits(*task);
            if agent.needs {
                (agent.line, agent.edited) = (self.task_asks(*task), None);
            }
        }
        // Those whose turn is over and that need nothing: where each left its work.
        let left = chats.iter().filter_map(|(task, colour, transcript, from)| {
            use crate::tasks::Group;
            let group = self.tasks.live(*task)?.group();
            let over = matches!(group, Some(Group::Running | Group::Sleeping | Group::Done)) && !self.snoozed(*task);
            let files = transcript.files_left();
            let stays = over && !files.is_empty() && !tasks.iter().any(|(id, _)| id == task);
            let agent = || Agent::waiting(Who::Task(*task), *colour, files, None, from);
            stays.then(|| (*task, Agent { at: None, needs: false, over: true, ..agent() }))
        });
        let left: Vec<(TaskId, Agent)> = left.collect();
        tasks.extend(left);
        tasks.sort_by_key(|(task, _)| *task);
        // A session no task has, at work in this checkout (as its Repos dot says), a task's space
        // too; or one whose card needs the person, at work or not.
        let cards = self.sessions_waiting();
        let needs = |s: &crate::sessions::Found| cards.iter().any(|(runner, id)| (runner, id) == (&s.runner, &s.id));
        let here = |s: &crate::sessions::Found| dirs.iter().find(|from| **from == s.repo).copied();
        let own_way = |s: &crate::sessions::Found| here(s).filter(|_| !self.tasks.adopted(&s.runner, &s.id));
        let free: Vec<(&crate::sessions::Found, &str)> =
            (self.at_work.iter()).filter_map(|s| Some((s, own_way(s)?))).collect();
        let waits: Vec<(&crate::sessions::Found, &str)> = (self.found.iter())
            .filter(|s| needs(s) && !free.iter().any(|(f, _)| (&f.runner, &f.id) == (&s.runner, &s.id)))
            .filter_map(|s| Some((s, own_way(s)?)))
            .collect();
        drawn.extend(free.iter().copied());
        let at_work = free.into_iter().map(|(s, from)| {
            let who = Who::Session { runner: &s.runner, id: &s.id, title: s.title.as_deref() };
            let agent = self.session_agent(s, who, None, from);
            match needs(s) {
                true => Agent { needs: true, line: self.session_asks(s), edited: None, ..agent },
                false => agent,
            }
        });
        let waiting = waits.iter().map(|(s, from)| {
            let who = Who::Session { runner: &s.runner, id: &s.id, title: s.title.as_deref() };
            Agent::waiting(who, None, self.session_files_last(s), self.session_asks(s), from)
        });
        let sessions = at_work.chain(waiting);
        // An agent CLI in one of our panes, working in this checkout, no session of it on show
        // here: by its process alone (no setting needed), hovering. A task's space: its own panes.
        // Drawn: the session its pane runs (`in_panes`); its session not known, one of its runner
        // in its folder. Another session in the same folder hides no known pane's.
        let shown = |p: &crate::sessions::PaneAgent| match self.in_panes.iter().find(|at| at.pane == p.pane) {
            // A session that waits is drawn by its task or itself.
            Some(at) => {
                // Nor a call's member's.
                let member = |t: &crate::tasks::Task| t.session.as_ref().is_some_and(|link| link.id == at.id);
                drawn.iter().chain(&waits).any(|(s, _)| s.id == at.id)
                    || cards.iter().any(|(_, id)| *id == at.id)
                    || self.tasks.members.iter().any(member)
            }
            None => drawn.iter().chain(&waits).any(|(s, _)| s.runner == p.runner && s.cwd == p.cwd),
        };
        // In one of these checkouts, not another listed below it.
        let inside = |cwd: &str| self.checkout_at(cwd).filter(|from| dirs.contains(from));
        let mine = |pane: PaneId| match own {
            None => true,
            Some(task) => self
                .tab_of(pane)
                .and_then(|id| self.tabs.iter().find(|tab| tab.id == id))
                .is_some_and(|tab| tab.space == Owner::Task { id: task }),
        };
        let in_panes = (self.pane_agents.iter())
            .filter(|p| mine(p.pane) && !shown(p) && self.pane(p.pane).is_some())
            .filter_map(|p| Some((p, inside(&p.cwd)?)))
            .map(|(p, from)| Agent {
                who: Who::Pane { pane: p.pane, runner: &p.runner },
                colour: None,
                at: None,
                work: None,
                near: Vec::new(),
                last: Vec::new(),
                busy: false,
                subagents: 0,
                station: None,
                act: None,
                line: None,
                edited: None,
                followed: false,
                context: None,
                mood: None,
                sent_at: None,
                subs: Vec::new(),
                needs: false,
                over: false,
                from,
            });
        let mut agents: Vec<Agent> =
            tasks.into_iter().map(|(_, agent)| agent).chain(sessions).chain(in_panes).collect();
        // On the Curtain, for anyone passing: those at work or waiting, never what they do or ask.
        if at == At::Curtain {
            // Nor one at its prompt in its pane, its last turn over.
            let quiet = |at: &crate::sessions::InPane| at.needs(self.now, crate::sessions::QUIET_MS).is_some();
            let idle = |who: Who| match who {
                Who::Pane { pane, .. } => self.in_panes.iter().any(|at| at.pane == pane && quiet(at)),
                _ => false,
            };
            // One between turns that goes on by itself stays, dimmed; a done one goes.
            let waiting = |who: Who| match who {
                Who::Task(id) => self.tasks.live(id).is_some_and(|t| t.group() == Some(crate::tasks::Group::Running)),
                _ => false,
            };
            agents.retain(|agent| (!agent.over || waiting(agent.who)) && !idle(agent.who));
            agents.iter_mut().for_each(|agent| (agent.line, agent.edited) = (None, None));
        }
        // A session's files are lit too, in its task's colour if a task has it, else in none: as a
        // chat's while a city follows its file (held a while), else the one it was last read at.
        let colour_of = |s: &crate::sessions::Found| self.tasks.adopter(&s.runner, &s.id).and_then(|task| task.colour);
        let lit = lit.chain(drawn.iter().flat_map(|&(s, from)| {
            let colour = colour_of(s);
            let held: Vec<Lit> = match self.followed(s) {
                Some(t) => {
                    t.files_held(now).into_iter().map(|(label, running)| Lit { label, colour, running, from }).collect()
                }
                None => file_of(s).map(|label| Lit { label, colour, running: true, from }).into_iter().collect(),
            };
            held
        }));
        // Its sub-agents' files too, in its colour: they may work in another worktree of the
        // repository, whose file a building here has by name (the last two parts of its path).
        let subs = drawn.iter().flat_map(|&(s, from)| {
            let colour = colour_of(s);
            s.sub_files.iter().map(move |label| Lit { label, colour, running: true, from })
        });
        let lit = lit.chain(subs);
        let view = self.city_view(at);
        // A followed session's reads and searches too, keyed by its runner and id.
        let followed = drawn.iter().filter_map(|&(s, from)| {
            let t = self.followed(s).filter(|t| t.pulse() == Pulse::Running)?;
            Some((format!("{}:{}", s.runner, s.id), colour_of(s), t, from, below(&s.cwd, from)))
        });
        let working = chats.iter().filter(|(.., transcript, _)| transcript.pulse() == Pulse::Running);
        let working = working
            .map(|(task, colour, transcript, from)| (task.to_string(), *colour, *transcript, *from, String::new()));
        let glimpses = (working.chain(followed))
            .flat_map(|(who, colour, transcript, from, below)| {
                let glances = transcript.glances.iter();
                glances.filter_map(|glance| glimpse(&who, colour, glance, from, &below)).collect::<Vec<_>>()
            })
            .collect();
        let (changes, cursor) = self.city_changes(at, dir);
        let goto = self.goto_lit(dir);
        let prs = self.city_prs(at, dir);
        City { dir, lit: lit.collect(), agents, view, glimpses, changes, cursor, prs, goto }
    }

    /// The checkout whose files go-to lists: its city is lit and not dimmed.
    pub fn goto_folder(&self) -> Option<&str> {
        let goto = self.palette.as_ref()?.goto.as_ref()?;
        goto.drill.as_ref()?.row.folder.as_deref()
    }

    /// Whether go-to lists the files of a checkout whose city is on show (the palette's): then
    /// nothing dims it.
    pub fn goto_over_city(&self) -> bool {
        let Some(folder) = self.goto_folder() else { return false };
        let behind = self.behind_tab().map(At::Tab);
        let places = self.empty_places().into_iter().filter(|at| *at != At::Rail).chain(behind);
        places.into_iter().any(|at| self.empty_folder(at) == Some(folder))
    }

    /// Go-to's matches in `dir`'s files, if it lists them and something is typed.
    fn goto_lit(&self, dir: &str) -> GotoLit<'_> {
        let Some(palette) = self.palette.as_ref().filter(|_| self.goto_folder() == Some(dir)) else {
            return GotoLit::default();
        };
        let Some(goto) = palette.goto.as_ref().filter(|_| !palette.query.text().is_empty()) else {
            return GotoLit::default();
        };
        let files = goto.rows.iter().take(GOTO_LIT).map(|row| row.path.as_str()).collect();
        GotoLit { files, selected: goto.rows.get(palette.selected).map(|row| row.path.as_str()) }
    }

    /// A session's agent on the city of `dir`: as a chat's from its file's transcript while a
    /// city follows it (`follows`), else from its last reading (`Found`).
    pub(super) fn session_agent<'a>(
        &'a self,
        s: &'a crate::sessions::Found,
        who: Who<'a>,
        colour: Option<u8>,
        dir: &'a str,
    ) -> Agent<'a> {
        let (busy, subagents) = (s.station.is_some(), s.subagents);
        let Some(t) = self.followed(s) else {
            let (station, line) = (station_of(s), line_of(s));
            let (followed, context, mood) = (false, None, None);
            let at = file_of(s);
            return Agent {
                who,
                colour,
                at,
                work: None,
                near: Vec::new(),
                last: Vec::new(),
                busy,
                subagents,
                station,
                act: None,
                line,
                edited: None,
                followed,
                context,
                mood,
                sent_at: None,
                subs: sub_files(s),
                needs: false,
                over: false,
                from: dir,
            };
        };
        let at = t.file_at();
        let from = below(&s.cwd, dir);
        let near = stands_near(t, self.now, t.shell_line().filter(|_| at.is_none()), dir, &from);
        // At no file and no path named: over the file it just left, a while.
        let at = at.or_else(|| t.file_held(self.now).filter(|_| near.is_empty()));
        // Its file, read as it is written, says what runs now: an older reading of it does not.
        let (busy, subagents) = (busy || t.calling(), subagents.max(t.subagents()));
        let station = t.calling_station();
        let (line, edited) = says(t, station, subagents, self.now);
        // Its file says when it writes, not whether its runner works: no thinking from that alone.
        let mood = t.mood(self.now).filter(|mood| *mood != crate::transcript::Mood::Thinking);
        let (context, sent_at) = (t.context_used(), t.sent_at());
        // A session's file says nothing of its sub-agents' calls (theirs are files of their own):
        // one at each file they are at, as last read.
        let subs = sub_files(s);
        let needs = false;
        Agent {
            who,
            colour,
            at,
            work: at.and_then(|at| t.work(at, self.now, |_| true)),
            near,
            last: t.files_last(),
            busy,
            subagents,
            station,
            act: t.calling_act(),
            line,
            edited,
            followed: true,
            context,
            mood,
            sent_at,
            subs,
            needs,
            over: false,
            from: dir,
        }
    }

    /// What task `id` asks of the person, in a line: its conversation's open card's question or call, else
    /// what its last reply needs (`needs_line`). None where neither is known.
    fn task_asks(&self, id: TaskId) -> Option<String> {
        let card = self.chat(&Subject::Task(id)).and_then(|chat| chat.transcript.cards.front());
        let asks = card.map(|card| self.question_shown(id).map_or_else(|| card.wants(), String::from));
        let asks = asks.or_else(|| self.needs_line(id).map(String::from));
        talk::call_line(&asks.or_else(|| self.session_asks(self.task_session(self.tasks.live(id)?)?))?)
    }

    /// The question on show on task `id`'s open card, whole, as its agent wrote it (markdown).
    pub fn question_shown(&self, id: TaskId) -> Option<&str> {
        let form = self.chat(&Subject::Task(id))?.transcript.cards.front()?.ask.as_ref()?;
        let last = form.questions.len().checked_sub(1)?;
        Some(form.questions[form.cursor.0.min(last)].question.text())
    }

    /// Why a session waits on the person: its file keeps no question.
    fn session_asks(&self, s: &crate::sessions::Found) -> Option<String> {
        self.waiting(&s.runner, &s.id).map(|(_, why)| why.label().to_string())
    }

    /// The files task `id`'s agent was last at: its chat's, else its session's.
    fn task_files_last(&self, id: TaskId) -> Vec<&str> {
        let chat = self.chat(&Subject::Task(id)).map(|chat| chat.transcript.files_last());
        chat.filter(|files| !files.is_empty()).unwrap_or_else(|| {
            self.tasks.live(id).and_then(|t| self.task_session(t)).map_or_else(Vec::new, |s| self.session_files_last(s))
        })
    }

    /// The files a session's agent was last at: followed, its transcript's; else as last read.
    fn session_files_last<'a>(&'a self, s: &'a crate::sessions::Found) -> Vec<&'a str> {
        self.followed(s).map_or_else(|| file_of(s).into_iter().collect(), Transcript::files_last)
    }

    /// Whether task `id` waits on the person, as `needs_you` counts it: under Needs you, not snoozed.
    fn task_waits(&self, id: TaskId) -> bool {
        !self.snoozed(id) && self.tasks.live(id).is_some_and(|t| t.group() == Some(crate::tasks::Group::NeedsYou))
    }

    /// The sessions that wait on the person: a card that needs you, or one its task under Needs
    /// you has. Each runner and id.
    fn sessions_waiting(&self) -> Vec<(String, String)> {
        let cards = self.session_cards().into_iter().filter(|card| card.state == crate::sessions::CardState::NeedsYou);
        // From the few tasks that wait, not every session found: each would search every task, on
        // each frame a city draws.
        let tasks = self.tasks.list.iter().filter_map(|t| {
            if t.group() != Some(crate::tasks::Group::NeedsYou) || self.snoozed(t.id) {
                return None;
            }
            let s = self.task_session(t)?;
            // Two tasks may name one session: it is the first's.
            let owner = self.tasks.adopter(&s.runner, &s.id)?;
            (owner.id == t.id).then(|| (s.runner.clone(), s.id.clone()))
        });
        cards.map(|card| (card.row.runner, card.row.id)).chain(tasks).collect()
    }

    /// The transcript of a session's file a city follows, once read to its end (`CaughtUp`):
    /// until then its history is coming in, and its last reading stands for it.
    fn followed(&self, s: &crate::sessions::Found) -> Option<&Transcript> {
        self.follows.get(&(s.runner.clone(), s.id.clone())).filter(|t| t.caught_up)
    }

    /// The sessions the code cities on show follow by their files, so they show as chats do:
    /// each at work (or waiting on the person) in a checkout whose agents a city on show has (`city_dirs`), no task's or a task's whose agent runs in
    /// a terminal (a live chat is its own), its runner one whose files are watched. Its runner,
    /// id and folder, for the shell's readers (`Action::SessionEvents`).
    pub fn city_follows(&self) -> Vec<(RunnerId, String, String)> {
        let shown = self.empty_places().into_iter().chain(self.behind_tab().map(At::Tab));
        let dirs: Vec<&str> =
            shown.filter_map(|at| Some(self.city_dirs(at, self.empty_folder(at)?))).flatten().collect();
        let live = |s: &crate::sessions::Found| {
            let task = self.tasks.adopter(&s.runner, &s.id);
            task.is_some_and(|task| self.chat(&Subject::Task(task.id)).is_some_and(|chat| chat.transcript.live))
        };
        // One that waits on the person too: its file says where it was last.
        let waiting = self.sessions_waiting();
        let waits = (self.found.iter()).filter(|s| {
            waiting.iter().any(|(runner, id)| (runner, id) == (&s.runner, &s.id))
                && !self.at_work.iter().any(|w| (&w.runner, &w.id) == (&s.runner, &s.id))
        });
        (self.at_work.iter().chain(waits))
            .filter(|s| dirs.contains(&s.repo.as_str()) && !live(s))
            .filter_map(|s| {
                let runner = RunnerId::named(&s.runner).filter(|r| r.spec().attach.watch == Support::Yes)?;
                Some((runner, s.id.clone(), s.cwd.clone()))
            })
            .collect()
    }

    /// A followed session's file said `events` at `at`: into its transcript, its turn running
    /// while the session is at work. One followed no more (`session_follows`) is dropped.
    pub(super) fn follow_events(&mut self, runner: String, id: String, events: Vec<Event>, at: u64) {
        let key = (runner, id);
        if !self.follows_wanted().contains(&key) {
            return;
        }
        let made = &mut self.records;
        let transcript = self.follows.entry(key).or_insert_with(|| {
            *made += 1;
            Transcript::followed(*made)
        });
        for event in events {
            transcript.fold(event, at);
        }
        self.follows_working();
    }

    /// The sessions followed by their files: the cities on show's, and the kept Terminal-view
    /// conversations' (`talks_kept_read`). Runner, id and folder, once each.
    pub fn session_follows(&self) -> Vec<(RunnerId, String, String)> {
        let kept = self.talks_kept_read().into_iter().map(|(_, runner, id, cwd)| (runner, id, cwd));
        let mut all = self.city_follows();
        for follow in kept {
            if !all.iter().any(|(r, id, _)| (r, id) == (&follow.0, &follow.1)) {
                all.push(follow);
            }
        }
        all
    }

    /// The sessions followed by their files, by runner and id.
    fn follows_wanted(&self) -> Vec<(String, String)> {
        self.session_follows().into_iter().map(|(r, id, _)| (r.name().to_string(), id)).collect()
    }

    /// Each followed session's turn runs while it is at work (`Found::works`), as last read; one
    /// followed no more is forgotten (its city closed, its pane shown, or it stopped).
    pub(crate) fn follows_working(&mut self) {
        let wanted = self.follows_wanted();
        self.follows.retain(|key, _| wanted.contains(key));
        let (at_work, now) = (&self.at_work, self.now);
        for ((runner, id), transcript) in &mut self.follows {
            let works = at_work.iter().any(|s| s.runner == *runner && s.id == *id);
            transcript.set_working(works, now);
        }
    }

    /// What a click on an agent's icon over the city at `at` does: the user's own opens the
    /// card of one that waits there (`cards`: the shell can draw one), else goes to its task (as its
    /// row does), or opens a session's conversation (as its row does); a client's click, a task gone, or
    /// an agent known by its pane alone, nothing.
    pub fn city_agent_click(&self, at: At, cards: bool, who: Who, origin: Origin) -> Option<Action> {
        if origin != Origin::User {
            return None;
        }
        match who {
            Who::Task(task) if cards && self.city_asks(at, task) => {
                Some(Action::CityCard { step: city_card::CardStep::Open { at, task } })
            }
            Who::Task(task) => self.tasks.live(task).is_some().then_some(Action::TaskGo { id: Some(task) }),
            // A session no task has: its read-only conversation, as its row opens it.
            Who::Session { runner, id, .. } => {
                Some(Action::SessionOpen { runner: runner.to_string(), id: id.to_string() })
            }
            Who::Pane { .. } => None,
        }
    }

    pub fn dedicated_city(&self, at: At) -> bool {
        matches!(at, At::Pane(id) if self.pane(id).is_some_and(|p| p.kind == crate::Kind::City))
    }

    pub fn tour(&self, at: At) -> Option<&[(String, usize)]> {
        self.tour_on(at).filter(|tour| tour.stop.is_none()).map(|tour| &tour.trail[..])
    }

    /// The tour that has the camera at `at`: an agent's, or a review's.
    fn tour_on(&self, at: At) -> Option<&Tour> {
        let tour = self.cameras.tour.as_ref()?;
        // The rail's city is every tab's of that checkout.
        let there = at == At::Rail || self.tab_at(at)? == tour.tab;
        (tour.at == at && there && self.empty_folder(at)? == tour.dir).then_some(tour)
    }

    /// The stop of a review's tour marked in the city at `at`: its number, from 1, and its file.
    pub fn city_stop(&self, at: At) -> Option<(usize, &str)> {
        let stop = self.tour_on(at)?.stop.as_ref()?;
        let tour = self.tour_at(&stop.of)?;
        // A client's step moves no camera: its stop is not the one marked.
        (tour.at == Some(stop.n)).then_some((stop.n + 1, &tour.stops.get(stop.n)?.file))
    }

    /// The city on show whose camera is to go to a stop's file: until the shell says from where (`CameraStep::Stop`).
    pub fn city_stop_due(&self) -> Option<(At, &str)> {
        let at = self.cameras.tour.as_ref().filter(|tour| tour.stop.as_ref().is_some_and(|s| !s.framed))?.at;
        let (_, file) = self.city_stop(at).filter(|_| self.empty_places().contains(&at))?;
        Some((at, file))
    }

    /// The user went to stop `n` of review `list`'s tour of the checkout at `root`: the city of it on show goes
    /// along. The one it is in already, else a city pane, else the first.
    pub(super) fn city_stop_at(&mut self, list: PaneId, root: &str, n: usize, effects: &mut Vec<Effect>) {
        let of = |at: &At| {
            // A pane too small draws none, a city pane neither; the rail's may be under an app.
            let draws = match at {
                At::Pane(id) => self.pane_draws_city(*id) && !self.city_small.contains(id),
                At::Rail => self.side_rail().is_some_and(|rail| rail.code_front) || self.code_here(),
                At::Curtain => false,
                At::Tab(_) => true,
            };
            draws && self.empty_folder(*at).is_some_and(|dir| dir.trim_end_matches('/') == root)
        };
        let places: Vec<At> = self.empty_places().into_iter().filter(of).collect();
        let now = self.cameras.tour.as_ref().map(|tour| tour.at).filter(|at| places.contains(at));
        let own = || places.iter().find(|at| self.dedicated_city(**at)).or(places.first()).copied();
        let Some(at) = now.or_else(own) else { return };
        // An agent's tour there gives way: the view before it is still the one to go back to.
        let from = match self.tour_on(at) {
            Some(tour) => tour.from,
            None => {
                self.city_tour_back(effects);
                self.city_view(at)
            }
        };
        let Some((tab, dir)) = self.tab_at(at).zip(self.camera_of(at)) else { return };
        let stop = self.tour_of(list).map(|of| Stop { of, n, framed: false });
        self.cameras.tour = Some(Tour { at, tab, dir, from, trail: Vec::new(), stop });
    }

    /// The tour that has a city's camera ends: the camera goes back to where the user had it.
    fn city_tour_back(&mut self, effects: &mut Vec<Effect>) {
        let Some(tour) = self.cameras.tour.take() else { return };
        let (at, key) = (tour.at, (tour.at, tour.dir));
        if self.cameras.places.get(&key).is_none_or(|was| *was == tour.from) {
            return;
        }
        let shown = self.empty_places().contains(&at) && self.empty_folder(at) == Some(key.1.as_str());
        if let Some(from) = self.cameras.places.insert(key, tour.from).filter(|_| shown) {
            effects.push(Effect::CityBack { at, from });
        }
    }

    /// After every step: a review's tour that ended, however it did, gives the camera back.
    pub(super) fn settle_city_stop(&mut self, effects: &mut Vec<Effect>) {
        let Some(Tour { at, tab, stop: Some(stop), .. }) = &self.cameras.tour else { return };
        let on = self.tour_at(&stop.of).is_some_and(|tour| tour.at.is_some());
        let there = *at == At::Rail || self.tab_at(*at) == Some(*tab);
        if !on || !there {
            self.city_tour_back(effects);
        }
    }

    /// The user took the camera at `at` from a tour. A review's follows no more until started again.
    fn city_tour_left(&mut self, at: At) {
        let along = |tour: &Tour| tour.stop.as_ref().map(|stop| stop.of.clone());
        let left: Vec<super::tour::Of> = if self.tour_on(at).is_some() {
            self.cameras.tour.take().as_ref().and_then(along).into_iter().collect()
        } else {
            // One no city goes along with yet (opened since its last step) leaves this one be too.
            let elsewhere = self.cameras.tour.as_ref().and_then(along);
            let of = |id: &PaneId| matches!(self.pane(*id).map(|p| &p.kind), Some(crate::Kind::Review { root }) if self.empty_folder(at) == Some(root));
            let lists = self.reviews.keys().copied().filter(of).map(super::tour::Of::List);
            lists.chain(self.code_tour_at(at)).filter(|of| Some(of) != elsewhere.as_ref()).collect()
        };
        for of in left {
            if let Some(tour) = self.tour_at_mut(&of) {
                tour.city_left = tour.at.is_some();
            }
        }
    }

    /// A step not the user's went to another stop of `list`: no camera goes for the one they were at.
    pub(super) fn city_stop_missed(&mut self, list: PaneId) {
        let of = self.tour_of(list);
        let stop = self.cameras.tour.as_mut().and_then(|tour| tour.stop.as_mut());
        if let Some(stop) = stop.filter(|stop| Some(&stop.of) == of.as_ref()) {
            stop.framed = true;
        }
    }

    pub fn can_visit(&self, at: At, caller: Caller) -> bool {
        self.tour(at).is_some() && self.may_guide(at, caller)
    }

    /// `caller` may ask to guide the city at `at`: one on show that it reaches.
    pub fn may_guide(&self, at: At, caller: Caller) -> bool {
        matches!(at, At::Pane(pane) if self.zoom.is_none() && self.empty_places().contains(&at)
            && self.pane_access(pane, caller).is_ok() && self.dedicated_city(at))
    }

    /// The offer on the city at `at`, while its agent may still guide it.
    pub fn tour_asked(&self, at: At) -> Option<&Asked> {
        self.cameras.asked.get(&at).filter(|asked| self.may_guide(at, asked.caller))
    }

    /// The user said not now to an offer here, a moment ago.
    pub fn tour_declined(&self, at: At) -> bool {
        self.cameras.declined.get(&at).is_some_and(|when| self.now.saturating_sub(*when) < DECLINED)
    }

    pub fn following_city(&self) -> Option<At> {
        self.cameras.follow.map(|follow| follow.at)
    }

    /// The terminal a visible, opted-in city follows: the focused one, else the last it followed.
    pub fn city_terminal(&self) -> Option<(At, PaneId, Option<u64>)> {
        // Not while a review's tour has its camera: it goes on after.
        let Follow { at, terminal, stamp } =
            self.cameras.follow.filter(|on| self.tour_on(on.at).is_none_or(|tour| tour.stop.is_none()))?;
        let is = |id: &PaneId| self.pane(*id).is_some_and(|pane| pane.kind == crate::Kind::Terminal);
        let terminal = self.focused.filter(is).or(terminal.filter(is))?;
        self.empty_places().contains(&at).then_some((at, terminal, stamp))
    }

    /// The checkout whose last camera a place starts from: its folder's.
    fn camera_of(&self, at: At) -> Option<String> {
        // The Curtain's is the whole city, always: no camera is kept.
        if at == At::Curtain {
            return None;
        }
        Some(self.empty_folder(at)?.to_string())
    }

    /// The camera of a place's city: its own as the user left it, else its checkout's last one
    /// used (a new tab of it starts there), else the fitted view.
    pub fn city_view(&self, at: At) -> View {
        let Some(folder) = self.camera_of(at) else { return View::default() };
        let own = self.cameras.places.get(&(at, folder.clone())).copied();
        own.or_else(|| self.cameras.views.get(&folder).copied()).unwrap_or_default()
    }

    /// A drag of a city's camera is in flight: Esc cancels it.
    pub fn camera_grabbed(&self) -> bool {
        self.cameras.grab.is_some()
    }

    /// The place's camera is moving: a drag of its own camera in flight that has moved it from
    /// where the drag began. A press that has not moved, or another place's drag, is no motion
    /// (its picture stays full size and named).
    pub fn camera_moving(&self, at: At) -> bool {
        let Some(grab) = &self.cameras.grab else { return false };
        grab.place.0 == at && self.camera_of(at).as_ref() == Some(&grab.place.1) && self.city_view(at) != grab.from
    }

    /// Moves a place's camera by the user's `step`. Clamped: never under the ground, never
    /// past the city's footprint, never nearer than a building or farther than the whole city.
    pub(crate) fn camera(&mut self, at: At, step: CameraStep, effects: &mut Vec<Effect>) {
        // A drag ends, or is put back, even if its city has gone meanwhile (a pane opened over it).
        match step {
            CameraStep::Let => return self.cameras.grab = None,
            CameraStep::Cancel => {
                if let Some(Grab { place, from, folder_was, tour }) = self.cameras.grab.take() {
                    // Its city goes along again (ended meanwhile, `settle_city_stop` gives it back).
                    if let Some(tour) = tour.filter(|_| self.cameras.tour.is_none()) {
                        let of = tour.stop.as_ref().map(|stop| stop.of.clone());
                        if let Some(tour) = of.and_then(|of| self.tour_at_mut(&of)) {
                            tour.city_left = false;
                        }
                        self.cameras.tour = Some(tour);
                    }
                    let folder = place.1.clone();
                    self.cameras.places.insert(place, from);
                    match folder_was {
                        Some(was) => self.cameras.views.insert(folder, was),
                        None => self.cameras.views.remove(&folder),
                    };
                }
                return;
            }
            _ => {}
        }
        let Some(key) = self.camera_of(at).filter(|_| self.city_at(at).is_some()) else { return };
        if let CameraStep::Visit { caller, view, trail } = step {
            if self.can_visit(at, caller) && view.sound() && trail.len() <= TOUR_STOPS {
                if let Some(tour) = &mut self.cameras.tour {
                    tour.trail = trail;
                }
                self.cameras.places.insert((at, key), view);
            }
            return;
        }
        if let CameraStep::Ask { caller, path, trail } = step {
            // One waiting stays: what the user reads is what their Show plays.
            let open = self.tour(at).is_none() && self.tour_asked(at).is_none() && !self.tour_declined(at);
            if open && self.may_guide(at, caller) && path.len() <= TOUR_PATH && trail.len() <= TOUR_TRAIL {
                let panes: Vec<PaneId> = self.panes.iter().map(|pane| pane.id).collect();
                self.cameras.asked.retain(|at, _| matches!(at, At::Pane(pane) if panes.contains(pane)));
                self.cameras.asked.insert(at, Asked { caller, path, trail });
            }
            return;
        }
        if matches!(step, CameraStep::Tour | CameraStep::Decline) {
            self.cameras.asked.remove(&at);
        }
        if step == CameraStep::Decline {
            let now = self.now;
            self.cameras.declined.retain(|_, when| now.saturating_sub(*when) < DECLINED);
            self.cameras.declined.insert(at, now);
            return;
        }
        if step == CameraStep::Tour {
            self.cameras.declined.remove(&at);
            if self.tour(at).is_some() {
                if let Some(Tour { from, .. }) = self.cameras.tour.take() {
                    self.cameras.places.insert((at, key), from);
                }
            } else if self.dedicated_city(at) {
                self.cameras.follow = None;
                // Over a review's: back to the view before that one.
                let from = self.tour_on(at).map_or_else(|| self.city_view(at), |tour| tour.from);
                self.city_tour_left(at);
                // A review's in another city: that one goes back.
                self.city_tour_back(effects);
                let trail = Vec::new();
                self.cameras.tour = self.tab_at(at).map(|tab| Tour { at, tab, dir: key, from, trail, stop: None });
            }
            return;
        }
        if let CameraStep::Stop { view } = step {
            if self.city_stop_due().is_some_and(|(due, _)| due == at)
                && let Some(stop) = self.cameras.tour.as_mut().and_then(|tour| tour.stop.as_mut())
            {
                stop.framed = true;
                if let Some(view) = view.filter(View::sound) {
                    self.cameras.places.insert((at, key), view);
                }
            }
            return;
        }
        // A press that moves nothing takes no camera from a review's tour (a click gives the pane the keyboard).
        let still = matches!(step, CameraStep::Grab | CameraStep::Card(_)) && self.tour(at).is_none();
        if !matches!(step, CameraStep::Tracked { .. }) && !still {
            self.city_tour_left(at);
        }
        match step {
            CameraStep::Follow => {
                if self.dedicated_city(at) {
                    self.cameras.follow =
                        (self.following_city() != Some(at)).then_some(Follow { at, terminal: None, stamp: None });
                }
                return;
            }
            CameraStep::Tracked { stamp, view } => {
                if let Some((_, terminal, _)) = self.city_terminal().filter(|(place, ..)| *place == at) {
                    self.cameras.follow = Some(Follow { at, terminal: Some(terminal), stamp: Some(stamp) });
                    if let Some(view) = view.filter(|v| v.sound()) {
                        self.cameras.places.insert((at, key), view);
                    }
                }
                return;
            }
            // A press moves nothing yet: what it drags does.
            CameraStep::Grab => {}
            _ if self.following_city() == Some(at) => self.cameras.follow = None,
            _ => {}
        }
        let now = self.city_view(at);
        let view = match step {
            CameraStep::Frame(view) | CameraStep::Card(view) => view.clamped(),
            CameraStep::Orbit { yaw, pitch } => now.orbited(yaw, pitch),
            CameraStep::Spin => now.orbited(SPIN_DEGREES, 0.),
            CameraStep::Pan { dx, dz, up, lower } => now.held(lower).panned(dx, dz, up).held(lower),
            CameraStep::Zoom { factor, about } => now.zoomed(factor, about),
            CameraStep::Grab => {
                let folder_was = self.cameras.views.get(&key).copied();
                let tour = self.tour_on(at).filter(|tour| tour.stop.is_some()).cloned();
                self.cameras.grab = Some(Grab { place: (at, key), from: now, folder_was, tour });
                return;
            }
            // Taken above.
            CameraStep::Tour
            | CameraStep::Ask { .. }
            | CameraStep::Decline
            | CameraStep::Visit { .. }
            | CameraStep::Let
            | CameraStep::Cancel
            | CameraStep::Follow
            | CameraStep::Stop { .. }
            | CameraStep::Tracked { .. } => return,
            CameraStep::Reset => View::default(),
        };
        // A step of no number moves nothing.
        if !view.sound() {
            return;
        }
        // Cameras of places gone go; every other place of this checkout on show keeps where it
        // is (it showed the checkout's last camera); then this place's own, and the checkout's.
        let (tabs, panes): (Vec<u32>, Vec<crate::PaneId>) =
            (self.tabs.iter().map(|tab| tab.id).collect(), self.panes.iter().map(|pane| pane.id).collect());
        self.cameras.places.retain(|(place, _), _| match place {
            At::Tab(id) => tabs.contains(id),
            At::Pane(id) => panes.contains(id),
            At::Rail | At::Curtain => true,
        });
        // A city behind panes too, kept from view by the rail's: back, it is as the user left it.
        let behind = self.behind_but_for_rail().map(At::Tab);
        for other in self.empty_places().into_iter().chain(behind).filter(|other| *other != at) {
            if self.camera_of(other).as_deref() == Some(key.as_str()) {
                let shown = self.city_view(other);
                self.cameras.places.entry((other, key.clone())).or_insert(shown);
            }
        }
        self.cameras.places.insert((at, key.clone()), view);
        self.cameras.views.insert(key, view);
    }

    /// The user's double-click on a building or district of `at`'s city: the file `id` (from the
    /// checkout's root) in a viewer, as Go to opens one; a folder (`folder`) in a terminal there, as
    /// Repos opens a checkout. In the empty pane the city is in (its tab's, for an empty tab, if
    /// the keyboard is there). Nothing for a place that shows no city, or a path that is not a
    /// plain one inside the checkout (`..`, `.`, empty parts, absolute).
    pub(crate) fn city_open(
        &mut self,
        at: At,
        id: &str,
        folder: bool,
        lines: Option<crate::viewer::Lines>,
        effects: &mut Vec<Effect>,
    ) {
        // A file that shares a folder's name has `/` at the end of its id (`atlas::repo`); a folder never.
        let id = if folder { id } else { id.strip_suffix('/').unwrap_or(id) };
        let plain = !id.is_empty() && id.split('/').all(|part| !matches!(part, "" | "." | ".."));
        let shown = plain && self.empty_places().contains(&at);
        let Some(dir) = self.city_at(at).filter(|_| shown).map(|city| city.dir.trim_end_matches('/').to_string())
        else {
            return;
        };
        let path = format!("{dir}/{id}");
        let pane = match at {
            At::Pane(pane) => Some(pane),
            At::Tab(tab) if self.tabs.get(self.active).is_some_and(|shown| shown.id == tab) => None,
            At::Tab(_) | At::Curtain => return,
            At::Rail => None,
        };
        if folder {
            if let Some(pane) = pane {
                self.focus(pane, effects);
            }
            self.open_terminal_at(Axis::Right, Some(path), effects);
        } else {
            self.open_file(path.clone(), Axis::Right, pane, false, lines, false, effects);
            // Gone to, not marked: the user knows what they chose.
            let shown =
                self.focused.filter(|id| self.pane(*id).is_some_and(|p| p.kind == crate::model::Kind::File { path }));
            if let Some(view) = shown.and_then(|id| self.viewers.get_mut(&id)) {
                view.marked = None;
            }
        }
    }

    /// The changes layer of `at`'s city of `dir` (`review`): the change's files, and the file a
    /// review list of `dir` on its tab has its cursor on.
    fn city_changes<'a>(&'a self, at: At, dir: &str) -> (&'a [crate::review::File], Option<&'a str>) {
        let Some(change) = self.change_at(at).filter(|_| at != At::Curtain) else { return (&[], None) };
        // Not shown, a click on its file still opens its diff (`city_changed`).
        let changes = match self.city_layers.changes {
            true if at == At::Rail => self.rail_lit_commit().map_or(&change.lit, |commit| &commit.files),
            true => change.files(),
            false => &[],
        };
        let cursor = self.review_list_on(dir, self.tab_at(at)).and_then(|p| match &self.reviews.get(&p)?.selected {
            Some(crate::review::Pick::File(path)) => Some(path.as_str()),
            _ => None,
        });
        (changes, cursor)
    }

    /// Whether `at`'s city of `dir` shows its repository's open pull requests (`city_prs`): its own folder's,
    /// in no task's space (as `city_dirs`), with no review list of it on that tab (its change alone shows).
    fn has_prs(&self, at: At, dir: &str) -> bool {
        let own = self.city_task(at).is_none() && self.repos.iter().any(|repo| repo.path == dir);
        own && at != At::Curtain && self.city_layers.prs && self.review_list_on(dir, self.tab_at(at)).is_none()
    }

    fn city_prs(&self, at: At, dir: &str) -> Vec<&crate::prs::Pr> {
        let read = self.prs.iter().find(|(repo, ..)| repo == dir).filter(|_| self.has_prs(at, dir));
        let mut prs: Vec<_> = read.into_iter().flat_map(|(_, open, _)| open).collect();
        prs.retain(|pr| pr.files.as_ref().is_some_and(|files| !files.is_empty()));
        prs.sort_by_key(|pr| std::cmp::Reverse(pr.number));
        prs.truncate(MAX_PRS);
        prs
    }

    /// The repositories whose cities on show want their pull requests' files (`has_prs`): the shell reads them.
    pub fn city_prs_wanted(&self) -> Vec<String> {
        let drawn = |at: &At| !matches!(at, At::Pane(id) if !self.pane_draws_city(*id));
        let shown = self.empty_places().into_iter().filter(drawn);
        shown.filter_map(|at| self.empty_folder(at).filter(|dir| self.has_prs(at, dir))).map(String::from).collect()
    }

    /// How far the review of `changes`, those of the checkout at `dir`, is. Comments: its pull request's
    /// threads not resolved, and the user's own not sent.
    pub fn city_reviewed(&self, dir: &str, changes: &[crate::review::File]) -> Reviewed {
        use crate::changes::Area;
        let of_city = |area: &Area| matches!(area, Area::Branch | Area::Uncommitted);
        let done = self.done.iter().filter(|(root, area, ..)| root == dir && of_city(area));
        let done: HashSet<(&str, &str)> = done.map(|(_, _, path, seen)| (path.as_str(), seen.as_str())).collect();
        let pr = self.review_pr(dir);
        let own = self.diff_comments.iter().filter(|c| c.unsent() && c.on_checkout(pr.as_ref()));
        let own = own.filter_map(|c| c.path.strip_prefix(dir.trim_end_matches('/'))?.strip_prefix('/'));
        let threads = self.review_brief(dir).into_iter().flat_map(|read| &read.threads);
        let mut comments: HashMap<&str, usize> = HashMap::new();
        for path in threads.filter(|t| !t.resolved).map(|t| t.path.as_str()).chain(own) {
            *comments.entry(path).or_default() += 1;
        }
        // Most cities, each frame: no walk of the change.
        if done.is_empty() && comments.is_empty() {
            return Reviewed::new();
        }
        let of = |file: &crate::review::File| {
            // Committed and changed since: both its diffs (`Change::relight`).
            let read = file.seen.split('\n').all(|seen| done.contains(&(file.path.as_str(), seen)));
            let comments = comments.get(file.path.as_str()).copied().unwrap_or(0);
            (read || comments > 0).then(|| (file.path.clone(), (read, comments)))
        };
        changes.iter().filter_map(of).collect()
    }

    /// The user's click on building `id` of `at`'s city (`review`): its diff from the checkout's
    /// base, if it is in the change. Through a review list of the checkout on its tab (its
    /// viewer reused), else in the empty place the city is in. The rail's: on the rail's display.
    pub(crate) fn city_diff(&mut self, at: At, id: &str, hunk: Option<Hunk>, effects: &mut Vec<Effect>) {
        let id = id.strip_suffix('/').unwrap_or(id);
        let Some(dir) = self.empty_folder(at).filter(|_| self.empty_places().contains(&at)).map(String::from) else {
            return;
        };
        // An empty tab's city only while that tab is the one on show, as a double-click's.
        if matches!(at, At::Tab(tab) if self.tabs.get(self.active).is_none_or(|shown| shown.id != tab)) {
            return;
        }
        if at == At::Rail {
            // A strip is between commits: its file's committed diff.
            let area = self.rail_area(id).filter(|_| hunk.is_none()).unwrap_or(crate::changes::Area::Branch);
            self.rail_rows_clicked();
            return self.rail_file(area, id, hunk);
        }
        let Some(base) = self.city_base(at, id) else { return };
        let path = format!("{}/{id}", dir.trim_end_matches('/'));
        if let Some(list) = self.review_list_on(&dir, self.tab_at(at)) {
            self.review_pick(list, id, effects);
        } else {
            let pane = match at {
                At::Pane(pane) => Some(pane),
                _ => None,
            };
            self.open_diff(path.clone(), pane, Some(base), effects);
        }
        if let Some(pane) = self.focused.filter(|p| {
            self.pane(*p).is_some_and(|p| matches!(&p.kind, crate::Kind::File { path: file } if file == &path))
        }) && let Some(view) = self.viewers.get_mut(&pane).filter(|v| v.diff)
        {
            // The displayed strip belongs to a particular pair of commits.
            hunk.map(|hunk| view.pin(hunk));
        }
    }

    /// Where its committed diff starts; none for a removed file: it has no building.
    pub fn city_base(&self, at: At, id: &str) -> Option<crate::review::Base> {
        let (status, base) = self.base_of(at, id)?;
        (status != crate::review::Status::Removed).then_some(base)
    }

    /// The change `at`'s city shows, however far it is read.
    pub fn city_change(&self, at: At) -> Option<&crate::review::Change> {
        self.change_at(at).map(|change| &**change)
    }

    pub(super) fn base_of(&self, at: At, id: &str) -> Option<(crate::review::Status, crate::review::Base)> {
        let dir = self.empty_folder(at)?;
        if let Some(commit) = self.rail_commit().filter(|_| at == At::Rail) {
            let file = commit.files.iter().find(|f| f.path == id)?;
            let (from, head) = (file.from.clone(), Some(commit.id.clone()));
            // One commit's alone, with the whole stack on too: no pull request's change, so no numbers and no comment to one.
            let base = commit.parent.clone();
            return Some((file.status, crate::review::Base { root: dir.into(), base, from, head, layers: Vec::new() }));
        }
        let change = self.change_at(at)?;
        let crate::review::Listing::Read { files, base, .. } = &change.listing else { return None };
        let file = files.iter().find(|f| f.path == id)?;
        Some((file.status, change.base_of(dir, base, file)))
    }

    /// Whether the user's click on building `id` of `at`'s city opens its diff (`city_diff`): a
    /// file of the change there. Then a double-click opens nothing more.
    pub fn city_changed(&self, at: At, id: &str) -> bool {
        let id = id.strip_suffix('/').unwrap_or(id);
        // Not committed yet: the code view alone has its diff.
        let local = || self.city_change(at).is_some_and(|change| change.local_files().iter().any(|f| f.path == id));
        self.city_base(at, id).is_some() || at == At::Rail && self.rail_commit().is_none() && local()
    }

    /// The tab place `at` is on.
    pub(super) fn tab_at(&self, at: At) -> Option<u32> {
        match at {
            At::Tab(tab) => Some(tab),
            At::Pane(pane) => self.tab_of(pane),
            At::Rail => self.tabs.get(self.active).map(|tab| tab.id),
            At::Curtain => None,
        }
    }

    /// A review list of the checkout at `dir` on tab `tab`.
    fn review_list_on(&self, dir: &str, tab: Option<u32>) -> Option<PaneId> {
        let list = |p: &&crate::model::Pane| matches!(&p.kind, crate::Kind::Review { root } if root == dir);
        self.panes.iter().filter(list).find(|p| self.tab_of(p.id) == tab).map(|p| p.id)
    }

    /// Every camera inside its clamps, and a drag only of a camera kept: for the model's check.
    pub fn cameras_sound(&self) -> Result<(), String> {
        let bad = self.cameras.views.values().chain(self.cameras.places.values()).find(|view| !view.sound());
        match bad {
            Some(view) => Err(format!("a camera out of its clamps: {view:?}")),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Station;
    use crate::features::Features;
    use crate::layout::Axis;
    use crate::model::{Action, Effect, Kind, Origin};
    use crate::repos::{Repo, Worktree};
    use crate::space::View;
    use crate::transcript::{Event, Outcome, Text};

    /// A task started in the listed checkout `/code/app`, its workspace on show.
    /// A task started in `/code/app`: its conversation's pane, its checkout's city beside it.
    fn task_in_app() -> Model {
        crate::city_replay::Replay::new("/code/app", Features::all()).into_model()
    }

    /// `task_in_app` with its space's tab empty, the tab the city: the city's pane closed, the
    /// conversation collapsed by the user (its task pending, the space stays).
    fn emptied() -> Model {
        let mut m = task_in_app();
        let city = m.panes.iter().find(|p| p.kind == Kind::City).map(|p| p.id);
        m.update(Action::Close { pane: city });
        m.update(Action::TalkToggle);
        assert_eq!((m.space(), m.layout.as_ref()), (&Owner::Task { id: 1 }, None));
        m
    }

    fn events(m: &mut Model, events: Vec<Event>) {
        m.update(Action::AgentEvents { task: Subject::Task(1), events, at: 5 }.sent_by(Origin::System));
    }

    fn call(id: &str, station: Station, label: &str) -> Event {
        let tool = if station == Station::Files { "Read" } else { "Bash" }.into();
        let (id, label) = (id.into(), label.into());
        Event::ToolStart { id, parent: None, tool, station, label, detail: Text::default(), diff: None, gist: None }
    }

    fn end(id: &str) -> Event {
        Event::ToolEnd { id: id.into(), failed: false, output: None }
    }

    /// The city of the main window's first empty place.
    fn city(m: &Model) -> Option<City<'_>> {
        m.empty_places().first().and_then(|at| m.city_at(*at))
    }

    fn labels(m: &Model) -> Option<Vec<&str>> {
        city(m).map(|city| city.lit.iter().map(|lit| lit.label).collect())
    }

    /// Two listed checkouts, `/code/app` (with a worktree `/code/app-fix`) and `/code/web`.
    fn listed() -> Model {
        let mut m = Model::default();
        let fix = Worktree { name: "app-fix".into(), path: "/code/app-fix".into(), branch: None, locked: false };
        let app = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![fix] };
        let web = Repo { name: "web".into(), path: "/code/web".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![app, web] });
        m
    }

    fn dir(m: &Model) -> Option<&str> {
        city(m).map(|city| city.dir)
    }

    /// A task started in another task's workspace joins its space: its agent floats on that
    /// space's city too, not only the space's own task's.
    #[test]
    fn a_task_that_joined_a_space_floats_on_its_city() {
        let mut m = task_in_app();
        m.update(Action::OpenCompose { text: "second".into() });
        m.update(Action::ComposeWorktree { new: Some(false) });
        m.update(Action::ComposeEnter);
        assert_eq!(m.space_tasks(&Owner::Task { id: 1 }), [1, 2], "task 2 joined task 1's space");
        m.update(Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System));
        let start = call("r", Station::Shell, "duped report");
        m.update(
            Action::AgentEvents { task: Subject::Task(2), events: vec![Event::TurnStarted, start], at: 5 }
                .sent_by(Origin::System),
        );
        let agents = city(&m).map(|c| c.agents.iter().map(|a| a.who).collect::<Vec<_>>()).unwrap_or_default();
        assert!(agents.contains(&Who::Task(2)), "{agents:?}");
        // One that joined but works in another checkout (`>web`): not on this city.
        let web = Repo { name: "web".into(), path: "/code/web".into(), branch: None, worktrees: vec![] };
        let app = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![app, web] });
        m.update(Action::OpenCompose { text: "third >web".into() });
        m.update(Action::ComposeWorktree { new: Some(false) });
        m.update(Action::ComposeEnter);
        assert!(m.space_tasks(&Owner::Task { id: 1 }).contains(&3), "task 3 joined task 1's space");
        assert_eq!(m.task_worktree(3), Some("/code/web"));
        m.update(Action::AgentStarted { task: Subject::Task(3), session: None, at: 1 }.sent_by(Origin::System));
        let start = call("w", Station::Shell, "cargo test");
        m.update(
            Action::AgentEvents { task: Subject::Task(3), events: vec![Event::TurnStarted, start], at: 5 }
                .sent_by(Origin::System),
        );
        let agents = city(&m).map(|c| c.agents.iter().map(|a| a.who).collect::<Vec<_>>()).unwrap_or_default();
        assert!(!agents.contains(&Who::Task(3)), "{agents:?}");
    }

    /// An agent that needs the person is drawn too, marked: over the file it was last at, while
    /// it waits; answered, it works on unmarked; snoozed, its city leaves it out.
    #[test]
    fn an_agent_that_needs_you_floats_over_its_last_file() {
        let mut m = task_in_app();
        let read = call("r", Station::Files, "src/lib.rs");
        events(&mut m, vec![Event::TurnStarted, read, end("r")]);
        fn needs(m: &Model) -> Option<Vec<(Who<'_>, Option<&str>, bool)>> {
            city(m).map(|c| c.agents.iter().map(|a| (a.who, a.at, a.needs)).collect())
        }
        assert_eq!(needs(&m), Some(vec![(Who::Task(1), Some("src/lib.rs"), false)]), "at work: not marked");
        let ask = Event::Permission {
            ticket: 7,
            tool: "Bash".into(),
            label: "git".into(),
            detail: Text::default(),
            len: 3,
            cut: false,
            claim: Text::default(),
            questions: Vec::new(),
        };
        events(&mut m, vec![ask]);
        // Long after its file's hold: still over it, as long as it waits.
        m.update(Action::Tick { now: 10_000_000 }.sent_by(Origin::System));
        assert_eq!(needs(&m), Some(vec![(Who::Task(1), Some("src/lib.rs"), true)]), "it waits on the person");
        events(&mut m, vec![Event::PermissionClosed { ticket: 7 }]);
        let marked = city(&m).map(|c| c.agents.iter().any(|a| a.needs));
        assert_eq!(marked, Some(false), "answered: no longer marked");
        events(
            &mut m,
            vec![Event::Permission {
                ticket: 8,
                tool: "Bash".into(),
                label: "git".into(),
                detail: Text::default(),
                len: 3,
                cut: false,
                claim: Text::default(),
                questions: Vec::new(),
            }],
        );
        assert_eq!(city(&m).map(|c| c.agents.iter().any(|a| a.needs)), Some(true));
        m.update(Action::TaskSnooze { id: 1, until: 20_000_000 }.sent_by(Origin::User));
        assert_eq!(city(&m).map(|c| c.agents.iter().any(|a| a.needs)), Some(false), "snoozed: not marked");
    }

    #[test]
    fn a_tasks_empty_tab_is_the_city_of_its_checkout() {
        let mut m = emptied();
        let colour = m.tasks.get(1).and_then(|task| task.colour);
        assert_eq!(dir(&m), Some("/code/app"));
        // A pane in the tab: the tab is no longer the floor.
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        assert_eq!(city(&m), None);
        m.update(Action::Close { pane: None });
        assert!(city(&m).is_some());
        // Home: none.
        m.update(Action::SpaceOpen { space: Owner::Home });
        assert_eq!(city(&m), None);
        m.update(Action::SpaceOpen { space: Owner::Task { id: 1 } });
        assert!(colour.is_some() && city(&m).is_some());
    }

    #[test]
    fn a_file_is_lit_while_its_call_runs_and_the_last_one_while_the_agent_works() {
        let mut m = task_in_app();
        let colour = m.tasks.get(1).and_then(|task| task.colour);
        events(&mut m, vec![Event::TurnStarted, call("a", Station::Files, "src/main.rs")]);
        assert_eq!(
            city(&m).map(|city| city.lit),
            Some(vec![Lit { label: "src/main.rs", colour, running: true, from: "/code/app" }])
        );
        // Ended: still where the agent was last, while its turn runs. A second call beside it.
        events(&mut m, vec![end("a")]);
        assert_eq!(
            city(&m).map(|city| city.lit),
            Some(vec![Lit { label: "src/main.rs", colour, running: false, from: "/code/app" }])
        );
        // The next read: the one just ended held a while beside it, a trail.
        events(&mut m, vec![call("b", Station::Files, "src/lib.rs")]);
        assert_eq!(labels(&m), Some(vec!["src/lib.rs", "src/main.rs"]));
        events(&mut m, vec![call("c", Station::Files, "docs/a.md")]);
        assert_eq!(labels(&m), Some(vec!["docs/a.md", "src/lib.rs", "src/main.rs"]));
        // A shell line names no file: once the files' hold is over, the agent is at none.
        events(&mut m, vec![end("b"), end("c"), call("d", Station::Shell, "cargo test")]);
        m.update(Action::Tick { now: 5 + crate::activity::HOLD_MS }.sent_by(Origin::System));
        assert_eq!(labels(&m), Some(vec![]));
        // The turn over: nothing is lit.
        events(&mut m, vec![end("d"), call("e", Station::Files, "src/main.rs"), end("e")]);
        assert_eq!(labels(&m), Some(vec!["src/main.rs"]));
        events(&mut m, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(labels(&m), Some(vec![]));
    }

    /// The owner's case: a Repos row (a checkout, or its worktree) opens its empty workspace, that
    /// checkout's city; a terminal there covers it; closed, the city again, as is an empty pane in it. Home never is.
    #[test]
    fn a_repository_tab_is_its_checkouts_city_after_its_terminal_closes() {
        for path in ["/code/app", "/code/app-fix"] {
            let mut m = listed();
            assert_eq!(m.empty_places(), [At::Tab(crate::model::HOME_TAB)]);
            assert_eq!(dir(&m), None, "Home has no folder");
            m.update(Action::RepoClick { path: path.into(), axis: Axis::Right });
            assert_eq!(dir(&m), Some(path), "its empty workspace");
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
            assert_eq!(city(&m), None, "a terminal covers it");
            m.update(Action::Close { pane: None });
            assert_eq!(dir(&m), Some(path));
            // An empty pane beside a terminal there: the same city.
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Empty });
            let places = m.empty_places();
            assert!(matches!(places[..], [At::Pane(_)]), "{places:?}");
            assert_eq!(m.city_at(places[0]).map(|city| city.dir), Some(path));
        }
    }

    /// `open_repo` into a workspace's empty tab: the tab keeps the checkout when its terminal
    /// closes, and it is nearer than the workspace's default.
    #[test]
    fn a_tab_opened_in_a_checkout_keeps_it_nearer_than_its_workspaces() {
        let mut m = listed();
        m.update(Action::RepoClick { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::NewTab);
        assert_eq!(dir(&m), Some("/code/app"), "the workspace's default");
        m.update(Action::OpenRepo { path: "/code/web".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        assert_eq!(dir(&m), Some("/code/web"), "the tab's own, nearer");
        // Unlisted, it is no city: the workspace's again.
        let app = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![app] });
        assert_eq!(dir(&m), Some("/code/app"));
    }

    /// A new tab (⌘T) in a workspace whose tab keeps a checkout (`open_repo` made it, from any
    /// origin) is a pane tab of that tab, the user's or a client's: it carries the checkout, its
    /// city, and ⌘D there opens a terminal in it. A workspace's default is still the user's alone to set.
    #[test]
    fn a_new_tab_carries_its_tabs_checkout() {
        for by in [Origin::User, Origin::Socket] {
            let mut m = listed();
            // A client's `open_repo` from Home: a workspace with no default, its tab the checkout's.
            m.update(Action::OpenRepo { path: "/code/web".into(), axis: Axis::Right }.sent_by(Origin::Socket));
            m.update(Action::Close { pane: None });
            assert_eq!(dir(&m), Some("/code/web"), "{by:?}: the tab keeps it");
            m.update(Action::NewTab.sent_by(by));
            assert_eq!(dir(&m), Some("/code/web"), "{by:?}: the new tab");
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
            let pane = m.focus_terminal(true).and_then(|id| m.pane(id)).and_then(|p| p.cwd.clone());
            assert_eq!(pane.as_deref(), Some("/code/web"), "{by:?}: ⌘D opens in it");
        }
    }

    /// A workspace's empty place lights every task that works in its folder (as the Repos
    /// dots decide), each in its colour; a task's lights only that task's.
    #[test]
    fn a_workspace_lights_every_task_in_its_folder_and_a_task_only_its_own() {
        let mut m = task_in_app();
        let one = m.tasks.get(1).and_then(|task| task.colour);
        events(&mut m, vec![Event::TurnStarted, call("a", Station::Files, "src/main.rs")]);
        // A second task in the same checkout, at another file: started from Home, a space of its own.
        m.update(Action::SpaceOpen { space: Owner::Home });
        m.update(Action::OpenCompose { text: "second >app".into() });
        m.update(Action::ComposeEnter);
        let two = 2;
        m.update(Action::AgentStarted { task: Subject::Task(two), session: None, at: 1 }.sent_by(Origin::System));
        let read = vec![Event::TurnStarted, call("b", Station::Files, "src/lib.rs")];
        m.update(Action::AgentEvents { task: Subject::Task(two), events: read, at: 5 }.sent_by(Origin::System));
        assert_eq!(m.task_worktree(two), Some("/code/app"));
        m.update(Action::SpaceOpen { space: Owner::Task { id: 1 } });
        assert_eq!(labels(&m), Some(vec!["src/main.rs"]), "a task's: its own");
        // A workspace of the checkout (`open_repo` from Home makes one): both, each in its colour.
        m.update(Action::SpaceOpen { space: Owner::Home });
        m.update(Action::OpenRepo { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        assert!(matches!(m.space(), Owner::Workbook { .. }), "{:?}", m.space());
        let lit = city(&m).map(|city| city.lit.into_iter().map(|lit| (lit.label, lit.colour)).collect::<Vec<_>>());
        let colour = m.tasks.get(two).and_then(|task| task.colour);
        assert_eq!(lit, Some(vec![("src/main.rs", one), ("src/lib.rs", colour)]));
    }

    fn agents(m: &Model) -> Option<Vec<(TaskId, Option<&str>)>> {
        let task = |agent: &Agent| match agent.who {
            Who::Task(task) => task,
            Who::Session { .. } | Who::Pane { .. } => 0,
        };
        city(m).map(|city| city.agents.iter().map(|agent| (task(agent), agent.at)).collect())
    }

    /// A session no task has, at work in the checkout (a `claude` in the user's terminal): an
    /// agent of the city at the file it reads, that file lit, in a task's space of the checkout
    /// too; idle, gone.
    #[test]
    fn a_session_in_a_terminal_floats_over_its_file() {
        let mut m = listed();
        m.update(Action::RepoClick { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        let found = |active: bool, station: &str, label: &str| crate::sessions::Found {
            runner: "claude".into(),
            id: "s1".into(),
            cwd: "/code/app".into(),
            repo: "/code/app".into(),
            started: Some(1),
            len: None,
            last_activity: Some(2),
            active,
            station: Some(station.into()),
            label: Some(label.into()),
            title: Some("fix the loop".into()),
            model: None,
            held: true,
            subagents: 0,
            sub_files: Vec::new(),
        };
        m.update(Action::SetSessions { found: vec![found(true, "files", "src/main.rs")], day: 0 });
        let city = city(&m).unwrap();
        let who = Who::Session { runner: "claude", id: "s1", title: Some("fix the loop") };
        let near = Vec::new();
        assert_eq!(
            city.agents,
            vec![Agent {
                who,
                colour: None,
                at: Some("src/main.rs"),
                work: None,
                near,
                last: Vec::new(),
                busy: true,
                subagents: 0,
                station: Some(Station::Files),
                act: None,
                line: Some("files · src/main.rs".into()),
                edited: None,
                followed: false,
                context: None,
                mood: None,
                sent_at: None,
                subs: Vec::new(),
                needs: false,
                over: false,
                from: "/code/app",
            }]
        );
        assert_eq!(city.lit, vec![Lit { label: "src/main.rs", colour: None, running: true, from: "/code/app" }]);
        m.update(Action::SetSessions { found: vec![found(true, "shell", "cargo test")], day: 0 });
        assert_eq!(agents(&m), Some(vec![(0, None)]), "a shell line: at no file");
        m.update(Action::SetSessions { found: vec![found(false, "files", "src/main.rs")], day: 0 });
        assert_eq!(agents(&m), Some(vec![]));
        // Quiet long enough, its card needs the person: back, marked, over its last file.
        m.update(Action::SessionQuiet { ms: 1_000 });
        m.update(Action::Tick { now: 60_000 }.sent_by(Origin::System));
        assert_eq!(agents(&m), Some(vec![(0, Some("src/main.rs"))]));
        assert!(m.empty_places().first().and_then(|at| m.city_at(*at)).is_some_and(|c| c.agents[0].needs));
        // A task's space of the checkout: there too.
        let mut m = task_in_app();
        m.update(Action::SetSessions { found: vec![found(true, "files", "src/main.rs")], day: 0 });
        let shown = m.empty_places().first().and_then(|at| m.city_at(*at));
        let who = shown.map(|c| c.agents.iter().map(|a| a.who).collect::<Vec<_>>());
        assert!(who.is_some_and(|w| w.contains(&Who::Session {
            runner: "claude",
            id: "s1",
            title: Some("fix the loop")
        })));
    }

    /// A `claude` in the user's terminal at work in the checkout is followed by its file while
    /// its city shows: its history plays nothing (no flash of a read long done); a read after it
    /// lights its file, floats it there and flashes, as a chat's does.
    #[test]
    fn a_terminal_session_followed_by_its_file_plays_as_a_chat() {
        let mut m = listed();
        m.update(Action::RepoClick { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        let found = crate::sessions::Found {
            runner: "claude".into(),
            id: "s1".into(),
            cwd: "/code/app".into(),
            repo: "/code/app".into(),
            started: Some(1),
            len: None,
            last_activity: Some(2),
            active: true,
            station: Some("shell".into()),
            label: Some("cargo test".into()),
            title: None,
            model: None,
            held: true,
            subagents: 0,
            sub_files: Vec::new(),
        };
        m.update(Action::SetSessions { found: vec![found.clone()], day: 0 }.sent_by(Origin::System));
        let follows: Vec<(String, String)> =
            m.city_follows().into_iter().map(|(r, id, cwd)| (format!("{}:{id}", r.name()), cwd)).collect();
        assert_eq!(follows, [("claude:s1".to_string(), "/code/app".to_string())]);
        let read = |id: &str, path: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Read".into(),
            station: Station::Files,
            label: path.into(),
            detail: Text::new(&format!("/code/app/{path}")),
            diff: None,
            gist: None,
        };
        let session = |m: &mut Model, events: Vec<Event>, at: u64| {
            m.update(Action::Tick { now: at }.sent_by(Origin::System));
            let (runner, id) = ("claude".into(), "s1".into());
            m.update(Action::SessionEvents { runner, id, events, at }.sent_by(Origin::System));
        };
        // Its history, read in two batches: nothing plays while it comes, nor after.
        session(&mut m, vec![Event::WatchFromStart, read("h", "src/old.rs")], 900);
        assert_eq!(city(&m).map(|c| c.glimpses.len()), Some(0), "its history, coming in, plays nothing");
        let said = Event::UserText { text: Text::new("made-up words"), images: Vec::new() };
        session(&mut m, vec![end("h"), said, Event::CaughtUp], 1_000);
        assert_eq!(city(&m).map(|c| c.glimpses.len()), Some(0), "its history plays nothing");
        assert_eq!(city(&m).map(|c| c.agents[0].mood), Some(None), "its last message, history: not just sent");
        // A read now: lit, the agent over it, glimpsed.
        session(&mut m, vec![read("r", "src/main.rs")], 2_000);
        let shown = city(&m).unwrap();
        assert_eq!(
            shown.agents.iter().map(|a| (a.at, a.station)).collect::<Vec<_>>(),
            [(Some("src/main.rs"), Some(Station::Files))]
        );
        assert!(shown.lit.iter().any(|l| l.label == "src/main.rs"), "{:?}", shown.lit);
        let glimpses: Vec<Vec<String>> = shown.glimpses.iter().map(|g| g.scope.clone()).collect();
        assert_eq!(glimpses, [vec!["src/main.rs".to_string()]]);
        // Ended and held a while, as a chat's: the shell is woken when the hold ends.
        session(&mut m, vec![end("r")], 2_010);
        assert_eq!(city(&m).map(|c| c.agents[0].at), Some(Some("src/main.rs")));
        assert_eq!(m.next_due(), Some(2_010 + crate::activity::HOLD_MS));
        // Quiet, its card needs the person: followed, and it waits over the file it read, though
        // the listing names none.
        let quiet = crate::sessions::Found { active: false, station: None, label: None, ..found.clone() };
        m.update(Action::SetSessions { found: vec![quiet], day: 0 }.sent_by(Origin::System));
        m.update(Action::SessionQuiet { ms: 1_000 });
        m.update(Action::Tick { now: 60_000 }.sent_by(Origin::System));
        assert_eq!(m.city_follows().len(), 1);
        // Followed again from the start (its reader went with its work): its history says where.
        session(&mut m, vec![Event::WatchFromStart, read("r", "src/main.rs"), end("r"), Event::CaughtUp], 60_000);
        let waits = city(&m).map(|c| c.agents.iter().map(|a| (a.at, a.needs)).collect::<Vec<_>>());
        assert_eq!(waits, Some(vec![(Some("src/main.rs"), true)]));
        // No longer at work: nothing followed.
        m.update(Action::SetSessions { found: vec![], day: 0 }.sent_by(Origin::System));
        assert!(m.city_follows().is_empty());
        // Started in a folder below the checkout: its relative paths are from there.
        let below = crate::sessions::Found { id: "s2".into(), cwd: "/code/app/src".into(), ..found.clone() };
        m.update(Action::SetSessions { found: vec![below], day: 0 }.sent_by(Origin::System));
        let cat = Event::ToolStart {
            id: "c".into(),
            parent: None,
            tool: "Bash".into(),
            station: Station::Shell,
            label: "cat".into(),
            detail: Text::new("cat lib.rs"),
            diff: None,
            gist: None,
        };
        m.update(Action::Tick { now: 9_000 }.sent_by(Origin::System));
        let grep = Event::ToolStart {
            id: "g".into(),
            parent: None,
            tool: "Grep".into(),
            station: Station::Files,
            label: "src/ui".into(),
            detail: Text::new(r#"{"pattern":"a","path":"ui"}"#),
            diff: None,
            gist: None,
        };
        let events = vec![Event::WatchFromStart, Event::CaughtUp, cat, end("c"), grep];
        m.update(
            Action::SessionEvents { runner: "claude".into(), id: "s2".into(), events, at: 9_000 }
                .sent_by(Origin::System),
        );
        let scopes: Vec<Vec<String>> = city(&m).unwrap().glimpses.iter().map(|g| g.scope.clone()).collect();
        assert_eq!(scopes, [vec!["src/lib.rs".to_string()], vec!["src/ui".to_string()]]);
        assert_eq!(city(&m).unwrap().agents[0].near, ["src/ui"], "its search's folder, from where it started");
    }

    /// The owner's case: a `claude` in another terminal, its own file quiet while its sub-agents
    /// work (in worktrees of the repository, under a temp folder). Read at work by their files,
    /// it is an agent of the city with its sub-agents counted, and their files are lit by name.
    #[test]
    fn a_terminal_session_waiting_on_its_subagents_floats_with_them_and_lights_their_files() {
        let mut m = listed();
        m.update(Action::RepoClick { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        let found = crate::sessions::Found {
            runner: "claude".into(),
            id: "s1".into(),
            cwd: "/code/app".into(),
            repo: "/code/app".into(),
            started: Some(1),
            len: None,
            last_activity: Some(2),
            active: false,
            station: Some("agents".into()),
            label: Some("Explore".into()),
            title: None,
            model: None,
            held: true,
            subagents: 2,
            sub_files: vec!["src/lib.rs".into(), "docs/a.md".into()],
        };
        m.update(Action::SetSessions { found: vec![found], day: 0 }.sent_by(Origin::System));
        let city = city(&m).unwrap();
        assert_eq!(
            city.agents.iter().map(|a| (a.at, a.subagents, a.station)).collect::<Vec<_>>(),
            [(None, 2, Some(Station::Agents))]
        );
        let lit: Vec<&str> = city.lit.iter().map(|lit| lit.label).collect();
        assert_eq!(lit, ["src/lib.rs", "docs/a.md"]);
    }

    /// An agent floats over the file it is at now: its newest call's; with a shell line its
    /// newest, at none, still working; its turn over, it waits on the person.
    #[test]
    fn an_agent_is_at_its_newest_file_while_it_works() {
        let mut m = task_in_app();
        assert_eq!(agents(&m), Some(vec![(1, None)]), "its first turn runs, at no file yet");
        events(&mut m, vec![Event::TurnStarted, call("a", Station::Files, "src/main.rs")]);
        assert_eq!(agents(&m), Some(vec![(1, Some("src/main.rs"))]));
        assert_eq!(city(&m).unwrap().agents[0].colour, m.tasks.get(1).and_then(|task| task.colour));
        // Two calls run: the newer one's file, whichever sorts first.
        events(&mut m, vec![call("b", Station::Files, "docs/a.md")]);
        assert_eq!(agents(&m), Some(vec![(1, Some("docs/a.md"))]));
        // The newer ends: the older still runs, and is where it is.
        events(&mut m, vec![end("b"), call("c", Station::Shell, "cargo test")]);
        assert_eq!(agents(&m), Some(vec![(1, Some("src/main.rs"))]));
        events(&mut m, vec![end("a")]);
        m.update(Action::Tick { now: 5 + crate::activity::HOLD_MS }.sent_by(Origin::System));
        assert_eq!(agents(&m), Some(vec![(1, None)]), "a shell line, the hold over: at no file");
        events(&mut m, vec![end("c"), Event::TurnFinished { outcome: Outcome::Completed }]);
        // Its turn over, the task needs the person: it waits, marked, over its last file.
        assert_eq!(agents(&m), Some(vec![(1, Some("src/main.rs"))]));
        assert!(city(&m).is_some_and(|c| c.agents[0].needs));
    }

    /// The owner's case: a chat whose turn is a Skill call, then shell lines, no file read or
    /// edited. The agent is in the city from its first event, at no file (so it hovers).
    #[test]
    fn an_agent_of_a_skill_and_shell_lines_shows_from_its_first_event() {
        let mut m = task_in_app();
        let tool = |id: &str, tool: &str, station: Station, label: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: tool.into(),
            station,
            label: label.into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        let turn = [
            vec![Event::TurnStarted],
            vec![tool("a", "Skill", Station::Skills, "review")],
            vec![end("a"), tool("b", "Bash", Station::Shell, "git status")],
            vec![end("b"), tool("c", "Bash", Station::Shell, "cargo test")],
            vec![end("c")],
        ];
        for (n, step) in turn.into_iter().enumerate() {
            events(&mut m, step);
            assert_eq!(agents(&m), Some(vec![(1, None)]), "after step {n}");
            assert_eq!(labels(&m), Some(vec![]), "nothing lit, step {n}");
        }
    }

    /// The owner's third case: shell lines only, each `cd <checkout> && <cmd> <path>`. While one
    /// runs, the agent is near the paths it names (the shell puts it over that building or
    /// plinth) and busy; between calls, near none and not busy; a file call wins over a line.
    #[test]
    fn a_shell_line_puts_its_agent_near_the_paths_it_names() {
        let mut m = task_in_app();
        let bash = |id: &str, line: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Bash".into(),
            station: Station::Shell,
            label: line.split(' ').nth(3).unwrap_or("").into(),
            detail: Text::new(line),
            diff: None,
            gist: None,
        };
        let near = |m: &Model| city(m).map(|city| (city.agents[0].near.clone(), city.agents[0].busy));
        events(&mut m, vec![Event::TurnStarted]);
        assert_eq!(near(&m), Some((vec![], false)));
        let lines = [
            ("a", "cd /code/app && cat src/main.rs", vec!["src/main.rs"]),
            ("b", "cd /code/app && rg -n loop src/model docs", vec!["src/model", "docs"]),
            ("c", "cd /code/app && git log --oneline -5", vec![]),
            ("d", "cd /code/app && wc -l src/lib.rs src/main.rs", vec!["src/lib.rs", "src/main.rs"]),
        ];
        for (id, line, want) in lines {
            events(&mut m, vec![bash(id, line)]);
            let want: Vec<String> = want.into_iter().map(String::from).collect();
            assert_eq!(near(&m), Some((want, true)), "{line}");
            assert_eq!(agents(&m), Some(vec![(1, None)]), "{line}");
            events(&mut m, vec![end(id)]);
            assert_eq!(near(&m), Some((vec![], false)), "{line}: ended");
        }
        // A file call beside a running line: at the file, near nothing.
        events(&mut m, vec![bash("e", "cd /code/app && cat docs/a.md"), call("f", Station::Files, "src/x.rs")]);
        assert_eq!(agents(&m), Some(vec![(1, Some("src/x.rs"))]));
        assert_eq!(near(&m), Some((vec![], true)));
    }

    /// An agent CLI in one of our panes, working in the checkout, shows by its process alone (no
    /// session read, no setting): in a workspace's city of that checkout, hovering; not for
    /// another checkout; gone with its pane.
    #[test]
    fn an_agent_cli_in_a_pane_shows_by_its_process() {
        let mut m = listed();
        m.update(Action::RepoClick { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let pane = m.focus_terminal(true).unwrap();
        m.update(Action::NewTab);
        let found = |cwd: &str| crate::sessions::PaneAgent { pane, runner: "claude".into(), cwd: cwd.into() };
        m.update(Action::PaneAgents { found: vec![found("/code/app/src")] }.sent_by(Origin::System));
        fn who(m: &Model) -> Option<Vec<String>> {
            city(m).map(|c| c.agents.iter().map(|a| format!("{:?} {:?}", a.who, a.at)).collect())
        }
        let want = format!("{:?} None", Who::Pane { pane, runner: "claude" });
        assert_eq!(who(&m), Some(vec![want]));
        m.update(Action::PaneAgents { found: vec![found("/code/application")] }.sent_by(Origin::System));
        assert_eq!(who(&m), Some(vec![]), "another checkout's");
        // Its session read too (`sessions` on): shown by the session, not twice.
        let session = crate::sessions::Found {
            runner: "claude".into(),
            id: "s1".into(),
            cwd: "/code/app/src".into(),
            repo: "/code/app".into(),
            started: Some(1),
            len: None,
            last_activity: Some(2),
            active: true,
            station: None,
            label: None,
            title: None,
            model: None,
            held: true,
            subagents: 0,
            sub_files: Vec::new(),
        };
        m.update(Action::PaneAgents { found: vec![found("/code/app/src")] }.sent_by(Origin::System));
        m.update(Action::SetSessions { found: vec![session], day: 0 });
        assert_eq!(who(&m).map(|w| w.len()), Some(1));
        assert!(who(&m).is_some_and(|w| w[0].starts_with("Session")), "{:?}", who(&m));
        // Its pane known to run another session, idle: the one at work hides its icon no more.
        let mine = crate::sessions::InPane {
            pane,
            runner: "claude".into(),
            id: "s0".into(),
            len: None,
            last_activity: Some(1),
            waits_for: None,
            cwd: Some("/code/app/src".into()),
            busy: false,
        };
        m.update(Action::SessionsInPanes { found: vec![mine] }.sent_by(Origin::System));
        assert_eq!(who(&m).map(|w| w.len()), Some(2), "{:?}", who(&m));
        m.update(Action::SessionsInPanes { found: vec![] }.sent_by(Origin::System));
        m.update(Action::SetSessions { found: vec![], day: 0 });
        m.update(Action::PaneAgents { found: vec![found("/code/app")] }.sent_by(Origin::System));
        m.update(Action::Close { pane: Some(pane) });
        assert_eq!(who(&m).map(|w| w.len()), Some(0), "its pane closed");
    }

    /// A task's session waits when it is listed and its task, the first that has it, waits.
    #[test]
    fn a_listed_session_of_a_waiting_task_waits() {
        let mut m = task_in_app();
        events(&mut m, vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }]);
        assert!(m.task_waits(1));
        let link = crate::sessions::Link { runner: "claude".into(), id: "s1".into(), state: None };
        m.tasks.list[0].session = Some(link);
        assert!(m.sessions_waiting().is_empty(), "its session is not listed");
        let found = |id: &str| crate::sessions::Found {
            runner: "claude".into(),
            id: id.into(),
            cwd: "/code/app".into(),
            repo: "/code/app".into(),
            started: Some(1),
            len: None,
            last_activity: Some(2),
            active: false,
            station: None,
            label: None,
            title: None,
            model: None,
            held: false,
            subagents: 0,
            sub_files: Vec::new(),
        };
        m.found = vec![found("s0"), found("s1")];
        assert_eq!(m.sessions_waiting(), [("claude".to_string(), "s1".to_string())]);
        // An earlier task that has it and does not wait: the session is that one's.
        let mut first = m.tasks.list[0].clone();
        (first.id, first.dismissed) = (0, true);
        m.tasks.list.insert(0, first);
        assert!(m.sessions_waiting().is_empty());
    }

    /// A task under Needs you whose session runs in one of our panes: drawn by its task, once,
    /// not by its pane's process too.
    #[test]
    fn a_waiting_tasks_agent_in_a_pane_shows_once() {
        let mut m = task_in_app();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let pane = m.focus_terminal(true).unwrap();
        m.update(Action::NewTab);
        let link = crate::sessions::Link { runner: "claude".into(), id: "s1".into(), state: None };
        m.tasks.list[0].session = Some(link);
        events(&mut m, vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }]);
        let agent = crate::sessions::PaneAgent { pane, runner: "claude".into(), cwd: "/code/app".into() };
        m.update(Action::PaneAgents { found: vec![agent] }.sent_by(Origin::System));
        let session = crate::sessions::Found {
            runner: "claude".into(),
            id: "s1".into(),
            cwd: "/code/app".into(),
            repo: "/code/app".into(),
            started: Some(1),
            len: None,
            last_activity: Some(2),
            active: false,
            station: None,
            label: None,
            title: None,
            model: None,
            held: true,
            subagents: 0,
            sub_files: Vec::new(),
        };
        m.update(Action::SetSessions { found: vec![session], day: 0 }.sent_by(Origin::System));
        let mine = crate::sessions::InPane {
            pane,
            runner: "claude".into(),
            id: "s1".into(),
            len: None,
            last_activity: Some(1),
            waits_for: None,
            cwd: Some("/code/app".into()),
            busy: false,
        };
        m.update(Action::SessionsInPanes { found: vec![mine] }.sent_by(Origin::System));
        let who = city(&m).map(|c| c.agents.iter().map(|a| (a.who, a.needs)).collect::<Vec<_>>());
        assert_eq!(who, Some(vec![(Who::Task(1), true)]));
    }

    /// A file read for an instant stays lit, and its agent over it, `HOLD_MS` after its call
    /// ends while the agent works (a shell line that names no path); then both go, and the
    /// shell is told to look again then (`due`). A path the shell line names wins at once.
    #[test]
    fn a_quick_read_holds_its_file_and_agent_a_while() {
        let mut m = task_in_app();
        let at = |m: &mut Model, events: Vec<Event>, now: u64| {
            m.update(Action::Tick { now }.sent_by(Origin::System));
            m.update(Action::AgentEvents { task: Subject::Task(1), events, at: now }.sent_by(Origin::System));
        };
        let shell = |id: &str, line: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Bash".into(),
            station: Station::Shell,
            label: line.into(),
            detail: Text::new(line),
            diff: None,
            gist: None,
        };
        fn held(m: &Model) -> Option<(Option<&str>, Vec<&str>)> {
            city(m).map(|c| (c.agents[0].at, c.lit.iter().map(|l| l.label).collect()))
        }
        at(&mut m, vec![Event::TurnStarted, call("r", Station::Files, "src/main.rs")], 1_000);
        at(&mut m, vec![end("r"), shell("s", "cargo test")], 1_005);
        assert_eq!(held(&m), Some((Some("src/main.rs"), vec!["src/main.rs"])), "held");
        let until = 1_005 + crate::activity::HOLD_MS;
        // Just before it ends, held still; at its end the shell looks again.
        m.update(Action::Tick { now: until - 1 }.sent_by(Origin::System));
        assert_eq!(held(&m), Some((Some("src/main.rs"), vec!["src/main.rs"])), "held still");
        assert!(!m.due(until - 1) && m.due(until), "the shell looks again when the hold ends");
        m.update(Action::Tick { now: until }.sent_by(Origin::System));
        assert_eq!(held(&m), Some((None, vec![])), "let go");
        // Two reads ended apart: each hold's end is due in turn, and the shell wakes for the first.
        at(&mut m, vec![call("a", Station::Files, "src/a.rs")], 3_000);
        at(&mut m, vec![end("a"), call("b", Station::Files, "src/b.rs")], 3_000);
        at(&mut m, vec![end("b"), shell("u", "cargo test")], 3_500);
        let hold = crate::activity::HOLD_MS;
        assert_eq!(m.next_due(), Some(3_000 + hold));
        assert!(m.due(3_000 + hold) && !m.due(3_000 + hold - 1));
        m.update(Action::Tick { now: 3_000 + hold }.sent_by(Origin::System));
        assert_eq!(held(&m), Some((Some("src/b.rs"), vec!["src/b.rs"])), "the first let go, the second held");
        m.update(Action::Tick { now: 3_500 + hold }.sent_by(Origin::System));
        assert_eq!(held(&m), Some((None, vec![])));
        // A shell line naming a path: there at once, the held file lit still.
        at(&mut m, vec![call("r2", Station::Files, "src/lib.rs")], 5_000);
        at(&mut m, vec![end("r2"), shell("t", "ls src/")], 5_010);
        let city = city(&m).unwrap();
        assert_eq!((city.agents[0].at, city.agents[0].near.clone()), (None, vec!["src".to_string()]));
        assert_eq!(city.lit.iter().map(|l| l.label).collect::<Vec<_>>(), ["src/lib.rs"]);
    }

    /// An agent carries the call it runs now as the sidebar says it: its station (the dial's
    /// glyph) and its line (the agent chip's label, `talk::call_line`); none once it ends.
    #[test]
    fn an_agent_carries_its_calls_station_and_the_sidebars_line() {
        let mut m = task_in_app();
        events(&mut m, vec![Event::TurnStarted, call("s", Station::Shell, "cargo test")]);
        let shown = city(&m).unwrap();
        let chat = m.chat(&Subject::Task(1)).unwrap();
        assert_eq!(
            (shown.agents[0].station, shown.agents[0].line.as_deref()),
            (Some(Station::Shell), Some("cargo test"))
        );
        assert_eq!(shown.agents[0].line, chat.transcript.live_label().and_then(talk::call_line), "the chip's");
        // Its command, once known: never its secrets, nor the folder it goes to first.
        let run = Event::ToolStart {
            id: "s2".into(),
            parent: None,
            tool: "Bash".into(),
            station: Station::Shell,
            label: "shell".into(),
            detail: Text::new("cd /Users/me/app && ./deploy --fast --token=sk-ant-api03-abcdefghijklmnopqrstuvwx"),
            diff: None,
            gist: None,
        };
        events(&mut m, vec![end("s"), run]);
        let line = city(&m).unwrap().agents[0].line.clone().unwrap();
        assert!(line.starts_with("./deploy --fast --token=") && !line.contains("abcdef"), "{line}");
        // Never that of a sub-agent left running in the background.
        let child = Event::ToolStart {
            id: "c".into(),
            parent: Some("gone".into()),
            tool: "Bash".into(),
            station: Station::Shell,
            label: "sleep".into(),
            detail: Text::new("sleep 30"),
            diff: None,
            gist: None,
        };
        events(&mut m, vec![child]);
        assert_eq!(city(&m).unwrap().agents[0].line.as_ref(), Some(&line));
        events(&mut m, vec![end("s2"), end("c")]);
        let ended = city(&m).unwrap();
        assert_eq!((ended.agents[0].station, ended.agents[0].line.as_deref()), (None, None));
    }

    /// An agent carries its context used as the dial says it: the share and its level, none
    /// before any usage is known.
    #[test]
    fn an_agent_carries_its_context_used_as_the_dial() {
        use crate::activity::Level;
        let mut m = task_in_app();
        events(&mut m, vec![Event::TurnStarted]);
        assert_eq!(city(&m).map(|c| c.agents[0].context), Some(None));
        let usage =
            |context| Event::Usage { context: Some(context), window: Some(200), cost_micro_usd: None, output: None };
        events(&mut m, vec![usage(50)]);
        assert_eq!(city(&m).map(|c| c.agents[0].context), Some(Some((0.25, Level::Calm))));
        events(&mut m, vec![usage(150)]);
        assert_eq!(city(&m).map(|c| c.agents[0].context), Some(Some((0.75, Level::Amber))));
        let dial = m.chat(&Subject::Task(1)).map(|chat| chat.transcript.dial(0));
        assert_eq!(dial.map(|d| (d.context, d.level)), Some((Some(0.75), Level::Amber)), "the dial's");
    }

    /// Between its calls an agent's mood: a message just sent to it, then thinking, talking as
    /// its reply streams, thinking again; none while a call runs or once its turn is over.
    #[test]
    fn an_agent_thinks_talks_and_shows_a_message_sent() {
        use crate::transcript::Mood;
        let mut m = task_in_app();
        let at = |m: &mut Model, events: Vec<Event>, now: u64| {
            m.update(Action::Tick { now }.sent_by(Origin::System));
            m.update(Action::AgentEvents { task: Subject::Task(1), events, at: now }.sent_by(Origin::System));
        };
        let mood = |m: &Model| city(m).and_then(|c| c.agents.first().and_then(|a| a.mood));
        // Its first message was sent as it started (at 0): long ago by 10 s.
        at(&mut m, vec![Event::TurnStarted], 10_000);
        assert_eq!(mood(&m), Some(Mood::Thinking));
        at(&mut m, vec![Event::TextDelta { text: Text::new("Hel") }], 10_100);
        assert_eq!(mood(&m), Some(Mood::Talking));
        at(&mut m, vec![Event::Text { text: Text::new("Hello") }], 10_200);
        assert_eq!(mood(&m), Some(Mood::Thinking));
        at(&mut m, vec![call("s", Station::Shell, "cargo test")], 10_300);
        assert_eq!(mood(&m), None, "a call runs");
        // A reply streams while the call runs: still the call's, no mood.
        at(&mut m, vec![Event::TextDelta { text: Text::new("so") }], 10_400);
        assert_eq!(mood(&m), None, "a call runs, a reply beside it");
        at(&mut m, vec![end("s"), Event::UserText { text: Text::new("and the docs"), images: Vec::new() }], 20_000);
        assert_eq!(mood(&m), Some(Mood::Sent));
        let until = 20_000 + crate::transcript::SENT_MS;
        assert_eq!(m.next_due(), Some(until), "the shell looks again when it ends");
        m.update(Action::Tick { now: until }.sent_by(Origin::System));
        assert_eq!(mood(&m), Some(Mood::Thinking), "sent a while ago");
    }

    /// Each sub-agent its agent runs is one of its small icons, at its own newest running call:
    /// a file's (its label), else none, with its station; one that ends goes.
    #[test]
    fn an_agents_sub_agents_each_carry_their_own_call() {
        let mut m = task_in_app();
        let start = |id: &str, parent: Option<&str>, tool: &str, station: Station, label: &str| Event::ToolStart {
            id: id.into(),
            parent: parent.map(str::to_string),
            tool: tool.into(),
            station,
            label: label.into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        events(
            &mut m,
            vec![
                Event::TurnStarted,
                start("a", None, "Agent", Station::Agents, "Explore"),
                start("b", None, "Agent", Station::Agents, "Explore"),
                start("a1", Some("a"), "Read", Station::Files, "src/x.rs"),
                start("b1", Some("b"), "Bash", Station::Shell, "cargo test"),
            ],
        );
        fn subs(m: &Model) -> Option<Vec<(String, Option<Station>, Option<String>)>> {
            let c = city(m)?;
            let subs = c.agents[0].subs.iter();
            Some(subs.map(|s| (s.id.to_string(), s.station, s.at.map(str::to_string))).collect())
        }
        let want = vec![
            ("a".to_string(), Some(Station::Files), Some("src/x.rs".to_string())),
            ("b".to_string(), Some(Station::Shell), None),
        ];
        assert_eq!(subs(&m), Some(want));
        // Their calls are theirs: the agent is at no file, by its own call (no shell beam of b's).
        let own = city(&m).map(|c| (c.agents[0].at.clone(), c.agents[0].station));
        assert_eq!(own, Some((None, Some(Station::Agents))));
        // What each file call does is its own: a search that ended leaves the read that runs.
        let acts = |m: &Model| city(m).map(|c| c.agents[0].subs.iter().map(|s| s.act).collect::<Vec<_>>());
        assert_eq!(acts(&m), Some(vec![Some(FileAct::Read), None]));
        events(&mut m, vec![start("a2", Some("a"), "Grep", Station::Files, "src/x.rs")]);
        assert_eq!(acts(&m), Some(vec![Some(FileAct::Search), None]));
        events(&mut m, vec![end("a2")]);
        assert_eq!(acts(&m), Some(vec![Some(FileAct::Read), None]));
        // b's call ends, then b itself: gone.
        events(&mut m, vec![end("b1"), end("b")]);
        assert_eq!(subs(&m).map(|s| s.len()), Some(1));
    }

    /// A disc stays with its agent's own work: at no file over the one it was last at, a search over the
    /// folder it covers, and a sub-agent's file is never its own. Its line says how many run.
    #[test]
    fn an_agent_at_no_file_stays_at_its_own_last_one() {
        let mut m = task_in_app();
        let start = |id: &str, parent: Option<&str>, tool: &str, station: Station, label: &str, detail: &str| {
            let (id, parent) = (id.into(), parent.map(str::to_string));
            let (tool, label, detail) = (tool.into(), label.into(), Text::new(detail));
            Event::ToolStart { id, parent, tool, station, label, detail, diff: None, gist: None }
        };
        type Place = (Option<String>, Option<String>, Vec<String>, Option<String>);
        let place = |m: &Model| -> Option<Place> {
            let a = city(m)?.agents.into_iter().next()?;
            Some((a.at.map(str::to_string), a.last.first().map(|file| file.to_string()), a.near, a.line))
        };
        let own = |s: &str| Some(s.to_string());
        events(&mut m, vec![Event::TurnStarted, start("r", None, "Read", Station::Files, "src/x.rs", "src/x.rs")]);
        assert_eq!(place(&m).map(|p| p.0), Some(own("src/x.rs")));
        let grep = r#"{"pattern":"a","path":"/code/app/src"}"#;
        events(&mut m, vec![end("r"), start("g", None, "Grep", Station::Files, "app/src", grep)]);
        let (_, last, near, _) = place(&m).unwrap();
        assert_eq!((last, near), (own("src/x.rs"), vec!["src".to_string()]), "a search is at no one file");
        events(&mut m, vec![end("g"), start("a", None, "Agent", Station::Agents, "Explore", "")]);
        events(&mut m, vec![start("a1", Some("a"), "Read", Station::Files, "src/y.rs", "src/y.rs")]);
        assert_eq!(place(&m), Some((None, own("src/x.rs"), vec![], own("1 sub-agent"))));
        events(&mut m, vec![end("a1"), end("a")]);
        let held = place(&m).map(|p| (p.0, p.1));
        assert_eq!(
            held,
            Some((own("src/x.rs"), own("src/x.rs"))),
            "back at its own: its sub-agent's file left with it"
        );
        // Its own shell call beside its sub-agent's read: its line is its own.
        let explore = start("b", None, "Agent", Station::Agents, "Explore", "");
        let shell = start("s", None, "Bash", Station::Shell, "cargo", "cargo test");
        let read = start("b1", Some("b"), "Read", Station::Files, "src/y.rs", "src/y.rs");
        events(&mut m, vec![explore, shell, read]);
        assert_eq!(place(&m).and_then(|p| p.3), own("cargo test"));
        events(&mut m, vec![end("b1"), end("b"), end("s")]);
        // A file of no city's keeps the one before it to stand at.
        events(&mut m, vec![start("t", None, "Read", Station::Files, "/tmp/x", "/tmp/x")]);
        assert_eq!(city(&m).map(|c| c.agents[0].last.clone()), Some(vec!["/tmp/x", "src/x.rs"]));
        // A quick search is seen: its folder a while past its end, until its next call.
        events(&mut m, vec![end("t"), start("q", None, "Grep", Station::Files, "app/src", grep), end("q")]);
        let near = |m: &Model| place(m).map(|p| p.2);
        assert_eq!(near(&m), Some(vec!["src".to_string()]));
        events(&mut m, vec![start("n", None, "Bash", Station::Shell, "cargo", "cargo test")]);
        assert_eq!(near(&m), Some(vec![]));
    }

    /// Its line says what a call does to its file, with the lines an edit changes, a moment past its end too.
    #[test]
    fn an_agents_line_says_what_it_does_to_its_file() {
        let mut m = task_in_app();
        let start = |id: &str, tool: &str, label: &str, change: Option<[&str; 2]>| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: tool.into(),
            station: Station::Files,
            label: label.into(),
            detail: Text::default(),
            diff: change.and_then(|[old, new]| {
                let input = serde_json::json!({ "file_path": label, "old_string": old, "new_string": new });
                crate::diff::claude("Edit", &input)
            }),
            gist: None,
        };
        let says = |m: &Model| city(m).map(|c| (c.agents[0].line.clone(), c.agents[0].edited));
        let line = |s: &str| Some(s.to_string());
        events(&mut m, vec![Event::TurnStarted, start("r", "Read", "src/dialog.rs", None)]);
        assert_eq!(says(&m), Some((line("reads dialog.rs"), None)));
        events(&mut m, vec![end("r"), start("e", "Edit", "src/dialog.rs", Some(["a", "b\nc"]))]);
        assert_eq!(says(&m), Some((line("edits dialog.rs"), Some((2, 1)))));
        events(&mut m, vec![end("e")]);
        assert_eq!(says(&m), Some((line("edits dialog.rs"), Some((2, 1)))), "a quick edit is read");
        // The call said is the one that runs, its own lines with it.
        let first = start("a", "Edit", "src/a.rs", Some(["a", "b"]));
        let second = start("b", "Edit", "src/dialog.rs", Some(["a", "b\nc"]));
        events(&mut m, vec![first, second, end("b")]);
        assert_eq!(says(&m), Some((line("edits a.rs"), Some((1, 1)))));
        events(&mut m, vec![end("a"), start("g", "Grep", "app/src", None), end("g")]);
        assert_eq!(says(&m), Some((line("searches src"), None)), "a quick search too");
        events(&mut m, vec![start("f", "Edit", "src/dialog.rs", Some(["a", "b"])), end("f")]);
        m.update(Action::Tick { now: 5 + crate::activity::HOLD_MS }.sent_by(Origin::System));
        assert_eq!(says(&m), Some((None, None)), "a moment, not all the while it thinks");
        // With no path its label is its tool's name.
        events(&mut m, vec![start("n", "Grep", "Grep", None)]);
        assert_eq!(says(&m), Some((line("searches"), None)));
    }

    /// One whose turn is over and that needs nothing stays, its trail the files it touched; one that
    /// touched none is gone, and one put on hold too.
    #[test]
    fn an_agent_whose_turn_is_over_stays_at_its_work() {
        let mut m = task_in_app();
        let read = |id: &str, label: &str| call(id, Station::Files, label);
        type Seen = Vec<(bool, bool, Vec<String>)>;
        let seen = |m: &Model| -> Seen {
            let agents = city(m).map(|c| c.agents).unwrap_or_default();
            agents.iter().map(|a| (a.over, a.needs, a.last.iter().map(|f| f.to_string()).collect())).collect()
        };
        let files = vec!["src/b.rs".to_string(), "src/a.rs".to_string()];
        events(&mut m, vec![Event::TurnStarted, read("a", "src/a.rs"), end("a"), read("b", "src/b.rs"), end("b")]);
        assert_eq!(seen(&m), vec![(false, false, files.clone())]);
        let id = m.tasks.list[0].id;
        m.tasks.list[0].state = crate::tasks::State::Done;
        m.chats.iter_mut().for_each(|chat| chat.transcript.live = false);
        assert_eq!(seen(&m), vec![(true, false, files)]);
        m.restore_snoozes(vec![(id, u64::MAX)]);
        assert_eq!(seen(&m), vec![], "snoozed from its header");
        m.finish.snoozed.clear();
        m.tasks.list[0].state = crate::tasks::State::Parked;
        assert_eq!(seen(&m), vec![], "on hold");
        m.tasks.list[0].state = crate::tasks::State::Done;
        m.chats.retain(|chat| chat.subject != Subject::Task(id));
        assert_eq!(seen(&m), vec![], "it touched nothing known");
    }

    /// What an agent asks, in its line: the question on show, or what it wants to run or use (never
    /// the JSON of its input).
    #[test]
    fn an_agent_that_needs_you_says_what_it_asks() {
        let mut m = task_in_app();
        let card = |ticket: u64, tool: &str, detail: &str| Event::Permission {
            ticket,
            tool: tool.into(),
            label: "fetch".into(),
            detail: Text::new(detail),
            len: detail.len(),
            cut: false,
            claim: Text::default(),
            questions: Vec::new(),
        };
        let line = |m: &Model| city(m).and_then(|c| c.agents[0].line.clone());
        events(&mut m, vec![Event::TurnStarted, card(1, "Bash", "command: git push\u{202e}")]);
        let asks = line(&m).unwrap();
        assert!(asks.starts_with("Wants to run: git push") && !asks.contains('\u{202e}'), "{asks}");
        events(&mut m, vec![Event::PermissionClosed { ticket: 1 }, card(2, "docs", "input: {\n  \"title\": \"x\"\n}")]);
        assert_eq!(line(&m).as_deref(), Some("Wants to use docs · fetch"));
    }

    /// An agent counts the sub-agents it runs: its `Agent`/`Task` calls not ended (a sub-agent's
    /// own calls are not its).
    #[test]
    fn an_agent_counts_the_subagents_it_runs() {
        let mut m = task_in_app();
        let agent = |id: &str, sub: bool| Event::ToolStart {
            id: id.into(),
            parent: sub.then(|| "p".into()),
            tool: "Agent".into(),
            station: Station::Agents,
            label: "Explore".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        let subs = |m: &Model| city(m).map(|c| c.agents[0].subagents);
        events(&mut m, vec![Event::TurnStarted, agent("a", false), agent("b", false), agent("c", true)]);
        assert_eq!(subs(&m), Some(2));
        events(&mut m, vec![end("a")]);
        assert_eq!(subs(&m), Some(1));
        events(&mut m, vec![end("b")]);
        assert_eq!(subs(&m), Some(0));
        // Interrupted: a call whose end never comes runs no more.
        events(&mut m, vec![agent("d", false), Event::TurnFinished { outcome: Outcome::Interrupted }]);
        assert_eq!(city(&m).map(|c| c.agents.iter().map(|a| a.subagents).sum::<usize>()), Some(0));
    }

    /// Reads and searches as the city's glimpses: a read's file, a search's scope (none: the
    /// whole checkout) and, once it ends, the files its result names; outside the checkout, none.
    #[test]
    fn an_agents_reads_and_searches_are_glimpses_of_the_city() {
        let mut m = task_in_app();
        let start = |id: &str, tool: &str, station: Station, detail: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: tool.into(),
            station,
            label: String::new(),
            detail: Text::new(detail),
            diff: None,
            gist: None,
        };
        let done = |id: &str, out: &str| Event::ToolEnd { id: id.into(), failed: false, output: Some(Text::new(out)) };
        events(
            &mut m,
            vec![
                Event::TurnStarted,
                start("r", "Read", Station::Files, "/code/app/src/main.rs"),
                start("x", "Read", Station::Files, "/etc/hosts"),
                start("g", "Grep", Station::Files, r#"{"pattern":"loop"}"#),
                start("b", "Bash", Station::Shell, "cd /code/app && rg -n loop src/model docs"),
                start("o", "Bash", Station::Shell, "rg password /etc"),
                start("e", "Bash", Station::Shell, "cd /elsewhere && rg -n loop"),
                start("c", "Bash", Station::Shell, "cd src && rg -n loop"),
            ],
        );
        let glimpses = |m: &Model| {
            city(m).map(|c| {
                c.glimpses
                    .iter()
                    .map(|g| (g.id.clone(), g.search, g.scope.clone(), g.found.clone()))
                    .collect::<Vec<_>>()
            })
        };
        let s = |v: &[&str]| v.iter().map(|p| p.to_string()).collect::<Vec<_>>();
        let want = vec![
            ("1:r".to_string(), false, s(&["src/main.rs"]), s(&[])),
            ("1:g".to_string(), true, s(&[]), s(&[])),
            ("1:b".to_string(), true, s(&["src/model", "docs"]), s(&[])),
            ("1:c".to_string(), true, s(&["src"]), s(&[])),
        ];
        assert_eq!(glimpses(&m), Some(want.clone()));
        events(
            &mut m,
            vec![done(
                "g",
                "/code/app/src/lib.rs:3:loop
src/main.rs:9:loop
/etc/x:1:loop",
            )],
        );
        // A result from where the search ran: `cd src && rg` names `ui/mod.rs`, `src/ui/mod.rs`.
        events(&mut m, vec![done("c", "ui/mod.rs:3:loop")]);
        let mut found = want;
        found[1].3 = s(&["src/lib.rs", "src/main.rs"]);
        found[3].3 = s(&["src/ui/mod.rs"]);
        assert_eq!(glimpses(&m), Some(found));
        // Its turn over: none.
        events(&mut m, vec![Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(glimpses(&m), Some(vec![]));
    }

    /// A task whose agent runs in a terminal floats in its
    /// city by its session at work, at its file, lit in its colour; once the session is idle, it is
    /// gone. A task with a live chat floats by its chat alone, never twice.
    #[test]
    fn a_task_in_a_terminal_floats_by_its_session() {
        let mut m = Model::default();
        let app = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![app] });
        m.update(Action::RepoClick { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::OpenCompose { text: "first".into() });
        m.update(Action::ComposeEnter);
        m.update(Action::Close { pane: None });
        assert!(m.chat(&Subject::Task(1)).is_none(), "its agent has no chat");
        let found = |id: &str, active: bool, station: &str, label: &str| crate::sessions::Found {
            runner: "codex".into(),
            id: id.into(),
            cwd: "/code/app".into(),
            repo: "/code/app".into(),
            started: Some(1),
            len: None,
            last_activity: Some(2),
            active,
            station: Some(station.into()),
            label: Some(label.into()),
            title: None,
            model: None,
            held: true,
            subagents: 0,
            sub_files: Vec::new(),
        };
        m.tasks.link(1, crate::sessions::Link { runner: "codex".into(), id: "s9".into(), state: None });
        m.update(Action::SetSessions { found: vec![found("s9", true, "files", "src/main.rs")], day: 0 });
        assert_eq!(agents(&m), Some(vec![(1, Some("src/main.rs"))]));
        let colour = m.tasks.get(1).and_then(|task| task.colour);
        assert_eq!(city(&m).unwrap().lit, vec![Lit { label: "src/main.rs", colour, running: true, from: "/code/app" }]);
        m.update(Action::SetSessions { found: vec![found("s9", true, "shell", "cargo test")], day: 0 });
        assert_eq!(agents(&m), Some(vec![(1, None)]), "a shell line: at the edge");
        m.update(Action::SetSessions { found: vec![], day: 0 });
        assert_eq!(agents(&m), Some(vec![]));
        // A task with a live chat: its chat decides; its session at work adds nothing.
        let mut m = task_in_app();
        m.tasks.link(1, crate::sessions::Link { runner: "codex".into(), id: "s9".into(), state: None });
        m.update(Action::SetSessions { found: vec![found("s9", true, "files", "src/lib.rs")], day: 0 });
        assert_eq!(agents(&m), Some(vec![(1, None)]), "its turn runs, at no file yet: once");
    }

    /// A workspace's city floats every task working in its folder, by task; a task's only its own.
    #[test]
    fn a_workspace_floats_every_working_task_and_a_task_only_its_own() {
        let mut m = task_in_app();
        events(&mut m, vec![Event::TurnStarted, call("a", Station::Files, "src/main.rs")]);
        // Started from Home: not in task 1's space, though in its checkout.
        m.update(Action::SpaceOpen { space: Owner::Home });
        m.update(Action::OpenCompose { text: "second >app".into() });
        m.update(Action::ComposeEnter);
        m.update(Action::AgentStarted { task: Subject::Task(2), session: None, at: 1 }.sent_by(Origin::System));
        let read = vec![Event::TurnStarted, call("b", Station::Files, "src/main.rs")];
        m.update(Action::AgentEvents { task: Subject::Task(2), events: read, at: 5 }.sent_by(Origin::System));
        m.update(Action::SpaceOpen { space: Owner::Task { id: 1 } });
        assert_eq!(agents(&m), Some(vec![(1, Some("src/main.rs"))]));
        m.update(Action::SpaceOpen { space: Owner::Home });
        m.update(Action::OpenRepo { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        assert_eq!(agents(&m), Some(vec![(1, Some("src/main.rs")), (2, Some("src/main.rs"))]));
    }

    /// The city of a repository's own folder has the agents of its worktrees too, each from its own
    /// checkout: a task's and a session's. A worktree's city has its own alone, a task's space its task's.
    #[test]
    fn the_repositorys_own_city_has_the_agents_of_its_worktrees() {
        fn from(m: &Model) -> Vec<(&str, Option<&str>)> {
            city(m).unwrap().agents.iter().map(|agent| (agent.from, agent.at)).collect()
        }
        let mut m = task_in_app();
        events(&mut m, vec![Event::TurnStarted, call("a", Station::Files, "src/main.rs")]);
        // Its agent moved into the worktree; a session of the user's runs there too, one in another repository.
        m.update(Action::SetRepos { repos: listed().repos });
        m.tasks.get_mut(1).unwrap().worktree = Some("/code/app-fix".into());
        assert_eq!(m.task_worktree(1), Some("/code/app-fix"));
        let session = |id: &str, repo: &str| crate::sessions::Found {
            station: Some("files".into()),
            label: Some("src/lib.rs".into()),
            held: true,
            ..crate::model::tests::session("claude", id, repo, true, 2)
        };
        m.at_work = vec![session("s1", "/code/app-fix"), session("s2", "/code/web")];
        m.update(Action::SpaceOpen { space: Owner::Home });
        m.update(Action::OpenRepo { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        assert_eq!(dir(&m), Some("/code/app"));
        let both = [("/code/app-fix", Some("src/main.rs")), ("/code/app-fix", Some("src/lib.rs"))];
        assert_eq!(from(&m), both);
        assert!(city(&m).unwrap().lit.iter().all(|lit| lit.from == "/code/app-fix"));
        assert!(m.city_follows().iter().any(|(_, id, _)| id == "s1") && m.city_follows().len() == 1);
        // The worktree's own city: the same two, its own.
        m.update(Action::OpenRepo { path: "/code/app-fix".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        assert_eq!((dir(&m), from(&m)), (Some("/code/app-fix"), both.to_vec()));
        // Another repository's: none of them.
        m.update(Action::OpenRepo { path: "/code/web".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        assert_eq!((dir(&m), from(&m)), (Some("/code/web"), vec![("/code/web", Some("src/lib.rs"))]));
        // Its task's own space, on the repository's folder: from the worktree it works in all the same.
        m.update(Action::SpaceOpen { space: Owner::Task { id: 1 } });
        m.update(Action::OpenRepo { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        assert_eq!((dir(&m), from(&m)[0]), (Some("/code/app"), ("/code/app-fix", Some("src/main.rs"))));
    }

    /// The Curtain shows one repository's city: first the one whose agents need the person, else at work;
    /// then each with an agent, a turn each. None with no agent, or once lifted.
    #[test]
    fn the_curtain_shows_the_city_of_the_repository_that_needs_you_most() {
        let draw = |m: &mut Model| {
            m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        };
        let shown = |m: &Model| m.curtain_shown().map(|c| (c.dir.to_string(), c.count.working, c.count.needs_you));
        let looks = |m: &mut Model, now: u64| {
            m.update(Action::Tick { now }.sent_by(Origin::System));
        };
        let session = |id: &str, repo: &str| crate::sessions::Found {
            held: true,
            ..crate::model::tests::session("claude", id, repo, true, 2)
        };
        // As `SetSessions` has them: listed, and at work.
        let works = |m: &mut Model, all: &[crate::sessions::Found]| (m.found, m.at_work) = (all.to_vec(), all.to_vec());
        // No agent anywhere: the plain Curtain, its face.
        let mut m = listed();
        draw(&mut m);
        assert_eq!((shown(&m), m.curtain.map(|c| c.city)), (None, Some(false)));
        assert!(!m.empty_places().contains(&At::Curtain) && m.city_at(At::Curtain).is_none());
        // One at work in a worktree comes: its repository's city, at the next look.
        let (s1, s2, s3) = (session("s1", "/code/app-fix"), session("s2", "/code/web"), session("s3", "/code/web"));
        works(&mut m, std::slice::from_ref(&s1));
        assert_eq!(shown(&m), None, "not before the next look");
        looks(&mut m, 1_000 + crate::curtain::PICK_MS);
        assert_eq!(shown(&m), Some(("/code/app".into(), 1, 0)));
        assert!(m.empty_places().contains(&At::Curtain));
        // Alone, it stays as long as it is.
        looks(&mut m, 60_000);
        assert_eq!((shown(&m), m.curtain.unwrap().turn.ends), (Some(("/code/app".into(), 1, 0)), None));
        // More at work elsewhere: that one's turn, once this one's is over and it has left.
        works(&mut m, &[s1, s2.clone(), s3.clone()]);
        looks(&mut m, 70_000);
        let gone = 70_000 + crate::curtain::turn::OUT_MS;
        looks(&mut m, gone - 1);
        assert_eq!(shown(&m), Some(("/code/app".into(), 1, 0)));
        assert!(!m.due(gone - 1) && m.due(gone));
        looks(&mut m, gone);
        assert_eq!(shown(&m), Some(("/code/web".into(), 2, 0)));
        // Every one with an agent is on the board, the city's marked; one with none only while its city shows.
        let board = |m: &Model, city: &str| {
            let rows = m.curtain_board(city).into_iter();
            rows.map(|row| (row.dir.unwrap_or_default(), row.count.working, row.here)).collect::<Vec<_>>()
        };
        let (app, web) = (("/code/app".to_string(), 1), ("/code/web".to_string(), 2));
        let on = |here: bool, (dir, working): &(String, usize)| (dir.clone(), *working, here);
        assert_eq!(board(&m, "/code/web"), [on(false, &app), on(true, &web)]);
        let quiet = Model { repos: m.repos.clone(), ..Model::default() };
        assert_eq!(board(&quiet, "/code/web"), [("/code/web".to_string(), 0, true)]);
        let begun = m.curtain.unwrap();
        let first = begun.since + crate::curtain::PICK_MS;
        assert_eq!((begun.listed, begun.turn.since), (first, gone), "one board from the first city on");
        // Then the first again, after a whole turn.
        let ends = gone + crate::curtain::turn::TURN_MS;
        assert_eq!(m.curtain.unwrap().turn.ends, Some(ends));
        looks(&mut m, ends);
        assert_eq!(shown(&m), Some(("/code/app".into(), 1, 0)));
        // Its agent done: it leaves at the next look.
        works(&mut m, &[s2.clone(), s3.clone()]);
        looks(&mut m, 100_000);
        looks(&mut m, 100_000 + crate::curtain::turn::OUT_MS);
        assert_eq!(shown(&m), Some(("/code/web".into(), 2, 0)));
        // None at work: its face, once the city has left.
        works(&mut m, &[]);
        looks(&mut m, 110_000);
        looks(&mut m, 110_000 + crate::curtain::turn::OUT_MS);
        assert_eq!((shown(&m), m.curtain.map(|c| c.city)), (None, Some(false)));
        works(&mut m, &[s2, s3]);
        looks(&mut m, 120_000);
        assert_eq!(shown(&m), Some(("/code/web".into(), 2, 0)));
        // It turns on the power adapter alone.
        assert_eq!((m.curtain_spins(false), m.curtain_spins(true)), (true, false));
        m.awake.power = crate::awake::Power::Battery;
        assert!(!m.curtain_spins(false));
        // Drawn at the clock's end, two at work: no overflow.
        let mut end = listed();
        works(&mut end, &[session("s1", "/code/app"), session("s2", "/code/web")]);
        end.update(Action::CurtainDraw { now: u64::MAX, seed: 7 }.sent_by(Origin::User));
        assert_eq!(end.curtain.unwrap().turn.ends, Some(u64::MAX));
        // Unlisted: none at once, its face back at the next look.
        m.update(Action::SetRepos { repos: vec![] });
        assert_eq!(shown(&m), None);
        assert!(m.due(130_000));
        looks(&mut m, 130_000);
        assert_eq!(m.curtain.map(|c| c.city), Some(false));
    }

    /// An agent CLI in a pane counts on the Curtain but for one at its prompt, its last turn long over.
    #[test]
    fn the_curtain_counts_no_agent_idle_at_its_prompt() {
        let now = 100 * crate::sessions::QUIET_MS;
        let counted = |ago: Option<u64>| {
            let mut m = listed();
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
            m.now = now;
            let (pane, runner) = (1, "claude".to_string());
            let agent = crate::sessions::PaneAgent { pane, runner: runner.clone(), cwd: "/code/app".into() };
            m.pane_agents = vec![agent];
            m.in_panes.extend(ago.map(|ago| crate::sessions::InPane {
                pane,
                runner,
                id: "s".into(),
                last_activity: Some(now - ago),
                len: None,
                waits_for: None,
                cwd: None,
                busy: false,
            }));
            m.curtain_counted("/code/app").count.working
        };
        assert_eq!((counted(None), counted(Some(0))), (1, 1), "its session not known, or at work");
        assert_eq!(counted(Some(2 * crate::sessions::QUIET_MS)), 0);
    }

    /// Its rows add up to the status bar's counts: a task between turns waits on its background task, dimmed
    /// on its city, a command's in background, any other at work; one in no listed repository has a row of its own; a done one is in none.
    #[test]
    fn the_curtains_board_adds_up_to_the_status_bar() {
        use crate::curtain::Count;
        use crate::tasks::{Assign, State};
        let mut m = task_in_app();
        m.update(Action::SetRepos { repos: listed().repos });
        let add = |m: &mut Model, state: State| {
            let (title, assign) = ("made-up".into(), Assign::default());
            m.update(Action::TaskAdd { title, priority: 3, state, tab: None, assign }.sent_by(Origin::Socket));
        };
        // In review with no agent: nothing of it works, nor runs.
        [State::NeedsYou, State::Running, State::Done, State::Review].into_iter().for_each(|state| add(&mut m, state));
        m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        let check = |m: &Model, app: Count| {
            let rows: Vec<_> = m.curtain_board("/code/app").into_iter().map(|row| (row.dir, row.count)).collect();
            let away = Count { working: 1, needs_you: 1, ..Count::default() };
            assert_eq!(rows, [(Some("/code/app".to_string()), app), (None, away)]);
            let sum = |of: fn(&Count) -> usize| rows.iter().map(|(_, n)| of(n)).sum::<usize>();
            let bar = m.agents();
            let counted = (sum(|n| n.working), sum(|n| n.background), sum(|n| n.needs_you));
            assert_eq!(counted, (bar.working, bar.background, bar.needs_you));
        };
        events(&mut m, vec![Event::TurnStarted, call("r", Station::Files, "src/lib.rs"), end("r")]);
        check(&m, Count { working: 1, ..Count::default() });
        let runs = Event::Subtask { id: Some("k".into()), description: Text::new("made-up") };
        events(
            &mut m,
            vec![call("k", Station::Shell, "made-up"), runs, Event::TurnFinished { outcome: Outcome::Completed }],
        );
        check(&m, Count { background: 1, ..Count::default() });
        assert_eq!(m.curtain_counted("/code/app").parts(), (Some("1 in background".into()), None));
        let agents = m.city_at(At::Curtain).unwrap().agents;
        assert!(agents.len() == 1 && agents[0].over && agents[0].line.is_none());
        // Terminal sessions, each once: between turns, not yet quiet (no city draws it); hidden: in none.
        let session = |id: &str, active: bool| crate::sessions::Found {
            held: true,
            ..crate::model::tests::session("claude", id, "/code/app", active, 2)
        };
        m.update(Action::SetSessions { found: vec![session("s1", false), session("s2", true)], day: 0 });
        check(&m, Count { working: 2, background: 1, queued: 0, needs_you: 0 });
        m.update(Action::SessionHide { runner: "claude".into(), id: "s2".into() }.sent_by(Origin::User));
        check(&m, Count { working: 1, background: 1, queued: 0, needs_you: 0 });
        // One a pane runs, not listed, asks: its repository's.
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let pane = m.panes.iter().find(|p| p.kind == Kind::Terminal).unwrap().id;
        let runner = "claude".to_string();
        m.pane_agents = vec![crate::sessions::PaneAgent { pane, runner: runner.clone(), cwd: "/code/app".into() }];
        m.in_panes = vec![crate::sessions::InPane {
            pane,
            runner,
            id: "s3".into(),
            last_activity: Some(1),
            len: None,
            waits_for: Some(crate::sessions::WaitsFor::Permission),
            cwd: None,
            busy: false,
        }];
        check(&m, Count { working: 1, background: 1, queued: 0, needs_you: 1 });
        // Snoozed in its turn: at work still, as its city draws it and the limit counts it.
        events(&mut m, vec![Event::TurnStarted]);
        check(&m, Count { working: 2, background: 0, queued: 0, needs_you: 1 });
        m.tasks.list[0].later = Some(crate::later::Later::back_at(u64::MAX));
        check(&m, Count { working: 2, background: 0, queued: 0, needs_you: 1 });
    }

    /// The Curtain's city names nothing: no line of what an agent does or asks, no change, no pull request,
    /// no agent whose work is over; the whole city, wherever the user left its camera.
    #[test]
    fn the_curtains_city_tells_no_one_what_agents_do_or_ask() {
        let mut m = task_in_app();
        m.update(Action::SetRepos { repos: listed().repos });
        events(&mut m, vec![Event::TurnStarted, call("r", Station::Files, "src/lib.rs"), end("r")]);
        let ask = Event::Permission {
            ticket: 7,
            tool: "Bash".into(),
            label: "git".into(),
            detail: Text::default(),
            len: 3,
            cut: false,
            claim: Text::default(),
            questions: Vec::new(),
        };
        events(&mut m, vec![ask]);
        // One at work in another repository: the one that waits comes first.
        m.at_work = vec![crate::sessions::Found {
            held: true,
            ..crate::model::tests::session("claude", "s2", "/code/web", true, 2)
        }];
        let at = m.empty_places()[0];
        let turned = CameraStep::Orbit { yaw: 40., pitch: 0. };
        m.update(Action::CityCamera { at, step: turned.clone() }.sent_by(Origin::User));
        assert!(m.city_at(at).unwrap().agents[0].line.is_some(), "its own city says what it asks");
        m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        let shown = m.curtain_shown().unwrap();
        assert_eq!((shown.dir, shown.count.working, shown.count.needs_you), ("/code/app", 0, 1));
        assert_eq!(shown.parts(), (None, Some("1 needs you".into())));
        let city = m.city_at(At::Curtain).unwrap();
        assert!(city.agents.iter().all(|a| a.needs && a.line.is_none() && a.edited.is_none()));
        assert!(city.changes.is_empty() && city.cursor.is_none() && city.prs.is_empty());
        assert_eq!(city.view, View::default());
        m.update(Action::CityCamera { at: At::Curtain, step: turned }.sent_by(Origin::User));
        assert_eq!(m.city_view(At::Curtain), View::default(), "nothing turns it");
        // Lifted: gone at once.
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert!(m.curtain_shown().is_none() && !m.empty_places().contains(&At::Curtain));
    }

    /// A repository's own city has its open pull requests, those whose files are read, the newest first; a
    /// worktree's, a task's space's and with the layer off, none, and none is asked for. The user's click
    /// opens one; a client's opens none.
    #[test]
    fn the_repositorys_own_city_has_its_open_pull_requests() {
        fn numbers(m: &Model) -> Vec<u32> {
            city(m).unwrap().prs.iter().map(|pr| pr.number).collect()
        }
        let mut m = listed();
        let open = |m: &mut Model, path: &str| {
            m.update(Action::SpaceOpen { space: Owner::Home });
            m.update(Action::OpenRepo { path: path.into(), axis: Axis::Right });
            m.update(Action::Close { pane: None });
        };
        open(&mut m, "/code/app");
        assert_eq!(m.city_prs_wanted(), ["/code/app"]);
        // In a pane too small for a city none is on show.
        m.update(Action::OpenRepo { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Open { kind: crate::Kind::Empty, axis: Axis::Right, beside: None });
        let empty = m.panes.iter().find(|pane| pane.kind == crate::Kind::Empty).unwrap().id;
        assert_eq!(m.city_prs_wanted(), ["/code/app"]);
        m.update(Action::CitySmall { panes: vec![empty] }.sent_by(Origin::System));
        assert_eq!(m.city_prs_wanted(), Vec::<String>::new());
        m.update(Action::CitySmall { panes: vec![] }.sent_by(Origin::System));
        open(&mut m, "/code/app");
        let list = r#"[{"number":7,"url":"https://github.com/o/app/pull/7"},{"number":9},{"number":8}]"#;
        let mut prs = crate::prs::parse(list).unwrap();
        let files = r#"[{"number":7,"author":{"login":"sam"},"files":[{"path":"src/main.rs","additions":3}]},
            {"number":9,"files":[{"path":"src/lib.rs"}]},{"number":8,"files":[]}]"#;
        crate::prs::with_files(&mut prs, &crate::prs::parse(files).unwrap());
        assert_eq!(prs[0].author.as_ref().unwrap().login, "sam");
        let branch = crate::prs::Branch { path: "/code/app".into(), ..Default::default() };
        m.update(Action::SetPrs { repo: "/code/app".into(), prs, branches: vec![branch] }.sent_by(Origin::System));
        assert_eq!(numbers(&m), [9, 7]);
        let click = Action::CityPrOpen { repo: "/code/app".into(), number: 7, browser: true };
        assert_eq!(m.refusal(&click, Origin::Socket), Some(crate::prs::USERS_ALONE));
        let url = "https://github.com/o/app/pull/7".to_string();
        assert!(m.update(click.sent_by(Origin::User)).contains(&Effect::OpenPr { url }));
        open(&mut m, "/code/app-fix");
        assert_eq!((numbers(&m), m.city_prs_wanted()), (vec![], vec![]));
        open(&mut m, "/code/app");
        m.city_layers.prs = false;
        assert_eq!((numbers(&m), m.city_prs_wanted()), (vec![], vec![]));
    }

    /// Only the user's own click on an agent goes to its task.
    #[test]
    fn only_the_users_click_on_an_agent_goes_to_its_task() {
        let m = task_in_app();
        assert_eq!(
            m.city_agent_click(At::Tab(1), true, Who::Task(1), Origin::User),
            Some(Action::TaskGo { id: Some(1) })
        );
        assert_eq!(m.city_agent_click(At::Tab(1), true, Who::Task(1), Origin::Socket), None);
        assert_eq!(m.city_agent_click(At::Tab(1), true, Who::Task(1), Origin::System), None);
        assert_eq!(m.city_agent_click(At::Tab(1), true, Who::Task(9), Origin::User), None, "no such task");
        let session = Who::Session { runner: "claude", id: "s1", title: None };
        let open = Action::SessionOpen { runner: "claude".into(), id: "s1".into() };
        assert_eq!(
            m.city_agent_click(At::Tab(1), true, session, Origin::User),
            Some(open),
            "its conversation, as its row opens it"
        );
        assert_eq!(m.city_agent_click(At::Tab(1), true, session, Origin::Socket), None);
        assert_eq!(m.city_agent_click(At::Tab(1), true, Who::Pane { pane: 1, runner: "claude" }, Origin::User), None);
    }

    /// The user's double-click opens a building's file in a viewer and a district's folder in a
    /// terminal there, in the empty place the city is in; a client's is refused, as is a path out
    /// of the checkout, and a place that shows no city.
    #[test]
    fn the_users_double_click_opens_a_file_or_a_folder_from_the_city() {
        let open = |m: &mut Model, at: At, id: &str, folder: bool, by: Origin| {
            let before = m.panes.len();
            m.update(
                Action::CityOpen { at, id: id.into(), folder, lines: crate::viewer::Lines::new(5, 8) }.sent_by(by),
            );
            (m.panes.len() > before).then(|| m.panes.last().map(|p| (p.kind.clone(), p.cwd.clone()))).flatten()
        };
        let file = |path: &str| Some((Kind::File { path: path.into() }, None));
        for (id, folder) in [("src/a.rs", false), ("src", true), ("../etc/x", false), ("", true), ("/etc", false)] {
            let mut m = emptied();
            let at = m.empty_places()[0];
            assert_eq!(open(&mut m, at, id, folder, Origin::Socket), None, "{id}: a client's");
            assert_eq!(open(&mut m, at, id, folder, Origin::System), None, "{id}: the system's");
        }
        let mut m = emptied();
        let at = m.empty_places()[0];
        for bad in ["../etc/passwd", "src/../../x", "./a", "a//b", "", "/etc/x"] {
            assert_eq!(open(&mut m, at, bad, false, Origin::User), None, "{bad}");
        }
        assert_eq!(open(&mut m, at, "src/a.rs", false, Origin::User), file("/code/app/src/a.rs"));
        let view = m.viewer(m.focused.unwrap()).unwrap();
        assert_eq!((view.top, view.marked), (1, None), "at line 5, nothing marked");
        // The viewer covers the floor: no city there now, so no second open.
        assert_eq!(open(&mut m, at, "src/b.rs", false, Origin::User), None);
        // A district: a terminal in its folder. A file that shares a folder's name (`a/`) is the file.
        let mut m = emptied();
        let at = m.empty_places()[0];
        assert_eq!(
            open(&mut m, at, "src/ui", true, Origin::User),
            Some((Kind::Terminal, Some("/code/app/src/ui".into())))
        );
        let mut m = emptied();
        assert_eq!(open(&mut m, at, "a/", false, Origin::User), file("/code/app/a"));
        // An empty pane's city: it fills that pane, beside a terminal.
        let mut m = emptied();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Empty });
        let empty = m.empty_places();
        let [At::Pane(pane)] = empty[..] else { panic!("{empty:?}") };
        m.update(Action::FocusCycle { delta: 1 });
        assert_eq!(open(&mut m, empty[0], "src/a.rs", false, Origin::User), None, "fills the pane: none new");
        assert_eq!(m.pane(pane).map(|p| p.kind.clone()), Some(Kind::File { path: "/code/app/src/a.rs".into() }));
        // A folder's id has no `/` at its end.
        let mut m = emptied();
        assert_eq!(open(&mut m, at, "src/", true, Origin::User), None);
        // A city not on show (its tab behind another): nothing opens, and the tab stays behind.
        let mut m = emptied();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Empty });
        let [hidden] = m.empty_places()[..] else { panic!() };
        m.update(Action::SpaceOpen { space: Owner::Home });
        let shown = m.active;
        assert_eq!(open(&mut m, hidden, "src/a.rs", false, Origin::User), None);
        assert_eq!((m.active, m.empty_places().contains(&hidden)), (shown, false));
        let At::Pane(pane) = hidden else { panic!() };
        assert_eq!(m.pane(pane).map(|p| p.kind.clone()), Some(Kind::Empty));
        // While the key reference has the keyboard, it waits, as any pane action.
        let mut m = emptied();
        // The empty place's box put aside first (`place_box`): it has the keyboard.
        m.update(Action::ComposeEscape);
        m.update(Action::ToggleKeys);
        assert!(m.keys);
        assert_eq!(open(&mut m, at, "src/a.rs", false, Origin::User), None);
        assert!(m.empty_places().contains(&at));
    }

    /// The user's camera moves, stays in its clamps, survives switching tabs, and comes back
    /// to the fitted view on Reset; a client's step is refused.
    #[test]
    fn the_users_camera_moves_within_its_clamps_and_a_clients_is_refused() {
        let mut m = task_in_app();
        let at = m.empty_places()[0];
        let step = |m: &mut Model, step: CameraStep, origin: Origin| {
            m.update(Action::CityCamera { at, step }.sent_by(origin));
            m.city_at(at).map(|city| city.view)
        };
        assert_eq!(step(&mut m, CameraStep::Orbit { yaw: 30., pitch: 0. }, Origin::Socket), Some(View::default()));
        let turned = step(&mut m, CameraStep::Orbit { yaw: 30., pitch: 90. }, Origin::User).unwrap();
        assert_eq!((turned.yaw, turned.pitch), (View::default().yaw + 30., crate::space::PITCH_RANGE.1));
        let near = step(&mut m, CameraStep::Zoom { factor: 0.001, about: [0.; 3] }, Origin::User).unwrap();
        assert_eq!(near.zoom, crate::space::ZOOM_RANGE.0);
        let moved =
            step(&mut m, CameraStep::Pan { dx: 5., dz: f32::NAN, up: f32::INFINITY, lower: f32::NAN }, Origin::User)
                .unwrap();
        assert!(moved.sound() && moved.pan[0] > 0., "{moved:?}");
        // Another tab and back: the same view. A new file list keeps it too (it is the tab's).
        m.update(Action::SpaceOpen { space: Owner::Home });
        m.update(Action::SpaceOpen { space: Owner::Task { id: 1 } });
        assert_eq!(m.city_at(at).map(|city| city.view), Some(moved));
        assert_eq!(step(&mut m, CameraStep::Reset, Origin::User), Some(View::default()));
        // Down past a tall pane's limit: the lift stops there, so a drag back moves it at once.
        let pan = |up: f32| CameraStep::Pan { dx: 0., dz: 0., up, lower: 0.28 };
        assert!((step(&mut m, pan(-9.), Origin::User).unwrap().lift + 0.18).abs() < 1e-6);
        assert!((step(&mut m, pan(0.05), Origin::User).unwrap().lift + 0.13).abs() < 1e-6);
    }

    /// Two places of one checkout turn apart: each keeps its own camera. A new place starts from
    /// the checkout's last camera used, and that is what is kept for it (`layout.json`).
    #[test]
    fn each_place_has_its_own_camera_and_a_new_one_starts_from_the_last_used() {
        let mut m = emptied();
        // Two empty panes of the checkout, beside a terminal, both at the fitted view.
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Empty });
        m.update(Action::Split { axis: Axis::Down, kind: Kind::Empty });
        let [a, b] = m.empty_places()[..] else { panic!("{:?}", m.empty_places()) };
        m.update(Action::CityCamera { at: a, step: CameraStep::Orbit { yaw: 30., pitch: 0. } });
        let turned = m.city_view(a);
        assert!(turned != View::default());
        assert_eq!(m.city_view(b), View::default(), "b, untouched, stays where it was");
        m.update(Action::CityCamera { at: b, step: CameraStep::Orbit { yaw: -50., pitch: 0. } });
        assert_eq!(m.city_view(a), turned, "a turns apart from b");
        // A new place starts from the last used: b's. That is the one kept.
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Empty });
        let c = *m.empty_places().iter().find(|p| **p != a && **p != b).unwrap();
        assert_eq!(m.city_view(c), m.city_view(b));
        assert_eq!(m.cameras.views.get("/code/app"), Some(&m.city_view(b)), "kept: the last used");
        // Esc on a drag of a puts a and the checkout's last used back where they were.
        let last = m.city_view(b);
        for step in [CameraStep::Grab, CameraStep::Orbit { yaw: 5., pitch: 0. }, CameraStep::Cancel] {
            m.update(Action::CityCamera { at: a, step });
        }
        assert_eq!((m.city_view(a), m.cameras.views.get("/code/app")), (turned, Some(&last)));
    }

    /// Esc during a drag puts the camera back where the drag began; a drag let go keeps it.
    #[test]
    fn a_drag_is_motion_once_it_moves_and_only_for_its_own_checkout() {
        let mut m = task_in_app();
        let at = m.empty_places()[0];
        let go = |m: &mut Model, step| drop(m.update(Action::CityCamera { at, step }));
        go(&mut m, CameraStep::Grab);
        assert!(m.camera_grabbed() && !m.camera_moving(at), "a press that has not moved");
        go(&mut m, CameraStep::Orbit { yaw: 10., pitch: 0. });
        assert!(m.camera_moving(at));
        // Another place of no checkout of this drag: none.
        m.update(Action::SpaceOpen { space: Owner::Home });
        assert!(m.empty_places().iter().all(|other| *other == at || !m.camera_moving(*other)));
        m.update(Action::SpaceOpen { space: Owner::Task { id: 1 } });
        go(&mut m, CameraStep::Let);
        assert!(!m.camera_moving(at));
    }

    /// A terminal pane draws no city, but its folder's city can stand under it (a test run's
    /// `city_under`): the same folder the empty tab drew.
    #[test]
    fn a_terminal_pane_has_its_folders_city_under_it() {
        let mut m = task_in_app();
        let at = m.empty_places()[0];
        let dir = m.city_at(at).map(|city| city.dir.to_string());
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let pane = m.focused.unwrap();
        assert!(m.city_at(At::Pane(pane)).is_none());
        assert_eq!(m.city_under(pane).map(|city| city.dir.to_string()), dir);
    }

    /// A tab's city behind its panes (`city_behind`): only while a terminal or an explorer in it
    /// lets it show and no pane draws a city; its tab's camera; the other panes, and every pane with
    /// none behind, opaque.
    #[test]
    fn a_tabs_city_is_behind_its_panes_only_while_one_lets_it_show() {
        let mut m = emptied();
        let tab = m.tabs[m.active].id;
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let terminal = m.focused.unwrap();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Explorer { root: "/code/app".into() } });
        let explorer = m.focused.unwrap();
        m.update(Action::Split { axis: Axis::Down, kind: Kind::File { path: "/code/app/README.md".into() } });
        let viewer = m.focused.unwrap();
        m.update(Action::Split { axis: Axis::Down, kind: Kind::Empty });
        let empty = m.focused.unwrap();
        let settings = |m: &mut Model, text: &str| {
            m.update(Action::SettingsRead { text: text.into(), written: true }.sent_by(Origin::System))
        };
        let opacities = |m: &Model| [terminal, explorer, viewer].map(|pane| m.pane_opacity(pane));
        // Opaque, as by default: nothing behind.
        assert!(m.city_behind().is_none());
        assert_eq!(opacities(&m), [1., 1., 1.]);
        // An empty pane draws the tab's city: none a second time behind, every pane opaque.
        settings(&mut m, r#"{"opacity": 0.85}"#);
        assert!(m.city_behind().is_none());
        assert_eq!(opacities(&m), [1., 1., 1.]);
        // Closed, the city is behind.
        m.update(Action::Close { pane: Some(empty) });
        let (at, city) = m.city_behind().unwrap();
        assert_eq!((at, city.dir), (At::Tab(tab), "/code/app"));
        assert_eq!(city.view, m.city_view(At::Tab(tab)), "the tab's own camera");
        assert_eq!(opacities(&m), [0.85, 0.85, 0.85]);
        assert_eq!(m.see_through_panes(), [(terminal, 0.85), (explorer, 0.85), (viewer, 0.85)]);
        // Kept in range.
        settings(&mut m, r#"{"opacity": 0.2}"#);
        assert_eq!(opacities(&m), [0.6, 0.6, 0.6]);
        assert!(m.city_behind().is_some());
        // An empty pane offering its app's new window draws the offer, no city: the city stays behind.
        let zoom = Kind::App { window: 1, title: "Main".into(), bundle: None, name: "zoom.us".into() };
        m.update(Action::Open { kind: zoom, axis: Axis::Right, beside: None }.sent_by(Origin::Socket));
        let app = m.focused.unwrap();
        let (subrole, frame) = ("AXStandardWindow".into(), crate::ax::Frame::new(0., 0., 800., 600.));
        let seen = crate::slot::Seen { pid: 7, window: 9, title: "x".into(), subrole, frame, ..Default::default() };
        m.update(Action::WindowOffered { pane: app, seen, why: "no slot".into() }.sent_by(Origin::System));
        let gone = Action::WindowGone { pane: app, app_running: true, at: 0, was: None };
        m.update(gone.sent_by(Origin::System));
        assert!(m.offer_waits(app) && m.pane(app).is_some_and(|p| p.kind == Kind::Empty));
        assert!(m.city_behind().is_some());
        // An empty pane too small for a city draws its lattice: the city stays behind (`CitySmall`).
        m.update(Action::Split { axis: Axis::Down, kind: Kind::Empty });
        let small = m.focused.unwrap();
        assert!(m.city_behind().is_none());
        m.update(Action::CitySmall { panes: vec![small] }.sent_by(Origin::System));
        assert!(m.city_behind().is_some());
        // Only the shell measures: a client's is refused.
        assert!(m.refusal(&Action::CitySmall { panes: vec![] }, Origin::Socket).is_some());
        // A city pane, however small, is the tab's city: none behind.
        m.update(Action::CityPane { axis: Axis::Right });
        let city = m.focused.unwrap();
        m.update(Action::CitySmall { panes: vec![small, city] }.sent_by(Origin::System));
        assert!(m.city_behind().is_none());
    }

    /// A conversation pane lets its tab's city show as a terminal does: at the
    /// opacity set, and alone it is enough for a city behind.
    #[test]
    fn a_conversation_pane_lets_its_tabs_city_show() {
        let mut m = task_in_app();
        // Tabs in panes: the open conversation fills its tab.
        m.update(Action::SetFeatures { features: Features::all() }.sent_by(Origin::System));
        let talk = m.panes.iter().find(|pane| matches!(pane.kind, Kind::Conversation { .. })).map(|pane| pane.id);
        let talk = talk.expect("the task's conversation in a pane");
        // Its city pane beside it (`city_beside_task`) closed: the conversation alone.
        let city = m.panes.iter().find(|pane| pane.kind == Kind::City).map(|pane| pane.id);
        m.update(Action::Close { pane: Some(city.expect("its city pane")) });
        let settings = |m: &mut Model, text: &str| {
            m.update(Action::SettingsRead { text: text.into(), written: true }.sent_by(Origin::System))
        };
        assert_eq!(m.pane_opacity(talk), 1.);
        settings(&mut m, r#"{"opacity": 0.7}"#);
        assert!(m.city_behind().is_some());
        assert_eq!(m.pane_opacity(talk), 0.7);
        assert_eq!(m.see_through_panes(), [(talk, 0.7)]);
    }

    /// The palette's Code City: a pane of the checkout's city beside the focused one, drawn as an
    /// empty place's; its tab then draws none behind. No checkout on show: none, and said.
    #[test]
    fn tours_require_a_user_grant_and_end_on_manual_navigation() {
        let mut m = task_in_app();
        m.update(Action::CityPane { axis: Axis::Right });
        let pane = m.focused.unwrap();
        let at = At::Pane(pane);
        let step = |step| Action::CityCamera { at, step };
        let allow = || step(CameraStep::Tour);
        let view = View { zoom: 0.25, ..View::default() };
        let stop =
            |caller| step(CameraStep::Visit { caller, view, trail: vec![("a.rs".into(), 0)] }).sent_by(Origin::Socket);
        m.update(allow().sent_by(Origin::Socket));
        m.update(stop(Caller::Anyone));
        assert!(m.tour(at).is_none());
        m.update(allow().sent_by(Origin::User));
        m.update(Action::ZoomOut.sent_by(Origin::User));
        assert!(!m.can_visit(at, Caller::Anyone));
        m.update(Action::ZoomOut.sent_by(Origin::User));
        m.update(stop(Caller::Unknown));
        assert_eq!(m.city_view(at), View::default());
        m.update(stop(Caller::Anyone));
        assert_eq!(m.city_view(at), view);
        assert_eq!(m.focused, Some(pane));
        m.update(step(CameraStep::Reset).sent_by(Origin::User));
        m.update(stop(Caller::Anyone));
        assert!(m.tour(at).is_none());
        assert_eq!(m.city_view(at), View::default());
    }

    /// An agent's request puts one offer on its city; Show grants the tour, × keeps the city quiet
    /// a while. Only an agent that reaches the city asks, and only the user answers.
    #[test]
    fn a_tour_is_offered_only_when_an_agent_asks() {
        let mut m = task_in_app();
        m.update(Action::CityPane { axis: Axis::Right });
        let at = At::Pane(m.focused.unwrap());
        let step = |step| Action::CityCamera { at, step };
        let ask =
            |caller| step(CameraStep::Ask { caller, path: "src".into(), trail: String::new() }).sent_by(Origin::Socket);
        assert_eq!(m.tour_asked(at), None);
        m.update(ask(Caller::Unknown));
        assert_eq!(m.tour_asked(at), None, "a pass no agent holds");
        m.update(ask(Caller::Anyone));
        assert_eq!(m.tour_asked(at).map(|asked| asked.path.as_str()), Some("src"));
        assert!(m.tour(at).is_none() && !m.can_visit(at, Caller::Anyone), "asked is not granted");
        m.update(step(CameraStep::Decline).sent_by(Origin::Socket));
        assert!(m.tour_asked(at).is_some(), "a client answers none");
        m.update(step(CameraStep::Decline).sent_by(Origin::User));
        m.update(ask(Caller::Anyone));
        assert_eq!(m.tour_asked(at), None, "quiet once declined");
        m.now += DECLINED;
        m.update(ask(Caller::Anyone));
        m.update(step(CameraStep::Tour).sent_by(Origin::User));
        assert!(m.can_visit(at, Caller::Anyone));
        assert_eq!(m.tour_asked(at), None, "answered");
        m.update(ask(Caller::Anyone));
        assert_eq!(m.tour_asked(at), None, "none while one runs");
        // Two cities, an offer each; a second for one waits for its first to be answered.
        m.update(step(CameraStep::Tour).sent_by(Origin::User));
        m.update(Action::CityPane { axis: Axis::Down });
        let other = At::Pane(m.focused.unwrap());
        let ask = |at, path: &str| {
            let step = CameraStep::Ask { caller: Caller::Anyone, path: path.into(), trail: String::new() };
            Action::CityCamera { at, step }.sent_by(Origin::Socket)
        };
        [(at, "a"), (other, "b"), (at, "c")].into_iter().for_each(|(at, path)| drop(m.update(ask(at, path))));
        let paths = [at, other].map(|at| m.tour_asked(at).map(|asked| asked.path.clone()));
        assert_eq!(paths, [Some("a".into()), Some("b".into())]);
    }

    /// A follow goes on with its last terminal while a pane of another kind has the keyboard, and a
    /// press that moves nothing keeps it.
    #[test]
    fn a_follow_outlives_a_focus_elsewhere_and_a_still_press() {
        let mut m = task_in_app();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let terminal = m.focused.unwrap();
        m.update(Action::CityPane { axis: Axis::Right });
        let city = m.focused.unwrap();
        let at = At::Pane(city);
        let user = |step| Action::CityCamera { at, step }.sent_by(Origin::User);
        m.update(user(CameraStep::Follow));
        assert_eq!(m.city_terminal(), None, "none focused yet");
        m.update(Action::Focus { pane: terminal }.sent_by(Origin::User));
        let tracked = CameraStep::Tracked { stamp: 1, view: None };
        m.update(Action::CityCamera { at, step: tracked }.sent_by(Origin::System));
        m.update(Action::Focus { pane: city }.sent_by(Origin::User));
        assert_eq!(m.city_terminal(), Some((at, terminal, Some(1))));
        m.update(user(CameraStep::Grab));
        m.update(user(CameraStep::Let));
        assert_eq!(m.following_city(), Some(at), "a still press");
        m.update(user(CameraStep::Grab));
        m.update(user(CameraStep::Orbit { yaw: 9., pitch: 0. }));
        assert_eq!(m.following_city(), None, "a drag");
        m.update(user(CameraStep::Let));
        m.update(user(CameraStep::Follow));
        m.update(Action::Close { pane: Some(terminal) }.sent_by(Origin::User));
        assert_eq!(m.city_terminal(), None, "its terminal closed");
    }

    #[test]
    fn following_the_shell_is_local_and_manual_navigation_stops_it() {
        let mut m = task_in_app();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let terminal = m.focused.unwrap();
        m.update(Action::CityPane { axis: Axis::Right });
        let at = At::Pane(m.focused.unwrap());
        let step = |step| Action::CityCamera { at, step };
        m.update(step(CameraStep::Follow).sent_by(Origin::Socket));
        assert_eq!(m.following_city(), None);
        m.update(step(CameraStep::Follow).sent_by(Origin::User));
        m.update(Action::Focus { pane: terminal }.sent_by(Origin::User));
        let view = View { zoom: 0.4, ..View::default() };
        let tracked = CameraStep::Tracked { stamp: 1, view: Some(view) };
        m.update(step(tracked.clone()).sent_by(Origin::Socket));
        assert_eq!(m.city_view(at), View::default());
        m.update(step(tracked.clone()).sent_by(Origin::System));
        assert_eq!(m.city_view(at), view);
        assert!(m.cameras.views.is_empty());
        m.update(step(CameraStep::Reset).sent_by(Origin::User));
        m.update(step(tracked).sent_by(Origin::System));
        assert_eq!(m.city_view(at), View::default());
        assert_eq!(m.following_city(), None);
    }

    #[test]
    fn a_city_pane_draws_its_checkouts_city_and_none_behind() {
        let mut m = emptied();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let terminal = m.focused.unwrap();
        m.update(Action::SettingsRead { text: r#"{"opacity": 0.8}"#.into(), written: true }.sent_by(Origin::System));
        assert!(m.city_behind().is_some());
        let opened = m.update(Action::CityPane { axis: Axis::Right });
        let city = m.focused.unwrap();
        assert_eq!(m.pane(city).map(|p| &p.kind), Some(&Kind::City));
        // The user's own city pane opens where asked: no glide, which is a new task's.
        assert!(!opened.iter().any(|e| matches!(e, Effect::CityGlide(_))));
        assert_eq!(m.city_at(At::Pane(city)).map(|c| c.dir), Some("/code/app"));
        assert!(m.empty_places().contains(&At::Pane(city)));
        // One city: the pane's. The terminal is opaque again.
        assert!(m.behind_tab().is_none());
        assert_eq!(m.pane_opacity(terminal), 1.);
        // Closed, the city behind comes back.
        m.update(Action::Close { pane: Some(city) });
        assert!(m.city_behind().is_some());
        // Home has no checkout: nothing opens, and the user is told.
        let mut home = Model::default();
        let said = home.update(Action::CityPane { axis: Axis::Right }.sent_by(Origin::User));
        assert!(home.panes.iter().all(|p| p.kind != Kind::City));
        assert!(said.iter().any(|e| matches!(e, Effect::Notice { .. })));
    }

    /// ⌘E lists Code city where a checkout is on show; choosing it opens a city pane there.
    /// Home has none: the row is left out.
    #[test]
    fn the_picker_offers_a_city_only_with_a_checkout_on_show() {
        use crate::model::PickItem;
        let items = || vec![PickItem::Terminal, PickItem::City];
        let open = |m: &mut Model| m.update(Action::OpenPicker { axis: Axis::Right, new_tab: false, items: items() });
        let mut home = Model::default();
        open(&mut home);
        assert_eq!(home.picker.as_ref().map(|p| p.items.clone()), Some(vec![PickItem::Terminal]));
        let mut m = emptied();
        open(&mut m);
        assert_eq!(m.picker.as_ref().map(|p| p.items.clone()), Some(items()));
        // A client's choice opens none: a city is the user's to open.
        m.update(Action::PickerChoose { index: Some(1) }.sent_by(Origin::Socket));
        assert!(m.panes.iter().all(|p| p.kind != Kind::City));
        open(&mut m);
        m.update(Action::PickerChoose { index: Some(1) }.sent_by(Origin::User));
        assert_eq!(m.focused.and_then(|id| m.pane(id)).map(|p| &p.kind), Some(&Kind::City));
        // A new tab keeps no checkout: no row.
        m.update(Action::OpenPicker { axis: Axis::Right, new_tab: true, items: items() });
        assert_eq!(m.picker.as_ref().map(|p| p.items.clone()), Some(vec![PickItem::Terminal]));
    }

    /// `city_beside_task`: a new task's conversation pane opens with its checkout's city on the
    /// right, the conversation focused: by default. Off: none.
    #[test]
    fn a_new_task_opens_its_city_beside_its_conversation_unless_off() {
        let start = |setting: &str| {
            let mut m = Model::default();
            m.update(Action::SetFeatures { features: Features::all() }.sent_by(Origin::System));
            m.update(Action::SettingsRead { text: setting.into(), written: true }.sent_by(Origin::System));
            let repo = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
            m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
            let mut opened = Vec::new();
            for act in [
                Action::RepoClick { path: "/code/app".into(), axis: Axis::Right },
                Action::OpenCompose { text: "fix it".into() },
                Action::ComposeEnter,
            ] {
                opened = m.update(act.sent_by(Origin::User));
            }
            // The shell is told of every pane opened: the city's too, and that it glides in.
            let city = m.panes.iter().find(|p| p.kind == Kind::City).map(|p| p.id);
            let told = |city| [Effect::Opened(city), Effect::CityGlide(city)].iter().all(|e| opened.contains(e));
            assert!(city.is_none_or(told));
            m
        };
        let kinds =
            |m: &Model| m.leaves_of(m.active).into_iter().map(|id| m.pane(id).unwrap().kind.name()).collect::<Vec<_>>();
        let m = start("{}");
        assert_eq!(kinds(&m), ["conversation", "city"]);
        assert_eq!(m.focused.and_then(|id| m.pane(id)).map(|p| p.kind.name()), Some("conversation"));
        assert!(m.behind_tab().is_none());
        for (action, origin, above) in [
            (Action::Split { axis: Axis::Right, kind: Kind::Terminal }, Origin::User, true),
            (Action::Open { axis: Axis::Right, kind: Kind::Terminal, beside: None }, Origin::User, true),
            (Action::Split { axis: Axis::Right, kind: Kind::Terminal }, Origin::Socket, false),
            (Action::Split { axis: Axis::Down, kind: Kind::Terminal }, Origin::User, false),
            // Any pane, not only a terminal: a page, a file.
            (Action::WebNew { axis: Axis::Right }, Origin::User, true),
            (
                // The file picker's: it names the focused pane.
                Action::OpenFile {
                    path: "/a.rs".into(),
                    axis: Axis::Right,
                    beside: None,
                    reuse: false,
                    at: None,
                    owner: None,
                    tab: false,
                },
                Origin::User,
                true,
            ),
        ] {
            let mut m = start("{}");
            let old = m.leaves_of(m.active);
            let city = old[1];
            let before = m.layout.clone();
            m.update(action.sent_by(origin));
            let new = m.leaves_of(m.active).into_iter().find(|id| !old.contains(id)).unwrap();
            if origin == Origin::User {
                assert_eq!(m.focused, Some(new));
            }
            assert_eq!(m.layout.as_ref().unwrap().is_split(city, new, Axis::Down, true), above);
            assert_eq!(m.layout.unwrap().remove(new), before);
        }
        let mut m = start("{}");
        let (task, city) = (m.focused.unwrap(), m.leaves_of(m.active)[1]);
        m.update(Action::Split { axis: Axis::Down, kind: Kind::Terminal }.sent_by(Origin::User));
        m.update(Action::Focus { pane: task }.sent_by(Origin::User));
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User));
        assert!(m.layout.unwrap().is_split(city, m.focused.unwrap(), Axis::Down, true));
        let m = start(r#"{"city_beside_task": false}"#);
        assert_eq!(kinds(&m), ["conversation"]);
    }

    /// A restart restores a task's conversation and city panes as empty ones: its workspace is not
    /// new, so it is due no city. Its empty pane draws the one city; a city closed stays closed.
    #[test]
    fn a_restored_tasks_workspace_opens_no_second_city() {
        let restarted = |close_city: bool| {
            let mut m = Model::default();
            m.update(Action::SetFeatures { features: Features::all() }.sent_by(Origin::System));
            let repo = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
            m.update(Action::SetRepos { repos: vec![repo.clone()] }.sent_by(Origin::System));
            for act in [
                Action::RepoClick { path: "/code/app".into(), axis: Axis::Right },
                Action::OpenCompose { text: "fix it".into() },
                Action::ComposeEnter,
            ] {
                m.update(act.sent_by(Origin::User));
            }
            if close_city {
                let city = m.panes.iter().find(|p| p.kind == Kind::City).map(|p| p.id);
                m.update(Action::Close { pane: Some(city.expect("its city pane")) });
            }
            let mut r = Model::default();
            r.update(Action::SetFeatures { features: Features::all() }.sent_by(Origin::System));
            r.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
            r.update(Action::RestoreTasks { tasks: m.tasks.list.clone(), floor: 9 }.sent_by(Origin::System));
            let file = Box::new(m.layout_file(&[], &[], 0));
            r.update(
                Action::RestoreLayout { layout: file, gone: vec![], home: None, launch: true }.sent_by(Origin::System),
            );
            r.update(Action::TaskGo { id: Some(1) }.sent_by(Origin::User));
            r.leaves_of(r.active).into_iter().map(|id| r.pane(id).unwrap().kind.name()).collect::<Vec<_>>()
        };
        assert_eq!(restarted(false), ["conversation", "empty"]);
        assert_eq!(restarted(true), ["conversation"]);
    }

    /// While a new task's worktree is made, its conversation collapsed and opened again brings no
    /// city back the user closed: the city opens once, as the task starts.
    #[test]
    fn a_closed_city_stays_closed_while_the_tasks_worktree_is_made() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all() }.sent_by(Origin::System));
        let setting = r#"{"city_beside_task": true}"#.into();
        m.update(Action::SettingsRead { text: setting, written: true }.sent_by(Origin::System));
        let repo = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        let dirs =
            crate::repos::RepoDirs { worktrees: Some("/home/.ottospace/worktrees".into()), ..Default::default() };
        m.update(Action::SetRepoDirs { dirs }.sent_by(Origin::System));
        m.update(Action::RepoClick { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::OpenCompose { text: "fix it".into() });
        m.update(Action::ComposeWorktree { new: Some(true) });
        let effects = m.update(Action::ComposeEnter);
        assert!(effects.iter().any(|e| matches!(e, Effect::AddWorktree { .. })), "{effects:?}");
        let city = || m.panes.iter().find(|p| p.kind == Kind::City).map(|p| p.id);
        let Some(id) = city() else { panic!("no city beside the new task") };
        m.update(Action::Close { pane: Some(id) });
        m.update(Action::TalkToggle);
        m.update(Action::TalkToggle);
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open));
        assert_eq!(m.panes.iter().find(|p| p.kind == Kind::City).map(|p| p.id), None);
    }

    /// A routine's report pane lets its tab's city show as a conversation does; another page does not.
    #[test]
    fn a_report_pane_lets_its_tabs_city_show() {
        let mut m = emptied();
        let page = Kind::Page { page: crate::model::web::Page::Report { task: 1 } };
        let report = m.open(page, Axis::Right, None, &mut Vec::new());
        m.update(Action::SettingsRead { text: r#"{"opacity": 0.7}"#.into(), written: true }.sent_by(Origin::System));
        assert_eq!(m.pane_opacity(report), 0.7);
        // Alone, it is enough for a city behind.
        assert!(m.city_behind().is_some());
        assert_eq!(m.see_through_panes(), [(report, 0.7)]);
    }

    /// A spin is a full turn, in motion all the way (half-size pictures, as a drag), and leaves
    /// the camera where it was.
    #[test]
    fn a_spin_turns_once_round_in_motion_and_puts_the_camera_back() {
        let mut m = task_in_app();
        let at = m.empty_places()[0];
        let go = |m: &mut Model, step| drop(m.update(Action::CityCamera { at, step }));
        go(&mut m, CameraStep::Orbit { yaw: 20., pitch: 5. });
        let was = m.city_view(at);
        go(&mut m, CameraStep::Grab);
        for i in 1..=SPIN_STEPS {
            go(&mut m, CameraStep::Spin);
            let turned = (m.city_view(at).yaw - was.yaw).rem_euclid(360.);
            let want = (i as f32 * SPIN_DEGREES).rem_euclid(360.);
            assert!((turned - want).abs() < 1e-2 || (turned - want).abs() > 360. - 1e-2, "step {i}: {turned}");
            assert!(i == SPIN_STEPS || m.camera_moving(at), "step {i}: not in motion");
            assert_eq!(m.city_view(at).pitch, was.pitch);
        }
        go(&mut m, CameraStep::Cancel);
        assert_eq!((m.city_view(at), m.camera_grabbed()), (was, false));
    }

    #[test]
    fn a_cancelled_drag_puts_the_camera_back() {
        let mut m = emptied();
        let at = m.empty_places()[0];
        let go = |m: &mut Model, step| drop(m.update(Action::CityCamera { at, step }));
        go(&mut m, CameraStep::Grab);
        go(&mut m, CameraStep::Orbit { yaw: 40., pitch: -5. });
        go(&mut m, CameraStep::Pan { dx: 0.2, dz: 0.1, up: 0.1, lower: crate::space::LOWER });
        assert!(m.camera_grabbed());
        go(&mut m, CameraStep::Cancel);
        assert_eq!((m.city_view(at), m.camera_grabbed()), (View::default(), false));
        go(&mut m, CameraStep::Grab);
        go(&mut m, CameraStep::Orbit { yaw: 40., pitch: 0. });
        go(&mut m, CameraStep::Let);
        go(&mut m, CameraStep::Cancel);
        assert_eq!(m.city_view(at).yaw, View::default().yaw + 40.);
        // A pane opened over the city mid-drag: Esc still puts it back, and ends the drag.
        go(&mut m, CameraStep::Grab);
        go(&mut m, CameraStep::Orbit { yaw: 30., pitch: 0. });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        assert!(m.city_at(at).is_none());
        go(&mut m, CameraStep::Cancel);
        m.update(Action::Close { pane: None });
        assert_eq!((m.city_view(at).yaw, m.camera_grabbed()), (View::default().yaw + 40., false));
    }

    /// `task_in_app`'s change from its base read: a file modified, one added, one removed.
    fn with_change() -> Model {
        use crate::review::{File, Status};
        let mut m = task_in_app();
        let asked = m.changes_asked().first().map(|(_, bases, _)| bases.to_vec()).unwrap_or_default();
        assert!(!asked.is_empty(), "a city on show asks its checkout's change");
        let file = |path: &str, status| File {
            path: path.into(),
            from: None,
            status,
            added: 3,
            removed: 1,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        };
        let files = vec![
            file("src/a.rs", Status::Modified),
            file("src/new.rs", Status::Added),
            file("old.rs", Status::Removed),
            file("Cargo.lock", Status::Modified),
        ];
        let read = Action::ReviewListed {
            root: "/code/app".into(),
            asked,
            base: Some("main".into()),
            files: Some(files),
            cut: false,
            head: None,
        };
        m.update(read.sent_by(Origin::System));
        m
    }

    /// The changes layer: the city lights its checkout's changed files by kind (a removed one has
    /// no building); a review list on its tab puts its cursor's beam on that file.
    #[test]
    fn a_city_lights_its_checkouts_change_by_kind_and_the_lists_cursor() {
        use crate::review::Status;
        let mut m = with_change();
        let at = m.empty_places()[0];
        let kinds = |c: &City| c.changes.iter().map(|f| (f.path.clone(), f.status)).collect::<Vec<_>>();
        let city = m.city_at(at).map(|c| (kinds(&c), c.cursor.map(String::from)));
        let all = vec![
            ("src/a.rs".to_string(), Status::Modified),
            ("src/new.rs".into(), Status::Added),
            ("old.rs".into(), Status::Removed),
            ("Cargo.lock".into(), Status::Modified),
        ];
        assert_eq!(city, Some((all, None)));
        // A review list of the checkout beside the city: its cursor is the beam.
        m.open_review_list("/code/app");
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Empty });
        let empty = m.empty_places()[0];
        assert_eq!(m.city_at(empty).and_then(|c| c.cursor.map(String::from)), Some("old.rs".into()), "the first row");
        let list = m.reviews.keys().next().copied().unwrap_or_default();
        m.update(Action::Focus { pane: list });
        m.update(Action::ReviewKey { key: "down".into() });
        assert_eq!(m.city_at(empty).and_then(|c| c.cursor.map(String::from)), Some("src/a.rs".into()));
    }

    /// The user's click on a changed building opens its diff from the base, in the empty place;
    /// with a review list of the checkout on the tab, through it (its viewer). An unchanged
    /// or removed file, or a client's click, opens nothing.
    #[test]
    fn a_click_on_a_changed_building_opens_its_diff() {
        let diff = |m: &mut Model, at: At, id: &str, by: Origin| {
            m.update(
                Action::CityDiff {
                    at,
                    id: id.into(),
                    hunk: Some(super::Hunk { row: 1, head: "b".repeat(40), base: "a".repeat(40) }),
                }
                .sent_by(by),
            );
            let viewer = m.viewers.iter().find(|(_, v)| v.diff).map(|(id, v)| (*id, v.base.clone()));
            viewer.and_then(|(id, base)| Some((m.pane(id)?.kind.clone(), base?.base)))
        };
        let file = |path: &str| Some((Kind::File { path: path.into() }, "a".repeat(40)));
        let mut m = with_change();
        let at = m.empty_places()[0];
        for none in ["src/b.rs", "old.rs", "../x", ""] {
            assert_eq!(diff(&mut m, at, none, Origin::User), None, "{none}");
        }
        assert_eq!(diff(&mut m, at, "src/a.rs", Origin::Socket), None, "a client's");
        assert_eq!(diff(&mut m, at, "src/a.rs", Origin::User), file("/code/app/src/a.rs"));
        let pane = m.focused.unwrap();
        m.viewer_read(
            pane,
            "/code/app/src/a.rs",
            crate::viewer::Read::Diff {
                rows: 20,
                hunks: vec![0, 12, 18],
                ends: vec![],
                added: 2,
                removed: 1,
                cut: false,
                gone: false,
                folds: vec![],
                moved: vec![],
            },
        );
        assert_eq!(m.viewer(pane).unwrap().top, 9);
        // Through the list beside it.
        let mut m = with_change();
        m.open_review_list("/code/app");
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Empty });
        let at = m.empty_places()[0];
        let list = m.reviews.keys().next().copied().unwrap_or_default();
        assert_eq!(diff(&mut m, at, "src/new.rs", Origin::User), file("/code/app/src/new.rs"));
        let review = m.review(list).cloned().unwrap_or_default();
        assert_eq!(review.selected, Some(crate::review::Pick::File("src/new.rs".into())));
        assert!(m.city_changed(at, "src/a.rs") && !m.city_changed(at, "old.rs") && !m.city_changed(at, "src/b.rs"));
        // A folded generated file: its rows open, so the list's cursor is on it.
        diff(&mut m, at, "Cargo.lock", Origin::User);
        let review = m.review(list).cloned().unwrap_or_default();
        assert!(review.open && review.selected_at(&review.rows()).is_some(), "{review:?}");
    }

    /// The side rail's list has a row for a removed file: its click opens its diff, the city's opens none.
    #[test]
    fn a_removed_files_row_on_the_side_rail_opens_its_diff() {
        use crate::model::displays::Display;
        use crate::model::side_rail::Act;
        let mut m = with_change();
        let display = |uid: &str, x| {
            let frame = crate::ax::Frame::new(x, 0., 1920., 1080.);
            Display { uid: uid.into(), frame, scale: 2., visible: None }
        };
        let displays = vec![display("a", -1920.), display("b", 0.)];
        m.update(Action::SetDisplays { displays, main: Some("b".into()) }.sent_by(Origin::System));
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        let tab = m.empty_places()[0];
        assert!(m.rail_area("old.rs").is_some() && m.city_base(tab, "old.rs").is_none());
        assert!(!m.city_changed(At::Rail, "old.rs"), "no building");
        let panes = m.panes.len();
        m.update(Action::CityDiff { at: At::Rail, id: "old.rs".into(), hunk: None }.sent_by(Origin::User));
        assert_eq!((m.rail_diff().map(|(path, _)| path), m.panes.len()), (Some("old.rs"), panes));
    }

    /// ⌘P over a checkout's city: its best matches lit, the highlighted one brighter,
    /// as the query and the highlight change, and nothing dims it; nothing typed, another
    /// checkout's files, or closed: none lit, dimmed as before.
    #[test]
    fn go_to_lights_its_matches_in_the_city_on_show() {
        use crate::edit::{Edit, Motion};
        let mut m = listed();
        m.update(Action::RepoClick { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        let goto = |m: &Model| {
            let lit = city(m).map(|c| c.goto).unwrap_or_default();
            (lit.files.iter().map(|f| f.to_string()).collect::<Vec<_>>(), lit.selected.map(String::from))
        };
        let typed = |m: &mut Model, text: &str| {
            m.update(Action::FieldEdit { edit: Edit::Delete { to: Motion::Start } });
            m.update(Action::FieldEdit { edit: Edit::Insert(text.into()) });
        };
        m.update(Action::PaletteGoTo);
        assert_eq!(m.update(Action::PaletteGoTo), [Effect::ListFiles { folder: "/code/app".into() }]);
        let paths = ["src/main.rs", "src/model.rs", "README.md"].map(String::from).to_vec();
        m.update(
            Action::GoToFiles { folder: "/code/app".into(), paths: Some(paths), cut: false }.sent_by(Origin::System),
        );
        assert!(m.goto_over_city(), "not dimmed");
        assert_eq!(goto(&m), (Vec::<String>::new(), None), "nothing typed");
        typed(&mut m, "src");
        assert_eq!(goto(&m), (vec!["src/main.rs".into(), "src/model.rs".into()], Some("src/main.rs".into())));
        m.update(Action::PaletteMove { delta: 1 });
        assert_eq!(goto(&m).1.as_deref(), Some("src/model.rs"));
        typed(&mut m, "read");
        assert_eq!(goto(&m), (vec!["README.md".into()], Some("README.md".into())));
        // Another checkout's files: this city lights none, and is dimmed.
        m.update(Action::GoToBack);
        typed(&mut m, "web");
        m.update(Action::GoToDrill);
        assert_eq!((goto(&m), m.goto_over_city()), ((Vec::new(), None), false));
        // Closed: none.
        m.update(Action::ClosePalette);
        assert_eq!((goto(&m), m.goto_over_city()), ((Vec::new(), None), false));
    }

    /// At most `GOTO_LIT` of go-to's matches are lit, the best; the highlight lights below them too.
    #[test]
    fn go_to_lights_at_most_its_best_fifty() {
        let mut m = listed();
        m.update(Action::RepoClick { path: "/code/app".into(), axis: Axis::Right });
        m.update(Action::Close { pane: None });
        m.update(Action::PaletteGoTo);
        m.update(Action::PaletteGoTo);
        let paths: Vec<String> = (0..GOTO_LIT * 2).map(|n| format!("f{n:03}.rs")).collect();
        m.update(
            Action::GoToFiles { folder: "/code/app".into(), paths: Some(paths), cut: false }.sent_by(Origin::System),
        );
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("f".into()) });
        let lit = city(&m).map(|c| c.goto.files.clone()).unwrap_or_default();
        assert_eq!((lit.len(), lit.first().copied()), (GOTO_LIT, Some("f000.rs")));
        m.update(Action::PaletteMove { delta: GOTO_LIT as i32 + 5 });
        assert_eq!(city(&m).and_then(|c| c.goto.selected), Some("f055.rs"));
    }
}
