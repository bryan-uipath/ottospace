//! Tasks as an inbox: what needs the user first. See `docs/ai/1-initial-brainstorm/tasks-inbox.md`.
//! Time comes in with the actions; nothing here reads a clock.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::later::{Later, Then};

pub type TaskId = u32;

/// A task's number as the user reads it: `T12`, apart from a pull request's `#12`.
pub fn number(id: TaskId) -> String {
    format!("T{id}")
}

/// The highest id a kept task may have. A file that claims more is not a task of ours, and
/// counting on from it would run out of numbers.
pub const MAX_ID: TaskId = 1_000_000_000;

/// The longest title, in characters. It keeps a task's file small enough to read back.
pub const MAX_TITLE: usize = 500;

/// The most characters the new-task box holds: a title and the lines after it.
pub const MAX_PROMPT: usize = 20_000;
/// `task_new` as each runner's transcript names it (`station::tool_label`).
pub const TASK_NEW: &str = "ottospace_task/task_new";

/// Who sent a socket request, by the pass it carried. The shell matches the pass; the core never
/// sees one (`docs/ai/agent-mode.md`, "Who is asking").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// No pass: anyone, e.g. the user's own shell.
    Anyone,
    /// The pass of a live agent ottospace started for this task.
    Task(TaskId),
    /// A pass no live agent holds: wrong, or its process ended.
    Unknown,
}

/// Where a task is in its life. See `quick-capture.md` for the full lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Captured,
    Triaged,
    Running,
    NeedsYou,
    Review,
    Stale,
    Parked,
    Done,
    Cleaned,
}

/// A heading of the inbox, in the order shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    NeedsYou,
    Running,
    /// Nothing runs: its agent wakes itself at a known time (`Task::asleep`).
    Sleeping,
    Captured,
    OnHold,
    Done,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::NeedsYou => "Needs you",
            Group::Running => "Running",
            Group::Sleeping => "Sleeping",
            Group::Captured => "Captured",
            Group::OnHold => "On hold",
            Group::Done => "Done",
        }
    }

    /// The words its rows offer on hover. A done task has nothing to snooze or finish: only Clear.
    pub fn row_actions(self) -> &'static [RowAction] {
        match self {
            Group::Done => &[RowAction::Clear],
            _ => &[RowAction::Snooze, RowAction::Dismiss],
        }
    }
}

/// A word on a task's row (`Group::row_actions`). Dismiss and Clear both take the row out of the
/// inbox (`RowDismiss`); Clear is a done task's, and the user's alone (`CLEAR_USERS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Snooze,
    Dismiss,
    Clear,
}

/// How long a done task stays in the list before it clears by itself (`Model::clear_done`).
pub const DONE_KEPT_MS: u64 = 7 * crate::sessions::DAY_MS;
/// None clears this soon after the first tick: a restored layout's tabs are not back yet.
pub const CLEAR_AFTER_START_MS: u64 = 60_000;

/// Why a client's Clear is refused.
pub const CLEAR_USERS: &str = "only the user clears a done task from the list";

/// A heading of the Tasks section's State view, in the order drawn: what needs the user, what
/// runs, what waits (captured or on hold), what is done. Last, the sessions that are no task's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heading {
    NeedsYou,
    Running,
    Sleeping,
    /// What waits: captured, on hold, or snoozed by the user (back under Needs you at its time,
    /// or at its agent's next news).
    Later,
    /// Done since the local day began, under the active ones.
    DoneToday,
    Done,
    /// Done jobs the dispatcher ran with a tool (a remote device's say, dictation): their own group.
    Dispatcher,
    Sessions,
}

impl Heading {
    pub fn title(self) -> &'static str {
        match self {
            Heading::NeedsYou => Group::NeedsYou.title(),
            Heading::Running => Group::Running.title(),
            Heading::Sleeping => Group::Sleeping.title(),
            Heading::Later => "Later",
            Heading::DoneToday => "Done today",
            Heading::Done => Group::Done.title(),
            Heading::Dispatcher => "Dispatcher",
            Heading::Sessions => "Elsewhere",
        }
    }
}

impl From<Group> for Heading {
    fn from(group: Group) -> Self {
        match group {
            Group::NeedsYou => Heading::NeedsYou,
            Group::Running => Heading::Running,
            Group::Sleeping => Heading::Sleeping,
            Group::Captured | Group::OnHold => Heading::Later,
            Group::Done => Heading::Done,
        }
    }
}

/// A row of the Tasks section, as drawn: one line; the rest is in its hover card (`Model::card`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TaskRow {
    /// What its session does now (`shell · cargo test`), while it is at work: a muted line under.
    pub live: Option<String>,
    /// Its agent works with nothing more to say: the turn's start, from which `working::verb`
    /// picks the word drawn in place of `live`. Running only.
    pub thinking: Option<u64>,
    /// Its working line sweeps (`ui::shimmer`): Running only, never while it needs you.
    pub shimmer: bool,
    /// Its turn is over and a background task runs (`Transcript::waiting`): its dot breathes.
    pub waits: bool,
    pub id: TaskId,
    /// The inbox group, whatever heading the row is under: its dot's colour.
    pub group: Group,
    /// Its tabs are the ones on show.
    pub current: bool,
    /// The one fact at its right (`fact`); none while `pr` is drawn there.
    pub fact: Option<String>,
    /// Its checkout's open pull request (`Model::checkout_pr`): drawn at its right, in place of `fact`.
    pub pr: Option<crate::prs::Summary>,
    /// What its badge shows in place of letters: where it works.
    pub glyph: Glyph,
    /// The worktree it works in, while its workspace's tasks work in more than one (`app-2`).
    pub worktree: Option<String>,
    /// The machine it is on, in place of `worktree`; none: this Mac.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Its agent's commands run slower, or at full speed by the user's push (`full_speed`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace: Option<crate::full_speed::Pace>,
    /// The cards its conversation waits on, a line each under it: the first `PENDING_LINES`;
    /// `more` the rest. Kinds and counts: their words are the agent's, drawn only.
    pub pending: Vec<Pending>,
    pub more: usize,
    /// A line under it says what its agent's last reply needs (`Model::needs_line`, `task_names`):
    /// while it needs you and no card waits. Its words are drawn only.
    pub needs: bool,
    /// Its agent opened a file or page in its workspace while off screen: marked until on show.
    pub opened: bool,
    /// The fold row drawn under it: its routine's open runs past `routines::OPEN_CAP`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fold: Option<RunFold>,
}

/// A routine's open runs past the cap, as the row after its last shown run says them: `and 3 more`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RunFold {
    /// The routine's name, as its runs have it.
    pub routine: String,
    /// The runs past the cap.
    pub more: usize,
    /// Unfolded: every run shows, and the row folds them again.
    pub open: bool,
}

/// A task row's badge, by where it works: `Pr` (its checkout's open pull request, coloured by
/// its look), `Branch` (a linked worktree of its own, no pull request yet), `Routine` (a routine's
/// run: told apart from the user's own tasks), else `Folder` (a repository's own checkout, or no checkout).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Glyph {
    Pr,
    Branch,
    Routine,
    Folder,
}

/// The most lines a task's waiting cards take under it; the rest are `+N more`.
pub const PENDING_LINES: usize = 2;

/// A card a task's conversation waits on, as its line under the task says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Pending {
    /// `? <the question on show>` and `2 of 3` (`shown` of `of`; on Review, the last).
    Question { shown: usize, of: usize },
    /// `⚠ Wants to run: <its summary>`.
    Permission,
}

/// The one fact a row shows at its right, by its group: how long it has run (since its agent
/// first started), waited (since filed) or been done, or when it wakes. Needs you: none, its dot says it.
pub fn fact(task: &Task, group: Group, now: u64) -> Option<String> {
    let since = match group {
        Group::NeedsYou => None,
        Group::Sleeping => {
            return task.retries().map(|at| retries(at, now)).or_else(|| task.asleep.map(|at| wakes(at, now)));
        }
        Group::Running => task.started_at,
        Group::Captured | Group::OnHold => task.created,
        Group::Done => task.finished_at,
    };
    since.map(|at| age(at, now))
}

/// When a snoozed row is back: `until` its time (ms since 1970), `in 52m`.
pub fn back(until: u64, now: u64) -> String {
    // As `age`, its minutes rounded up: a minute left says `in 1m`, never `in now`.
    format!("in {}", age(0, until.saturating_sub(now).max(1).saturating_add(59_999)))
}

/// When an agent asleep until `at` wakes: `wakes in 12m`, then `waking`.
pub fn wakes(at: u64, now: u64) -> String {
    if at <= now { "waking".into() } else { format!("wakes {}", back(at, now)) }
}

/// When a run its usage limit stopped goes on: `retries in 2h`, then `retrying`.
pub(crate) fn retries(at: u64, now: u64) -> String {
    if at <= now { "retrying".into() } else { format!("retries {}", back(at, now)) }
}

/// A snoozed row's fact under Later: `back in 52m`, or `when it needs you` (snoozed in
/// its header, back at its agent's news).
pub(crate) fn when(until: Option<u64>, now: u64) -> String {
    match until {
        Some(until) => format!("back {}", back(until, now)),
        None => "when it needs you".into(),
    }
}

/// A heading of the Tasks section with its rows. A collapsed one keeps its count and no rows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TaskSection {
    pub heading: Heading,
    pub count: usize,
    pub collapsed: bool,
    pub rows: Vec<TaskRow>,
    /// The terminal sessions under it, after its tasks (`terminal_tasks`). None while collapsed.
    pub cards: Vec<crate::sessions::Card>,
}

/// The listed tasks by project, as the Project view groups them: by `project_of` (its `#project`,
/// else its repository's name; whatever the case of the letters). Projects with an open task, then
/// those with only done ones; in each, projects named as a repository in the Repos section's order
/// (`repos`), the others by name. The tasks of none last. In each: needs you, running, later, done;
/// within those, most urgent first, then oldest first. Every task of `inbox` once.
pub fn by_project<'a>(
    inbox: Vec<(Group, &'a Task)>,
    project_of: impl Fn(&Task) -> Option<String>,
    repos: &[&str],
) -> Vec<(Option<String>, Vec<(Group, &'a Task)>)> {
    let mut groups: Vec<(Option<String>, Vec<(Group, &Task)>)> = Vec::new();
    for (group, task) in inbox {
        let project = project_of(task);
        // `ottospace` and `#Ottospace` are one group, named as its first task says.
        let same = |p: &Option<String>| match (p, &project) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            (a, b) => a == b,
        };
        match groups.iter_mut().find(|(p, _)| same(p)) {
            Some((_, tasks)) => tasks.push((group, task)),
            None => groups.push((project, vec![(group, task)])),
        }
    }
    let state = |group: Group| Heading::from(group);
    for (_, tasks) in &mut groups {
        tasks.sort_by_key(|(group, task)| (state(*group), task.wakes_in(*group), task.priority, task.id));
    }
    // Lowercased once: `Web` takes the place of a repository `web`.
    let repos: Vec<String> = repos.iter().map(|r| r.to_lowercase()).collect();
    let key = |(project, tasks): &(Option<String>, Vec<(Group, &Task)>)| {
        let name = project.as_deref().map(str::to_lowercase);
        let place = name.as_ref().map(|n| repos.iter().position(|r| r == n).unwrap_or(usize::MAX));
        let idle = tasks.iter().all(|(group, _)| *group == Group::Done);
        (project.is_none(), idle, place, name, project.clone())
    };
    groups.sort_by_cached_key(key);
    groups
}

/// The listed tasks by machine, as the Machine view groups them: this Mac's (`None`) first, then each of
/// `machines` in their order, then one no longer paired. In each, as `by_project`.
pub fn by_machine<'a>(
    inbox: Vec<(Group, &'a Task)>,
    machine_of: impl Fn(&Task) -> Option<String>,
    machines: &[&str],
) -> Vec<(Option<String>, Vec<(Group, &'a Task)>)> {
    let mut groups = by_project(inbox, machine_of, &[]);
    groups.sort_by_key(|(name, _)| {
        name.as_deref().map(|name| machines.iter().position(|m| *m == name).unwrap_or(usize::MAX))
    });
    groups
}

/// A project's tasks by state: the segments of its bar, in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Segments {
    pub needs_you: usize,
    pub running: usize,
    pub sleeping: usize,
    pub later: usize,
    pub done: usize,
}

impl Segments {
    pub fn of(tasks: &[(Group, &Task)]) -> Segments {
        let mut s = Segments::default();
        for (group, _) in tasks {
            match Heading::from(*group) {
                Heading::NeedsYou => s.needs_you += 1,
                Heading::Running => s.running += 1,
                Heading::Sleeping => s.sleeping += 1,
                Heading::Done | Heading::DoneToday | Heading::Dispatcher => s.done += 1,
                Heading::Later | Heading::Sessions => s.later += 1,
            }
        }
        s
    }

    /// Each segment's share of the bar, by task count, in order. All 0 with no tasks.
    pub fn shares(&self) -> [f32; 5] {
        let counts = [self.needs_you, self.running, self.sleeping, self.later, self.done];
        let total: usize = counts.iter().sum();
        counts.map(|n| if total == 0 { 0. } else { n as f32 / total as f32 })
    }

    /// The bar's tooltip: `1 needs you · 2 running · 0 later · 3 done`, with `1 sleeping` while one does.
    pub fn tip(&self) -> String {
        let need = if self.needs_you == 1 { "needs" } else { "need" };
        let sleeping = if self.sleeping > 0 { format!(" · {} sleeping", self.sleeping) } else { String::new() };
        let Segments { needs_you, running, later, done, .. } = self;
        format!("{needs_you} {need} you · {running} running{sleeping} · {later} later · {done} done")
    }
}

/// What the user just did to a task with the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moved {
    Snoozed,
    Held,
    Dismissed,
    /// A task never started, dismissed (`Model::cancels`).
    Cancelled,
    /// A done task taken off the list (its row's Clear).
    Cleared,
}

impl Moved {
    pub fn title(self) -> &'static str {
        match self {
            Moved::Snoozed => "Snoozed",
            Moved::Held => "On hold",
            Moved::Dismissed => "Dismissed",
            Moved::Cancelled => "Cancelled",
            Moved::Cleared => "Cleared",
        }
    }
}

/// The line at the top of the Tasks section that offers to take a mouse move back: a click on a
/// row's button is easy to get wrong, and `u` is a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub moved: Moved,
    /// Shown until this time (milliseconds since 1970).
    pub until: u64,
}

/// How long a notice stays.
pub const NOTICE_MS: u64 = 6_000;

/// How long ago `then` was, in one unit: `now`, `5m`, `3h`, `2d`. Times are milliseconds.
pub fn age(then: u64, now: u64) -> String {
    let minutes = now.saturating_sub(then) / 60_000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

/// An age as a card says it: `3h ago`, but `now`.
pub fn ago(age: String) -> String {
    if age == "now" { age } else { format!("{age} ago") }
}

/// A worktree made for a task (`Task::made`): of the repository at `repo`, on `branch`, at `path`
/// (as git listed it), asked for at `asked`. `removed`: its Done removed it; the branch stays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Made {
    pub repo: String,
    pub branch: String,
    pub path: String,
    pub asked: String,
    /// The worktrees folder it was made in (`worktrees_dir` then). Not trusted: read from disk.
    #[serde(default)]
    pub root: String,
    #[serde(default)]
    pub removed: bool,
    /// Its task got a workspace of its own for it, which Done closes; false: it joined one (#1145's).
    #[serde(default = "own_space")]
    pub own: bool,
}

/// Before joining, every made worktree's task had a workspace of its own.
fn own_space() -> bool {
    true
}

/// Also the shape of a task's file on disk; fields a hand-written file leaves out take a default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub title: String,
    pub state: State,
    /// 1 is most urgent. Shown as P1, P2, ...
    #[serde(default = "default_priority")]
    pub priority: u8,
    /// Off the person's plate until its When: snoozed (`Then::Back`), or filed to start by itself
    /// (`Then::Start`). See `later`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub later: Option<crate::later::Later>,
    /// A file's snooze from before snoozes were a Later, read once (`restore`), never written. Not
    /// a time: the file is unread, as before.
    #[serde(default, rename = "snoozed_until", skip_serializing)]
    pub(crate) old_snooze: Option<u64>,
    /// Taken out of the inbox by the user. The task itself goes on.
    #[serde(default)]
    pub dismissed: bool,
    /// By a client, not the user: its audit is kept (`Model::audits_over`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub client_dismissed: bool,
    /// The project this task serves, from a `#tag`. Many tasks serve none.
    #[serde(default)]
    pub project: Option<String>,
    /// The path of the repository the work is in, from a `>name`.
    #[serde(default)]
    pub repo: Option<String>,
    /// The folder the user took from the new-task box's dropdown, as an absolute path: its
    /// agent runs there, not in `repo`. See `dir`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The worktree its agent moved into, as its session said: where it works since. `None`:
    /// the checkout of `dir` (`Model::task_worktree`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// The worktree the new-task box made for it: its own, removed when it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<Made>,
    /// Who works it, from an `@name`. Stored and shown; nothing acts on it yet.
    #[serde(default)]
    pub agent: Option<String>,
    /// The saved agent it was filed for (`@bob`): its row in Agents and its instructions, kept when
    /// a model pick rewrites `agent`. `None`: the worker's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona: Option<String>,
    /// Its agent's effort level, the user's pick (`@claude@high`, the pickers). `None`: its saved
    /// agent's, else the worker's (`Model::task_effort`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Its agent's permission mode, the user's pick or what it went on to after one. `None`: the CLI's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<crate::agents::Permission>,
    /// Its level on its worker, for itself alone: the user's pick at ↵, its job's to keep. Its file, which an agent
    /// could write, has only that it asks (`stricter`).
    #[serde(default, skip_serializing_if = "stricter::none", with = "stricter")]
    pub access: Option<crate::workers::Access>,
    /// The worker it runs on (`workers` flag), the user's choice. `None`: this Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::workers::WorkerId>,
    /// The worker an agent suggested when it filed it (`task_new`'s `machine`): a chip the user
    /// picks before ↵, never a move by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested: Option<crate::workers::WorkerId>,
    /// The folder it runs in on its worker, by the alias the worker grants, when this Mac lists no
    /// repository of that name (`>name`). Else `repo`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// Its job on its worker while one is under way. Never read from or written to its file (the
    /// folder may be shared): the shell keeps it privately (`Job`).
    #[serde(skip)]
    pub job: Option<crate::workers::Job>,
    /// Paths the task is about, from `/path` words, as typed.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Where each of `paths` was found when the task was filed, as an absolute path, in the same
    /// order. Empty: not known (the paths were given outright, or the task is from before this
    /// was kept). Not checked since: validate before anything acts on it.
    #[serde(default)]
    pub resolved: Vec<String>,
    /// Skills to load for it, from `$name` words.
    #[serde(default)]
    pub skills: Vec<String>,
    /// The task whose agent filed it (`task_new` with its pass): its words are that agent's, not
    /// the user's, and its own agent is told so (`agents::filed_by`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filed_by: Option<TaskId>,
    /// The task whose call this one's agent is in (`docs/ai/agents-call.md`). One with it is in
    /// `Tasks::members`, never in the list. `None`: a task as any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_of: Option<TaskId>,
    /// The line it was filed from, as typed: the first message shows it, its tags as pills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// The lines after its title's in the box, as typed: its agent is asked them after the title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Messages the user queued in its conversation while its agent worked, oldest first: kept
    /// over a restart. Unsent words: a task serialises them as their count alone (the socket,
    /// the state, the inbox); only its file has them (`file_json`).
    #[serde(default, skip_serializing_if = "Vec::is_empty", serialize_with = "count", deserialize_with = "texts")]
    pub queued: Vec<Queued>,
    /// Messages its agent drafted for others' agents (`session_send`), oldest first: kept over a
    /// restart. The state has each one's id, ends, status and time; its words are in its file alone.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "crate::drafts::seen",
        deserialize_with = "valid_each"
    )]
    pub drafts: Vec<crate::drafts::Draft>,
    /// Tasks whose message was the last delivered between them and this one: its next to one of them
    /// is a reply.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub to_answer: std::collections::BTreeSet<TaskId>,
    /// Its conversation's foot asks the user something (a message to send, a setting to set), as of
    /// the last step (`Model::settle_asks`): it needs the user whatever its agent does.
    #[serde(skip)]
    pub asks: bool,
    /// What its members ask or do, as of the last step (`Model::settle_calls`): shown over its own
    /// agent's `state`. `None`: none does.
    #[serde(skip)]
    pub call: Option<State>,
    /// When its agent, asleep, wakes itself (ms since 1970), as of the last step
    /// (`Model::settle_asleep`): its row is under Sleeping, not Running.
    #[serde(skip)]
    pub asleep: Option<u64>,
    /// The call its line's tags make, its agent the mediator: who is in it, where it is, and what they
    /// posted. The state has no word of it; its file has all (`file_json`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::call::seen",
        deserialize_with = "crate::call::kept"
    )]
    pub board: Option<crate::call::Call>,
    /// The calls before `board`, each over, the oldest first: drawn under their messages. In its file alone.
    #[serde(default, skip_serializing)]
    pub rounds: Vec<crate::call::Call>,
    /// Images pasted in the new-task box for its first message: kept until it is cleaned away or
    /// gone, then removed (`Model::settle_images`). The state has their count.
    #[serde(default, skip_serializing_if = "Vec::is_empty", serialize_with = "count", deserialize_with = "valid_each")]
    pub images: Vec<Pasted>,
    /// When it was filed (milliseconds since 1970). `None`: filed before this was kept.
    #[serde(default)]
    pub created: Option<u64>,
    /// The session it was adopted from, if it was: that session is this task's.
    #[serde(default)]
    pub session: Option<crate::sessions::Link>,
    /// Nobody typed its title: it was filed from captures alone, and named by fixed words.
    /// A reader of its brief is told so, and not that the user said it.
    #[serde(default)]
    pub title_generated: bool,
    /// A few words for a title too long for its row (`summarize.task_names`), as the summarizer gave
    /// them (`name_from`): drawn in place of the title on its row; its card keeps the title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The user chose its name (Rename on its row's menu; `name` none: its title): drawn with the
    /// setting off too, never named over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub renamed: bool,
    /// What was captured for it: each capture's file, as a path inside the materials folder,
    /// e.g. `7-k3f9a2c41b7d/1.json`. Its brief is `brief.md` beside them. The folder is named by
    /// the task's number and a word made up for it: numbers start again in another tasks folder,
    /// and a new task 7 must not be handed an old one's captures. Not in the tasks folder.
    #[serde(default)]
    pub materials: Vec<String>,
    /// A quick note's folder in the materials folder (`7-k3f9a2c41b7d`): its brief is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// What was open that the task points at, from `^name` words, as it was when the task was
    /// added. Stored and shown; nothing acts on it yet.
    #[serde(default)]
    pub refs: Vec<Ref>,
    /// When its agent first started, and when it was last done (milliseconds since 1970).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<u64>,
    /// When its agent last ended: its session's writes up to then are that agent's, also after
    /// a restart (`Model::ours_at`); a later one is another terminal's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<u64>,
    /// What its agent's sessions did, one entry a session, the newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub work: Vec<crate::progress::Work>,
    /// Its agent's last checkpoint for the next runner (`task_handoff`). The state has its time,
    /// runner and count; only its file has the words (`file_json`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::handoff::seen",
        deserialize_with = "crate::handoff::kept"
    )]
    pub handoff: Option<crate::handoff::Handoff>,
    /// What sent it its words, oldest first: the dispatcher's runs, one agent handing it to the next.
    /// Its file has their facts, a private one their words (`dispatch.rs`): they quote other tasks.
    #[serde(default, skip_serializing, deserialize_with = "valid_each")]
    pub runs: Vec<crate::dispatch::Run>,
    /// The dispatcher's proposal that waits here for the user's Send. In its private file alone.
    #[serde(skip)]
    pub waits: Option<Box<crate::dispatch::Waits>>,
    /// Back from a worker with settings an agent here loads by itself: none starts but by the user's own act.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub loads: bool,
    /// What its agent on a worker said last, at its end: its handoff once the task is brought back
    /// (`returning.rs`). Only its file has it (`file_json`).
    #[serde(default, skip_serializing)]
    pub said: Option<String>,
    /// What it is asked besides its title, filed from another task's brief (`new_brief`): an agent's words,
    /// the user's edits in them. Only its file has it (`file_json`).
    #[serde(default, skip_serializing)]
    pub brief: Option<String>,
    /// The folder of the user's notes it works in, having no other (`project_home`): its session goes on
    /// there. Only its file has it (`file_json`): the state gives no path of the notes.
    #[serde(default, skip_serializing)]
    pub notes: Option<String>,
    /// Its identity colour: an index into the shell's palette of `COLOURS`, given when it is
    /// filed (`colour_for`) and kept, so its badge and tabs look the same after a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<u8>,
    /// The routine it is a run of, by name (`Model::routine_run`). None: no routine's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine: Option<String>,
    /// The try at a factory's work packet it is (`factory_run`). None: no factory's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet: Option<crate::model::factory_run::Of>,
    /// The factory's station a routine's run was told to hand its findings over for. None: told of none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feeds: Option<crate::model::factory_run::Feeds>,
    /// Filed from the box's routine line (`RoutineNew`): its agent writes a new routine's file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub routine_draft: bool,
    /// Filed from the box's agent line (`AgentDraft`): its agent writes this agent's file (`""` a
    /// new one's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_draft: Option<String>,
    /// What the user named the routine or agent its agent writes (`box_name`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_name: Option<String>,
    /// A bug report saved for later: the user's start makes its new worktree of `repo` first
    /// (`Model::bug_saved_start`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bug_saved: bool,
    /// Not started, and its start makes a new worktree first: the user's choice in the box it was filed
    /// from, or at its composer (`Model::start_pick`). One filed for a time keeps it there (`Later::worktree`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh: Option<crate::later::Fresh>,
    /// A job the dispatcher ran with a tool (`DispatcherJob`): done, its own group while done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dispatched: bool,
    /// Its run's verdict, read when its turn last ended (`Model::routine_verdict`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<crate::routines::Verdict>,
    /// Its run stopped on its runner's usage limit, with no verdict (`Model::routine_verdict`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited: Option<crate::routines::Limited>,
    /// The report its run wrote, as found when its turn last ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<crate::routines::Report>,
    /// The pull requests it is linked to (`pr_links`), kept once its worktree and branch are gone.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "valid_each")]
    pub prs: Vec<crate::pr_links::Link>,
    /// Its session was read for them, or has no file to read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prs_read: bool,
    /// Keys this build does not know, written back as they were: a later build's (its tabs and
    /// layout, say) survive a write by this one.
    #[serde(flatten)]
    pub extra: crate::records::Extra,
}

/// Why a client's rename of a task is refused.
pub(crate) const RENAMES_USERS: &str = "only the user renames a task";

/// Why a client's `TaskNamed` is refused.
pub(crate) const NAMES_SHELLS: &str = "only Taloplex names a task";

/// The longest title a row shows whole (`Task::needs_name`): a longer one is named.
pub const NAME_FITS: usize = 26;

/// The longest name kept: a longer answer is no name.
pub const NAME_MOST: usize = 40;

/// A needs line is cut here (`needs_from`), never refused: the row cuts it shorter.
pub const NEEDS_MOST: usize = 300;

/// The summarizer's answer as a name: its first line (`first_line`). `None`: empty, or longer
/// than `most`.
pub(crate) fn line_from(answer: &str, most: usize) -> Option<String> {
    first_line(answer, most + 8).filter(|name| name.chars().count() <= most)
}

/// The summarizer's answer as a needs line: its first line, however long, cut at `NEEDS_MOST`.
pub(crate) fn needs_from(answer: &str) -> Option<String> {
    first_line(answer, NEEDS_MOST)
}

/// An answer's first line, plain, at most `max` characters, without quotes or a closing period.
fn first_line(answer: &str, max: usize) -> Option<String> {
    let line = crate::capture::plain(answer.lines().find(|l| !l.trim().is_empty())?, max);
    let name = line.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '*' | '.') || c.is_whitespace());
    Some(name.to_string()).filter(|name| !name.is_empty())
}

/// How many identity colours there are: hues apart from each other and from the state colours.
pub const COLOURS: u8 = 8;

/// The colour for a task filed after `tasks`: one no live task (not done, not dismissed) has,
/// the one used longest ago (by the newest task that had it) first, never-used ones before
/// all. With every colour taken, the one used longest ago.
pub fn colour_for(tasks: &[Task]) -> u8 {
    let live = |task: &&Task| task.undone();
    let taken: Vec<u8> = tasks.iter().filter(live).filter_map(|task| task.colour).collect();
    let last_used = |colour: u8| tasks.iter().filter(|task| task.colour == Some(colour)).map(|task| task.id).max();
    let free = (0..COLOURS).filter(|colour| !taken.contains(colour));
    let pick = free.min_by_key(|colour| (last_used(*colour), *colour));
    pick.unwrap_or_else(|| (0..COLOURS).min_by_key(|colour| (last_used(*colour), *colour)).unwrap_or(0))
}

impl Task {
    /// What its row says: its name, else its title.
    pub fn row_title(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.title)
    }

    /// Its name as drawn: the user's always, the summarizer's while `named` (`task_names` on).
    pub fn shown_name(&self, named: bool) -> &str {
        if named || self.renamed { self.row_title() } else { &self.title }
    }

    /// Its title is too long for its row, and it has no name yet.
    pub fn needs_name(&self) -> bool {
        self.name.is_none() && !self.renamed && self.title.chars().count() > NAME_FITS
    }

    /// The task's file: `for_file`, with its queued messages' words, which nothing else serialises.
    pub fn file_json(&self) -> serde_json::Value {
        let file = self.for_file();
        let mut value = serde_json::to_value(&file).unwrap_or_default();
        if let Some(fields) = value.as_object_mut().filter(|_| !self.queued.is_empty()) {
            fields.insert("queued".into(), serde_json::to_value(&self.queued).unwrap_or_default());
        }
        if let Some(fields) = value.as_object_mut().filter(|_| !self.drafts.is_empty()) {
            fields.insert("drafts".into(), serde_json::to_value(&self.drafts).unwrap_or_default());
        }
        if let Some(fields) = value.as_object_mut().filter(|_| !self.images.is_empty()) {
            fields.insert("images".into(), serde_json::to_value(&self.images).unwrap_or_default());
        }
        if let Some((fields, handoff)) = value.as_object_mut().zip(self.handoff.as_ref()) {
            fields.insert("handoff".into(), serde_json::to_value(handoff).unwrap_or_default());
        }
        if let Some(fields) = value.as_object_mut().filter(|_| !self.runs.is_empty()) {
            fields.insert("runs".into(), serde_json::to_value(&file.runs).unwrap_or_default());
        }
        if let Some((fields, said)) = value.as_object_mut().zip(self.said.as_ref()) {
            fields.insert("said".into(), said.as_str().into());
        }
        if let Some((fields, brief)) = value.as_object_mut().zip(self.brief.as_ref()) {
            fields.insert("brief".into(), brief.as_str().into());
        }
        if let Some((fields, notes)) = value.as_object_mut().zip(self.notes.as_ref()) {
            fields.insert("notes".into(), notes.as_str().into());
        }
        if let Some((fields, board)) = value.as_object_mut().zip(self.board.as_ref()) {
            fields.insert("board".into(), serde_json::to_value(board).unwrap_or_default());
        }
        if let Some(fields) = value.as_object_mut().filter(|_| !self.rounds.is_empty()) {
            fields.insert("rounds".into(), serde_json::to_value(&self.rounds).unwrap_or_default());
        }
        value
    }

    /// The task as it is written to its file. A reference keeps what it is, its name, its id
    /// then and its app's name: not a window's title, a terminal's directory or program, or
    /// where an app is installed, or its job. The tasks folder may be shared; those stay in memory.
    pub fn for_file(&self) -> Task {
        let kept = |r: &Ref| Ref { title: None, cwd: None, program: None, bundle: None, ..r.clone() };
        Task {
            refs: self.refs.iter().map(kept).collect(),
            job: None,
            asks: false,
            call: None,
            asleep: None,
            // Their words quote other tasks: in a private file (`dispatch::written`).
            runs: self.runs.iter().map(crate::dispatch::Run::facts).collect(),
            waits: None,
            ..self.clone()
        }
    }

    /// Where its agent runs: the folder taken in the box, else its repository. `None`: the
    /// home folder.
    pub fn dir(&self) -> Option<&String> {
        self.folder.as_ref().or(self.repo.as_ref())
    }

    /// `dir`, else the folder of the notes its session was started in. Never for the state.
    pub fn works_in(&self) -> Option<&String> {
        self.dir().or(self.notes.as_ref())
    }

    /// The folder it works in, no repository's: e.g. the routines folder, for a routine's run.
    pub fn own_folder(&self) -> Option<&String> {
        self.folder.as_ref().or(self.notes.as_ref())
    }
}

/// What a reference points at.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    Tab,
    Pane,
    /// A named way back to a pane or tab: no more, but a task filed with one still reads.
    Mark,
    /// An installed app that was not running.
    App,
    /// A name a list of `config.ts` gave, e.g. a ticket: `Ref::of`.
    Tag,
}

/// Something a task points at, as it was when the task was added. `title`, `cwd`, `program`
/// and `bundle` tell it apart while ottospace runs, and are not written to the task's file
/// (`Task::for_file`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ref {
    pub kind: RefKind,
    /// The name it was typed by: `Tab 1`, `flow-app`, `Sketchpad`.
    pub name: String,
    /// The tab's, pane's or mark's id then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    /// A tab's title, or an app pane's window title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The app of an app pane, or the app itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// A terminal pane's directory, and the program in front of its shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// Where an app that was not running is installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
    /// A tag's list, by title: it alone says what the name means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
}

/// Who works a task, the paths it is about and the skills it loads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assign {
    pub agent: Option<String>,
    pub effort: Option<String>,
    pub paths: Vec<String>,
    /// Where each path was found, in the same order; or empty.
    pub resolved: Vec<String>,
    pub skills: Vec<String>,
}

/// The longest resolved path kept.
pub const MAX_RESOLVED: usize = 1024;

/// A folder an agent may run in: an absolute path, with no control character, not too long.
pub(crate) fn folder_fits(path: &str) -> bool {
    path.starts_with('/') && path.chars().count() <= MAX_RESOLVED && !path.chars().any(char::is_control)
}

/// The longest agent, path or skill name kept, and the most paths or skills on one task.
pub const MAX_TAG: usize = 200;
pub const MAX_TAGS: usize = 20;

/// A task's folder of captures: `<id>-<word>`, the word 8 to 32 letters and digits.
pub fn materials_dir(id: TaskId, word: &str) -> Option<String> {
    let plain = (8..=32).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_alphanumeric());
    plain.then(|| format!("{id}-{word}"))
}

/// `dir` is a materials folder of task `id`'s: `<id>-<word>`, nothing else.
pub fn own_dir(id: TaskId, dir: &str) -> bool {
    dir.strip_prefix(&format!("{id}-")).and_then(|word| materials_dir(id, word)).as_deref() == Some(dir)
}

/// The folder and the capture's number, if `file` is what a task names a capture by:
/// `<id>-<word>/<number>.json`, e.g. `7-k3f9a2c41b7d/1.json`. Nothing else is ever joined to
/// the materials folder.
pub fn material_file(id: TaskId, file: &str) -> Option<(&str, u32)> {
    let (dir, name) = file.split_once('/')?;
    let word = dir.strip_prefix(&format!("{id}-"))?;
    let number = name.strip_suffix(".json").filter(|n| n.len() <= 4 && n.bytes().all(|b| b.is_ascii_digit()))?;
    materials_dir(id, word).map(|_| (dir, number.parse().ok())).and_then(|(dir, n)| Some((dir, n?)))
}

pub(crate) fn default_priority() -> u8 {
    3
}

impl State {
    /// The inbox heading for a task in this state. `None`: cleaned tasks are not listed.
    pub fn group(self) -> Option<Group> {
        match self {
            State::NeedsYou | State::Stale => Some(Group::NeedsYou),
            // A PR in review needs nothing from the user until checks or comments say so
            // (not read yet), so it sits with the running tasks.
            State::Running | State::Review => Some(Group::Running),
            State::Captured | State::Triaged => Some(Group::Captured),
            State::Parked => Some(Group::OnHold),
            State::Done => Some(Group::Done),
            State::Cleaned => None,
        }
    }
}

impl Task {
    /// A routine's or a factory's run: no one watches it, and it may ask nothing. So it is told only what its file says.
    pub fn unattended(&self) -> bool {
        self.routine.is_some() || self.packet.is_some()
    }

    /// Whose it is: its persona, else (filed before personas were kept) its `@agent` tag.
    pub fn who(&self) -> Option<&str> {
        self.persona.as_deref().or(self.agent.as_deref())
    }

    /// Live and not done: shown outside the Tasks section's Done group. The owner: a done task
    /// shows only there, never as a repository row's or a workspace's badge or title.
    pub fn undone(&self) -> bool {
        !self.dismissed && !matches!(self.state, State::Done | State::Cleaned)
    }

    /// Its state as shown: its call's (`call`) while open, not on hold or snoozed for a time, else its own.
    pub fn shown(&self) -> State {
        let open = self.undone() && self.state != State::Parked && self.snoozed_until().is_none();
        // One that goes on by itself needs nothing of the user.
        let waits = self.retries().map(|_| State::Running);
        self.call.filter(|_| open).or(waits).unwrap_or(self.state)
    }

    /// When its run, stopped by a usage limit, goes on by itself. None: it does not wait so.
    pub fn retries(&self) -> Option<u64> {
        let waits = self.state == State::NeedsYou && !self.dismissed && self.call.is_none();
        self.limited.filter(|_| waits)?.again
    }

    /// The folder its captures are in, inside the materials folder. `None`: it has none.
    pub fn materials_dir(&self) -> Option<&str> {
        let note = || self.note.as_deref().filter(|dir| own_dir(self.id, dir));
        self.materials.iter().find_map(|file| material_file(self.id, file)).map(|(dir, _)| dir).or_else(note)
    }

    /// The inbox heading for this task. `None`: not listed (cleaned, snoozed or dismissed).
    pub fn group(&self) -> Option<Group> {
        let group = self.shown().group().filter(|_| !self.dismissed && self.snoozed_until().is_none())?;
        let asleep = group == Group::Running && self.wakes_at().is_some() && self.call.is_none();
        Some(match group {
            _ if self.asks && self.undone() => Group::NeedsYou,
            _ if asleep => Group::Sleeping,
            group => group,
        })
    }

    /// Under Sleeping, when it wakes: soonest first there. None under any other group.
    pub(crate) fn wakes_in(&self, group: Group) -> Option<u64> {
        self.wakes_at().filter(|_| group == Group::Sleeping)
    }

    /// When it goes on by itself: its run's retry, else its agent's own wake.
    pub(crate) fn wakes_at(&self) -> Option<u64> {
        self.retries().or(self.asleep)
    }

    /// Hidden from the inbox until this time (milliseconds since 1970): its Later comes back then.
    pub fn snoozed_until(&self) -> Option<u64> {
        self.later.as_ref().filter(|later| later.then == Then::Back).and_then(Later::at)
    }

    /// The new worktree it starts in, if one was chosen: its time's, else its own.
    pub(crate) fn new_worktree(&self) -> Option<&crate::later::Fresh> {
        match &self.later {
            Some(later) if later.then == crate::later::Then::Start => later.worktree.as_ref(),
            _ => self.fresh.as_ref(),
        }
    }

    pub(crate) fn set_new_worktree(&mut self, fresh: Option<crate::later::Fresh>) {
        match &mut self.later {
            Some(later) if later.then == crate::later::Then::Start => (later.worktree, self.fresh) = (fresh, None),
            _ => self.fresh = fresh,
        }
    }

    /// `later` in place of its time, which it returns. A new worktree chosen stays chosen: snoozed,
    /// a timed task's moves onto the task; Undo gives it back to its time.
    fn put_later(&mut self, later: Option<Later>) -> Option<Later> {
        let fresh = self.new_worktree().cloned();
        let before = std::mem::replace(&mut self.later, later);
        self.set_new_worktree(fresh);
        before
    }

    /// Its snooze ends. A time to start is no snooze: it stays.
    fn unsnooze(&mut self) {
        if self.snoozed_until().is_some() {
            self.later = None;
        }
    }
}

/// What `undo` puts back: only the field the user's move changed, so a state an agent reported
/// since then is not lost.
#[derive(Debug)]
enum Undo {
    Snooze { id: TaskId, before: Option<Later> },
    Hold { id: TaskId, before: State },
    Dismiss { id: TaskId },
}

/// A message queued in a task's conversation: its words, and an id of its own, so a click on its
/// row acts on it even if the queue moved under the pointer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queued {
    pub id: u64,
    pub text: String,
    /// The images pasted with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "valid_each")]
    pub images: Vec<Pasted>,
    /// Queued by a remote device without `control`: never sent by itself to an agent that asks
    /// nothing (`Model::remote_unasked`); the queue waits for the user's ↵ instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub device: bool,
    /// The draft it is (`drafts::Draft::id`), an agent's message the user approved: its words are
    /// not the user's, so it goes alone and is never edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<u64>,
    /// The agents it calls (`Call::round`) once sent; their models settled at the user's ↵.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<crate::call::Member>,
}

/// An image the user pasted, as the shell saved it: `<id>.<kind>` in ottospace's private images
/// folder. The core never sees its bytes. e.g. `{"id": "3f2a9c0e7b1d4e55", "kind": "png"}`.
/// Only ever made by `Pasted::new` (read back too, `try_from`): its file name is one component of
/// 16 hex digits, a dot and a known kind, never a path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "RawPasted")]
pub struct Pasted {
    id: String,
    kind: String,
    /// A comment's picture (`Model::comment_pictured`): its note beside it, `note_file`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    comment: bool,
}

/// A `Pasted` as read, before it is checked.
#[derive(Deserialize)]
struct RawPasted {
    id: String,
    kind: String,
    #[serde(default)]
    comment: bool,
}

impl TryFrom<RawPasted> for Pasted {
    type Error = &'static str;

    fn try_from(raw: RawPasted) -> Result<Self, Self::Error> {
        let pasted = Pasted::new(&raw.id, &raw.kind).ok_or("not an image name Taloplex makes")?;
        Ok(Pasted { comment: raw.comment, ..pasted })
    }
}

impl Pasted {
    /// The kinds an image may be, by what its first bytes say.
    pub const KINDS: [&str; 4] = ["png", "jpeg", "gif", "webp"];

    /// Only a name the shell makes (random bytes as 16 lowercase hex digits) and a known kind.
    /// Anything else (`../x`, `/etc/x`, `a/b`, empty, longer, upper case): none.
    pub fn new(id: &str, kind: &str) -> Option<Self> {
        let hex = id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        (hex && Self::KINDS.contains(&kind)).then(|| Self { id: id.into(), kind: kind.into(), comment: false })
    }

    /// A comment's picture: as `new`, its note in `note_file`.
    pub fn comment(id: &str, kind: &str) -> Option<Self> {
        Some(Self { comment: true, ..Self::new(id, kind)? })
    }

    pub fn is_comment(&self) -> bool {
        self.comment
    }

    /// A comment's note's file in the images folder, beside its picture: e.g. `3f2a9c0e7b1d4e55.note.txt`.
    pub fn note_file(&self) -> Option<String> {
        self.comment.then(|| format!("{}.note.txt", self.id))
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Its file's name in the images folder: one component, no separator.
    pub fn file(&self) -> String {
        format!("{}.{}", self.id, self.kind)
    }
}

/// Pasted images, drafts or comments read back from a file: each one that is not as ottospace writes it (an
/// image's name, the state's copy of a draft) is left out, never the task or the message it is in.
pub(crate) fn valid_each<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Kept {
        Each(Vec<serde_json::Value>),
        Count(serde::de::IgnoredAny),
    }
    Ok(match Kept::deserialize(deserializer)? {
        Kept::Each(values) => values.into_iter().filter_map(|value| serde_json::from_value(value).ok()).collect(),
        Kept::Count(_) => Vec::new(),
    })
}

/// A list as its count: queued messages never by their words (`Task::queued`), pasted images
/// never by their names (`Task::images`), a comment's answers never by theirs (`DiffComment::said`).
pub(crate) fn count<S: serde::Serializer, T>(items: &[T], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u64(items.len() as u64)
}

/// Queued messages from a task's file: their words; a count (a state's copy) brings none back.
fn texts<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Queued>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Kept {
        Texts(Vec<Queued>),
        Count(serde::de::IgnoredAny),
    }
    Ok(match Kept::deserialize(deserializer)? {
        Kept::Texts(texts) => texts,
        Kept::Count(_) => Vec::new(),
    })
}

/// The task list, and the one step that `undo` takes back.
#[derive(Debug, Default, Serialize)]
pub struct Tasks {
    /// The tasks there are, as every list, count and space takes them: no member of a call.
    /// By id, lowest first, as `members` is: `placed` relies on it.
    pub list: Vec<Task>,
    /// The agents of calls (`Task::member_of`): tasks by id alone, on no list. One id space with `list`.
    #[serde(skip)]
    pub members: Vec<Task>,
    /// The last snooze, hold or dismiss, until it is taken back or the task's state changes.
    #[serde(skip)]
    undo: Option<Undo>,
    #[serde(skip)]
    next_id: TaskId,
}

/// Where task `id` is in `tasks`, which are by id: halved, not walked, as a step asks once a workspace.
fn placed(tasks: &[Task], id: TaskId) -> Option<usize> {
    tasks.binary_search_by_key(&id, |task| task.id).ok()
}

impl Tasks {
    /// Task `id`, a member of a call too.
    pub fn get(&self, id: TaskId) -> Option<&Task> {
        placed(&self.list, id).map(|at| &self.list[at]).or_else(|| Some(&self.members[placed(&self.members, id)?]))
    }

    pub fn get_mut(&mut self, id: TaskId) -> Option<&mut Task> {
        match placed(&self.list, id) {
            Some(at) => self.list.get_mut(at),
            None => placed(&self.members, id).and_then(|at| self.members.get_mut(at)),
        }
    }

    /// The list, then the members of calls: only for what would lose a member's work without
    /// them (its session, worktree, queue, drafts, images, job). What the user is shown takes `list`.
    pub fn all(&self) -> impl Iterator<Item = &Task> {
        self.list.iter().chain(&self.members)
    }

    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Task> {
        self.list.iter_mut().chain(&mut self.members)
    }

    /// A task there is and that is not dismissed: one a tab, a badge or the rail may stand for.
    /// Never a member.
    pub fn live(&self, id: TaskId) -> Option<&Task> {
        placed(&self.list, id).map(|at| &self.list[at]).filter(|task| !task.dismissed)
    }

    /// As `live`, a member of a live task too: its agent may run, its conversation be kept.
    pub fn there(&self, id: TaskId) -> Option<&Task> {
        self.live(self.host(id)).and_then(|_| self.get(id)).filter(|task| !task.dismissed)
    }

    /// Open, and so is the task it shows as.
    pub fn open(&self, id: TaskId) -> bool {
        [id, self.host(id)].into_iter().all(|id| self.there(id).is_some_and(Task::undone))
    }

    /// The task `id` shows as: the one whose call it is in, else itself.
    pub fn host(&self, id: TaskId) -> TaskId {
        self.get(id).and_then(|task| task.member_of).unwrap_or(id)
    }

    /// The inbox: listed tasks by group, then most urgent first (asleep: soonest to wake), then oldest first.
    pub fn inbox(&self) -> Vec<(Group, &Task)> {
        let mut rows: Vec<(Group, &Task)> = self.list.iter().filter_map(|t| Some((t.group()?, t))).collect();
        // Ids rise with age, so the id is the "oldest first" tie-break.
        rows.sort_by_key(|(group, task)| (*group, task.wakes_in(*group), task.priority, task.id));
        rows
    }

    /// The task "pop next" opens: the first one under Needs you.
    pub fn next(&self) -> Option<&Task> {
        self.inbox().into_iter().find(|(group, _)| *group == Group::NeedsYou).map(|(_, task)| task)
    }

    pub fn needs_you(&self) -> usize {
        self.list.iter().filter(|t| t.group() == Some(Group::NeedsYou)).count()
    }

    /// Starts from the tasks kept on disk. Of two tasks with one id the first is kept. New ids go on after the highest, and after
    /// `floor`: the highest id among files that could not be read, so none of them is overwritten.
    pub fn restore(&mut self, mut tasks: Vec<Task>, floor: TaskId) {
        tasks.retain(|task| (1..=MAX_ID).contains(&task.id));
        tasks.sort_by_key(|task| task.id);
        tasks.dedup_by_key(|task| task.id);
        // A draft's id is one of all tasks': of two files' drafts with one id the first is kept.
        let mut drafts = std::collections::BTreeSet::new();
        for task in &mut tasks {
            task.priority = task.priority.clamp(1, 9);
            crate::drafts::restored(task.id, &mut task.drafts);
            task.drafts.retain(|draft| drafts.insert(draft.id));
            // A file from before snoozes were a Later: its `snoozed_until` comes back as one. Beside
            // a time to start (the build before kept both), the start stays, as it did there.
            if let Some(until) = task.old_snooze.take() {
                if task.later.as_ref().is_none_or(|later| later.then != Then::Start) {
                    task.later = Some(Later::back_at(until));
                }
            }
            // The file is the user's to edit, or a notes repository's: a name there is not a path to follow.
            let id = task.id;
            let dir = task.materials.iter().find_map(|file| material_file(id, file)).map(|(dir, _)| dir.to_string());
            let kept = |file: &String| dir.is_some() && material_file(id, file).map(|(dir, _)| dir) == dir.as_deref();
            task.materials.retain(kept);
            task.materials.dedup();
            task.folder = task.folder.take().filter(|path| folder_fits(path));
            // A sub-agent's worktree is never the task's.
            let sub = |path: &String| crate::model::subagent_path(path);
            task.worktree = task.worktree.take().filter(|path| folder_fits(path) && !sub(path));
        }
        self.next_id = tasks.last().map_or(0, |task| task.id).max(floor.min(MAX_ID));
        // A task from before colours, or with one out of range, is given one, oldest first.
        for at in 0..tasks.len() {
            if tasks[at].colour.is_none_or(|colour| colour >= COLOURS) {
                tasks[at].colour = Some(colour_for(&tasks[..at]));
            }
        }
        // A member whose task is not here, or is one itself, is a task as any: never lost.
        let hosts: Vec<TaskId> = tasks.iter().filter(|task| task.member_of.is_none()).map(|task| task.id).collect();
        for task in &mut tasks {
            task.member_of = task.member_of.filter(|id| *id < task.id && hosts.contains(id));
        }
        (self.members, self.list) = tasks.into_iter().partition(|task| task.member_of.is_some());
        self.members.iter_mut().for_each(|task| (task.board, task.rounds) = (None, Vec::new()));
        for task in &mut self.list {
            let (host, members) = (task.id, &self.members);
            let member = |id| members.iter().any(|member| member.id == id && member.member_of == Some(host));
            task.board.iter_mut().for_each(|call| call.restored(member));
            for call in &mut task.rounds {
                call.restored(member);
                call.end(crate::call::Phase::Over, "stopped", call.began);
            }
        }
        self.undo = None;
    }

    /// The project task `id` serves, or none.
    pub fn set_project(&mut self, id: TaskId, project: Option<String>) {
        if let Some(task) = self.get_mut(id) {
            task.project = project;
        }
    }

    /// Task `id`'s priority, kept in 1 to 9.
    pub fn set_priority(&mut self, id: TaskId, priority: u8) {
        if let Some(task) = self.get_mut(id) {
            task.priority = priority.clamp(1, 9);
        }
    }

    pub fn add(&mut self, title: String, priority: u8, state: State) -> TaskId {
        self.next_id += 1;
        let priority = priority.clamp(1, 9);
        let (id, dismissed, project, repo) = (self.next_id, false, None, None);
        let Assign { agent, effort, paths, resolved, skills } = Assign::default();
        self.list.push(Task {
            id,
            title,
            state,
            priority,
            later: None,
            old_snooze: None,
            dismissed,
            client_dismissed: false,
            project,
            repo,
            folder: None,
            worktree: None,
            agent,
            persona: None,
            effort,
            permission: None,
            access: None,
            machine: None,
            suggested: None,
            alias: None,
            job: None,
            paths,
            resolved,
            skills,
            filed_by: None,
            member_of: None,
            line: None,
            body: None,
            queued: Vec::new(),
            drafts: Vec::new(),
            to_answer: Default::default(),
            asks: false,
            call: None,
            asleep: None,
            board: None,
            rounds: Vec::new(),
            images: Vec::new(),
            created: None,
            session: None,
            refs: Vec::new(),
            materials: Vec::new(),
            note: None,
            title_generated: false,
            name: None,
            renamed: false,
            started_at: None,
            finished_at: None,
            ended_at: None,
            made: None,
            work: Vec::new(),
            colour: Some(colour_for(&self.list)),
            routine: None,
            packet: None,
            feeds: None,
            routine_draft: false,
            agent_draft: None,
            draft_name: None,
            bug_saved: false,
            fresh: None,
            dispatched: false,
            verdict: None,
            limited: None,
            report: None,
            handoff: None,
            prs: Vec::new(),
            prs_read: false,
            runs: Vec::new(),
            waits: None,
            notes: None,
            loads: false,
            said: None,
            brief: None,
            extra: Default::default(),
        });
        self.next_id
    }

    /// A member of `host`'s call: its title, words and place, no place on the list.
    pub(crate) fn add_member(&mut self, host: &Task) -> TaskId {
        let id = self.add(host.title.clone(), host.priority, State::Captured);
        if let Some(task) = self.list.pop() {
            self.members.push(Task {
                member_of: Some(host.id),
                repo: host.repo.clone(),
                line: host.line.clone(),
                body: host.body.clone(),
                brief: host.brief.clone(),
                filed_by: host.filed_by,
                images: host.images.clone(),
                refs: host.refs.clone(),
                created: host.created,
                ..task
            });
        }
        id
    }

    /// Filed from the box's routine line: its agent writes a routine's file.
    pub fn set_routine_draft(&mut self, id: TaskId) {
        if let Some(task) = self.get_mut(id) {
            task.routine_draft = true;
        }
    }

    /// Filed from the box's agent line: its agent writes the agent `name`'s file.
    /// A dispatcher job, done at `now`: cleared with the rest of Done in time.
    pub fn set_dispatched(&mut self, id: TaskId, now: u64) {
        if let Some(task) = self.get_mut(id) {
            (task.dispatched, task.finished_at) = (true, Some(now).filter(|now| *now > 0));
        }
    }

    /// The dispatcher's (an ask kept in it), not yet done: listed under Dispatcher.
    pub fn mark_dispatched(&mut self, id: TaskId) {
        if let Some(task) = self.get_mut(id) {
            task.dispatched = true;
        }
    }

    pub fn set_agent_draft(&mut self, id: TaskId, name: String) {
        if let Some(task) = self.get_mut(id) {
            task.agent_draft = Some(name);
        }
    }

    /// What the user named the routine or agent it writes.
    pub fn set_draft_name(&mut self, id: TaskId, name: String) {
        if let Some(task) = self.get_mut(id) {
            task.draft_name = Some(name);
        }
    }

    /// Makes it a run of the routine `name`.
    pub fn set_routine(&mut self, id: TaskId, name: &str) {
        if let Some(task) = self.get_mut(id) {
            task.routine = Some(name.to_string());
        }
    }

    /// Its run's verdict: `critical` raises it to P2, `immediate` to P1. Never lowers it: a
    /// priority the user set stays over a later turn's verdict.
    pub fn set_verdict(&mut self, id: TaskId, verdict: crate::routines::Verdict) {
        let Some(task) = self.get_mut(id) else { return };
        match verdict.level {
            crate::routines::Level::Critical => task.priority = task.priority.min(2),
            crate::routines::Level::Immediate => task.priority = 1,
            _ => {}
        }
        task.verdict = Some(verdict);
    }

    /// Its run's usage limit (none: it went on).
    pub fn set_limited(&mut self, id: TaskId, limited: Option<crate::routines::Limited>) {
        if let Some(task) = self.get_mut(id) {
            task.limited = limited;
        }
    }

    /// The report its run wrote (none: none found).
    pub fn set_report(&mut self, id: TaskId, report: Option<crate::routines::Report>) {
        if let Some(task) = self.get_mut(id) {
            task.report = report;
        }
    }

    /// The messages queued in its conversation, kept with it.
    pub fn set_queued(&mut self, id: TaskId, queued: Vec<Queued>) {
        if let Some(task) = self.get_mut(id) {
            task.queued = queued;
        }
    }

    /// What its agent is asked after the title: the box's lines after the title's.
    pub fn set_body(&mut self, id: TaskId, body: Option<String>) {
        if let Some(task) = self.get_mut(id) {
            task.body = body;
        }
    }

    /// The task whose agent filed it.
    pub fn filed_by(&mut self, id: TaskId, by: Option<TaskId>) {
        if let Some(task) = self.get_mut(id) {
            task.filed_by = by;
        }
    }

    /// The line the task was filed from, as typed (its tags in place).
    pub fn set_line(&mut self, id: TaskId, line: &str) {
        if let Some(task) = self.get_mut(id) {
            task.line = Some(line.to_string());
        }
    }

    /// Notes that nobody typed a task's title.
    pub fn untitled(&mut self, id: TaskId) {
        if let Some(task) = self.get_mut(id) {
            task.title_generated = true;
        }
    }

    /// Notes what was captured for a task just filed.
    pub fn attach(&mut self, id: TaskId, materials: Vec<String>) {
        if let Some(task) = self.get_mut(id) {
            task.materials = materials;
        }
    }

    /// Names the folder a quick note's brief is in, of a task just filed.
    pub fn note(&mut self, id: TaskId, dir: String) -> Option<&Task> {
        let task = self.get_mut(id)?;
        task.note = Some(dir);
        Some(task)
    }

    /// Names the project and repository of a task just filed from the new-task box.
    pub fn tag(&mut self, id: TaskId, project: Option<String>, repo: Option<String>) {
        if let Some(task) = self.get_mut(id) {
            (task.project, task.repo) = (project, repo);
        }
    }

    /// Sets the folder a task's agent runs in: an absolute path, kept only if it is one.
    pub fn set_folder(&mut self, id: TaskId, folder: Option<String>) {
        if let Some(task) = self.get_mut(id) {
            task.folder = folder.filter(|path| folder_fits(path));
        }
    }

    /// Sets what a task points at: at most `MAX_TAGS`, each name once.
    pub fn point(&mut self, id: TaskId, refs: Vec<Ref>) {
        let mut kept: Vec<Ref> = Vec::new();
        for reference in refs.into_iter().filter(|r| !r.name.is_empty() && r.name.chars().count() <= MAX_TAG) {
            if kept.len() < MAX_TAGS && kept.iter().all(|k| k.name != reference.name) {
                kept.push(reference);
            }
        }
        if let Some(task) = self.get_mut(id) {
            task.refs = kept;
        }
    }

    /// Names who works a task, the paths it is about and the skills it loads. Names too long to
    /// keep, and those past the twentieth, are dropped. Where the paths were found is kept only
    /// if it is known for every one of them.
    pub fn assign(&mut self, id: TaskId, assign: Assign) {
        let Assign { agent, effort, paths, resolved, skills } = assign;
        let fits = |name: &String| !name.is_empty() && name.chars().count() <= MAX_TAG;
        let kept = |names: Vec<String>| names.into_iter().filter(fits).take(MAX_TAGS).collect();
        let found = |path: &String| path.starts_with('/') && path.chars().count() <= MAX_RESOLVED;
        let places: Vec<Option<String>> = if resolved.len() == paths.len() && resolved.iter().all(found) {
            resolved.into_iter().map(Some).collect()
        } else {
            paths.iter().map(|_| None).collect()
        };
        let pairs = paths.into_iter().zip(places).filter(|(path, _)| fits(path)).take(MAX_TAGS);
        let (paths, places): (Vec<String>, Vec<Option<String>>) = pairs.unzip();
        if let Some(task) = self.get_mut(id) {
            (task.agent, task.paths, task.skills) = (agent.filter(fits), paths, kept(skills));
            task.effort = effort.filter(|level| crate::agents::is_effort(level));
            task.resolved = places.into_iter().flatten().collect();
        }
    }

    /// Its `@agent` tag: the model the user picked for it (`claude-haiku-5-5`).
    pub fn set_agent(&mut self, id: TaskId, agent: String) {
        if let Some(task) = self.get_mut(id) {
            task.agent = Some(agent).filter(|agent| !agent.is_empty() && agent.chars().count() <= MAX_TAG);
        }
    }

    /// Its agent's effort level, the user's pick: `None`, its agent's own.
    pub fn set_effort(&mut self, id: TaskId, effort: Option<String>) {
        if let Some(task) = self.get_mut(id) {
            task.effort = effort.filter(|level| crate::agents::is_effort(level));
        }
    }

    /// Its level on its worker: `None`, its runner's there.
    pub fn set_access(&mut self, id: TaskId, access: Option<crate::workers::Access>) {
        if let Some(task) = self.get_mut(id) {
            task.access = access;
        }
    }

    /// Its agent's permission mode: `None`, the CLI's own.
    pub fn set_permission(&mut self, id: TaskId, permission: Option<crate::agents::Permission>) {
        if let Some(task) = self.get_mut(id) {
            task.permission = permission;
        }
    }

    /// The worker it runs on: `None`, this Mac.
    pub fn set_machine(&mut self, id: TaskId, machine: Option<crate::workers::WorkerId>) {
        if let Some(task) = self.get_mut(id) {
            // More than its runner's was for the machine it was picked on.
            if task.machine != machine {
                task.access = task.access.filter(|access| *access == crate::workers::Access::Ask);
            }
            task.machine = machine;
            // A job is its worker's: none here or on another.
            if task.job.as_ref().is_some_and(|j| Some(j.worker) != machine) {
                task.job = None;
            }
        }
    }

    /// Its agent started. Here, the user let it load what its folder has, and goes on past what one said there.
    pub(crate) fn began(&mut self, id: TaskId) {
        if let Some(task) = self.get_mut(id).filter(|t| t.machine.is_none()) {
            (task.loads, task.said) = (false, None);
        }
    }

    pub fn set_job(&mut self, id: TaskId, job: Option<crate::workers::Job>) {
        if let Some(task) = self.get_mut(id) {
            task.job = job;
        }
    }

    /// The worker an agent suggested for it.
    pub fn set_suggested(&mut self, id: TaskId, machine: Option<crate::workers::WorkerId>) {
        if let Some(task) = self.get_mut(id) {
            task.suggested = machine;
        }
    }

    pub fn set_alias(&mut self, id: TaskId, alias: Option<String>) {
        if let Some(task) = self.get_mut(id) {
            task.alias = alias;
        }
    }

    /// The saved agent it was filed for: `None`, the worker's.
    pub fn set_persona(&mut self, id: TaskId, persona: Option<String>) {
        if let Some(task) = self.get_mut(id) {
            task.persona = persona;
        }
    }

    /// Notes the session a task just filed was adopted from.
    pub fn link(&mut self, id: TaskId, session: crate::sessions::Link) {
        if let Some(task) = self.get_mut(id) {
            task.session = Some(session);
        }
    }

    /// The task follows no session any more.
    pub fn unlink(&mut self, id: TaskId) {
        if let Some(task) = self.get_mut(id) {
            task.session = None;
        }
    }

    /// Notes the state a task just took from the session it was adopted from.
    pub fn followed(&mut self, id: TaskId, state: State) {
        if let Some(link) = self.get_mut(id).and_then(|task| task.session.as_mut()) {
            link.state = Some(state);
        }
    }

    /// True if a task, listed or not, was adopted from this session.
    pub fn adopted(&self, runner: &str, id: &str) -> bool {
        self.adopter(runner, id).is_some()
    }

    /// The task whose session this is, if one's is.
    pub(crate) fn adopter(&self, runner: &str, id: &str) -> Option<&Task> {
        let is = |link: &crate::sessions::Link| link.runner == runner && link.id == id;
        self.all().find(|task| task.session.as_ref().is_some_and(is))
    }

    /// Notes when a task's agent first started. Kept from the first time on.
    pub fn started(&mut self, id: TaskId, at: Option<u64>) {
        if let Some(task) = self.get_mut(id).filter(|t| t.started_at.is_none()) {
            task.started_at = at;
        }
    }

    /// Task `id`'s agent ended at `at` (0: no clock yet, not known).
    pub fn ended(&mut self, id: TaskId, at: u64) {
        if let Some(task) = self.get_mut(id) {
            task.ended_at = Some(at).filter(|at| *at > 0);
        }
    }

    /// A task that became done since `before` (each task's state then) was finished at `now`;
    /// one that is no longer done is not finished. `now` 0 (no clock yet): not known.
    pub fn finished(&mut self, before: &[(TaskId, State)], now: u64) {
        let before: HashMap<TaskId, State> = before.iter().copied().collect();
        for task in self.all_mut() {
            let Some(was) = before.get(&task.id) else { continue };
            match (*was == State::Done, task.state == State::Done) {
                (false, true) => task.finished_at = Some(now).filter(|now| *now > 0),
                (true, false) => task.finished_at = None,
                _ => {}
            }
        }
    }

    /// Notes when a task just filed was filed.
    pub fn stamp(&mut self, id: TaskId, now: u64) {
        if let Some(task) = self.get_mut(id) {
            task.created = Some(now);
        }
    }

    /// Every project named by a task, once each, by name.
    pub fn projects(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.list.iter().filter_map(|t| t.project.as_deref()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// A task that moves under Needs you comes back into the inbox, snoozed or dismissed or not.
    /// A report of the state it already has is not news: it stays hidden.
    pub fn set_state(&mut self, id: TaskId, state: State) {
        if let Some(task) = self.get_mut(id) {
            let needs_you = |state: State| state.group() == Some(Group::NeedsYou);
            if needs_you(state) && !needs_you(task.state) {
                task.unsnooze();
                // Cancelled, then back by a report, not the user's Undo: it no longer starts by itself.
                if let Some(later) = task.later.as_mut().filter(|later| task.dismissed && later.then == Then::Start) {
                    later.missed = true;
                }
                task.dismissed = false;
            }
            task.state = state;
            // The report is newer than the user's last move on this task: undo must not hide it.
            let undone = self.undo.as_ref().map(|u| match u {
                Undo::Snooze { id, .. } | Undo::Hold { id, .. } | Undo::Dismiss { id } => *id,
            });
            if undone == Some(id) {
                self.undo = None;
            }
        }
    }

    /// Task `id` no longer snoozed or dismissed: a run's alert that came back higher. Not the
    /// user's move: their undo of it goes.
    pub fn show(&mut self, id: TaskId) {
        if let Some(task) = self.get_mut(id) {
            task.unsnooze();
            task.dismissed = false;
        }
        let undone = self.undo.as_ref().map(|u| match u {
            Undo::Snooze { id, .. } | Undo::Hold { id, .. } | Undo::Dismiss { id } => *id,
        });
        if undone == Some(id) {
            self.undo = None;
        }
    }

    /// A snooze, hold or dismiss that changes nothing is no move: `undo` still takes back the
    /// one before it. A time to start is replaced: snoozed, it starts nothing (Undo puts it back).
    pub fn snooze(&mut self, id: TaskId, until: u64) {
        if let Some(task) = self.get_mut(id).filter(|t| t.snoozed_until() != Some(until)) {
            self.undo = Some(Undo::Snooze { id, before: task.put_later(Some(Later::back_at(until))) });
        }
    }

    /// A device's snooze: no move of the user's, so their Undo stays theirs. Never of a task filed
    /// to start (`Model::remote_snooze_check` refuses it).
    pub fn snooze_unsaid(&mut self, id: TaskId, until: u64) {
        if let Some(task) = self.get_mut(id) {
            task.put_later(Some(Later::back_at(until)));
        }
    }

    /// Pauses a task. Not one that is finished: there is nothing left to pause. Nor one on hold already.
    pub fn hold(&mut self, id: TaskId) {
        let open = |task: &&mut Task| !matches!(task.state, State::Done | State::Cleaned | State::Parked);
        if let Some(task) = self.get_mut(id).filter(open) {
            self.undo = Some(Undo::Hold { id, before: std::mem::replace(&mut task.state, State::Parked) });
        }
    }

    pub fn dismiss(&mut self, id: TaskId) {
        if let Some(task) = self.get_mut(id).filter(|t| !t.dismissed) {
            task.dismissed = true;
            self.undo = Some(Undo::Dismiss { id });
        }
    }

    /// There is a snooze, hold or dismiss that `undo` would take back.
    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }

    /// The task `undo` would change.
    pub fn undoes(&self) -> Option<TaskId> {
        let (Undo::Snooze { id, .. } | Undo::Hold { id, .. } | Undo::Dismiss { id }) = self.undo.as_ref()?;
        Some(*id)
    }

    /// Takes back the last snooze, hold or dismiss. One step only. The task it changed back.
    pub fn undo(&mut self) -> Option<TaskId> {
        let undo = self.undo.take()?;
        let (Undo::Snooze { id, .. } | Undo::Hold { id, .. } | Undo::Dismiss { id }) = undo;
        let task = self.get_mut(id)?;
        match undo {
            Undo::Snooze { before, .. } => {
                task.put_later(before);
            }
            Undo::Hold { before, .. } => task.state = before,
            Undo::Dismiss { .. } => task.dismissed = false,
        }
        Some(id)
    }

    /// True if a snoozed task's time has come, so `tick` would change the inbox.
    pub fn due(&self, now: u64) -> bool {
        self.list.iter().any(|t| t.snoozed_until().is_some_and(|until| until <= now))
    }

    /// When `due` turns true next: the soonest snooze's end.
    pub fn next_due(&self) -> Option<u64> {
        self.list.iter().filter_map(Task::snoozed_until).min()
    }

    /// Snoozed tasks whose time has come are listed again.
    pub fn tick(&mut self, now: u64) {
        for task in &mut self.list {
            if task.snoozed_until().is_some_and(|until| until <= now) {
                task.unsnooze();
            }
        }
    }
}

/// `Task::access` as its file has it: `ask`, or nothing. More would be an agent's to write; read back, *auto* asks and
/// *full access* is its runner's level: never more than was picked.
pub(crate) mod stricter {
    use super::*;
    use crate::workers::Access;

    pub(crate) fn kept(access: Option<Access>) -> Option<Access> {
        access.filter(|a| *a != Access::Full).map(|_| Access::Ask)
    }

    pub(crate) fn none(access: &Option<Access>) -> bool {
        kept(*access).is_none()
    }

    pub(crate) fn serialize<S: serde::Serializer>(_: &Option<Access>, to: S) -> Result<S::Ok, S::Error> {
        Access::Ask.serialize(to)
    }

    pub(crate) fn deserialize<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Access>, D::Error> {
        Ok(Option::<String>::deserialize(from)?.map(|_| Access::Ask))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task filed when Marks were there may point at one: its file still reads, the reference kept.
    #[test]
    fn a_task_that_points_at_a_mark_still_reads() {
        let text = r#"{"id": 1, "title": "tidy", "state": "triaged", "priority": 3, "refs": [{"kind": "mark", "name": "notes", "id": 2}]}"#;
        let task: Task = serde_json::from_str(text).unwrap();
        assert_eq!((task.refs[0].kind, task.refs[0].name.as_str()), (RefKind::Mark, "notes"));
        assert_eq!(serde_json::to_value(&task).unwrap()["refs"][0]["kind"], "mark");
    }

    #[test]
    fn a_member_is_by_id_alone_and_one_with_no_task_is_a_task_as_any() {
        let mut tasks = Tasks::default();
        (0..5).for_each(|_| _ = tasks.add("a".into(), 3, State::Running));
        let mut kept = tasks.list.clone();
        // 2 of 1; 3 of 2, itself a member; 4 of none there; 5 of itself.
        for (at, of) in [(1, 1), (2, 2), (3, 9), (4, 5)] {
            kept[at].member_of = Some(of);
        }
        tasks.restore(kept, 0);
        assert_eq!(
            tasks.list.iter().map(|t| (t.id, t.member_of)).collect::<Vec<_>>(),
            [1, 3, 4, 5].map(|id| (id, None))
        );
        assert_eq!(tasks.members.iter().map(|t| (t.id, t.member_of)).collect::<Vec<_>>(), [(2, Some(1))]);
        assert_eq!((tasks.host(2), tasks.host(3)), (1, 3));
        // Found and changed by id, never as one a tab may stand for; its file says whose it is.
        tasks.set_state(2, State::NeedsYou);
        assert_eq!((tasks.get(2).map(|t| t.state), tasks.live(2), tasks.needs_you()), (Some(State::NeedsYou), None, 0));
        let file: Task = serde_json::from_value(tasks.members[0].file_json()).unwrap();
        assert_eq!(file.member_of, Some(1));
        // Its task dismissed, it is too.
        assert!(tasks.there(2).is_some());
        tasks.dismiss(1);
        assert!(tasks.there(2).is_none() && tasks.get(2).is_some());
        // Never of a later task: an id none has yet may be given to one that has no call.
        let mut kept: Vec<Task> = tasks.all().cloned().collect();
        kept.iter_mut().for_each(|t| t.member_of = Some(5).filter(|_| t.id == 3));
        tasks.restore(kept, 0);
        assert_eq!((tasks.members.len(), tasks.list.len()), (0, 5));
        let mut kept: Vec<Task> = tasks.all().cloned().collect();
        kept[1].member_of = Some(1);
        tasks.restore(kept, 0);
        // One id space: a new task takes no member's id.
        tasks.restore(tasks.all().take(1).cloned().chain(tasks.members.clone()).collect(), 0);
        assert_eq!(tasks.add("b".into(), 3, State::Running), 3);
    }

    /// Each listed state's row words: a done task's Clear alone; an open one's Snooze and Dismiss.
    #[test]
    fn a_rows_words_follow_its_state() {
        use RowAction::*;
        let open: &[RowAction] = &[Snooze, Dismiss];
        for (state, words) in [
            (State::Captured, open),
            (State::Triaged, open),
            (State::Running, open),
            (State::NeedsYou, open),
            (State::Review, open),
            (State::Stale, open),
            (State::Parked, open),
            (State::Done, &[Clear]),
        ] {
            assert_eq!(state.group().map(Group::row_actions), Some(words), "{state:?}");
        }
        // Cleaned is not listed: no row.
        assert_eq!(State::Cleaned.group(), None);
    }

    fn titles(tasks: &Tasks) -> Vec<(Group, &str)> {
        tasks.inbox().into_iter().map(|(group, task)| (group, task.title.as_str())).collect()
    }

    #[test]
    fn a_row_shows_the_one_fact_of_its_state() {
        let hour = 3_600_000;
        let mut tasks = Tasks::default();
        tasks.add("t".into(), 2, State::Running);
        let task = &mut tasks.list[0];
        (task.created, task.started_at, task.finished_at) = (Some(0), Some(hour), Some(3 * hour));
        let at = |task: &Task, group| fact(task, group, 5 * hour);
        assert_eq!(at(task, Group::Running).as_deref(), Some("4h"), "run since its agent started");
        assert_eq!(at(task, Group::Captured).as_deref(), Some("5h"), "waited since filed");
        assert_eq!(at(task, Group::OnHold).as_deref(), Some("5h"));
        assert_eq!(at(task, Group::Done).as_deref(), Some("2h"), "done since");
        assert_eq!(at(task, Group::NeedsYou), None, "the dot says it");
        task.started_at = None;
        assert_eq!(at(task, Group::Running), None, "not known: nothing");
    }

    #[test]
    fn inbox_is_grouped_then_by_priority_then_oldest_first() {
        let mut tasks = Tasks::default();
        tasks.add("build".into(), 2, State::Running);
        tasks.add("old question".into(), 2, State::NeedsYou);
        tasks.add("idea".into(), 3, State::Captured);
        tasks.add("urgent question".into(), 1, State::NeedsYou);
        tasks.add("new question".into(), 2, State::NeedsYou);
        tasks.add("open pr".into(), 1, State::Review);
        tasks.add("paused".into(), 1, State::Parked);
        tasks.add("forgotten".into(), 3, State::Stale);
        tasks.add("merged".into(), 1, State::Done);
        tasks.add("gone".into(), 1, State::Cleaned);
        assert_eq!(
            titles(&tasks),
            [
                (Group::NeedsYou, "urgent question"),
                (Group::NeedsYou, "old question"),
                (Group::NeedsYou, "new question"),
                (Group::NeedsYou, "forgotten"),
                (Group::Running, "open pr"),
                (Group::Running, "build"),
                (Group::Captured, "idea"),
                (Group::OnHold, "paused"),
                (Group::Done, "merged"),
            ]
        );
        assert_eq!((tasks.needs_you(), tasks.next().map(|t| t.title.as_str())), (4, Some("urgent question")));
    }

    #[test]
    fn back_says_when_a_snoozed_task_returns() {
        let at = |until| back(until, 0);
        assert_eq!(
            [at(1), at(60_000), at(3_000_000), at(3_600_000), at(90_000_000)],
            ["in 1m", "in 1m", "in 50m", "in 1h", "in 1d"]
        );
    }

    #[test]
    fn a_snoozed_task_is_hidden_until_its_time() {
        let mut tasks = Tasks::default();
        let a = tasks.add("a".into(), 1, State::NeedsYou);
        tasks.add("b".into(), 2, State::NeedsYou);
        tasks.snooze(a, 1_000);
        assert_eq!(tasks.next().map(|t| t.title.as_str()), Some("b"), "pop skips the snoozed task");
        tasks.tick(999);
        assert_eq!(titles(&tasks), [(Group::NeedsYou, "b")]);
        tasks.tick(1_000);
        assert_eq!(tasks.next().map(|t| t.title.as_str()), Some("a"));
    }

    #[test]
    fn needing_the_user_again_brings_a_hidden_task_back() {
        let mut tasks = Tasks::default();
        let a = tasks.add("a".into(), 1, State::Running);
        let b = tasks.add("b".into(), 1, State::Running);
        tasks.snooze(a, 1_000);
        tasks.dismiss(b);
        assert!(tasks.inbox().is_empty());
        // Still running: nothing new, so both stay hidden.
        tasks.set_state(a, State::Running);
        assert!(tasks.inbox().is_empty());
        tasks.set_state(a, State::NeedsYou);
        tasks.set_state(b, State::NeedsYou);
        assert_eq!(titles(&tasks), [(Group::NeedsYou, "a"), (Group::NeedsYou, "b")]);
    }

    #[test]
    fn hold_and_dismiss_move_a_task_and_undo_takes_one_step_back() {
        let mut tasks = Tasks::default();
        let a = tasks.add("a".into(), 1, State::NeedsYou);
        tasks.hold(a);
        assert_eq!(titles(&tasks), [(Group::OnHold, "a")]);
        tasks.undo();
        assert_eq!(titles(&tasks), [(Group::NeedsYou, "a")]);
        tasks.dismiss(a);
        assert_eq!((tasks.inbox().len(), tasks.get(a).map(|t| t.state)), (0, Some(State::NeedsYou)));
        tasks.undo();
        tasks.undo(); // nothing left to take back
        assert_eq!(titles(&tasks), [(Group::NeedsYou, "a")]);
        // An unknown id changes nothing, and does not replace what undo holds.
        tasks.snooze(a, 5);
        tasks.hold(99);
        tasks.undo();
        assert_eq!(tasks.get(a).and_then(|t| t.snoozed_until()), None);
    }

    #[test]
    fn undo_does_not_take_back_what_an_agent_reported_since() {
        let mut tasks = Tasks::default();
        let a = tasks.add("a".into(), 1, State::Running);
        tasks.dismiss(a);
        tasks.set_state(a, State::NeedsYou);
        tasks.undo();
        assert_eq!(titles(&tasks), [(Group::NeedsYou, "a")], "the report stands");
        tasks.hold(a);
        tasks.set_state(a, State::Done);
        tasks.undo();
        assert_eq!(tasks.get(a).map(|t| t.state), Some(State::Done));
        // Undo puts back only what the move changed.
        let b = tasks.add("b".into(), 1, State::Running);
        tasks.snooze(b, 10);
        tasks.snooze(b, 20);
        tasks.undo();
        assert_eq!(tasks.get(b).and_then(|t| t.snoozed_until()), Some(10));
    }

    #[test]
    fn live_tasks_get_different_colours_the_one_used_longest_ago_first() {
        let mut tasks = Tasks::default();
        let ids: Vec<TaskId> = (0..COLOURS).map(|n| tasks.add(format!("t{n}"), 1, State::Running)).collect();
        let colour = |tasks: &Tasks, id| tasks.get(id).and_then(|task| task.colour);
        let all: Vec<Option<u8>> = ids.iter().map(|id| colour(&tasks, *id)).collect();
        assert_eq!(all, (0..COLOURS).map(Some).collect::<Vec<_>>(), "every colour once");
        // A colour a dismissed or done task had is free again: the one freed longest ago first.
        tasks.dismiss(ids[5]);
        tasks.set_state(ids[2], State::Done);
        let id = tasks.add("next".into(), 1, State::Captured);
        assert_eq!(colour(&tasks, id), Some(2));
        // All taken: the one used longest ago.
        let id = tasks.add("more".into(), 1, State::Captured);
        assert_eq!(colour(&tasks, id), Some(5));
        let id = tasks.add("past".into(), 1, State::Captured);
        assert_eq!(colour(&tasks, id), Some(0));
        // Restored tasks keep theirs; one with none, or out of range, gets a free one.
        let mut list = tasks.list.clone();
        list.truncate(3);
        list[1].colour = None;
        list[2].colour = Some(200);
        tasks.restore(list, 0);
        let kept: Vec<Option<u8>> = tasks.list.iter().map(|task| task.colour).collect();
        assert_eq!(kept, [Some(0), Some(1), Some(2)]);
    }

    #[test]
    fn a_finished_task_cannot_be_put_on_hold() {
        let mut tasks = Tasks::default();
        let (done, cleaned) = (tasks.add("a".into(), 1, State::Done), tasks.add("b".into(), 1, State::Cleaned));
        tasks.hold(done);
        tasks.hold(cleaned);
        assert_eq!(titles(&tasks), [(Group::Done, "a")]);
    }

    #[test]
    fn a_task_that_goes_stale_comes_back_but_a_repeated_report_does_not() {
        let mut tasks = Tasks::default();
        let a = tasks.add("a".into(), 1, State::Parked);
        tasks.dismiss(a);
        tasks.set_state(a, State::Stale);
        assert_eq!(titles(&tasks), [(Group::NeedsYou, "a")]);
        // Snoozed while it waits: the same report again is not news.
        tasks.snooze(a, 1_000);
        tasks.set_state(a, State::NeedsYou);
        assert!(tasks.inbox().is_empty() && tasks.due(1_000) && !tasks.due(999));
    }

    #[test]
    fn restored_tasks_keep_their_place_and_new_ids_go_on() {
        let task = |id, title: &str| Task {
            id,
            title: title.into(),
            state: State::NeedsYou,
            priority: 2,
            later: None,
            old_snooze: None,
            dismissed: false,
            client_dismissed: false,
            project: None,
            repo: None,
            folder: None,
            worktree: None,
            agent: None,
            persona: None,
            effort: None,
            permission: None,
            access: None,
            machine: None,
            suggested: None,
            alias: None,
            job: None,
            paths: Vec::new(),
            resolved: Vec::new(),
            skills: Vec::new(),
            filed_by: None,
            member_of: None,
            line: None,
            body: None,
            queued: Vec::new(),
            drafts: Vec::new(),
            to_answer: Default::default(),
            asks: false,
            call: None,
            asleep: None,
            board: None,
            rounds: Vec::new(),
            images: Vec::new(),
            created: None,
            session: None,
            refs: Vec::new(),
            materials: Vec::new(),
            note: None,
            title_generated: false,
            name: None,
            renamed: false,
            started_at: None,
            finished_at: None,
            ended_at: None,
            made: None,
            work: Vec::new(),
            colour: None,
            routine: None,
            packet: None,
            feeds: None,
            routine_draft: false,
            agent_draft: None,
            draft_name: None,
            bug_saved: false,
            fresh: None,
            dispatched: false,
            verdict: None,
            limited: None,
            report: None,
            handoff: None,
            prs: Vec::new(),
            prs_read: false,
            runs: Vec::new(),
            waits: None,
            notes: None,
            loads: false,
            said: None,
            brief: None,
            extra: Default::default(),
        };
        let mut tasks = Tasks::default();
        // A capture is named by its task's number and its own: nothing else is kept from a file.
        let mut odd = task(9, "odd");
        let names = [
            "9/1.json",
            "9-k3f9a2c41b7d/1.json",
            "../9-k3f9a2c41b7d/1.json",
            "9-k3f9a2c41b7d/../1.json",
            "/etc/passwd",
            "8-k3f9a2c41b7d/1.json",
            "9-k3f9a2c41b7d/x.json",
            "9-k3f9a2c41b7d/.json",
            "9-short/1.json",
            "9-k3f9a2c41b7d/2.json",
            "9-anotherword99/3.json",
        ];
        odd.materials = names.map(String::from).to_vec();
        tasks.restore(vec![odd], 0);
        let kept = tasks.get(9).expect("the task");
        // One folder a task: a name in another is dropped with the rest.
        assert_eq!(kept.materials, ["9-k3f9a2c41b7d/1.json", "9-k3f9a2c41b7d/2.json"]);
        assert_eq!(kept.materials_dir(), Some("9-k3f9a2c41b7d"));
        assert_eq!((materials_dir(9, "k3f9"), materials_dir(9, "k3f9a2c4/x")), (None, None));
        // With no name that is right, none is kept.
        let mut wrong = task(9, "odd");
        wrong.materials = vec!["/etc/passwd".into(), "9/1.json".into()];
        tasks.restore(vec![wrong], 0);
        assert_eq!(tasks.get(9).map(|task| (task.materials.len(), task.materials_dir())), Some((0, None)));
        tasks.restore(vec![task(7, "late"), task(2, "early"), task(7, "twin")], 0);
        assert_eq!(titles(&tasks), [(Group::NeedsYou, "early"), (Group::NeedsYou, "late")]);
        assert_eq!(tasks.add("new".into(), 3, State::Captured), 8);
        // A file that could not be read keeps its number: new ids go on after it too.
        tasks.restore(vec![task(2, "early"), task(0, "no id"), task(u32::MAX, "not ours")], 40);
        assert_eq!((tasks.list.len(), tasks.add("after".into(), 3, State::Captured)), (1, 41));
        tasks.restore(Vec::new(), u32::MAX);
        assert_eq!(tasks.add("capped".into(), 3, State::Captured), MAX_ID + 1);
        // A file written by hand may leave fields out.
        let read: Task = serde_json::from_str(r#"{"id":1,"title":"by hand","state":"captured"}"#).unwrap();
        assert_eq!((read.priority, read.snoozed_until(), read.dismissed), (3, None, false));
        assert_eq!((read.agent, read.paths.len(), read.skills.len()), (None, 0, 0));
    }

    #[test]
    fn a_file_from_before_snoozes_were_a_later_still_loads() {
        let file = |extra: &str| -> Task {
            serde_json::from_str(&format!(r#"{{"id":1,"title":"old","state":"running"{extra}}}"#)).unwrap()
        };
        let start = r#","later":{"when":{"at":7},"then":"start"}"#;
        let mut tasks = Tasks::default();
        tasks.restore(vec![file(r#","snoozed_until":5000"#)], 0);
        assert_eq!(tasks.list[0].later, Some(Later::back_at(5_000)));
        assert!(tasks.list[0].extra.is_empty() && tasks.list[0].group().is_none(), "snoozed, as before");
        let written = tasks.list[0].file_json();
        assert_eq!((written.get("snoozed_until"), &written["later"]["then"]), (None, &serde_json::json!("back")));
        // A null one, beside a time to start (the build before wrote both): the start stays.
        tasks.restore(vec![file(&format!(r#","snoozed_until":null{start}"#))], 0);
        assert_eq!((tasks.list[0].later.as_ref().map(|l| l.then), tasks.list[0].extra.len()), (Some(Then::Start), 0));
        // A time and a time to start: the start, as that build would have started it.
        tasks.restore(vec![file(&format!(r#","snoozed_until":9{start}"#))], 0);
        assert_eq!(tasks.list[0].later, Some(Later::start_at(7, None)));
        // Not a time: unread, as before.
        let text = r#"{"id":1,"title":"old","state":"running","snoozed_until":"tomorrow"}"#;
        assert!(serde_json::from_str::<Task>(text).is_err());
    }

    #[test]
    fn a_snooze_replaces_a_time_to_start_and_undo_puts_it_back() {
        let mut tasks = Tasks::default();
        let a = tasks.add("a".into(), 1, State::Captured);
        tasks.list[0].later = Some(Later::start_at(50, None));
        assert_eq!(tasks.get(a).and_then(Task::snoozed_until), None, "a time to start is no snooze");
        tasks.snooze(a, 20);
        assert_eq!(tasks.get(a).and_then(|t| t.later.clone()), Some(Later::back_at(20)));
        tasks.undo();
        assert_eq!(tasks.get(a).and_then(|t| t.later.clone()), Some(Later::start_at(50, None)));
        // Its time to start never ends by the clock or a report, as a snooze does.
        tasks.tick(100);
        tasks.set_state(a, State::NeedsYou);
        tasks.show(a);
        assert_eq!(tasks.get(a).and_then(|t| t.later.clone()), Some(Later::start_at(50, None)));
        assert!(!tasks.due(100) && tasks.next_due().is_none());
    }

    #[test]
    fn a_task_keeps_its_agent_paths_and_skills_within_limits() {
        let mut tasks = Tasks::default();
        let a = tasks.add("a".into(), 1, State::Captured);
        let many: Vec<String> = (0..30).map(|n| format!("/p{n}")).collect();
        let skills = vec!["deploy".into(), String::new(), "x".repeat(MAX_TAG + 1)];
        let effort = Some("--max".into());
        let assign = Assign { agent: Some("claude".into()), effort, paths: many, resolved: Vec::new(), skills };
        tasks.assign(a, assign);
        let task = tasks.get(a).unwrap();
        assert_eq!(task.effort, None, "no effort level");
        assert_eq!(
            (task.agent.as_deref(), task.paths.len(), &task.skills, task.resolved.len()),
            (Some("claude"), MAX_TAGS, &vec!["deploy".to_string()], 0)
        );
        // Where the paths were found stays in step with them: a path dropped takes its place with it.
        let list = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let paths = vec!["/a".to_string(), "x".repeat(MAX_TAG + 1), "~/c".into()];
        let resolved = list(&["/code/app/a", "/long", "/Users/me/c"]);
        tasks.assign(a, Assign { paths: paths.clone(), resolved, ..Assign::default() });
        let task = tasks.get(a).unwrap();
        assert_eq!((&task.paths, &task.resolved), (&list(&["/a", "~/c"]), &list(&["/code/app/a", "/Users/me/c"])));
        // Known for some only: not kept, rather than out of step.
        tasks.assign(a, Assign { paths, resolved: list(&["/code/app/a"]), ..Assign::default() });
        assert_eq!((tasks.get(a).unwrap().paths.len(), tasks.get(a).unwrap().resolved.len()), (2, 0));
    }

    #[test]
    fn age_is_one_unit() {
        let minute = 60_000;
        let ages = [0, 59_999, minute, 59 * minute, 60 * minute, 23 * 60 * minute, 24 * 60 * minute, 9 * 1440 * minute];
        assert_eq!(ages.map(|ms| age(1_000, 1_000 + ms)), ["now", "now", "1m", "59m", "1h", "23h", "1d", "9d"]);
        assert_eq!(age(5_000, 1_000), "now", "a clock that went back");
    }

    #[test]
    fn a_verdict_raises_priority_never_lowers_it() {
        let mut tasks = Tasks::default();
        let id = tasks.add("run".into(), 3, State::Running);
        let critical = crate::routines::Verdict {
            level: crate::routines::Level::Critical,
            ..crate::routines::Verdict::unassessed()
        };
        tasks.set_verdict(id, critical.clone());
        assert_eq!(tasks.get(id).map(|t| t.priority), Some(2));
        // P1 set by the user: a later turn's `critical` keeps it.
        tasks.set_priority(id, 1);
        tasks.set_verdict(id, critical);
        assert_eq!(tasks.get(id).map(|t| t.priority), Some(1));
    }

    #[test]
    fn priority_stays_in_range() {
        let mut tasks = Tasks::default();
        let (low, high) = (tasks.add("a".into(), 0, State::Captured), tasks.add("b".into(), 200, State::Captured));
        assert_eq!((tasks.get(low).map(|t| t.priority), tasks.get(high).map(|t| t.priority)), (Some(1), Some(9)));
    }

    #[test]
    fn a_folder_is_kept_only_as_an_absolute_path() {
        let mut tasks = Tasks::default();
        let id = tasks.add("a".into(), 3, State::Captured);
        for (given, kept) in [("/Users/me/notes", true), ("notes", false), ("/a\nb", false), ("~/notes", false)] {
            tasks.set_folder(id, Some(given.into()));
            assert_eq!(tasks.get(id).and_then(|t| t.folder.as_deref()), kept.then_some(given), "{given:?}");
        }
        // Nor from a file: the tasks folder may be shared.
        let task = Task { folder: Some("../../etc".into()), ..tasks.get(id).cloned().unwrap() };
        tasks.restore(vec![task], 0);
        assert_eq!(tasks.get(id).map(|t| (t.folder.clone(), t.dir().cloned())), Some((None, None)));
    }

    /// An image name is only one ottospace makes: read back, a bad one is left out, never its task.
    #[test]
    fn an_image_name_is_never_a_path() {
        for id in
            ["../x", "/etc/x", "a/b", "", "0123456789abcdef0", "0123456789ABCDEF", "0123456789abcde\u{0}", "..\\..\\x"]
        {
            assert_eq!(Pasted::new(id, "png"), None, "{id:?}");
        }
        assert_eq!(Pasted::new("0123456789abcdef", "png/../x"), None);
        assert_eq!(Pasted::new("0123456789abcdef", "tiff"), None);
        let good = Pasted::new("0123456789abcdef", "png").unwrap_or_else(|| panic!());
        assert_eq!(good.file(), "0123456789abcdef.png");
        let json = serde_json::json!({"id": 7, "title": "look", "state": "captured", "priority": 3, "images": [
            {"id": "../../etc/passwd", "kind": "png"}, {"id": "0123456789abcdef", "kind": "png"}, {"id": "0123456789abcdef", "kind": "/x"}
        ], "queued": [{"id": 1, "text": "hi", "images": [{"id": "/etc/x", "kind": "png"}]}]});
        let task: Task = serde_json::from_value(json).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((task.images, task.queued[0].images.len()), (vec![good], 0));
    }
}
