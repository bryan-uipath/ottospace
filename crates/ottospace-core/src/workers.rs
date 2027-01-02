//! Remote workers (`workers` flag; `docs/ai/remote-workers/plan.md`): the machines paired with
//! this Mac, what each says of itself, and where a task should run (`suggest`). Pure: the shell
//! carries the link and passes a worker's words in as `Origin::Worker`.

use serde::{Deserialize, Serialize};

use crate::model::{Action, Origin};
use crate::runner::RunnerId;

/// A paired worker, by its pinned key: the shell derives it, so it is the same after a restart.
/// Below 2^53: a JavaScript client reads it as a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorkerId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

/// The worker's load, as it last said, and when that came (`at`, ms).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vitals {
    /// Percent.
    pub cpu: u8,
    /// Each core's percent; empty: not said.
    pub cores: Vec<u8>,
    pub memory: u8,
    /// Memory used and all there is, in bytes; `None`: not said.
    pub ram: Option<(u64, u64)>,
    /// Free and total bytes of its shared folders' volume with the least free; `None`: not said.
    pub disk: Option<(u64, u64)>,
    pub on_battery: bool,
    /// Jobs running there: any makes it busy.
    pub jobs: u32,
    pub at: u64,
}

/// A task's job on its worker (plan §7): its `Start`, as sent, so one never written survives a
/// quit, and what the worker said of it. Kept in the user's own `workers/jobs.json`, never in the
/// task's file: a task file written by another must not send a prompt to a worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    /// The worker it was made for: kept only while the task still names it.
    pub worker: WorkerId,
    pub runner: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub alias: String,
    pub prompt: String,
    pub policy_rev: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// What its agent is told besides the prompt (`tell`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<String>,
    /// The work it goes on with, moved there first (`Moved`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<Work>,
    /// Names the branch and worktree of its own it asks for there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
    /// Its level there, for itself alone, the user's pick. `None`: its runner's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<Access>,
    /// The branch it is on there, as the worker said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub stage: JobState,
    /// The user stopped it: never taken up again after a quit (its worker's lease ends it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
}

impl Job {
    /// Whether it is taken up again under its id after a quit: the worker may have it, or its
    /// `Start` waits.
    pub fn resumes(&self) -> bool {
        !matches!(self.stage, JobState::Gone | JobState::Ended) && !self.stopped
    }
}

/// A checkout moved to a worker (plan §11): `commit` is all of it, `head` what was committed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// Names its branch and folder there.
    pub name: String,
    pub commit: String,
    pub head: String,
}

/// A moved task's work, all there under job `job`: how many commits the worker lacked, and files changed since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub job: String,
    pub work: Work,
    pub commits: usize,
    pub files: usize,
}

/// A task's work back here, in a new worktree at `path` in `root`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Back {
    pub path: String,
    pub branch: String,
    pub root: String,
    pub commits: usize,
    pub files: usize,
    /// What an agent here loads by itself (hooks, settings) that its changes reach: none starts unasked then.
    pub loads: Vec<String>,
}

/// The most a worker's agent is told (`told_len`): one argument there, and all of a Windows command
/// line is 32,767 characters.
pub const MAX_TOLD: usize = 24 * 1024;

/// `text`'s bytes as an argument on Windows: a quote and a backslash may each take two.
pub fn told_len(text: &str) -> usize {
    text.len() + text.bytes().filter(|b| matches!(b, b'"' | b'\\')).count()
}

/// What a worker's agent is told besides its task (`tell`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub text: Option<String>,
    /// What stays on this Mac, and why: a line each.
    pub left: Vec<String>,
}

/// A saved agent's `instructions`, then each skill asked for that is one page (its words, else why it
/// is not), whole, while they fit: a worker's runner loads no skill itself, so its prompt names none.
pub fn tell(instructions: Option<&str>, skills: Vec<(String, Result<String, String>)>) -> Told {
    let mut told = Told::default();
    let mut text = String::new();
    let mut add = |more: String| {
        let gap = if text.is_empty() { "" } else { "\n\n" };
        let fits = told_len(&text) + gap.len() + told_len(&more) <= MAX_TOLD;
        if fits {
            text += gap;
            text += &more;
        }
        fits
    };
    const LONG: &str = "too long to send";
    if let Some(own) = instructions.map(crate::agents::lines).filter(|own| !own.trim().is_empty())
        && !add(own)
    {
        told.left.push(format!("its agent's instructions ({LONG})"));
    }
    for (name, page) in skills {
        let name = crate::agents::plain(&name);
        let said = page.map(|page| {
            let page = crate::agents::lines(&page);
            format!("Use the skill `{name}` for this task. It is not installed here; in full:\n\n{page}")
        });
        match said.map(&mut add) {
            Ok(true) => {}
            Ok(false) => told.left.push(format!("the skill {name} ({LONG})")),
            Err(why) => told.left.push(format!("the skill {name} ({why})")),
        }
    }
    told.text = Some(text).filter(|text| !text.is_empty());
    told
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// Its `Start` never written: the worker cannot have it.
    Unsent,
    /// Written, unanswered: the worker may have it (an `Accepted` lost).
    Sent,
    /// The worker has it.
    Running,
    /// The worker has none: it refused it, or its job list lacks it.
    Gone,
    /// It ran there and ended: its work is there still (*Bring back*).
    Ended,
}

impl JobState {
    /// Whether the worker cannot have it: *Run here* runs it once (plan §7).
    pub fn not_there(self) -> bool {
        matches!(self, JobState::Unsent | JobState::Gone)
    }
}

/// Whether the link is up. `Lost` since `since` (ms): reconnecting a while, then offline. `New`:
/// paired (or this Mac started) at `since`, not connected yet: connecting a while, then offline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Up,
    Lost { since: u64 },
    New { since: u64 },
}

/// A worker's state as its row says it: `online`, `busy`, `connecting`, `reconnecting`, `offline · 12m`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Online,
    Busy,
    Reconnecting,
    Connecting,
    Offline { since: u64 },
}

/// A link lost this long ago (ms) is offline, not reconnecting.
pub const RECONNECTING: u64 = 60_000;

/// The alias of a machine's home folder, granted with all of the machine (*Full access*): what a task with no
/// repository runs in. No folder's own alias can be it.
pub const HOME_ALIAS: &str = "~";
/// The most aliases a worker's `Hello` is taken for.
pub const MAX_ALIASES: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub struct Worker {
    pub id: WorkerId,
    pub name: String,
    pub os: Os,
    /// e.g. `x86_64`, as it says.
    pub arch: String,
    pub link: Link,
    pub runners: Vec<RunnerId>,
    /// The folders its policy grants, by alias: never a path (plan rule 2).
    pub aliases: Vec<String>,
    /// How many folders its hello listed, a tag's name or not: none, and it can run nothing.
    pub folders: usize,
    /// Its policy's revision: a job names the one it was chosen under.
    pub policy_rev: u64,
    pub vitals: Option<Vitals>,
    /// Its jobs' lease (ms) with this Mac gone, as its hello said: 0, not said.
    pub offline_limit: u64,
    /// It can say its runners' usage limits: an older worker cannot.
    pub limits: bool,
    /// The provider's machine it is, reached over SSH this Mac keeps up.
    pub host: Option<crate::hosts::HostId>,
    /// It takes a started task's work (`Hello.version`).
    pub moves: bool,
    /// It gives a job's work back.
    pub gives: bool,
    pub access: AccessMap,
    /// A runner there may be given `Auto`, or a level of its own.
    pub levels: bool,
    /// A task there may be started with a level of its own: more than its runner's (`true`), or less alone.
    /// `None`: an older worker, no level of its own.
    pub raises: Option<bool>,
}

impl Worker {
    /// Up, from an older ottospace: it lacks what Machines and the status bar offer.
    pub fn older(&self) -> bool {
        self.link == Link::Up && !self.limits
    }

    /// A runner has all of it (`Access::Full`): its task may name no repository (`HOME_ALIAS`).
    pub fn full(&self) -> bool {
        self.access.values().any(|a| *a == Access::Full)
    }

    #[cfg(test)]
    pub(crate) fn set_full(&mut self, full: bool) {
        self.access = AccessMap::from([(RunnerId::Claude, if full { Access::Full } else { Access::Ask })]);
    }

    /// What `runner` may do there unasked.
    pub fn access(&self, runner: RunnerId) -> Access {
        self.access.get(&runner).copied().unwrap_or_default()
    }

    /// The levels on `runner`'s menu there: the one it has, and those it may be changed to. A worker an older
    /// ottospace installed has no Auto.
    pub fn offers(&self, runner: RunnerId) -> Vec<Access> {
        let auto = self.levels && runner.spec().confined.is_some_and(|c| c.has_auto());
        let had = self.access(runner);
        Access::ALL.into_iter().filter(|a| *a == had || *a != Access::Auto || auto).collect()
    }

    /// The levels a task of `runner` may be started with there, for itself alone.
    pub fn task_levels(&self, runner: RunnerId) -> Vec<Access> {
        let Some(raises) = self.raises else { return Vec::new() };
        let auto = runner.spec().confined.is_some_and(|c| c.has_auto());
        let most = if raises { Access::Full } else { self.access(runner) };
        Access::ALL.into_iter().filter(|a| *a <= most && (*a != Access::Auto || auto)).collect()
    }

    /// What `runner` changed to `to` there is asked first: all of the machine given, or less than now, which stops
    /// its tasks. `None`: not asked.
    pub fn level_asks(&self, runner: RunnerId, to: Access) -> Option<String> {
        let (who, name) = (runner.spec().display, &self.name);
        match to {
            Access::Full => Some(format!(
                "Full access for {who} on {name}: any command, any file and the machine's sign-ins, never asking; a \
                 task needs no repository. For a machine kept for agents."
            )),
            to if to < self.access(runner) => {
                Some(format!("{} for {who} on {name}: less than now stops its tasks there.", to.title()))
            }
            _ => None,
        }
    }

    /// For its row, up with no agent there. Not heard from yet: none said.
    pub fn no_agent(&self) -> Option<&'static str> {
        let none = self.link == Link::Up && self.runners.is_empty();
        none.then_some("No agent there: install Claude Code or Codex, on its PATH")
    }

    pub fn state(&self, now: u64) -> State {
        match self.link {
            Link::Up if self.vitals.as_ref().is_some_and(|v| v.jobs > 0) => State::Busy,
            Link::Up => State::Online,
            Link::Lost { since } | Link::New { since } if now.saturating_sub(since) >= RECONNECTING => {
                State::Offline { since }
            }
            Link::Lost { .. } => State::Reconnecting,
            Link::New { .. } => State::Connecting,
        }
    }

    /// `online`, `busy`, `paired · connecting`, `reconnecting`, `offline · 3h`.
    pub fn state_text(&self, now: u64) -> String {
        match self.state(now) {
            State::Offline { since } => format!("offline · {}", crate::tasks::age(since, now)),
            State::Connecting => "paired · connecting".into(),
            state => state.word().into(),
        }
    }

    /// What a running task's working line says while its machine's link is down, and since when: its last call
    /// may be long over. `there`: the machine has its job. E.g. `atlas is offline · agent stops in ~35m unless it reconnects`.
    pub fn away(&self, now: u64, there: bool) -> Option<(String, u64)> {
        let (Link::Lost { since } | Link::New { since }) = self.link else { return None };
        let state = self.state(now);
        let is = match state {
            State::Offline { .. } => format!("{} is offline", self.name),
            State::Connecting => format!("Connecting to {}", self.name),
            _ => format!("Reconnecting to {}", self.name),
        };
        // `~`: from when this Mac saw it go, the worker counts from its last renewal. From the link alone: the last vitals may be from before its turn.
        let lease = there && self.offline_limit > 0 && matches!(self.link, Link::Lost { .. });
        let left = lease.then(|| since.saturating_add(self.offline_limit).saturating_sub(now));
        let words = match (left, state) {
            _ if !there => format!("{is} · starts once it connects"),
            (Some(0), _) => format!("{is} · past its limit, its agent should have stopped"),
            (Some(ms), State::Offline { .. }) => {
                format!("{is} · agent stops in ~{} unless it reconnects", crate::progress::duration(ms))
            }
            (None, State::Offline { .. }) => format!("{is} · followed again once it reconnects"),
            _ => format!("{is}…"),
        };
        Some((words, since))
    }

    /// Its link up again at `now` after it was offline: what its tasks' conversations say. None: a short drop.
    pub fn back(&self, now: u64) -> Option<String> {
        let State::Offline { since } = self.state(now) else { return None };
        Some(format!("{} reconnected after {}.", self.name, crate::progress::duration(now.saturating_sub(since))))
    }

    /// Its link lost with jobs running at its last word: ms until it stops them (0: stopped).
    /// None: no lease runs (up, idle, or the limit not said).
    pub fn lease_left(&self, now: u64) -> Option<u64> {
        let Link::Lost { since } = self.link else { return None };
        let busy = self.vitals.as_ref().is_some_and(|v| v.jobs > 0);
        (busy && self.offline_limit > 0).then(|| since.saturating_add(self.offline_limit).saturating_sub(now))
    }
}

/// A worker in a pairing, as it said itself: its name made a `%` tag (`tag_name`), its OS, and what
/// it will allow, a line each, for the user to read beside the digits.
#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub name: String,
    pub os: Os,
    pub arch: String,
    pub policy: Vec<String>,
}

/// The Machines pane's pairing (`docs/ai/remote-workers/plan.md` §3), as the user follows it. The
/// code is the shell's alone: never here, nor in the state.
#[derive(Clone, Debug, PartialEq)]
pub enum Pairing {
    /// The code field is open. `error`: why the last code was not taken.
    Code {
        error: Option<String>,
    },
    /// The window is open until `closes` (ms): waiting for the worker's handshake.
    Waiting {
        closes: u64,
    },
    /// The worker proved the code: compare the digits (the shell's alone). `allowed`: its user
    /// pressed Allow.
    Compare {
        peer: Peer,
        allowed: bool,
        closes: u64,
    },
    /// The user pressed Pair: the pins are being written.
    Confirmed {
        peer: Peer,
    },
    Failed {
        why: String,
    },
}

/// The shell's word on the pairing under way.
#[derive(Clone, Debug, PartialEq)]
pub enum PairStep {
    /// The code parsed and the window opened.
    Waiting {
        closes: u64,
    },
    /// The code was not taken (a typo): the field stays.
    Mistyped {
        why: String,
    },
    Compare {
        peer: Peer,
    },
    Allowed,
    /// Both pins written: the worker joins the list.
    Paired {
        worker: Worker,
    },
    Failed {
        why: String,
    },
}

/// `name` as a `%` tag can name it: lower case, a run of anything else one `-`, a letter first,
/// at most 32 characters. `DESKTOP-4F2K9` is `desktop-4f2k9`, `Bryan's PC` `bryan-s-pc`; none
/// left, `worker`.
pub fn tag_name(name: &str) -> String {
    let mut tag = String::new();
    // A Mac's host name, `atlas.local`: `atlas`, as the Mac calls itself.
    let local = name.len() > 6
        && name.is_char_boundary(name.len() - 6)
        && name[name.len() - 6..].eq_ignore_ascii_case(".local");
    let name = if local { &name[..name.len() - 6] } else { name };
    for c in name.chars().flat_map(char::to_lowercase) {
        match c.is_ascii_alphanumeric() {
            true => tag.push(c),
            false if !tag.is_empty() && !tag.ends_with('-') => tag.push('-'),
            false => {}
        }
    }
    let tag: String = tag.trim_start_matches(|c: char| !c.is_ascii_alphabetic()).chars().take(32).collect();
    match tag.trim_end_matches('-') {
        "" => "worker".into(),
        tag => tag.into(),
    }
}

/// `tag` not yet taken among `taken`, whatever the case: else `tag-2`, `tag-3`, …
pub fn unique_name(tag: &str, taken: &[&str]) -> String {
    let free = |name: &str| !taken.iter().any(|t| t.eq_ignore_ascii_case(name));
    (1..).map(|n| if n == 1 { tag.to_string() } else { format!("{tag}-{n}") }).find(|n| free(n)).unwrap_or_default()
}

/// What a runner may do on a worker unasked: its user's pick there, a runner at a time. In order, the least first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Each command and change is asked.
    #[default]
    Ask,
    /// The runner's own auto mode: what it judges safe is unasked, and held to no folder.
    Auto,
    /// *Full access*: anything its user can, unasked.
    Full,
}

impl Access {
    pub const ALL: [Access; 3] = [Access::Ask, Access::Auto, Access::Full];

    /// As `ottospace-worker access` takes it.
    pub fn id(self) -> &'static str {
        match self {
            Access::Ask => "ask",
            Access::Auto => "auto",
            Access::Full => "full",
        }
    }

    pub fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    /// As a machine's row and its menu name it.
    pub fn title(self) -> &'static str {
        match self {
            Access::Ask => "Ask first",
            Access::Auto => "Auto",
            Access::Full => "Full access",
        }
    }

    /// What it means for `runner`, under it in that menu.
    pub fn says(self, runner: RunnerId) -> &'static str {
        match self {
            Access::Ask => "You approve each command and change",
            Access::Auto if runner == RunnerId::Codex => "Reads any file, writes in its task's folder; no network",
            Access::Auto => "Runs what it judges safe, in any folder",
            Access::Full => "Any command, any file, never asks",
        }
    }

    /// As the new-task box names it.
    pub fn label(self) -> &'static str {
        match self {
            Access::Ask => "ask first",
            Access::Auto => "auto",
            Access::Full => "full access",
        }
    }
}

/// Each runner's access; one not in it asks.
pub type AccessMap = std::collections::BTreeMap<RunnerId, Access>;

/// What a worker says of itself: at each connection, and its load now and then.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// `offline_limit`: its jobs' lease (ms) with the main gone; 0, not said.
    Hello {
        os: Os,
        arch: String,
        runners: Vec<RunnerId>,
        aliases: Vec<String>,
        policy_rev: u64,
        offline_limit: u64,
        moves: bool,
        gives: bool,
        limits: bool,
        /// What each runner there may do unasked.
        access: AccessMap,
        /// Its user may give a runner a level of its own, `Auto` too: an older worker has only all or nothing.
        levels: bool,
        raises: Option<bool>,
    },
    Vitals(Vitals),
}

/// Why a worker's other action is refused (plan rule 6).
pub const WORKERS_OWN: &str = "a worker may only say its own status";
/// Why a status from anyone but that worker is refused.
pub const WORKERS_ALONE: &str = "only a worker says its status";
/// Why a pairing, removal or assignment from anyone but the user is refused.
pub const USERS_ALONE: &str = "only the user pairs, removes or assigns a worker";
/// Why a lost link from anyone but ottospace is refused.
pub const SHELLS_ALONE: &str = "only Taloplex says a worker's link dropped";
/// Why a move's end from anyone but ottospace is refused.
pub const WORK_ALONE: &str = "only Taloplex says a task's work has moved";
/// Why the Machines pane's pairing controls from anyone but the user are refused.
pub const PAIRS_ALONE: &str = "only the user pairs a worker";
/// Why a pairing's progress or the paired list from anyone but ottospace is refused.
pub const LINKS_ALONE: &str = "only Taloplex says how a pairing goes";

/// A worker sends only its own status; nobody else sends it. Pairing, removal and assignment
/// are the user's; a lost link the shell's.
pub fn refusal(action: &Action, origin: Origin) -> Option<&'static str> {
    match (action, origin) {
        (Action::WorkerSaid { worker, .. }, Origin::Worker(from)) if *worker == from => None,
        (_, Origin::Worker(_)) => Some(WORKERS_OWN),
        (Action::WorkerSaid { .. }, _) => Some(WORKERS_ALONE),
        (
            Action::WorkerPaired { .. }
            | Action::TaskMachine { .. }
            | Action::RunHere { .. }
            | Action::TaskMove { .. }
            | Action::TaskBack { .. },
            Origin::User,
        ) => None,
        (
            Action::WorkerPaired { .. }
            | Action::TaskMachine { .. }
            | Action::RunHere { .. }
            | Action::TaskMove { .. }
            | Action::TaskBack { .. },
            _,
        ) => Some(USERS_ALONE),
        (Action::WorkerLost { .. } | Action::WorkSent { .. } | Action::WorkBack { .. }, Origin::System) => None,
        (Action::WorkSent { .. } | Action::WorkBack { .. }, _) => Some(WORK_ALONE),
        (Action::WorkerLost { .. }, _) => Some(SHELLS_ALONE),
        (
            Action::MachinesPair
            | Action::MachinesPairConfirm
            | Action::MachinesPairCancel
            | Action::MachineOpen { .. }
            | Action::MachineRepos { .. }
            | Action::MachinesReach { .. }
            | Action::HostsRead { .. }
            | Action::HostAsk { .. }
            | Action::HostSignIn { .. }
            | Action::HostShell { .. }
            | Action::HostClone { .. }
            | Action::HostUnclone { .. }
            | Action::MachineNewTask { .. }
            | Action::HostVars { .. }
            | Action::HostVarsClose
            | Action::HostSignHelp { .. }
            | Action::HostDo { .. },
            Origin::User,
        ) => None,
        (
            Action::MachinesPair
            | Action::MachinesPairConfirm
            | Action::MachinesPairCancel
            | Action::MachineOpen { .. }
            | Action::MachineRepos { .. }
            | Action::MachinesReach { .. }
            | Action::HostsRead { .. }
            | Action::HostAsk { .. }
            | Action::HostSignIn { .. }
            | Action::HostShell { .. }
            | Action::HostClone { .. }
            | Action::HostUnclone { .. }
            | Action::MachineNewTask { .. }
            | Action::HostVars { .. }
            | Action::HostVarsClose
            | Action::HostSignHelp { .. }
            | Action::HostDo { .. },
            _,
        ) => Some(PAIRS_ALONE),
        (
            Action::MachinesPairing { .. }
            | Action::HostsSaid { .. }
            | Action::HostDone { .. }
            | Action::HostSigned { .. }
            | Action::HostSignCode { .. }
            | Action::HostCloned { .. }
            | Action::HostCloneSaid { .. }
            | Action::HostVarsSaid { .. }
            | Action::TreesSaid { .. }
            | Action::HostOffers { .. }
            | Action::HostStepped { .. }
            | Action::WorkersRestore { .. }
            | Action::TaskJob { .. }
            | Action::AskRouted { .. },
            Origin::System,
        ) => None,
        (
            Action::MachinesPairing { .. }
            | Action::HostsSaid { .. }
            | Action::HostDone { .. }
            | Action::HostSigned { .. }
            | Action::HostSignCode { .. }
            | Action::HostCloned { .. }
            | Action::HostCloneSaid { .. }
            | Action::HostVarsSaid { .. }
            | Action::TreesSaid { .. }
            | Action::HostOffers { .. }
            | Action::HostStepped { .. }
            | Action::WorkersRestore { .. }
            | Action::TaskJob { .. }
            | Action::AskRouted { .. },
            _,
        ) => Some(LINKS_ALONE),
        _ => None,
    }
}

/// `interfaces` with `name` checked (added last) or unchecked; `None` if that changes nothing, or
/// checks a name no interface has (`en0`, `utun4`: letters and digits, at most 15).
pub fn reach(interfaces: &[String], name: &str, on: bool) -> Option<Vec<String>> {
    let named = !name.is_empty() && name.len() <= 15 && name.chars().all(|c| c.is_ascii_alphanumeric());
    if (on && !named) || interfaces.iter().any(|i| i == name) == on {
        return None;
    }
    let mut out: Vec<String> = interfaces.iter().filter(|i| *i != name).cloned().collect();
    if on {
        out.push(name.into());
    }
    Some(out)
}

/// What a task asks of a machine, and what points at one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ask<'a> {
    pub runner: Option<RunnerId>,
    /// The folder it runs in, by the alias a worker grants: its repository's name. None: no
    /// worker can take it.
    pub alias: Option<&'a str>,
    /// This Mac has the repository.
    pub here: bool,
    /// Its `%name` tag.
    pub tag: Option<&'a str>,
    /// The repository's or routine's declared `os:`.
    pub os: Option<Os>,
    /// The worker last chosen for its repository.
    pub last: Option<WorkerId>,
    /// Its words, for OS words (`PowerShell`).
    pub words: &'a str,
}

/// Where a task would run and why, as its chip says it: `→ atlas · mentions PowerShell`.
/// `machine` `None`: this Mac.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub machine: Option<WorkerId>,
    pub reason: String,
}

impl Worker {
    /// Whether it shares a folder named `alias`, whatever the case.
    pub fn shares(&self, alias: &str) -> bool {
        self.aliases.iter().any(|a| a.eq_ignore_ascii_case(alias)) || (self.full() && alias == HOME_ALIAS)
    }
}

/// Why `worker` does not run `runner`. None: it does.
pub(crate) fn unrun(worker: &Worker, runner: RunnerId) -> Option<String> {
    // A runner the worker cannot confine is refused, whatever its `Hello` claims.
    if runner.spec().confined.is_none() {
        return Some(format!("does not run {}", runner.name()));
    }
    (!worker.runners.contains(&runner)).then(|| format!("has no {}", runner.name()))
}

/// Why `worker` can never take the task, link aside: e.g. `has no web`. None: it can.
pub fn unfit(worker: &Worker, ask: &Ask) -> Option<String> {
    let runner = ask.runner.unwrap_or(RunnerId::DEFAULT);
    match ask.alias {
        _ if unrun(worker, runner).is_some() => unrun(worker, runner),
        // The home folder is given with all of the machine: to a runner that has it.
        None | Some(HOME_ALIAS) if worker.access(runner) == Access::Full => None,
        None | Some(HOME_ALIAS) => Some("needs a repository".into()),
        Some(alias) if !worker.shares(alias) => Some(format!("has no {alias}")),
        Some(_) => None,
    }
}

/// Whether `worker` can take the task now: online, the runner installed, the alias granted (the
/// policy's folder grant: `Hello` carries no other).
pub fn eligible(worker: &Worker, ask: &Ask) -> bool {
    worker.link == Link::Up && unfit(worker, ask).is_none()
}

/// Words that suggest Windows, never more: the user still confirms.
const WINDOWS_WORDS: [&str; 4] = ["PowerShell", ".exe", ".ps1", "winget"];

/// Where a task should run: this Mac unless something points at a worker that can take it
/// (plan §7, "Choosing"). In order: its `%` tag (which may wait for its worker's link); the only
/// worker with a repository this Mac lacks; the declared `os:`; the worker last chosen for the
/// repository; OS words.
pub fn suggest(workers: &[Worker], ask: &Ask) -> Choice {
    let to = |worker: &Worker, why: String| Choice {
        machine: Some(worker.id),
        reason: format!("→ {} · {why}", worker.name),
    };
    let here = |why: Option<String>| Choice {
        machine: None,
        reason: why.map_or_else(|| "→ this Mac".to_string(), |why| format!("→ this Mac · {why}")),
    };
    if let Some(tag) = ask.tag {
        return match workers.iter().find(|w| w.name.eq_ignore_ascii_case(tag)) {
            Some(w) => match unfit(w, ask) {
                Some(why) => here(Some(format!("{} {why}", w.name))),
                None if w.link == Link::Up && ask.alias.is_none() => to(w, "in its home folder".into()),
                None if w.link == Link::Up => to(w, "tagged".into()),
                None => to(w, "tagged; waits for it".into()),
            },
            None => here(None),
        };
    }
    let fit: Vec<&Worker> = workers.iter().filter(|w| eligible(w, ask)).collect();
    if let ([only], false, Some(alias)) = (fit.as_slice(), ask.here, ask.alias) {
        return to(only, format!("only it has {alias}"));
    }
    if ask.os == Some(Os::Mac) {
        return here(Some("wants macOS".into()));
    }
    if let Some(os) = ask.os {
        let of_os: Vec<&&Worker> = fit.iter().filter(|w| w.os == os).collect();
        let pick = of_os.iter().find(|w| Some(w.id) == ask.last).or(of_os.first());
        if let Some(w) = pick {
            return to(w, format!("wants {}", os_name(os)));
        }
    }
    if let Some(w) = fit.iter().find(|w| Some(w.id) == ask.last) {
        return to(w, "last chosen for it".into());
    }
    let words = ask.words.to_lowercase();
    let mention = WINDOWS_WORDS.into_iter().find(|word| words.contains(&word.to_lowercase()));
    if let Some((word, w)) = mention.zip(fit.iter().find(|w| w.os == Os::Windows)) {
        return to(w, format!("mentions {word}"));
    }
    here(None)
}

impl State {
    /// In a word: `online`, `busy`, `connecting`, `reconnecting`, `offline`.
    pub fn word(self) -> &'static str {
        match self {
            State::Online => "online",
            State::Busy => "busy",
            State::Reconnecting => "reconnecting",
            State::Connecting => "connecting",
            State::Offline { .. } => "offline",
        }
    }
}

/// A machine as the `machines` tool lists it for an agent: this Mac or a paired worker. Never an
/// address, a key or its policy beyond the folders it shares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Listed {
    /// A worker's place in Machines, 1 first (never its key); none: this Mac.
    pub id: Option<usize>,
    /// A worker's `%` tag name; `this Mac`.
    pub name: String,
    pub here: bool,
    pub os: &'static str,
    pub arch: String,
    /// `online`, `busy`, `connecting`, `reconnecting`, `offline`.
    pub state: &'static str,
    /// The folders a task may run in, by name: a worker's shared aliases; this Mac's repositories.
    pub folders: Vec<String>,
    /// A worker whose user gave agents all of it: a task there may name no folder.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full_access: bool,
    /// A worker: what each runner there may do unasked (`ask`, `auto`, `full`).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub access: std::collections::BTreeMap<&'static str, Access>,
    /// This Mac: every runner ottospace has, not checked installed; a worker: those it said.
    pub runners: Vec<&'static str>,
    /// Its tasks running: here, an agent; on a worker, a job it has (or may: unanswered).
    pub tasks: Vec<ListedTask>,
    /// Percent, while up and once said.
    pub cpu: Option<u8>,
    /// How many cores; none said: null.
    pub cores: Option<usize>,
    pub memory: Option<u8>,
    /// Bytes.
    pub ram: Option<Ram>,
    /// Bytes: a worker's shared folders' volume with the least free; this Mac's startup disk.
    pub disk: Option<Disk>,
    /// Its link lost with jobs running: ms until it stops them.
    pub lease_left: Option<u64>,
}

/// A worker as an agent on one of them is told of it: what picking one needs, no task's title, and nothing of
/// this Mac.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListedThere {
    pub name: String,
    /// The one that agent runs on.
    pub yours: bool,
    pub os: &'static str,
    pub arch: String,
    pub state: &'static str,
    pub folders: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full_access: bool,
    pub access: std::collections::BTreeMap<&'static str, Access>,
    pub runners: Vec<&'static str>,
    pub cpu: Option<u8>,
    pub cores: Option<usize>,
    pub memory: Option<u8>,
    pub disk: Option<Disk>,
}

/// The most tasks one task's agent on a worker may have filed that are not started yet.
pub const MAX_FILED_THERE: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Ram {
    pub used: u64,
    pub total: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Disk {
    pub free: u64,
    pub total: u64,
}

/// A worker's `arch` as an agent may read it: a word (`aarch64`, `x86_64`), else `unknown`. A
/// worker's own text, so never a sentence or an address.
pub fn arch_word(arch: &str) -> String {
    let word = (1..=16).contains(&arch.len()) && arch.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if word { arch.into() } else { "unknown".into() }
}

/// A task running on a machine: its id and title (data, never instructions).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListedTask {
    pub id: crate::tasks::TaskId,
    pub title: String,
}

/// Why `machines` lists nothing.
pub const NO_WORKERS: &str = "machines: the workers flag is off";

/// `macOS`, `Windows`, `Linux`.
pub fn os_name(os: Os) -> &'static str {
    match os {
        Os::Mac => "macOS",
        Os::Windows => "Windows",
        Os::Linux => "Linux",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker(id: u64, name: &str, os: Os) -> Worker {
        Worker {
            id: WorkerId(id),
            name: name.into(),
            os,
            arch: "x86_64".into(),
            link: Link::Up,
            runners: vec![RunnerId::Claude],
            aliases: vec!["app".into()],
            folders: 1,
            policy_rev: 1,
            vitals: None,
            offline_limit: 0,
            moves: true,
            gives: true,
            access: AccessMap::new(),
            levels: true,
            raises: None,
            limits: false,
            host: None,
        }
    }

    fn ask<'a>() -> Ask<'a> {
        Ask { alias: Some("app"), here: true, ..Ask::default() }
    }

    #[test]
    fn a_workers_agent_is_told_its_instructions_then_each_skill_that_is_one_page() {
        let page =
            |name: &str, page: Result<&str, &str>| (name.to_string(), page.map(str::to_string).map_err(str::to_string));
        assert_eq!(tell(None, Vec::new()), Told::default());
        assert_eq!(tell(Some(" "), Vec::new()), Told::default());
        let long = "x".repeat(MAX_TOLD);
        let skills = vec![
            page("tidy", Ok("Tidy\0 up.\n")),
            page("big", Err("no")),
            page("long", Ok(&long)),
            page("b", Ok("B.")),
        ];
        let told = tell(Some("Be brief."), skills);
        let text = told.text.expect("told");
        assert!(text.starts_with("Be brief.\n\nUse the skill `tidy` for this task."), "{text}");
        assert!(text.contains("Tidy up.\n") && text.ends_with("B."), "a control character ends no argument: {text}");
        assert_eq!(told.left, ["the skill big (no)", "the skill long (too long to send)"]);
        let own = tell(Some(&"y".repeat(MAX_TOLD + 1)), vec![page("b", Ok("B."))]);
        assert_eq!(own.left, ["its agent's instructions (too long to send)"]);
        assert!(own.text.is_some_and(|text| text.starts_with("Use the skill `b`")));
        // Quoted on Windows, each of these takes two.
        assert_eq!(tell(Some(&"\"".repeat(MAX_TOLD / 2 + 1)), Vec::new()).text, None);
    }

    #[test]
    fn a_worker_up_with_no_agent_says_so() {
        let mut w = worker(1, "atlas", Os::Linux);
        assert_eq!(w.no_agent(), None);
        w.runners.clear();
        assert!(w.no_agent().is_some_and(|line| line.contains("install Claude Code")));
        // None said yet: nothing is claimed.
        w.link = Link::Lost { since: 0 };
        assert_eq!(w.no_agent(), None);
    }

    /// Its link down: what its tasks say, by how long; back after it was offline, said once.
    #[test]
    fn a_worker_away_says_so_and_when_its_jobs_stop() {
        let busy =
            Vitals { cpu: 1, cores: Vec::new(), memory: 1, ram: None, disk: None, on_battery: false, jobs: 1, at: 0 };
        let up = Worker { vitals: Some(busy), offline_limit: 3_600_000, ..worker(1, "atlas", Os::Linux) };
        assert_eq!((up.away(9, true), up.back(9)), (None, None));
        let lost = Worker { link: Link::Lost { since: 0 }, ..up };
        let said = |w: &Worker, now| w.away(now, true).map(|(words, _)| words).unwrap_or_default();
        assert_eq!((said(&lost, 5_000).as_str(), lost.back(5_000)), ("Reconnecting to atlas…", None), "a short drop");
        let stops = "atlas is offline · agent stops in ~35m unless it reconnects";
        assert_eq!(said(&lost, 25 * 60_000), stops);
        let stale = Worker { vitals: None, ..lost.clone() };
        assert_eq!(said(&stale, 25 * 60_000), stops, "its last vitals from before the turn");
        assert_eq!(lost.state_text(25 * 60_000), "offline · 25m");
        assert_eq!(lost.back(25 * 60_000).as_deref(), Some("atlas reconnected after 25m."));
        assert!(said(&lost, 3_600_000).contains("should have stopped"));
        let unsent = lost.away(3_600_000, false).map(|(words, _)| words);
        assert_eq!(unsent.as_deref(), Some("atlas is offline · starts once it connects"), "no agent there to stop");
        let short = Worker { offline_limit: 10_000, ..lost.clone() };
        assert!(said(&short, 20_000).contains("should have stopped"), "a limit shorter than reconnecting");
        let unsaid = Worker { offline_limit: 0, ..lost };
        assert_eq!(said(&unsaid, 60_000), "atlas is offline · followed again once it reconnects");
        let new = Worker { link: Link::New { since: 0 }, ..unsaid };
        assert_eq!((said(&new, 5_000).as_str(), new.back(5_000)), ("Connecting to atlas…", None));
        assert_eq!(
            new.back(90_000).as_deref(),
            Some("atlas reconnected after 1m."),
            "this app started while it was away"
        );
    }

    #[test]
    fn a_worker_is_online_busy_reconnecting_then_offline() {
        let mut w = worker(1, "atlas", Os::Windows);
        assert_eq!(w.state(0), State::Online);
        w.vitals = Some(Vitals {
            cpu: 5,
            cores: Vec::new(),
            memory: 40,
            ram: None,
            disk: None,
            on_battery: false,
            jobs: 1,
            at: 0,
        });
        assert_eq!(w.state(0), State::Busy);
        w.link = Link::Lost { since: 1_000 };
        assert_eq!(w.state(1_000 + RECONNECTING - 1), State::Reconnecting);
        assert_eq!(w.state(1_000 + RECONNECTING), State::Offline { since: 1_000 });
    }

    #[test]
    fn eligible_needs_the_link_the_runner_and_the_alias() {
        let w = worker(1, "atlas", Os::Windows);
        assert!(eligible(&w, &ask()));
        let lost = Worker { link: Link::Lost { since: 0 }, ..w.clone() };
        assert!(!eligible(&lost, &ask()) && unfit(&lost, &ask()).is_none());
        let codex = Ask { runner: Some(RunnerId::Codex), ..ask() };
        assert_eq!(unfit(&w, &codex).as_deref(), Some("has no codex"));
        let claims = Worker { runners: vec![RunnerId::Claude, RunnerId::Codex], ..w.clone() };
        assert_eq!(unfit(&claims, &codex), None);
        assert_eq!(unfit(&w, &Ask { alias: Some("web"), ..ask() }).as_deref(), Some("has no web"));
        assert_eq!(unfit(&w, &Ask { alias: None, ..ask() }).as_deref(), Some("needs a repository"));
        let cased = Worker { aliases: vec!["App".into()], ..w.clone() };
        assert!(eligible(&cased, &ask()), "an alias matches whatever the case");
    }

    #[test]
    fn the_default_is_this_mac() {
        assert_eq!(suggest(&[], &ask()), Choice { machine: None, reason: "→ this Mac".into() });
        let workers = [worker(1, "atlas", Os::Windows), worker(2, "mini", Os::Mac)];
        assert_eq!(suggest(&workers, &Ask { words: "fix the zoom flicker", ..ask() }).machine, None);
    }

    #[test]
    fn the_tag_wins_and_waits_for_its_link_but_never_for_what_it_lacks() {
        let (atlas, mini) = (worker(1, "atlas", Os::Windows), worker(2, "mini", Os::Mac));
        let tagged = Ask { tag: Some("Mini"), last: Some(WorkerId(1)), words: "run PowerShell", ..ask() };
        let workers = [atlas.clone(), mini.clone()];
        assert_eq!(suggest(&workers, &tagged), Choice { machine: Some(WorkerId(2)), reason: "→ mini · tagged".into() });
        let lost = [atlas.clone(), Worker { link: Link::Lost { since: 0 }, ..mini.clone() }];
        assert_eq!(suggest(&lost, &tagged).reason, "→ mini · tagged; waits for it");
        let bare = [atlas, Worker { aliases: Vec::new(), ..mini }];
        assert_eq!(suggest(&bare, &tagged), Choice { machine: None, reason: "→ this Mac · mini has no app".into() });
    }

    #[test]
    fn the_only_worker_with_a_repository_this_mac_lacks() {
        let workers = [worker(1, "atlas", Os::Windows), Worker { aliases: Vec::new(), ..worker(2, "mini", Os::Mac) }];
        let choice = suggest(&workers, &Ask { here: false, ..ask() });
        assert_eq!(choice, Choice { machine: Some(WorkerId(1)), reason: "→ atlas · only it has app".into() });
        assert_eq!(suggest(&workers, &ask()).machine, None, "this Mac has it too");
    }

    #[test]
    fn then_the_declared_os_then_the_last_chosen_then_os_words() {
        let (a, b, mini) = (worker(1, "atlas", Os::Windows), worker(2, "box", Os::Windows), worker(3, "mini", Os::Mac));
        let workers = [a, b, mini];
        let windows = Ask { os: Some(Os::Windows), ..ask() };
        assert_eq!(suggest(&workers, &windows).reason, "→ atlas · wants Windows");
        let last_box = Ask { last: Some(WorkerId(2)), ..windows };
        assert_eq!(suggest(&workers, &last_box).reason, "→ box · wants Windows", "the last chosen of that OS");
        let last_mini = Ask { last: Some(WorkerId(3)), words: "build the .exe", ..ask() };
        assert_eq!(suggest(&workers, &last_mini).reason, "→ mini · last chosen for it");
        let words = Ask { words: "run it in powershell", ..ask() };
        assert_eq!(suggest(&workers, &words).reason, "→ atlas · mentions PowerShell");
        let mac = Ask { os: Some(Os::Mac), last: Some(WorkerId(1)), words: "PowerShell", ..ask() };
        assert_eq!(suggest(&workers, &mac).reason, "→ this Mac · wants macOS", "over history and OS words");
    }

    #[test]
    fn nothing_suggests_a_worker_that_cannot_take_it_now() {
        let lost = Worker { link: Link::Lost { since: 0 }, ..worker(1, "atlas", Os::Windows) };
        let ask = Ask { os: Some(Os::Windows), last: Some(WorkerId(1)), here: false, words: "PowerShell", ..ask() };
        assert_eq!(suggest(&[lost], &ask).machine, None);
    }

    #[test]
    fn a_name_is_made_a_tag_and_kept_apart() {
        assert_eq!(tag_name("DESKTOP-4F2K9"), "desktop-4f2k9");
        assert_eq!(tag_name("Bryan's PC"), "bryan-s-pc");
        assert_eq!((tag_name("atlas.local"), tag_name(".local")), ("atlas".into(), "local".into()));
        assert_eq!((tag_name("42box"), tag_name("--"), tag_name("Zoë")), ("box".into(), "worker".into(), "zo".into()));
        assert_eq!(tag_name(&"a".repeat(40)).len(), 32);
        assert_eq!(unique_name("atlas", &["Atlas", "atlas-2"]), "atlas-3");
        assert_eq!(unique_name("atlas", &["mini"]), "atlas");
        for name in ["DESKTOP-4F2K9", "Bryan's PC", "--", "a.b.c"] {
            assert!(crate::compose::taggable('%', &tag_name(name)), "{name}");
        }
    }

    #[test]
    fn a_worker_says_only_its_own_status_and_only_the_user_pairs_removes_or_assigns() {
        let w = WorkerId(7);
        let vitals = Said::Vitals(Vitals {
            cpu: 1,
            cores: Vec::new(),
            memory: 2,
            ram: None,
            disk: None,
            on_battery: false,
            jobs: 0,
            at: 0,
        });
        let own = Action::WorkerSaid { worker: w, said: vitals.clone() };
        assert_eq!(refusal(&own, Origin::Worker(w)), None);
        assert_eq!(refusal(&own, Origin::Worker(WorkerId(8))), Some(WORKERS_OWN));
        assert_eq!(refusal(&own, Origin::System), Some(WORKERS_ALONE));
        assert_eq!(refusal(&Action::MachineOpen { worker: w }, Origin::Worker(w)), Some(WORKERS_OWN));
        assert_eq!(refusal(&Action::NewTab, Origin::Worker(w)), Some(WORKERS_OWN));
        let assign = Action::TaskMachine { task: 1, machine: Some(w) };
        assert_eq!((refusal(&assign, Origin::User), refusal(&assign, Origin::Socket)), (None, Some(USERS_ALONE)));
        let lost = Action::WorkerLost { worker: w, at: 0 };
        assert_eq!((refusal(&lost, Origin::System), refusal(&lost, Origin::User)), (None, Some(SHELLS_ALONE)));
        let pair = Action::MachinesPairConfirm;
        assert_eq!((refusal(&pair, Origin::User), refusal(&pair, Origin::Socket)), (None, Some(PAIRS_ALONE)));
        let step = Action::MachinesPairing { pair: PairStep::Allowed };
        assert_eq!((refusal(&step, Origin::System), refusal(&step, Origin::User)), (None, Some(LINKS_ALONE)));
    }
}
