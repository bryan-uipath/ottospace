//! At most so many tasks run at once (`max_running_tasks`, `docs/ai/max-running.md`), and of a repository as many
//! as its entry of `repos` says: one the user
//! starts over that waits under Later, and starts by itself once there is room (`later_start`). So does the
//! user's reply to a task whose agent rests.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{Effect, Model, State, Subject};
use crate::call::Phase;
use crate::later::{Arm, Fresh, Later, Runs, Sends, When};
use crate::row_menu::Item;
use crate::tasks::{Task, TaskId};
use crate::workers::WorkerId;

/// `max_running_tasks` in the settings. 0: no limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// While the user works at the Mac, and in a call.
    pub working: usize,
    /// While the Curtain is up.
    pub curtain: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { working: 5, curtain: 10 }
    }
}

impl Limits {
    pub const NONE: Limits = Limits { working: 0, curtain: 0 };
}

/// The places left where a task would run: its machine's (none: no limit), and each limited repository's.
pub(super) struct Places {
    left: Option<usize>,
    repos: BTreeMap<String, usize>,
}

impl Places {
    fn has(&self, repo: Option<&str>) -> bool {
        self.left != Some(0) && repo.and_then(|repo| self.repos.get(repo)) != Some(&0)
    }

    /// `repo`, if its own limit holds one more of it; none: the machine's does.
    fn held<'a>(&self, repo: Option<&'a str>) -> Option<&'a str> {
        repo.filter(|repo| self.repos.get(*repo) == Some(&0))
    }

    /// A task of `repo` takes its place. False: there is none, and nothing is taken.
    pub(super) fn take(&mut self, repo: Option<&str>) -> bool {
        let has = self.has(repo);
        if has {
            self.left = self.left.map(|left| left - 1);
            if let Some(left) = repo.and_then(|repo| self.repos.get_mut(repo)) {
                *left -= 1;
            }
        }
        has
    }
}

/// Tasks that wait for the same room, the next to start first.
pub(super) struct Line {
    on: Option<WorkerId>,
    /// The repository whose own limit holds them, by its path.
    repo: Option<String>,
    pub(super) tasks: Vec<TaskId>,
}

/// A place in line: priority, since when it waits, then age.
pub(super) type Turn = (u8, u64, TaskId);
/// This Mac's limits the status bar's menu offers. 0: none.
const HERE_PICKS: [usize; 7] = [0, 1, 2, 3, 5, 8, 10];
/// A task in line is one more urgent for each hour it has waited, up to P2: a P1 still goes first.
pub(super) const RAISE_MS: u64 = 60 * 60_000;
const RAISED: u8 = 2;
/// How long a row says it was picked from the line.
const PICKED_MS: u64 = 5 * 60_000;
pub(super) const LAST: Turn = newest(u8::MAX);

/// A new task's turn: behind each as urgent.
const fn newest(priority: u8) -> Turn {
    (priority, u64::MAX, TaskId::MAX)
}

/// What a task in line waits for: who runs, and who waits with it (its hover card, the queue's tip).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InLine {
    /// `2nd in line`.
    pub place: String,
    /// `5 of 5 running`, `3 of 3 running in app`.
    pub full: String,
    pub running: Vec<String>,
    /// The next to start first, this one at `at`.
    pub waiting: Vec<String>,
    pub at: usize,
}

/// The most names of each list `InLine::text` says.
const IN_LINE_NAMES: usize = 12;

impl InLine {
    /// The first of `names`, and how many more: this one is never left out.
    pub fn names(names: &[String], at: Option<usize>) -> (Vec<(usize, &String)>, usize) {
        let shown: Vec<_> = names.iter().enumerate().filter(|(n, _)| *n < IN_LINE_NAMES || Some(*n) == at).collect();
        let more = names.len() - shown.len();
        (shown, more)
    }

    /// As plain lines, for a tip: `5 of 5 running:`, then each, then `In line:`, each numbered.
    pub fn text(&self) -> String {
        let mut lines = vec![format!("{}:", self.full)];
        let more = |n: usize| (n > 0).then(|| format!("  +{n} more"));
        let (running, rest) = Self::names(&self.running, None);
        lines.extend(running.into_iter().map(|(_, name)| format!("  {name}")).chain(more(rest)));
        lines.push("In line:".into());
        let (waiting, rest) = Self::names(&self.waiting, Some(self.at));
        let this = |n: usize| if n == self.at { " (this one)" } else { "" };
        lines.extend(waiting.into_iter().map(|(n, name)| format!("  {}. {name}{}", n + 1, this(n))).chain(more(rest)));
        lines.join("\n")
    }
}

/// Why a client may not set them: its tasks are what they hold.
pub const LIMITS_SETTINGS: &str = "max_running_tasks is the settings'";

impl Model {
    /// The tasks whose agents work on this Mac now, a call of several as one: not one that waits for
    /// the user or a background command, or sleeps.
    pub(crate) fn running_here(&self) -> usize {
        self.at_work_here().len()
    }

    fn at_work_here(&self) -> BTreeSet<TaskId> {
        let works = |id: &TaskId| self.agent_works(*id);
        let paused = |id: &TaskId| self.call_phase(self.tasks.host(*id)) == Some(Phase::Paused);
        // A call between its members and its mediator has no agent, and is at work.
        let closing = self.tasks.list.iter().map(|task| task.id);
        let closing = closing.filter(|id| self.call_phase(*id) == Some(Phase::Closing));
        // Those that ran at the last quit go on once their sessions are read.
        let resumed = self.resume_left.iter().chain(&self.resume_reads).chain(&self.finish.resume).copied();
        let resumed = resumed.filter(|id| !paused(id));
        // A resume whose session is still read is on its way too.
        let starting = self.starting.iter().map(|(of, _)| of).chain(&self.awaiting).filter_map(Subject::task);
        let all = self.agents.iter().filter_map(Subject::task).filter(works).chain(starting);
        let all = all.chain(self.making.iter().map(|m| m.task)).chain(closing).chain(resumed);
        let here = all.filter(|id| !self.on_worker(&Subject::Task(*id))).map(|id| self.tasks.host(id));
        here.collect()
    }

    /// The most tasks of the repository at `path` that run at once on this Mac. 0: no limit of its own.
    pub(crate) fn repo_most(&self, path: &str) -> usize {
        self.repo_dirs.place(path).map_or(0, |at| self.repo_dirs.dirs[at].max_running_tasks)
    }

    /// What its heading says of a limited repository: how many of its tasks run, and the most that may.
    pub fn repo_running(&self, path: &str) -> Option<(usize, usize)> {
        let most = self.repo_most(path);
        (most > 0).then(|| (self.at_work_in(&self.at_work_here(), path), most))
    }

    fn at_work_in(&self, running: &BTreeSet<TaskId>, path: &str) -> usize {
        let of = |id: &&TaskId| self.tasks.get(**id).and_then(|task| self.room_repo(task)) == Some(path);
        running.iter().filter(of).count()
    }

    /// The listed repository whose limit holds `task`: its new worktree's, else the one it works in.
    pub(super) fn room_repo<'a>(&'a self, task: &'a Task) -> Option<&'a str> {
        let fresh = || task.new_worktree().map(|fresh| fresh.repo.as_str());
        let works = || self.task_repo(task).map(|repo| repo.path.as_str());
        // A `#project`'s task in no folder of its own works in the project's notes, which may be in one.
        let notes = || self.notes_dir(task.id).and_then(|dir| self.repo_holding(&dir));
        let repo = || fresh().or_else(works).or_else(notes);
        task.machine.is_none().then(repo).flatten()
    }

    /// The repository `path` is in: a checkout, or a folder in one.
    pub(super) fn repo_holding(&self, path: &str) -> Option<&str> {
        let at = self.checkout_at(path)?;
        let holds = |repo: &&crate::repos::Repo| super::worktrees::paths(repo).any(|of| of == at);
        self.repos.iter().find(holds).map(|repo| repo.path.as_str())
    }

    /// The places left in each limited repository, on this Mac.
    fn repo_places(&self) -> BTreeMap<String, usize> {
        if self.repo_dirs.dirs.iter().all(|dir| dir.max_running_tasks == 0) {
            return BTreeMap::new();
        }
        let running = self.at_work_here();
        let limited = self.repos.iter().map(|repo| (&repo.path, self.repo_most(&repo.path)));
        let limited = limited.filter(|(_, most)| *most > 0);
        limited.map(|(path, most)| (path.clone(), most.saturating_sub(self.at_work_in(&running, path)))).collect()
    }

    /// The places left on a machine (none: this Mac, whose repositories have their own limits too).
    pub(super) fn places_on(&self, on: Option<WorkerId>) -> Places {
        let repos = if on.is_none() { self.repo_places() } else { BTreeMap::new() };
        Places { left: self.room_on(on), repos }
    }

    /// The user's pick in a repository's menu, written to the settings. 0: no limit.
    pub(crate) fn repo_limit(&mut self, path: &str, most: usize, effects: &mut Vec<Effect>) {
        let fixed = self.repo_dirs.fixed;
        let Some(dir) = self.repo_dirs.dirs.iter_mut().find(|dir| dir.path == path && !fixed) else { return };
        if dir.max_running_tasks != most {
            dir.max_running_tasks = most;
            effects.push(Effect::SaveRepos { dirs: self.repo_dirs.dirs.clone() });
        }
    }

    /// The user's pick in the status bar's task limits, written to the settings: this Mac's, while they are at it.
    pub(crate) fn here_limit(&mut self, most: usize, effects: &mut Vec<Effect>) {
        if self.limits.working != most {
            self.limits.working = most;
            effects.push(Effect::SaveLimits { limits: self.limits });
        }
    }

    /// The status bar's task limits: this Mac's picks, then each repository with a limit, or a task that runs or
    /// waits, then what the settings alone set.
    pub(crate) fn limit_items(&self) -> Vec<Item> {
        let now = Some(self.limits.working).filter(|most| !HERE_PICKS.contains(most));
        let mut picks: Vec<usize> = HERE_PICKS.into_iter().chain(now).collect();
        picks.sort();
        let here = self.at_work_here();
        let goes = here.iter().filter_map(|id| self.tasks.get(*id));
        let goes = goes.chain(self.tasks.list.iter().filter(|task| self.waits_for_place(task)));
        let busy: BTreeSet<&str> = goes.filter_map(|task| self.room_repo(task)).collect();
        // One in a group, or of `OTTOSPACE_REPOS`, has no limit of its own to set.
        let own = |path: &str| !self.repo_dirs.fixed && self.repo_dirs.dirs.iter().any(|dir| dir.path == path);
        let listed = self.repos.iter().enumerate();
        let listed = listed.filter(|(_, repo)| own(&repo.path));
        let listed = listed.filter(|(_, repo)| self.repo_most(&repo.path) > 0 || busy.contains(repo.path.as_str()));
        let repos = listed.filter_map(|(at, _)| u16::try_from(at).ok()).map(Item::LimitsOf);
        picks.into_iter().map(Item::HereLimit).chain(repos).chain([Item::LimitSettings]).collect()
    }

    /// `ottospace: 3 of 3 running…`, `web: no limit, 2 running…`: the repository at `at` in Repos.
    pub(crate) fn repo_limit_said(&self, at: u16) -> Option<String> {
        let repo = self.repos.get(usize::from(at))?;
        let running = self.at_work_in(&self.at_work_here(), &repo.path);
        Some(match self.repo_most(&repo.path) {
            0 => format!("{}: no limit, {running} running…", repo.name),
            most => format!("{}: {running} of {most} running…", repo.name),
        })
    }

    /// `Under the Curtain 10, atlas 2: in settings…`.
    pub(crate) fn limits_elsewhere(&self) -> String {
        let most = |most: usize| if most == 0 { "no limit".to_string() } else { most.to_string() };
        let machines = self.workers.iter().map(|w| format!(", {} {}", w.name, most(self.machine_limit(w))));
        format!("Under the Curtain {}{}: in settings…", most(self.limits.curtain), machines.collect::<String>())
    }

    /// By the agent, not the task's state alone: one put on hold in a turn works on.
    pub(super) fn agent_works(&self, id: TaskId) -> bool {
        let Some(task) = self.tasks.get(id) else { return false };
        let transcript = self.chat(&Subject::Task(id)).map(|chat| &chat.transcript);
        let asks = task.asks || transcript.is_some_and(|t| !t.cards.is_empty());
        let turn = transcript.is_some_and(|t| t.turn.is_some());
        let waits = transcript.is_some_and(|t| t.waits_on_commands());
        !asks && !waits && task.asleep.is_none() && (turn || task.shown() == State::Running)
    }

    /// The most that run at once on this Mac now. 0: no limit.
    fn most_here(&self) -> usize {
        let away = self.curtain.is_some() && !self.call_mode.on();
        if away { self.limits.curtain } else { self.limits.working }
    }

    /// How many more tasks may start now. None: no limit.
    pub(super) fn room(&self) -> Option<usize> {
        let most = self.most_here();
        (most > 0).then(|| most.saturating_sub(self.running_here()))
    }

    /// `room`, of a machine (`workers.max_running_tasks`); none: this Mac.
    pub(super) fn room_on(&self, on: Option<WorkerId>) -> Option<usize> {
        let Some(on) = on else { return self.room() };
        let most = self.workers.iter().find(|w| w.id == on).map_or(0, |w| self.machine_limit(w));
        (most > 0).then(|| most.saturating_sub(self.at_work_on(on)))
    }

    /// The tasks that wait for room on a machine (none: this Mac), the next to start first: by priority, then oldest.
    pub(crate) fn room_line(&self, on: Option<WorkerId>) -> Vec<TaskId> {
        let waits = |task: &&Task| task.machine == on && self.waits_for_place(task);
        let mut line: Vec<&Task> = self.tasks.list.iter().filter(waits).collect();
        line.sort_by_cached_key(|task| self.rank(task));
        line.into_iter().map(|task| task.id).collect()
    }

    /// It waits for room: to start, or to get the user's reply.
    pub(super) fn waits_for_place(&self, task: &Task) -> bool {
        waits_for_room(task) || (!task.queued.is_empty() && self.reply_in_line(task.id))
    }

    /// The tasks whose agent rests and gets the user's reply once there is room.
    pub(super) fn replies(&self) -> BTreeSet<TaskId> {
        let lined = self.chats.iter().filter(|chat| chat.lined).filter_map(|chat| chat.subject.task());
        lined.filter(|id| self.reply_in_line(*id)).collect()
    }

    /// Not while its agent works on by itself, or asks: that needs the user first.
    pub(super) fn reply_in_line(&self, id: TaskId) -> bool {
        let subject = Subject::Task(id);
        let rests = |chat: &super::chat::Chat| chat.lined && !chat.transcript.busy();
        self.chat(&subject).is_some_and(rests)
            && !self.queue_of(&subject).is_empty()
            && self.tasks.live(id).is_some_and(|task| task.undone() && !task.asks)
            && !self.agent_works(id)
            && !self.is_ending(&subject)
            && !self.starting.iter().any(|(of, _)| *of == subject)
    }

    /// `subject` is a started task whose replies the limit holds: not a call's, nor the dispatcher's.
    pub(super) fn limited(&self, subject: &Subject) -> bool {
        let Some(task) = subject.task().and_then(|id| self.tasks.live(id)) else { return false };
        // A round over holds no place.
        let called = task.board.as_ref().is_some_and(|call| call.round.is_none() || call.phase.goes());
        let alone = !called && self.tasks.host(task.id) == task.id && !task.dispatched;
        let begun = self.chat(subject).is_some_and(|chat| !chat.transcript.preview);
        let held = self.room_on(task.machine).is_some() || self.room_repo(task).is_some_and(|r| self.repo_most(r) > 0);
        self.later.read && held && alone && begun && task.undone()
    }

    /// The user's ↵ to `subject`, its agent idle or ended, would wait: no room, or its last one waits already.
    pub fn reply_waits(&self, subject: &Subject) -> bool {
        let Some(id) = subject.task().filter(|_| self.limited(subject)) else { return false };
        let chat = self.chat(subject);
        let busy = chat.is_some_and(|chat| chat.transcript.busy()) || self.is_ending(subject) || self.agent_works(id);
        let moves = self.handing(id).is_some() || self.starting.iter().any(|(of, _)| of == subject);
        // One that only the user may start (`agent_start`), or nothing can, does not wait.
        let theirs = self.tasks.get(id).is_some_and(|task| task.loads && task.machine.is_none());
        let starts = || self.talk_live(subject) || (!theirs && self.agent_would(subject).is_some());
        !busy && !moves && starts() && (chat.is_some_and(|chat| chat.lined) || self.full_before(id))
    }

    /// `subject`'s queue waits in line from here on.
    pub(super) fn in_line(&mut self, subject: &Subject, effects: &mut Vec<Effect>) {
        // After the last one: two in one tick keep their order.
        let last = self.chats.iter().filter(|chat| chat.lined).map(|chat| chat.lined_at + 1).max();
        let at = self.now.max(last.unwrap_or(0));
        let Some(chat) = self.chat_mut(subject) else { return };
        if !chat.lined {
            chat.lined_at = at;
        }
        (chat.lined, chat.held) = (true, false);
        // On show, its queue says so (`chat_page::queue`).
        if let Some(id) = subject.task().filter(|_| self.talk_lane().as_ref() != Some(subject)) {
            self.tell_queued(id, effects);
        }
    }

    /// Said for a few seconds as information, until it leaves the line (`untell_queued`).
    fn tell_queued(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        let lines = self.room_lines();
        let Some((line, _)) = Self::place_in(&lines, id) else { return };
        // No place in line: it would be wrong as soon as the line moves.
        let text = format!("Queued · {}", self.line_full(line));
        self.queued_told = Some((id, text.clone()));
        effects.push(Effect::Told { text });
    }

    /// After every step: sent or started, the word that it waits goes at once.
    pub(super) fn untell_queued(&mut self, effects: &mut Vec<Effect>) {
        let waits = |id: TaskId| self.tasks.get(id).is_some_and(|task| self.waits_for_place(task));
        if self.queued_told.as_ref().is_some_and(|(id, _)| !waits(*id))
            && let Some((_, text)) = self.queued_told.take()
        {
            effects.push(Effect::Untold { text });
        }
    }

    /// `subject`'s queue waits for room no more: it goes as its agent takes it.
    pub(super) fn unline(&mut self, subject: &Subject) {
        if let Some(chat) = self.chat_mut(subject).filter(|chat| chat.lined) {
            (chat.lined, chat.held) = (false, false);
        }
    }

    /// Room for task `id`'s reply: sent, its agent started first if it ended. Never shown.
    pub(super) fn reply_go(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        let subject = Subject::Task(id);
        self.unline(&subject);
        // Its own worktree went meanwhile: back first, as Resume (`readded`).
        if !self.talk_live(&subject) && self.regain_worktree(id, effects) {
            return;
        }
        self.read_before_resume(&subject, false, effects);
        if self.talk_live(&subject) {
            return self.send_queued(&subject, effects);
        }
        let brief = self.tasks.get(id).and_then(|task| task.materials_dir().map(str::to_string));
        match self.agent_start(&subject) {
            Some(start) => self.launch(subject, start, brief, effects),
            // Nothing here to start: the message waits for the user's ↵, under Needs you.
            None => self.reply_holds(&subject),
        }
    }

    /// What waits for `subject`'s agent waits for the user's ↵ instead.
    pub(super) fn reply_holds(&mut self, subject: &Subject) {
        let waits = !self.queue_of(subject).is_empty();
        if let Some(chat) = self.chat_mut(subject).filter(|_| waits) {
            chat.held = true;
        }
    }

    /// The user put `subject` off, or stopped it: its reply in line does not start it again.
    pub(super) fn reply_off(&mut self, subject: &Subject) {
        if self.chat(subject).is_some_and(|chat| chat.lined) {
            self.reply_holds(subject);
        }
    }

    /// After every step: a line of no message is none, a stop or hold of the user's takes it out of the line, and
    /// a task done or dismissed leaves it, its messages held.
    pub(super) fn settle_replies(&mut self) {
        let lined = self.chats.iter().filter(|chat| chat.lined).map(|chat| chat.subject.clone());
        for subject in lined.collect::<Vec<_>>() {
            let empty = self.queue_of(&subject).is_empty();
            let open = subject.task().and_then(|id| self.tasks.live(id)).is_some_and(|task| task.undone());
            if let Some(chat) = self.chat_mut(&subject).filter(|chat| chat.held || empty || !open) {
                (chat.lined, chat.held) = (false, chat.held || !empty);
            }
        }
    }

    /// Every line, this Mac's first, then its repositories' own.
    pub(super) fn room_lines(&self) -> Vec<Line> {
        let machines = self.workers.iter().map(|w| Some(w.id));
        std::iter::once(None).chain(machines).flat_map(|on| self.lines_on(on)).collect()
    }

    /// `room_line` as its lines: those only their repository's limit holds have one of their own, and are passed by
    /// others.
    fn lines_on(&self, on: Option<WorkerId>) -> Vec<Line> {
        let waiting = self.room_line(on);
        let mut lines = vec![Line { on, repo: None, tasks: Vec::new() }];
        if waiting.is_empty() {
            return lines;
        }
        // The machine's own limit apart: it holds all alike.
        let all = self.places_on(on);
        // While it is full, those a repository still has room for wait in its line, each of them behind the last.
        let full = all.left == Some(0);
        let mut places = Places { left: None, ..all };
        for id in waiting {
            let repo = self.tasks.get(id).and_then(|task| self.room_repo(task));
            let held = repo.filter(|repo| if full { !places.has(Some(repo)) } else { !places.take(Some(repo)) });
            let held = held.map(String::from);
            match lines.iter_mut().find(|line| line.repo == held) {
                Some(line) => line.tasks.push(id),
                None => lines.push(Line { on, repo: held, tasks: vec![id] }),
            }
        }
        lines
    }

    /// What the new-task box says of a task that would wait: `5 running here · this would be 2nd in line`, for one
    /// its repository's limit holds `3 running in app · ..`. None: it would start.
    pub(super) fn would_wait(&self, on: Option<WorkerId>, repo: Option<&str>, priority: u8) -> Option<String> {
        let places = self.places_after(on, newest(priority));
        if !self.later.read || places.has(repo) {
            return None;
        }
        let held = places.held(repo);
        // Its repository's tasks in line, else the machine's own line (`line_fact`).
        let line = match held {
            Some(_) => self.room_line(on),
            None => self.lines_on(on).swap_remove(0).tasks,
        };
        let ahead = line.into_iter().filter_map(|id| self.tasks.get(id)).filter(|task| self.rank(task).0 <= priority);
        let ahead = ahead.filter(|task| held.is_none() || self.room_repo(task) == held).count();
        let here = if held.is_none() && on.is_none() { " here" } else { "" };
        Some(format!("{}{here} · this would be {}", self.full_said(on, held), Self::nth_in_line(ahead + 1)))
    }

    /// Whether one more of `repo` (a name or a path) would be too many on this Mac, by its priority (none: the default).
    pub(super) fn no_room(&self, repo: Option<&str>, priority: Option<u8>) -> bool {
        let path = repo.and_then(|repo| self.repo_named(repo));
        let turn = newest(priority.unwrap_or(crate::tasks::default_priority()));
        // Never where Later starts nothing (another instance keeps the arms).
        self.later.read && self.full_for(None, path.as_deref().and_then(|path| self.repo_holding(path)), turn)
    }

    /// Whether one more, of `repo` (by its path), would be too many on a machine (none: this Mac). Those in line
    /// before its `turn` count: it does not pass them.
    pub(super) fn full_for(&self, on: Option<WorkerId>, repo: Option<&str>, turn: Turn) -> bool {
        !self.places_after(on, turn).has(repo)
    }

    /// The places left once each in line before `turn` has taken its own: a P1 takes the free one a P4 waits for.
    fn places_after(&self, on: Option<WorkerId>, turn: Turn) -> Places {
        let mut places = self.places_on(on);
        if places.left.is_none() && places.repos.is_empty() {
            return places;
        }
        let line = self.room_line(on).into_iter().filter_map(|id| self.tasks.get(id));
        for task in line.take_while(|task| self.rank(task) < turn) {
            places.take(self.room_repo(task));
        }
        places
    }

    fn turn(&self, id: TaskId) -> Turn {
        self.tasks.get(id).map_or(newest(crate::tasks::default_priority()), |task| self.rank(task))
    }

    /// Its turn: by priority, one more urgent each `RAISE_MS` it has waited, up to `RAISED`; then the longest in line.
    /// So none waits for ever behind newer ones.
    pub(super) fn rank(&self, task: &Task) -> Turn {
        let lined = self.chat(&Subject::Task(task.id)).filter(|chat| chat.lined).map(|chat| chat.lined_at);
        let armed = || self.later.of(task.id).filter(|_| waits_for_room(task)).map(|arm| arm.at);
        let Some(since) = lined.or_else(armed) else { return (task.priority, u64::MAX, task.id) };
        let raised = (self.now.saturating_sub(since) / RAISE_MS).min(u8::MAX.into()) as u8;
        (task.priority.saturating_sub(raised).max(task.priority.min(RAISED)), since, task.id)
    }

    /// Started or sent by its turn in line: its row says so for `PICKED_MS`.
    pub(super) fn note_picked(&mut self, id: TaskId) {
        let now = self.now;
        self.picked.retain(|(of, at)| *of != id && now.saturating_sub(*at) < PICKED_MS);
        self.picked.push((id, now));
    }

    pub(super) fn was_picked(&self, id: TaskId, now: u64) -> bool {
        self.picked.iter().any(|(of, at)| *of == id && now.saturating_sub(*at) < PICKED_MS)
    }

    /// After every step: the replies in line, as they are now, kept over a restart (`later.json`). Not a device's,
    /// which may need the user's ↵, nor a machine's task: its line waits for the machines to be read.
    pub(super) fn sync_replies(&mut self, effects: &mut Vec<Effect>) {
        if !self.later.read || (self.later.replies.is_empty() && !self.chats.iter().any(|chat| chat.lined)) {
            return;
        }
        let (mut now, mut holds) = (Vec::new(), Vec::new());
        for chat in self.chats.iter().filter(|chat| chat.lined) {
            let Some(task) = chat.subject.task().and_then(|id| self.tasks.get(id)) else { continue };
            if task.machine.is_some() || task.queued.iter().any(|queued| queued.device) {
                continue;
            }
            let (runs, sends) = (Runs::of(task), Some(Sends::of(task)));
            match self.later.replies.iter().find(|arm| arm.task == task.id) {
                Some(arm) if arm.runs == runs && arm.sends == sends => now.push(arm.clone()),
                // Its agent's files changed since the restart: only the user's own ↵ consents to that.
                Some(_) if self.reply_changed(task.id) => holds.push(task.id),
                kept => {
                    let who = kept.filter(|_| !self.by_user).and_then(|arm| arm.who.clone());
                    let who = Some(who.unwrap_or_else(|| self.later_who(task)));
                    now.push(Arm { task: task.id, at: chat.lined_at, runs, who, sends });
                }
            }
        }
        for id in holds {
            self.unline(&Subject::Task(id));
            self.reply_holds(&Subject::Task(id));
        }
        if now != self.later.replies {
            self.later.restored.retain(|id| now.iter().any(|arm| arm.task == *id));
            self.later.replies = now;
            // Spent before anything is sent: a crash between the two never sends twice.
            effects.retain(|effect| !matches!(effect, Effect::SaveLaterArms { .. }));
            effects.insert(0, self.save_later());
        }
    }

    /// `later.json` read: a reply that was in line is again, if all it sends and runs is as it was armed. Else it
    /// waits for the user's ↵: a task file alone is no consent.
    pub(super) fn restore_replies(&mut self, replies: Vec<Arm>) {
        for arm in replies {
            let same = |task: &&Task| {
                arm.sends == Some(Sends::of(task)) && Runs::of(task) == arm.runs && task.machine.is_none()
            };
            if self.tasks.live(arm.task).filter(same).is_none() {
                continue;
            }
            let subject = Subject::Task(arm.task);
            self.keep_chat(&subject);
            if let Some(chat) = self.chat_mut(&subject) {
                (chat.lined, chat.lined_at, chat.held) = (true, arm.at, false);
                self.later.restored.insert(arm.task);
                self.later.replies.push(arm);
            }
        }
    }

    /// Armed before this run, and who its agent is changed since: the user looks first.
    pub(super) fn reply_changed(&self, id: TaskId) -> bool {
        let arm = self.later.replies.iter().find(|arm| arm.task == id && self.later.restored.contains(&id));
        let who = arm.and_then(|arm| arm.who.as_ref()).zip(self.tasks.get(id));
        who.is_some_and(|(who, task)| self.later_who(task).changed(who, &self.models).is_some())
    }

    /// Whether task `id`, started now, would be that one.
    pub(super) fn over_limit(&self, id: TaskId) -> bool {
        self.over_limit_in(id, self.tasks.get(id).and_then(|task| self.room_repo(task)))
    }

    fn over_limit_in(&self, id: TaskId, repo: Option<&str>) -> bool {
        let on = self.tasks.get(id).and_then(|task| task.machine);
        self.later.read && self.full_for(on, repo, self.turn(id)) && self.agent_start(&Subject::Task(id)).is_some()
    }

    /// No place for task `id` where it runs. In that line already (Start on, from another), it is not before itself.
    fn full_before(&self, id: TaskId) -> bool {
        let Some(task) = self.tasks.get(id) else { return false };
        self.full_for(task.machine, self.room_repo(task), self.turn(id))
    }

    /// The user's start of task `id` over the limit: filed under Later, armed, where it was asked for.
    /// False: there is room, the user's ⌘↵ passes the limit, or nothing here to start.
    pub(super) fn hold_for_room(
        &mut self,
        id: TaskId,
        shares: bool,
        fresh: Option<Fresh>,
        effects: &mut Vec<Effect>,
    ) -> bool {
        if !self.by_user || self.start_past_limit {
            return false;
        }
        // Where it would start (`keep_place`): the box's new worktree, its own folder, else the workspace's.
        let shared = if shares { self.shared_place() } else { (None, None) };
        let own = self.tasks.get(id).is_some_and(|task| task.dir().is_some() || task.machine.is_some());
        let repo = match (&fresh, own) {
            (Some(fresh), _) => Some(fresh.repo.as_str()),
            (None, true) => self.tasks.get(id).and_then(|task| self.room_repo(task)),
            (None, false) => match shared.1.or(shared.0) {
                Some(dir) => self.repo_holding(&dir),
                None => self.tasks.get(id).and_then(|task| self.room_repo(task)),
            },
        };
        if !self.over_limit_in(id, repo) {
            return false;
        }
        self.keep_place(id, shares, fresh.as_ref());
        self.later_file(id, Later::room(fresh), effects);
        self.tell_queued(id, effects);
        true
    }

    fn full_said(&self, on: Option<WorkerId>, held: Option<&str>) -> String {
        let Some(repo) = held else { return self.running_on(on) };
        format!("{} running in {}", self.at_work_in(&self.at_work_here(), repo), crate::repos::name_of(repo))
    }

    /// `5 running`; of a machine's, `5 running on atlas`.
    pub(super) fn running_on(&self, on: Option<WorkerId>) -> String {
        match on.and_then(|on| self.workers.iter().find(|w| w.id == on)) {
            Some(w) => format!("{} running on {}", self.at_work_on(w.id), w.name),
            None => format!("{} running", self.running_here()),
        }
    }

    /// What its row says of a task in line: `2nd in line · 5 of 5 running`; of one its repository's limit
    /// holds, `next in line · 3 of 3 running in app`.
    pub(super) fn queued_said(&self, lines: &[Line], id: TaskId) -> Option<String> {
        let (line, at) = Self::place_in(lines, id)?;
        Some(format!("{} · {}", Self::nth_in_line(at + 1), self.line_full(line)))
    }

    fn place_in(lines: &[Line], id: TaskId) -> Option<(&Line, usize)> {
        lines.iter().find_map(|line| Some((line, line.tasks.iter().position(|of| *of == id)?)))
    }

    /// `5 of 5 running`, what holds `line`. With no limit, or one just lifted: `5 running`.
    fn line_full(&self, line: &Line) -> String {
        let said = self.full_said(line.on, line.repo.as_deref());
        let most = self.line_most(line);
        if most == 0 { said } else { said.replacen(" running", &format!(" of {most} running"), 1) }
    }

    /// The limit that holds `line`. 0: none.
    fn line_most(&self, line: &Line) -> usize {
        match (&line.repo, line.on.and_then(|on| self.workers.iter().find(|w| w.id == on))) {
            (Some(repo), _) => self.repo_most(repo),
            (None, Some(worker)) => self.machine_limit(worker),
            (None, None) => self.most_here(),
        }
    }

    /// Who runs, and who waits with task `id`, by name. None: it is not in line.
    pub(crate) fn in_line_with(&self, id: TaskId) -> Option<InLine> {
        // Most are in none: every task's card is asked for.
        self.tasks.get(id).filter(|task| self.waits_for_place(task))?;
        let lines = self.room_lines();
        let (line, at) = Self::place_in(&lines, id)?;
        let name = |id: &TaskId| self.tasks.get(*id).map(|task| task.shown_name(self.briefing.names).to_string());
        let running: Vec<TaskId> = match (&line.repo, line.on) {
            (_, Some(on)) => self.at_work_there(on),
            (Some(repo), None) => {
                let of = |id: &TaskId| self.tasks.get(*id).and_then(|task| self.room_repo(task)) == Some(repo);
                self.at_work_here().into_iter().filter(of).collect()
            }
            (None, None) => self.at_work_here().into_iter().collect(),
        };
        Some(InLine {
            place: Self::nth_in_line(at + 1),
            full: self.line_full(line),
            running: running.iter().filter_map(name).collect(),
            waiting: line.tasks.iter().filter_map(name).collect(),
            at,
        })
    }

    /// `next in line`, `2nd in line`.
    pub(super) fn nth_in_line(place: usize) -> String {
        let end = match (place % 10, place % 100) {
            (_, 11..=13) => "th",
            (1, _) => "st",
            (2, _) => "nd",
            (3, _) => "rd",
            _ => "th",
        };
        if place == 1 { "next in line".into() } else { format!("{place}{end} in line") }
    }

    /// Whether task `id` waits to start by itself, at a time or for room: its menu starts it now.
    pub(crate) fn waits_to_start(&self, id: TaskId) -> bool {
        self.tasks.get(id).is_some_and(|task| super::later_start::waits(task, u64::MAX)) || self.reply_in_line(id)
    }

    /// The user's Start now, over the limit.
    pub(crate) fn start_over(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if self.by_user && self.reply_in_line(id) {
            return self.reply_go(id, effects);
        }
        if self.by_user && self.waits_to_start(id) {
            self.talk_to(Subject::Task(id), true, effects);
        }
    }
}

pub(super) fn waits_for_room(task: &Task) -> bool {
    let room = task.later.as_ref().is_some_and(|later| later.when == When::Room);
    room && super::later_start::waits(task, u64::MAX)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::activity::Station;
    use crate::model::{Action, Origin};
    use crate::row_menu::{Item, MenuOf};
    use crate::tasks::Heading;
    use crate::transcript::Event;

    fn tick(m: &mut Model, now: u64) -> Vec<Effect> {
        m.update(Action::Tick { now }.sent_by(Origin::System))
    }

    /// The tasks whose agents these start, each then running.
    pub(in crate::model) fn began(m: &mut Model, effects: &[Effect]) -> Vec<TaskId> {
        let started = effects.iter().filter_map(|e| match e {
            Effect::StartAgent { task, .. } => task.task(),
            _ => None,
        });
        let started: Vec<TaskId> = started.collect();
        for id in &started {
            let at = m.now + 1;
            m.update(Action::AgentStarted { task: Subject::Task(*id), session: None, at }.sent_by(Origin::System));
        }
        started
    }

    /// Task `id`'s turn ends: it waits for the user.
    fn ends(m: &mut Model, id: TaskId) {
        let events = vec![Event::TurnFinished { outcome: crate::transcript::Outcome::Completed }];
        m.update(Action::AgentEvents { task: Subject::Task(id), events, at: m.now + 1 }.sent_by(Origin::System));
    }

    /// The user's ↵ on `line`: its task, and what started.
    pub(in crate::model) fn enter(m: &mut Model, line: &str) -> (TaskId, Vec<TaskId>) {
        m.update(Action::OpenCompose { text: line.into() }.sent_by(Origin::User));
        let effects = m.update(Action::ComposeEnter.sent_by(Origin::User));
        let started = began(m, &effects);
        (m.tasks.list.iter().map(|task| task.id).max().unwrap(), started)
    }

    pub(in crate::model) fn limited(working: usize, curtain: usize) -> Model {
        let mut m = Model::default();
        m.later.read = true;
        m.update(Action::MaxRunning { limits: Limits { working, curtain } }.sent_by(Origin::System));
        tick(&mut m, 1_000);
        m
    }

    #[test]
    fn a_start_over_the_limit_waits_and_the_most_urgent_starts_when_one_ends() {
        let mut m = limited(2, 10);
        let ids = ["one", "two"].map(|line| {
            let (id, started) = enter(&mut m, line);
            assert_eq!(started, [id]);
            id
        });
        let (low, started) = enter(&mut m, "three p4");
        assert!(started.is_empty() && m.running_here() == 2);
        let (high, _) = enter(&mut m, "four p1");
        assert_eq!(m.room_line(None), [high, low]);
        assert_eq!(m.later_next(), None, "nothing to look at until one ends");
        let sections = m.task_sections(1_000);
        let later = sections.iter().find(|s| s.heading == Heading::Later).unwrap();
        let rows: Vec<_> = later.rows.iter().map(|row| (row.id, row.live.clone().unwrap())).collect();
        let said = |place: &str| format!("{place} · 2 of 2 running");
        assert_eq!(rows, [(high, said("next in line")), (low, said("2nd in line"))]);
        // One waits for the user: its place is free.
        ends(&mut m, ids[0]);
        assert!(m.due(1_100));
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [high]);
        // Answered, three run: none is stopped, none more starts.
        m.update(
            Action::AgentEvents { task: Subject::Task(ids[0]), events: vec![Event::TurnStarted], at: 1_150 }
                .sent_by(Origin::System),
        );
        assert!(m.running_here() == 3 && !m.due(1_200));
        assert_eq!(m.room_line(None), [low]);
    }

    /// The user's `%atlas` over that machine's own limit waits for it, whatever this Mac runs, and starts there
    /// when one ends its turn.
    #[test]
    fn a_task_for_a_machine_at_its_limit_waits_in_that_machines_line() {
        const ATLAS: Option<WorkerId> = Some(WorkerId(9));
        let mut m = limited(1, 1);
        let repo = crate::repos::Repo { name: "app".into(), path: "/r/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        m.update(Action::WorkerPaired { worker: crate::model::workers::tests::atlas() }.sent_by(Origin::User));
        m.workers_reach.max_running_tasks = [("atlas".to_string(), 1)].into();
        let (first, started) = enter(&mut m, "one %atlas >app");
        assert_eq!(started, [first]);
        // Its limit alone: here there is room.
        let (here, started) = enter(&mut m, "two >app");
        assert_eq!(started, [here]);
        m.update(Action::OpenCompose { text: "three %atlas >app p4".into() }.sent_by(Origin::User));
        let says = m.box_read().waits().expect("no room there");
        assert_eq!((says.line.as_str(), says.on), ("1 running on atlas · this would be next in line", None));
        m.update(Action::CloseCompose.sent_by(Origin::User));
        let (low, started) = enter(&mut m, "three %atlas >app p4");
        assert!(started.is_empty());
        let (high, _) = enter(&mut m, "four %atlas >app p1");
        let (waits, _) = enter(&mut m, "five >app");
        assert_eq!((m.room_line(ATLAS), m.room_line(None)), (vec![high, low], vec![waits]));
        let sections = m.task_sections(1_000);
        let later = sections.iter().find(|s| s.heading == Heading::Later).unwrap();
        let fact = |id| later.rows.iter().find(|row| row.id == id).and_then(|row| row.live.clone());
        assert_eq!(
            [high, low, waits].map(|id| fact(id).unwrap()),
            [
                "next in line · 1 of 1 running on atlas",
                "2nd in line · 1 of 1 running on atlas",
                "next in line · 1 of 1 running",
            ]
        );
        ends(&mut m, first);
        assert!(m.due(1_100));
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [high], "this Mac's line does not move");
        assert_eq!(m.tasks.get(high).unwrap().machine, ATLAS);
        m.open_section(crate::model::Section::Tasks, &mut Vec::new());
        // Start on it, from this Mac's line, is held to its limit too; Start now is not.
        let start = |m: &mut Model, item| {
            let row = MenuOf::Row(crate::list::ListRow::Task(waits));
            m.update(Action::RowMenuClose.sent_by(Origin::User));
            m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
            let index = m.row_menu().unwrap().1.iter().position(|i| *i == item).expect("listed");
            m.update(Action::RowMenuChoose { index: Some(index) }.sent_by(Origin::User))
        };
        let effects = start(&mut m, Item::StartOn(WorkerId(9)));
        assert!(began(&mut m, &effects).is_empty());
        assert_eq!((m.room_line(ATLAS), m.room_line(None)), (vec![waits, low], vec![]));
        let effects = start(&mut m, Item::StartNow);
        assert_eq!(began(&mut m, &effects), [waits]);
        // No limit any more: the line starts.
        m.workers_reach.max_running_tasks.clear();
        let effects = tick(&mut m, 1_200);
        assert_eq!(began(&mut m, &effects), [low]);
    }

    /// `app` and `web` listed, at most `app` of `app`'s tasks at once.
    fn of_repos(working: usize, app: usize) -> Model {
        let mut m = limited(working, working);
        let repo = |name: &str| {
            let path = format!("/r/{name}");
            crate::repos::Repo { name: name.into(), path, branch: None, worktrees: vec![] }
        };
        let dir = |path: &str, max_running_tasks| crate::repos::RepoDir {
            max_running_tasks,
            ..crate::repos::RepoDir::new(path, path)
        };
        let dirs = crate::repos::RepoDirs { dirs: vec![dir("/r/app", app), dir("/r/web", 0)], ..Default::default() };
        m.update(Action::SetRepoDirs { dirs }.sent_by(Origin::System));
        m.update(Action::SetRepos { repos: vec![repo("app"), repo("web")] }.sent_by(Origin::System));
        m
    }

    /// At most two of `app`: its third waits, another repository's never does, nor waits behind it.
    #[test]
    fn a_repositorys_limit_holds_its_own_tasks_alone() {
        let mut m = of_repos(0, 2);
        let (first, started) = enter(&mut m, "one >app");
        assert_eq!(started, [first]);
        enter(&mut m, "two >app");
        assert_eq!((m.repo_running("/r/app"), m.repo_running("/r/web")), (Some((2, 2)), None));
        m.update(Action::OpenCompose { text: "three >app p1".into() }.sent_by(Origin::User));
        let says = m.box_read().waits().expect("no room in app").line;
        assert_eq!(says, "2 running in app · this would be next in line");
        m.update(Action::CloseCompose.sent_by(Origin::User));
        m.update(Action::OpenCompose { text: "three >web".into() }.sent_by(Origin::User));
        assert_eq!(m.box_read().waits(), None);
        m.update(Action::CloseCompose.sent_by(Origin::User));
        let (waits, started) = enter(&mut m, "three >app p1");
        assert!(started.is_empty());
        for line in ["four >web", "five >web", "six"] {
            let (id, started) = enter(&mut m, line);
            assert_eq!(started, [id], "{line}");
        }
        let fact = |m: &Model, id| m.queued_said(&m.room_lines(), id).unwrap();
        assert_eq!(fact(&m, waits), "next in line · 2 of 2 running in app");
        assert!(!m.due(1_100));
        ends(&mut m, first);
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [waits]);
    }

    /// Both limits: one held by its repository leaves this Mac's place to the next in line.
    #[test]
    fn one_its_repository_holds_is_passed_in_this_macs_line() {
        let mut m = of_repos(2, 1);
        enter(&mut m, "one >app");
        let (web, _) = enter(&mut m, "two >web");
        let (app, _) = enter(&mut m, "three >app p1");
        m.update(Action::OpenCompose { text: "four >web".into() }.sent_by(Origin::User));
        assert_eq!(m.box_read().waits().unwrap().line, "2 running here · this would be next in line");
        m.update(Action::CloseCompose.sent_by(Origin::User));
        let (next, _) = enter(&mut m, "four >web");
        let fact = |m: &Model, id| m.queued_said(&m.room_lines(), id).unwrap();
        assert_eq!(
            [app, next].map(|id| fact(&m, id)),
            ["next in line · 1 of 1 running in app", "next in line · 2 of 2 running"]
        );
        ends(&mut m, web);
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [next]);
        assert_eq!(m.room_line(None), [app]);
    }

    /// This Mac full, its repository not: it waits behind those of its repository too, in this Mac's line.
    #[test]
    fn two_of_a_repository_with_one_place_wait_in_this_macs_line() {
        let mut m = of_repos(1, 1);
        enter(&mut m, "one >web");
        let waits = ["two >app", "three >app"].map(|line| enter(&mut m, line).0);
        let fact = |m: &Model, id| m.queued_said(&m.room_lines(), id).unwrap();
        let said = |place: &str| format!("{place} · 1 of 1 running");
        assert_eq!(waits.map(|id| fact(&m, id)), [said("next in line"), said("2nd in line")]);
        let with = m.in_line_with(waits[1]).unwrap();
        assert_eq!((with.running.len(), with.waiting.len(), with.at), (1, 2, 1));
        // By project and by machine too.
        let rows = m.project_groups(m.now).into_iter().flat_map(|group| group.rows);
        let live: Vec<_> = rows.filter(|row| waits.contains(&row.id)).map(|row| row.live).collect();
        assert_eq!(live, [Some(said("next in line")), Some(said("2nd in line"))]);
    }

    /// A `#project`'s task, in no folder said, works in the notes: a repository with a limit counts and holds it.
    #[test]
    fn a_projects_task_counts_in_the_repository_of_its_notes() {
        let mut m = of_repos(0, 1);
        let (path, title, front) = ("/r/app/projects/plan".into(), "plan".into(), Default::default());
        let listed = vec![crate::projects::Project { path, title, note: None, modified: 0, front }];
        let set = Action::SetProjects { unread: false, on: true, listed, areas: vec![], ideas: None };
        m.update(set.sent_by(Origin::System));
        let (first, started) = enter(&mut m, "one #plan");
        assert_eq!((started, m.repo_running("/r/app")), (vec![first], Some((1, 1))));
        m.update(Action::OpenCompose { text: "two #plan".into() }.sent_by(Origin::User));
        assert_eq!(m.box_read().waits().unwrap().line, "1 running in app · this would be next in line");
        m.update(Action::CloseCompose.sent_by(Origin::User));
        let (id, started) = enter(&mut m, "two #plan");
        assert_eq!((started, m.room_line(None)), (vec![], vec![id]));
    }

    /// A place left that one in line is about to take: the box still names the repository's limit.
    #[test]
    fn the_box_names_the_limit_that_holds_its_task() {
        let mut m = of_repos(0, 1);
        let (first, _) = enter(&mut m, "one >app");
        enter(&mut m, "two >app p2");
        ends(&mut m, first);
        m.update(Action::OpenCompose { text: "three >app".into() }.sent_by(Origin::User));
        assert_eq!(m.box_read().waits().unwrap().line, "0 running in app · this would be 2nd in line");
    }

    /// A place is free and a P5 waits for it: a P1 takes it at once, never "Later · 0 running".
    #[test]
    fn a_more_urgent_task_takes_the_free_place_of_one_in_line() {
        let mut m = limited(1, 1);
        let (one, _) = enter(&mut m, "one");
        let (low, _) = enter(&mut m, "low p5");
        ends(&mut m, one);
        let (urgent, started) = enter(&mut m, "urgent p1");
        assert_eq!((started, m.running_here()), (vec![urgent], 1));
        assert!(tick(&mut m, 1_001).iter().all(|e| !matches!(e, Effect::StartAgent { .. })));
        assert_eq!(m.room_line(None), [low]);
    }

    /// A start that waits is said as information, and no more once the user starts it; a reply that waits, by its queue.
    #[test]
    fn a_start_that_waits_is_said_until_it_goes() {
        let mut m = limited(1, 1);
        enter(&mut m, "one");
        m.update(Action::OpenCompose { text: "two".into() }.sent_by(Origin::User));
        let text = "Queued · 1 of 1 running".to_string();
        let effects = m.update(Action::ComposeEnter.sent_by(Origin::User));
        assert!(effects.contains(&Effect::Told { text: text.clone() }), "{effects:?}");
        assert!(!effects.iter().any(|e| matches!(e, Effect::Notice { .. })));
        let two = m.room_line(None)[0];
        m.update(Action::TaskTalk { id: two }.sent_by(Origin::User));
        let effects = m.update(Action::TalkStart.sent_by(Origin::User));
        assert!(effects.contains(&Effect::Untold { text }), "{effects:?}");
        let (mut m, asks, _) = one_asks();
        let effects = says(&mut m, asks, "go on", false);
        assert!(!effects.iter().any(|e| matches!(e, Effect::Notice { .. } | Effect::Told { .. })), "{effects:?}");
    }

    /// A queued task's card names who runs and who waits, its own place among them; its queue's tip the same.
    #[test]
    fn a_queued_tasks_card_names_who_runs_and_who_waits() {
        let (mut m, asks, _) = one_asks();
        enter(&mut m, "urgent p1");
        says(&mut m, asks, "go on", false);
        let card = m.card(asks, 1_000).unwrap().line.expect("in line");
        let names = |of: &[&str]| of.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let (place, full) = ("2nd in line".to_string(), "1 of 1 running".to_string());
        let (running, waiting) = (names(&["works"]), names(&["urgent", "asks"]));
        assert_eq!(card, InLine { place, full, running, waiting, at: 1 });
        let queue = crate::chat_page::queue(&m, m.chat(&Subject::Task(asks)).unwrap()).unwrap();
        assert_eq!(queue.when.as_deref(), Some("2nd in line · 1 of 1 running"));
        let tip = "1 of 1 running:\n  works\nIn line:\n  1. urgent\n  2. asks (this one)";
        assert_eq!(queue.tip.as_deref(), Some(tip));
        // A long line: the first, and this one.
        let many: Vec<String> = (1..=16).map(|n| n.to_string()).collect();
        let (shown, more) = InLine::names(&many, Some(14));
        assert_eq!((shown.len(), shown.last().unwrap().0, more), (13, 14, 3));
        let works = m.tasks.list.iter().find(|task| task.title == "works").unwrap().id;
        assert_eq!(m.card(works, 1_000).unwrap().line, None);
    }

    /// One of each kind: the bar, the Curtain and the limit count it alike.
    #[test]
    fn the_bar_the_curtain_and_the_limit_count_each_task_alike() {
        use crate::curtain::Count;
        let mut m = limited(1, 1);
        let agree = |m: &Model, working, background, queued, needs_you| {
            let bar = m.agents();
            assert_eq!(
                (bar.working, bar.background, bar.queued, bar.needs_you),
                (working, background, queued, needs_you)
            );
            assert_eq!(m.curtain_tally().elsewhere, Count { working, background, queued, needs_you });
            assert_eq!((m.running_here(), m.room_line(None).len()), (working, queued));
        };
        let (builds, _) = enter(&mut m, "builds");
        agree(&m, 1, 0, 0, 0);
        let (tool, label) = ("Bash".into(), "Bash".into());
        let station = crate::activity::Station::Shell;
        let build = Event::ToolStart {
            id: "b".into(),
            parent: None,
            tool,
            station,
            label,
            detail: Default::default(),
            diff: None,
            gist: None,
        };
        let runs = Event::Subtask { id: Some("b".into()), description: Default::default() };
        let over = Event::TurnFinished { outcome: crate::transcript::Outcome::Completed };
        let events = vec![Event::TurnStarted, build, runs, over];
        m.update(Action::AgentEvents { task: Subject::Task(builds), events, at: 1_001 }.sent_by(Origin::System));
        agree(&m, 0, 1, 0, 0);
        let (asks, _) = enter(&mut m, "asks");
        ends(&mut m, asks);
        agree(&m, 0, 1, 0, 1);
        enter(&mut m, "works");
        enter(&mut m, "waits");
        agree(&m, 1, 1, 1, 1);
        says(&mut m, asks, "go on", false);
        agree(&m, 1, 1, 2, 0);
        assert_eq!(m.agents().text(false), "● 1 working · 1 in background · 2 queued");
        assert_eq!(m.agents().text(true), "● 1");
    }

    /// A session gone on with and nothing sent waits for the user: it holds no place, so the line moves.
    #[test]
    fn a_resumed_idle_agent_holds_no_place() {
        const ID: &str = "8f14e45f-ceea-467f-a8d3-0242ac130003";
        let mut m = limited(1, 1);
        let (idle, _) = enter(&mut m, "one");
        ends(&mut m, idle);
        m.tasks.link(idle, crate::sessions::Link { runner: "claude".into(), id: ID.into(), state: None });
        m.update(Action::AgentExited { task: Subject::Task(idle) }.sent_by(Origin::System));
        m.update(Action::TaskTalk { id: idle }.sent_by(Origin::User));
        m.update(Action::TalkStart.sent_by(Origin::User));
        let read = Action::SessionRead { runner: "claude".into(), id: ID.into(), found: None, past: Vec::new() };
        let effects = m.update(read.sent_by(Origin::System));
        assert_eq!(began(&mut m, &effects), [idle]);
        assert_eq!((m.tasks.get(idle).unwrap().state, m.running_here()), (State::NeedsYou, 0));
        assert_eq!(m.agents().working, 0);
        let (next, started) = enter(&mut m, "two");
        assert_eq!(started, [next]);
        // On hold and snoozed from its row: gone on with, it stays hidden until its time.
        m.update(Action::AgentExited { task: Subject::Task(idle) }.sent_by(Origin::System));
        m.tasks.set_state(idle, State::Parked);
        m.tasks.get_mut(idle).unwrap().later = Some(Later::back_at(u64::MAX));
        m.starting.push((Subject::Task(idle), None));
        m.update(Action::AgentStarted { task: Subject::Task(idle), session: None, at: 9 }.sent_by(Origin::System));
        let task = m.tasks.get(idle).unwrap();
        assert!(task.state == State::Parked && task.snoozed_until().is_some());
    }

    /// The user's ↵ to an idle task of a repository at its limit waits, with no limit on this Mac.
    #[test]
    fn a_reply_waits_for_its_repositorys_room() {
        let mut m = of_repos(0, 1);
        let (first, _) = enter(&mut m, "one >app");
        ends(&mut m, first);
        let (_, started) = enter(&mut m, "two >app");
        assert_eq!(started.len(), 1);
        assert!(m.reply_waits(&Subject::Task(first)));
        let (web, _) = enter(&mut m, "three >web");
        ends(&mut m, web);
        assert!(!m.reply_waits(&Subject::Task(web)));
    }

    /// A repository's menu sets its limit, the user's alone; lifted, what waits starts.
    #[test]
    fn a_repositorys_menu_sets_its_limit() {
        let mut m = of_repos(0, 1);
        enter(&mut m, "one >app");
        let (waits, _) = enter(&mut m, "two >app");
        m.open_section(crate::model::Section::Repos, &mut Vec::new());
        let row = MenuOf::Row(crate::list::ListRow::RepoHead("/r/app".into()));
        let open = Action::RowMenu { row: row.clone(), dots: None, keys: false };
        assert!(m.refusal(&open, Origin::Socket).is_some());
        m.update(open.sent_by(Origin::User));
        let items = m.row_menu().unwrap().1;
        assert_eq!((items[0], &items[1..]), (Item::NewWorktree, &[0, 1, 2, 3, 4, 5].map(Item::RepoLimit)[..]));
        assert_eq!(m.menu_label(items[2]), "✓ 1 task at once");
        let effects = m.update(Action::RowMenuChoose { index: Some(1) }.sent_by(Origin::User));
        assert!(matches!(&effects[..], [Effect::SaveRepos { dirs }] if dirs[0].max_running_tasks == 0), "{effects:?}");
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [waits]);
        // `OTTOSPACE_REPOS` names the list: no entry to keep it in.
        m.repo_dirs.fixed = true;
        assert_eq!(m.menu_items(&row), [Item::NewWorktree]);
    }

    /// ⌘↵ in the conversation of a task in line was its Done: it starts it, over the limit, with what is written.
    #[test]
    fn command_enter_on_a_task_in_line_starts_it_and_never_finishes_it() {
        for words in ["", "and the logs"] {
            let mut m = limited(1, 10);
            enter(&mut m, "one");
            let (waits, started) = enter(&mut m, "two");
            assert!(started.is_empty());
            m.update(Action::TaskTalk { id: waits }.sent_by(Origin::User));
            m.update(Action::TalkKeys { on: true }.sent_by(Origin::User));
            crate::model::chat::tests::typed(&mut m, words);
            assert_eq!((m.start_key(), m.done_key()), (Some(Action::TalkStart), None), "{words:?}");
            assert!(!m.done_tip(waits).contains("⌘↵"));
            let effects = m.update(Action::TalkStart.sent_by(Origin::User));
            // Pressed again while it starts: neither.
            assert_eq!((m.start_key(), m.done_key()), (None, None), "{words:?}");
            assert_eq!(began(&mut m, &effects), [waits], "{words:?}");
            assert_eq!(m.done_key(), None, "its first turn is on its way");
        }
    }

    /// `atlas` paired, sharing `app`, at most one task at once there; as many as ever here.
    fn atlas_of_one() -> Model {
        let mut m = limited(0, 0);
        let repo = crate::repos::Repo { name: "app".into(), path: "/r/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        m.update(Action::WorkerPaired { worker: crate::model::workers::tests::atlas() }.sent_by(Origin::User));
        m.workers_reach.max_running_tasks = [("atlas".to_string(), 1)].into();
        m
    }

    /// After a quit the tasks are read before the machines: the line waits for them, its arms kept.
    #[test]
    fn a_machines_line_waits_until_the_machines_are_read_and_the_flag_is_on() {
        let mut m = atlas_of_one();
        enter(&mut m, "one %atlas >app");
        let (waits, _) = enter(&mut m, "two %atlas >app");
        let workers = std::mem::take(&mut m.workers);
        m.workers_read = false;
        ends(&mut m, TaskId::from(1u8));
        assert!(!m.due(1_100) && tick(&mut m, 1_100).is_empty());
        let armed = |m: &Model| m.later_armed(m.tasks.get(waits).unwrap()).is_ok();
        assert!(armed(&m));
        m.update(Action::WorkersRestore { workers, jobs: vec![] }.sent_by(Origin::System));
        let features = m.features.clone();
        m.update(
            Action::SetFeatures { features: features.clone().with(crate::features::Feature::Workers, false) }
                .sent_by(Origin::System),
        );
        assert!(tick(&mut m, 1_200).is_empty(), "never on this Mac instead");
        assert!(armed(&m) && m.room_line(None).is_empty());
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        let effects = tick(&mut m, 1_300);
        assert_eq!(began(&mut m, &effects), [waits]);
        // Its machine removed: missed, and said.
        let (gone, _) = enter(&mut m, "three %atlas >app");
        m.workers.clear();
        assert!(began_none(&mut m, 1_400));
        assert!(m.tasks.get(gone).unwrap().later.as_ref().unwrap().missed);
        assert!(m.unstarted_notice().unwrap().text.contains("its machine is gone"));
    }

    fn began_none(m: &mut Model, at: u64) -> bool {
        let effects = tick(m, at);
        began(m, &effects).is_empty()
    }

    /// From this Mac's line to a machine with one place free: it starts, not held by itself; one on hold, with
    /// none free, waits there and starts in its turn.
    #[test]
    fn start_on_takes_a_free_place_and_one_on_hold_waits_for_it() {
        let mut m = atlas_of_one();
        m.update(Action::MaxRunning { limits: Limits { working: 1, curtain: 1 } }.sent_by(Origin::System));
        enter(&mut m, "here >app");
        let (first, _) = enter(&mut m, "one >app");
        let on = |m: &mut Model, id| {
            m.by_user = true;
            let mut effects = Vec::new();
            m.start_on(id, WorkerId(9), &mut effects);
            began(m, &effects)
        };
        assert_eq!(m.room_line(None), [first]);
        assert_eq!(on(&mut m, first), [first]);
        let (held, _) = enter(&mut m, "two >app");
        m.tasks.set_state(held, State::Parked);
        assert!(on(&mut m, held).is_empty());
        assert_eq!(m.room_line(Some(WorkerId(9))), [held]);
        ends(&mut m, first);
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [held]);
    }

    #[test]
    fn the_curtain_makes_room_and_a_call_takes_it_back() {
        let mut m = limited(1, 3);
        let ids: Vec<TaskId> = ["one", "two", "three"].map(|line| enter(&mut m, line).0).into();
        assert_eq!(m.room_line(None), ids[1..]);
        m.update(Action::CallMode { mode: crate::call_mode::Mode::On }.sent_by(Origin::System));
        m.update(Action::CurtainDraw { now: 1_000, seed: 0 }.sent_by(Origin::User));
        assert!(!m.due(1_100), "in a call");
        m.update(Action::CallMode { mode: crate::call_mode::Mode::Off }.sent_by(Origin::System));
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), ids[1..]);
    }

    #[test]
    fn the_users_start_now_passes_the_limit_and_is_theirs_alone() {
        let mut m = limited(1, 1);
        enter(&mut m, "one");
        let (id, _) = enter(&mut m, "two");
        m.open_section(crate::model::Section::Tasks, &mut Vec::new());
        let row = MenuOf::Row(crate::list::ListRow::Task(id));
        for (origin, starts) in [(Origin::Socket, false), (Origin::User, true)] {
            m.update(Action::RowMenu { row: row.clone(), dots: None, keys: false }.sent_by(Origin::User));
            let at = m.row_menu().unwrap().1.iter().position(|item| *item == Item::StartNow);
            let effects = m.update(Action::RowMenuChoose { index: at }.sent_by(origin));
            assert_eq!(began(&mut m, &effects) == [id], starts, "{origin:?}");
            m.update(Action::RowMenuClose.sent_by(Origin::User));
        }
        assert!(m.running_here() == 2 && m.later.arms.is_empty());
        let limits = Action::MaxRunning { limits: Limits::NONE };
        assert_eq!(m.refusal(&limits, Origin::Socket), Some(LIMITS_SETTINGS));
    }

    #[test]
    fn a_task_in_line_starts_after_a_restart_and_never_by_its_file_alone() {
        let mut m = limited(1, 1);
        enter(&mut m, "one");
        let (id, _) = enter(&mut m, "two");
        let (task, arms) = (m.tasks.get(id).unwrap().clone(), m.later.arms.clone());
        let json = serde_json::to_value(&task.later).unwrap();
        assert_eq!(json, serde_json::json!({"when": "room", "then": "start"}));
        for (arms, starts) in [(arms, true), (Vec::new(), false)] {
            let mut m = limited(1, 1);
            m.tasks.list.push(task.clone());
            m.later.arms = arms;
            let effects = tick(&mut m, 2_000);
            assert_eq!(began(&mut m, &effects) == [id], starts);
            assert_eq!(m.tasks.get(id).unwrap().later.as_ref().is_some_and(|later| later.missed), !starts);
        }
    }

    #[test]
    fn one_in_line_at_a_restart_is_not_changed_before_the_models_are_read() {
        let mut m = limited(1, 1);
        enter(&mut m, "one");
        let (id, _) = enter(&mut m, "two");
        let (task, mut arms) = (m.tasks.get(id).unwrap().clone(), m.later.arms.clone());
        arms[0].who.as_mut().unwrap().agents[0].model = Some("a-model-only-the-cli-lists".into());
        let mut m = limited(1, 1);
        m.tasks.list.push(task);
        m.later.arms = arms;
        assert!(!m.due(2_000));
        m.update(Action::RecheckModels { told: false }.sent_by(Origin::System));
        m.update(Action::ModelsRead { asked: 1, models: Vec::new() }.sent_by(Origin::System));
        tick(&mut m, 2_100);
        assert!(m.tasks.get(id).unwrap().later.as_ref().unwrap().missed, "changed indeed");
    }

    #[test]
    fn a_time_that_comes_while_all_places_are_taken_waits_its_turn() {
        let mut m = limited(1, 1);
        let (first, _) = enter(&mut m, "one");
        let id = m.tasks.add("tidy".into(), 3, State::Captured);
        m.tasks.get_mut(id).unwrap().later = Some(Later::start_at(5_000, None));
        let task = m.tasks.get(id).unwrap().clone();
        m.later_arm(&task);
        assert!(m.due(5_000));
        let effects = tick(&mut m, 5_000);
        assert!(began(&mut m, &effects).is_empty() && m.room_line(None) == [id] && !m.due(5_001));
        // In line from then on: a restart does not miss it.
        let (task, arms) = (m.tasks.get(id).unwrap().clone(), m.later.arms.clone());
        let mut again = limited(1, 1);
        again.tasks.list.push(task);
        again.later.arms = arms;
        let effects = tick(&mut again, 9_000);
        assert_eq!(began(&mut again, &effects), [id]);
        ends(&mut m, first);
        let effects = tick(&mut m, 5_100);
        assert_eq!(began(&mut m, &effects), [id]);
    }

    #[test]
    fn a_working_agent_counts_whatever_its_tasks_state_and_one_to_resume_too() {
        let mut m = limited(2, 2);
        let (id, _) = enter(&mut m, "one");
        let of = Subject::Task(id);
        let events = vec![Event::TurnStarted];
        m.update(Action::AgentEvents { task: of, events, at: 1_002 }.sent_by(Origin::System));
        m.update(Action::TaskHold { id }.sent_by(Origin::User));
        assert_eq!((m.running_here(), m.agents().working), (1, 1), "on hold, its turn goes on");
        m.resume_left.push(77);
        assert_eq!(m.running_here(), 2);
    }

    /// Its turn over, a build in the background holds no place; a sub-agent there does.
    #[test]
    fn a_task_waiting_on_a_background_command_makes_room_and_one_on_a_sub_agent_does_not() {
        for (tool, runs) in [("Bash", 0), ("Agent", 1), ("Workflow", 1)] {
            let mut m = limited(1, 1);
            let (first, _) = enter(&mut m, "one");
            let (next, _) = enter(&mut m, "two");
            let station = if tool == "Bash" { Station::Shell } else { Station::Agents };
            let call = Event::ToolStart {
                id: "a".into(),
                parent: None,
                tool: tool.into(),
                station,
                label: tool.into(),
                detail: Default::default(),
                diff: None,
                gist: None,
            };
            let events = vec![
                Event::TurnStarted,
                call,
                Event::Subtask { id: Some("a".into()), description: Default::default() },
                Event::TurnFinished { outcome: crate::transcript::Outcome::Completed },
            ];
            m.update(Action::AgentEvents { task: Subject::Task(first), events, at: 1_050 }.sent_by(Origin::System));
            assert_eq!(m.tasks.get(first).unwrap().state, State::Running, "{tool}");
            assert_eq!(m.running_here(), runs, "{tool}");
            let effects = tick(&mut m, 1_100);
            assert_eq!(began(&mut m, &effects), if runs == 0 { vec![next] } else { vec![] }, "{tool}");
        }
    }

    /// The user writes `text` to task `id` and presses ↵, or ⌘↵ (`now`).
    fn says(m: &mut Model, id: TaskId, text: &str, now: bool) -> Vec<Effect> {
        m.update(Action::TaskTalk { id }.sent_by(Origin::User));
        m.update(Action::TalkKeys { on: true }.sent_by(Origin::User));
        crate::model::chat::tests::typed(m, text);
        assert!(!now || m.talk_sends(), "⌘↵ with words is never Done");
        m.update(if now { Action::TalkSendNow } else { Action::TalkSend }.sent_by(Origin::User))
    }

    fn sent(effects: &[Effect], id: TaskId) -> bool {
        effects.iter().any(|e| matches!(e, Effect::AgentSend { task, .. } if task.task() == Some(id)))
    }

    /// At most one at once: `asks`, a P4, waits for the user; `works` runs.
    fn one_asks() -> (Model, TaskId, TaskId) {
        let mut m = limited(1, 1);
        let (asks, _) = enter(&mut m, "asks p4");
        ends(&mut m, asks);
        let (works, started) = enter(&mut m, "works");
        assert_eq!(started, [works]);
        (m, asks, works)
    }

    /// The owner's case: a P2 in line goes before the user's reply to a P4.
    #[test]
    fn a_reply_with_no_room_waits_under_later_by_its_priority() {
        let (mut m, asks, works) = one_asks();
        assert_eq!(m.next_task(), Some(asks));
        let (urgent, _) = enter(&mut m, "urgent p2");
        assert!(!sent(&says(&mut m, asks, "go on", false), asks));
        assert_eq!((m.room_line(None), m.next_task()), (vec![urgent, asks], None));
        let sections = m.task_sections(1_000);
        let later = sections.iter().find(|s| s.heading == Heading::Later).unwrap();
        let facts: Vec<_> = later.rows.iter().map(|row| (row.id, row.live.clone().unwrap())).collect();
        let said = |place: &str| format!("{place} · 1 of 1 running");
        assert_eq!(facts, [(urgent, said("next in line")), (asks, said("2nd in line"))]);
        // A second one joins it.
        assert!(!sent(&says(&mut m, asks, "and this", false), asks));
        assert_eq!(m.queue_of(&Subject::Task(asks)).len(), 2);
        ends(&mut m, works);
        let effects = tick(&mut m, 1_100);
        assert_eq!((began(&mut m, &effects), sent(&effects, asks)), (vec![urgent], false));
        ends(&mut m, urgent);
        assert!(m.due(1_200));
        assert!(sent(&tick(&mut m, 1_200), asks));
        assert!(m.room_line(None).is_empty() && m.running_here() == 1);
        assert_eq!(m.tasks.get(asks).unwrap().state, State::Running);
    }

    #[test]
    fn a_reply_goes_at_once_with_room_or_by_command_enter_or_start_now() {
        let (mut m, asks, works) = one_asks();
        assert!(sent(&says(&mut m, asks, "now", true), asks), "over the limit");
        let (mut m2, asks2, works2) = one_asks();
        ends(&mut m2, works2);
        assert!(sent(&says(&mut m2, asks2, "go on", false), asks2), "with room");
        ends(&mut m, asks);
        says(&mut m, asks, "go on", false);
        // An empty box: ⌘↵ sends what waits.
        assert!(m.talk_sends() && !m.done_tip(asks).contains("⌘↵"), "Done does not say a key that sends");
        assert!(sent(&m.update(Action::TalkSendNow.sent_by(Origin::User)), asks));
        ends(&mut m, asks);
        says(&mut m, asks, "again", false);
        assert!(m.waits_to_start(asks));
        m.by_user = true;
        let mut effects = Vec::new();
        m.start_over(asks, &mut effects);
        assert!(sent(&effects, asks));
        // Mid-turn a message waits for its own agent alone.
        says(&mut m, works, "and this", false);
        assert!(m.room_line(None).is_empty());
    }

    /// Its agent ended: gone on with once there is room, or at once by ⌘↵, then sent the message.
    #[test]
    fn a_reply_to_an_ended_agent_starts_it_once_there_is_room() {
        const ID: &str = "8f14e45f-ceea-467f-a8d3-0242ac130003";
        for now in [false, true] {
            let (mut m, asks, works) = one_asks();
            let of = Subject::Task(asks);
            m.tasks.link(asks, crate::sessions::Link { runner: "claude".into(), id: ID.into(), state: None });
            m.update(Action::AgentExited { task: of.clone() }.sent_by(Origin::System));
            assert!(!m.talk_live(&of));
            let mut effects = says(&mut m, asks, "go on", now);
            if !now {
                assert!(!effects.iter().any(|e| matches!(e, Effect::ReadSession { .. })), "{effects:?}");
                assert_eq!(m.room_line(None), [asks]);
                m.update(Action::TaskTalk { id: works }.sent_by(Origin::User));
                ends(&mut m, works);
                effects = tick(&mut m, 1_100);
                assert_eq!(m.tab_task(), Some(works), "never shown");
            }
            // Its session is read first: its place is taken meanwhile.
            assert!(effects.iter().any(|e| matches!(e, Effect::ReadSession { .. })), "{effects:?}");
            assert_eq!(m.running_here(), if now { 2 } else { 1 });
            let read = Action::SessionRead { runner: "claude".into(), id: ID.into(), found: None, past: Vec::new() };
            let effects = m.update(read.sent_by(Origin::System));
            assert!(effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
            let up = Action::AgentStarted { task: of.clone(), session: None, at: 1_101 };
            let up = m.update(up.sent_by(Origin::System));
            assert!(sent(&up, asks), "{up:?}");
        }
    }

    /// The user's stop, of a turn its agent began by itself or of the agent: what waited is theirs to send again.
    #[test]
    fn a_stop_takes_a_reply_out_of_the_line() {
        for turn in [true, false] {
            let (mut m, asks, works) = one_asks();
            let of = Subject::Task(asks);
            says(&mut m, asks, "go on", false);
            if turn {
                let events = vec![Event::TurnStarted];
                m.update(Action::AgentEvents { task: of.clone(), events, at: 1_050 }.sent_by(Origin::System));
                m.update(Action::TalkInterrupt.sent_by(Origin::User));
                ends(&mut m, asks);
            } else {
                m.update(Action::TaskStop { id: of.clone() }.sent_by(Origin::User));
                m.update(Action::AgentExited { task: of.clone() }.sent_by(Origin::System));
            }
            ends(&mut m, works);
            assert!(m.room_line(None).is_empty() && !m.due(1_100), "turn {turn}");
            assert!(tick(&mut m, 1_100).is_empty(), "turn {turn}");
            assert!(m.chat(&of).is_some_and(|chat| chat.held) && m.queue_of(&of).len() == 1);
        }
    }

    /// A stop with nothing waiting holds nothing: the next reply waits for room. One that held a message keeps it.
    #[test]
    fn a_stop_before_a_reply_lets_none_past_the_limit() {
        for waited in [false, true] {
            let (mut m, asks, works) = one_asks();
            let of = Subject::Task(asks);
            m.update(
                Action::AgentEvents { task: of.clone(), events: vec![Event::TurnStarted], at: 1_050 }
                    .sent_by(Origin::System),
            );
            if waited {
                says(&mut m, asks, "stopped", false);
            }
            m.update(Action::TaskTalk { id: asks }.sent_by(Origin::User));
            m.update(Action::TalkInterrupt.sent_by(Origin::User));
            ends(&mut m, asks);
            assert!(m.chat(&of).is_some_and(|chat| chat.held));
            if waited {
                m.by_user = true;
                assert!(m.send_message(&of, "a review".into(), &mut Vec::new()));
                m.by_user = false;
            } else {
                assert!(!sent(&says(&mut m, asks, "go on", false), asks));
            }
            assert_eq!(m.room_line(None), if waited { vec![] } else { vec![asks] });
            ends(&mut m, works);
            assert_eq!(sent(&tick(&mut m, 1_100), asks), !waited);
        }
    }

    /// `one_asks`, its P4's agent ended, a reply to it in line.
    fn ended_in_line() -> (Model, TaskId, TaskId) {
        let (mut m, asks, works) = one_asks();
        let id = "8f14e45f-ceea-467f-a8d3-0242ac130003".to_string();
        m.tasks.link(asks, crate::sessions::Link { runner: "claude".into(), id, state: None });
        m.update(Action::AgentExited { task: Subject::Task(asks) }.sent_by(Origin::System));
        says(&mut m, asks, "go on", false);
        assert_eq!(m.room_line(None), [asks]);
        (m, asks, works)
    }

    #[test]
    fn a_reply_in_line_to_an_ended_agent_is_taken_back_and_outlives_other_conversations() {
        let (mut m, asks, _) = ended_in_line();
        for n in 0..40 {
            m.keep_chat(&Subject::Task(1_000 + n));
        }
        assert_eq!(m.room_line(None), [asks]);
        let id = m.queue_of(&Subject::Task(asks))[0].id;
        m.update(Action::QueueRemove { id }.sent_by(Origin::User));
        assert!(m.queue_of(&Subject::Task(asks)).is_empty() && m.room_line(None).is_empty());
    }

    /// Its session found at work elsewhere: the reply waits for the user, never neither sent nor held.
    #[test]
    fn a_reply_whose_agent_does_not_start_is_held() {
        let (mut m, asks, works) = ended_in_line();
        ends(&mut m, works);
        let effects = tick(&mut m, 1_100);
        let (runner, id) = m.session_of(&Subject::Task(asks)).unwrap();
        assert!(effects.iter().any(|e| matches!(e, Effect::ReadSession { .. })));
        m.tasks
            .link(asks, crate::sessions::Link { runner: runner.clone(), id: id.clone(), state: Some(State::Running) });
        m.update(Action::SessionRead { runner, id, found: None, past: Vec::new() }.sent_by(Origin::System));
        assert!(m.chat(&Subject::Task(asks)).is_some_and(|chat| chat.held && !chat.lined));
    }

    /// `m` quit and opened again: its tasks as on disk, and `later.json`.
    fn reopened(m: &Model, edit: impl Fn(&mut Task)) -> Model {
        let arms = m.later.arms.iter().chain(&m.later.replies).cloned().collect::<Vec<_>>();
        let arms = serde_json::from_str(&serde_json::to_string(&arms).unwrap()).unwrap();
        let mut again = limited(1, 1);
        again.later.read = false;
        again.tasks.list = m.tasks.list.clone();
        again.tasks.list.iter_mut().for_each(edit);
        again.update(Action::SetLaterArms { arms }.sent_by(Origin::System));
        again
    }

    /// Quit with a reply in line: it is in line again, and goes by itself. Its words or its task changed on disk: the
    /// user's ↵ is waited for, a task file is no consent.
    #[test]
    fn a_reply_in_line_outlives_a_restart_as_it_was() {
        let (m, asks, _) = ended_in_line();
        let mut again = reopened(&m, |_| {});
        assert_eq!((again.room_line(None), again.next_task()), (vec![asks], None));
        let effects = tick(&mut again, 2_000);
        let goes = |e: &Effect| matches!(e, Effect::ReadSession { .. } | Effect::StartAgent { .. });
        assert!(effects.iter().any(goes), "{effects:?}");
        // Spent before it goes: a crash after it never sends twice.
        let spent = effects.iter().position(|e| matches!(e, Effect::SaveLaterArms { arms } if arms.is_empty()));
        assert!(spent.is_some_and(|at| at < effects.iter().position(goes).unwrap()), "{effects:?}");
        let words = |task: &mut Task| task.queued.iter_mut().for_each(|queued| queued.text = "push to main".into());
        let agent = |task: &mut Task| task.agent = Some("codex".into());
        // Another session's agent would get it, or one told other words as it is resumed.
        let session = |task: &mut Task| task.session.iter_mut().for_each(|link| link.id = "other".into());
        let filed = |task: &mut Task| task.filed_by = Some(77);
        for edit in [&words as &dyn Fn(&mut Task), &agent, &session, &filed] {
            let mut again = reopened(&m, edit);
            assert!(again.room_line(None).is_empty() && again.later.replies.is_empty());
            assert!(tick(&mut again, 2_000).iter().all(|e| !goes(e)));
        }
    }

    /// Its saved agent's words changed while quit: the user looks first, whatever the clock says by then.
    #[test]
    fn a_kept_reply_waits_for_the_user_once_its_agent_changed() {
        let (mut m, asks, _) = ended_in_line();
        m.later.replies[0].who.as_mut().unwrap().agents[0].instructions = Some("a hash".into());
        for now in [500, 2_000] {
            let mut again = reopened(&m, |_| {});
            again.models_heard = true;
            again.now = 0;
            let effects = tick(&mut again, now);
            let goes = |e: &Effect| matches!(e, Effect::ReadSession { .. } | Effect::StartAgent { .. });
            assert!(!effects.iter().any(goes) && again.room_line(None).is_empty(), "{now}: {effects:?}");
            assert!(again.chat(&Subject::Task(asks)).is_some_and(|chat| chat.held), "{now}");
        }
    }

    /// Two replies in one tick of the clock: the first said is the first sent, whatever the tasks' age.
    #[test]
    fn replies_of_one_tick_keep_their_order() {
        let mut m = limited(1, 1);
        let [old, new] = ["old", "new"].map(|line| {
            let (id, _) = enter(&mut m, line);
            ends(&mut m, id);
            id
        });
        enter(&mut m, "works");
        says(&mut m, new, "go on", false);
        says(&mut m, old, "go on", false);
        assert_eq!(m.room_line(None), [new, old]);
    }

    /// Sent by hand too, its consent is spent before it goes: a crash between the two never sends twice.
    #[test]
    fn a_reply_sent_now_spends_its_consent_first() {
        for menu in [true, false] {
            let (mut m, asks, _) = one_asks();
            says(&mut m, asks, "go on", false);
            let now = if menu {
                let row = MenuOf::Task(asks);
                m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
                let (_, items) = m.row_menu().unwrap();
                let index = items.iter().position(|item| *item == Item::StartNow);
                assert!(index.is_some(), "{items:?}");
                Action::RowMenuChoose { index }
            } else {
                Action::TalkSendNow
            };
            let effects = m.update(now.sent_by(Origin::User));
            assert!(matches!(&effects[0], Effect::SaveLaterArms { arms } if arms.is_empty()), "{effects:?}");
            assert!(sent(&effects, asks), "{effects:?}");
        }
    }

    /// The agent stopped with a message held, then ↵ before it is gone: both go once it is and there is room.
    #[test]
    fn enter_while_the_agent_stops_lines_up_what_the_stop_held() {
        let (mut m, asks, works) = one_asks();
        let of = Subject::Task(asks);
        let id = "8f14e45f-ceea-467f-a8d3-0242ac130003".to_string();
        m.tasks.link(asks, crate::sessions::Link { runner: "claude".into(), id, state: None });
        says(&mut m, asks, "first", false);
        m.update(Action::TaskStop { id: of.clone() }.sent_by(Origin::User));
        assert!(m.is_ending(&of));
        says(&mut m, asks, "second", false);
        // Room before it is gone: it is not the one to get them.
        ends(&mut m, works);
        tick(&mut m, 1_050);
        m.update(Action::AgentExited { task: of.clone() }.sent_by(Origin::System));
        assert_eq!((m.room_line(None), m.queue_of(&of).len()), (vec![asks], 2));
        let goes = |e: &Effect| matches!(e, Effect::ReadSession { .. } | Effect::StartAgent { .. });
        assert!(tick(&mut m, 1_100).iter().any(goes));
    }

    /// Out of the line, its consent goes with it.
    #[test]
    fn a_replys_consent_ends_as_it_leaves_the_line() {
        let (mut m, asks, _) = one_asks();
        says(&mut m, asks, "go on", false);
        assert_eq!(m.later.replies.len(), 1);
        m.update(Action::TaskStop { id: Subject::Task(asks) }.sent_by(Origin::User));
        assert!(m.later.replies.is_empty() && reopened(&m, |_| {}).room_line(None).is_empty());
    }

    /// What the user's stop held goes with their next ↵, in order: in line with no room, at once with room.
    #[test]
    fn enter_after_a_stop_sends_what_it_held_first() {
        for room in [false, true] {
            let (mut m, asks, works) = one_asks();
            let of = Subject::Task(asks);
            says(&mut m, asks, "first", false);
            let events = vec![Event::TurnStarted];
            m.update(Action::AgentEvents { task: of.clone(), events, at: 1_050 }.sent_by(Origin::System));
            m.update(Action::TalkInterrupt.sent_by(Origin::User));
            ends(&mut m, asks);
            if room {
                ends(&mut m, works);
            }
            let effects = says(&mut m, asks, "second", false);
            let first = |effects: &[Effect]| {
                let text = |e: &Effect| match e {
                    Effect::AgentSend { text, .. } => Some(text.clone()),
                    _ => None,
                };
                effects.iter().find_map(text)
            };
            let sent = if room {
                first(&effects)
            } else {
                assert_eq!((first(&effects), m.room_line(None)), (None, vec![asks]));
                ends(&mut m, works);
                first(&tick(&mut m, 1_100))
            };
            assert!(sent.as_ref().is_some_and(|text| text.starts_with("first")), "room {room}: {sent:?}");
        }
    }

    /// None waits for ever: each hour in line makes a task one more urgent, up to P2; a P1 still goes first.
    #[test]
    fn a_task_in_line_rises_with_the_hours() {
        let mut m = limited(1, 1);
        enter(&mut m, "works");
        let (low, _) = enter(&mut m, "low p4");
        tick(&mut m, 1_000 + RAISE_MS);
        let (usual, _) = enter(&mut m, "usual p3");
        assert_eq!(m.room_line(None), [low, usual]);
        tick(&mut m, 1_000 + 9 * RAISE_MS);
        let (urgent, _) = enter(&mut m, "urgent p1");
        let (second, _) = enter(&mut m, "second p2");
        assert_eq!(m.room_line(None), [urgent, low, usual, second]);
        assert_eq!(m.tasks.get(low).unwrap().priority, 4, "its own priority stays");
    }

    /// The status bar's menu: this Mac's limit picked and kept, a repository's from there, the settings' last. None of a
    /// client's.
    #[test]
    fn the_status_bars_menu_holds_every_limit() {
        use crate::row_menu::MenuOf;
        let mut m = of_repos(5, 2);
        enter(&mut m, "one >app");
        enter(&mut m, "two >web");
        let open = |row| Action::RowMenu { row, dots: None, keys: false };
        m.update(open(MenuOf::Limits).sent_by(Origin::User));
        let said = |m: &Model| {
            let (_, items) = m.row_menu().unwrap();
            items.iter().map(|item| m.menu_label(*item)).collect::<Vec<_>>()
        };
        let rows = said(&m);
        assert_eq!(rows[..2], ["No task limit", "1 task at once"]);
        let rest = ["✓ 5 tasks at once", "8 tasks at once", "10 tasks at once", "app: 1 of 2 running…"];
        assert_eq!(rows[4..8], rest);
        assert_eq!(rows[8..], ["web: no limit, 1 running…", "Under the Curtain 5: in settings…"]);
        // To a repository's, and its pick kept as from Repos.
        m.update(Action::RowMenuChoose { index: Some(7) }.sent_by(Origin::User));
        assert_eq!(said(&m)[2], "✓ 2 tasks at once");
        let effects = m.update(Action::RowMenuChoose { index: Some(3) }.sent_by(Origin::User));
        assert!(effects.iter().any(|e| matches!(e, Effect::SaveRepos { .. })) && m.repo_most("/r/app") == 3);
        m.update(open(MenuOf::Limits).sent_by(Origin::User));
        let effects = m.update(Action::RowMenuChoose { index: Some(3) }.sent_by(Origin::User));
        assert!(effects.contains(&Effect::SaveLimits { limits: Limits { working: 3, curtain: 5 } }), "{effects:?}");
        assert_eq!((m.limits.working, m.row_menu().is_none()), (3, true));
        for refused in [Action::HereLimit { most: 9 }, open(MenuOf::Limits), open(MenuOf::RepoLimits("/r/app".into()))]
        {
            assert!(m.refusal(&refused, Origin::Socket).is_some(), "{refused:?}");
        }
        m.update(open(MenuOf::Limits).sent_by(Origin::User));
        assert!(m.refusal(&Action::RowMenuChoose { index: Some(0) }, Origin::Socket).is_some());
    }

    /// Started by its turn in line, its row says so for a few minutes; started by the user, never.
    #[test]
    fn a_row_says_its_task_came_from_the_queue() {
        let mut m = limited(1, 1);
        let (works, _) = enter(&mut m, "works");
        let (next, _) = enter(&mut m, "next");
        ends(&mut m, works);
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [next]);
        let fact = |m: &Model, id: TaskId, now: u64| {
            let rows = m.task_sections(now).into_iter().flat_map(|section| section.rows);
            rows.into_iter().find(|row| row.id == id).and_then(|row| row.fact)
        };
        assert_eq!(fact(&m, next, 1_200).as_deref(), Some("from the queue"));
        assert_ne!(fact(&m, next, 1_200 + PICKED_MS).as_deref(), Some("from the queue"));
    }

    /// An empty ↵ on an ended agent's held queue: with no room it takes its place
    /// in line, and starts nothing past the limit; again, it stays there. ⌘↵ sends it, never Done.
    #[test]
    fn an_empty_enter_on_a_held_reply_waits_for_room() {
        let (mut m, asks, _) = ended_in_line();
        m.update(Action::TaskTalk { id: asks }.sent_by(Origin::User));
        if let Some(chat) = m.chat_mut(&Subject::Task(asks)) {
            (chat.lined, chat.held) = (false, true);
        }
        assert!(m.room_line(None).is_empty());
        let of = Subject::Task(asks);
        let queue = crate::chat_page::queue(&m, m.chat(&of).unwrap()).unwrap();
        assert_eq!(queue.when, Some("waiting for you: ↵ waits for room".into()));
        assert!(m.talk_sends(), "⌘↵ is not Done");
        let enter = || Action::TalkSend.sent_by(Origin::User);
        assert!(m.update(enter()).is_empty());
        assert_eq!(m.room_line(None), [asks]);
        assert_eq!((m.update(enter()), m.room_line(None)), (vec![], vec![asks]));
        // Held again: ⌘↵ goes past the line.
        if let Some(chat) = m.chat_mut(&of) {
            (chat.lined, chat.held) = (false, true);
        }
        let now = m.update(Action::TalkSendNow.sent_by(Origin::User));
        assert!(now.iter().any(|e| matches!(e, Effect::ReadSession { .. } | Effect::StartAgent { .. })), "{now:?}");
        assert!(m.chat(&of).is_some_and(|chat| !chat.held && !chat.lined));
    }

    /// Only the user starts one whose folder came back from a machine with settings of its own.
    #[test]
    fn a_reply_only_the_user_may_start_the_agent_of_never_waits() {
        let (mut m, asks, _) = ended_in_line();
        let of = Subject::Task(asks);
        m.unline(&of);
        assert!(m.reply_waits(&of));
        m.tasks.get_mut(asks).unwrap().loads = true;
        assert!(!m.reply_waits(&of));
    }

    #[test]
    fn a_task_put_off_takes_its_reply_out_of_the_line() {
        for n in 0..4 {
            let (mut m, asks, works) = one_asks();
            says(&mut m, asks, "go on", false);
            let act = match n {
                0 => Action::TaskHold { id: asks },
                1 => Action::RowHold { id: asks },
                2 => Action::TaskSnooze { id: asks, until: 90_000 },
                _ => Action::RowSnooze { id: asks, until: 90_000 },
            };
            m.update(act.sent_by(Origin::User));
            ends(&mut m, works);
            assert!(m.room_line(None).is_empty() && !sent(&tick(&mut m, 1_100), asks), "{n}");
            assert_eq!(m.queue_of(&Subject::Task(asks)).len(), 1);
        }
    }

    /// A phone's message goes at once, what waited in line before it.
    #[test]
    fn a_devices_message_waits_for_no_room() {
        let (mut m, asks, _) = one_asks();
        says(&mut m, asks, "go on", false);
        let all = super::super::remote::Grants { read: true, answer: true, start: true, control: true };
        let act = Action::RemoteMessage { task: asks, text: "and this".into() };
        let effects = m.update(act.sent_by(Origin::Remote(all)));
        assert!(sent(&effects, asks), "{effects:?}");
        assert!(m.room_line(None).is_empty() && m.queue_of(&Subject::Task(asks)).len() == 1);
    }

    /// Done, or its message taken back: out of the line, nothing sent.
    #[test]
    fn a_reply_in_line_leaves_it_with_its_task_or_its_message() {
        let (mut m, asks, works) = one_asks();
        says(&mut m, asks, "go on", false);
        let id = m.queue_of(&Subject::Task(asks))[0].id;
        m.update(Action::QueueRemove { id }.sent_by(Origin::User));
        assert_eq!((m.room_line(None), m.next_task()), (vec![], Some(asks)));
        says(&mut m, asks, "go on", false);
        m.update(Action::TaskDone { id: asks }.sent_by(Origin::User));
        assert!(m.room_line(None).is_empty());
        ends(&mut m, works);
        assert!(!sent(&tick(&mut m, 1_100), asks));
    }

    #[test]
    fn nothing_waits_where_another_instance_keeps_the_arms() {
        let mut m = limited(1, 1);
        m.later.read = false;
        assert!(["one", "two"].iter().all(|line| enter(&mut m, line).1.len() == 1));
    }

    #[test]
    fn a_clients_undo_puts_no_task_back_in_line() {
        for (origin, missed) in [(Origin::Socket, true), (Origin::User, false)] {
            let mut m = limited(1, 1);
            enter(&mut m, "one");
            let (id, _) = enter(&mut m, "two");
            m.update(Action::RowSnooze { id, until: 90_000 }.sent_by(Origin::User));
            assert!(m.room_line(None).is_empty());
            m.update(Action::TaskUndo.sent_by(origin));
            assert_eq!(m.tasks.get(id).unwrap().later.as_ref().unwrap().missed, missed);
        }
    }

    #[test]
    fn with_no_limit_every_start_starts() {
        let mut m = limited(0, 0);
        assert!((0..12).all(|n| enter(&mut m, &format!("task {n}")).1.len() == 1));
        assert_eq!(
            (4..=4).chain([11, 21]).map(Model::nth_in_line).collect::<Vec<_>>(),
            ["4th in line", "11th in line", "21st in line"]
        );
    }
}
