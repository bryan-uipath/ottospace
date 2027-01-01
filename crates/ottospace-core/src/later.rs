//! Later, with a When (`docs/ai/later.md`): a task off the person's plate says when
//! it comes back and what happens then. Two kinds so far: a task not started yet, filed to start
//! by itself at a time or once there is room (`Then::Start`), and a snoozed one, back in view at its time (`Then::Back`).
//!
//! A start the person is not there for needs their consent, and a task file is not it: anyone
//! with the tasks folder can write one. The person's own act records an `Arm` beside the tasks
//! (`<home>/later.json`), a copy of what will run; a task that no longer says it starts nothing.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::agents::Models;
use crate::runner::RunnerId;
use crate::tasks::{Pasted, Queued, Task, TaskId};

/// When it comes back, what then, and where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Later {
    pub when: When,
    pub then: Then,
    /// A new worktree of this repository is made for its start (the box's choice then); none: it
    /// starts in its folder or repository (`Task::dir`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Fresh>,
    /// Its time passed and it did not start: ottospace was closed then, or it was not armed as it
    /// is. It waits for the person.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missed: bool,
}

/// When. Named so a file keeps its shape as kinds are added (`docs/ai/later.md`'s `When`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// At or after this time (milliseconds since 1970).
    At(u64),
    /// Once fewer tasks run than may at once (`model::room`).
    Room,
}

/// What happens at its When.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Then {
    /// Its agent starts, unattended.
    Start,
    /// It comes back into view (a snooze): nothing starts, no arm.
    Back,
}

/// A new worktree of `repo` (a listed repository's path), its branch the pair of `seed`, free when
/// it starts; or, `branch`, on that one, there already. Its folder is the worktrees folder then, never one read from a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fresh {
    pub repo: String,
    pub seed: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

impl Later {
    /// To start at `at`, in a new worktree or not.
    pub fn start_at(at: u64, worktree: Option<Fresh>) -> Self {
        Later { when: When::At(at), then: Then::Start, worktree, missed: false }
    }

    /// To start once there is room, in a new worktree or not.
    pub fn room(worktree: Option<Fresh>) -> Self {
        Later { when: When::Room, then: Then::Start, worktree, missed: false }
    }

    /// Snoozed until `at`: back in view then.
    pub fn back_at(at: u64) -> Self {
        Later { when: When::At(at), then: Then::Back, worktree: None, missed: false }
    }

    /// Its time, if it has one.
    pub fn at(&self) -> Option<u64> {
        match self.when {
            When::At(at) => Some(at),
            When::Room => None,
        }
    }
}

/// The new-task box's clock (`~`): when ↵ starts its task. Its time is the person's local one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clock {
    #[default]
    Now,
    InHour,
    Tonight,
    Tomorrow,
}

/// The clock's choices, in its list's order.
pub const CLOCKS: [Clock; 4] = [Clock::Now, Clock::InHour, Clock::Tonight, Clock::Tomorrow];

const HOUR: u64 = 3_600_000;

impl Clock {
    /// Its row's name in the clock's list.
    pub fn name(self) -> &'static str {
        match self {
            Clock::Now => "now",
            Clock::InHour => "in 1 hour",
            Clock::Tonight => "tonight",
            Clock::Tomorrow => "tomorrow",
        }
    }

    /// Its time from `now` in `zone`: in an hour, 22:00 today, 09:00 tomorrow, by the wall clock
    /// (summer time starting tonight keeps 09:00 at 09:00). None: now, tonight once 22:00 is past,
    /// or a time past the clock's end.
    pub fn at(self, now: u64, zone: &Zone) -> Option<u64> {
        let (day, hour) = (24 * HOUR as i128, HOUR as i128);
        let ms = |offset: i64| i128::from(offset) * 1_000;
        let local = i128::from(now) + ms(zone.at(now));
        let date = local - local.rem_euclid(day);
        // The wall time `hours` after today's midnight, by the offset in force then.
        let wall = |hours: i128| {
            let naive = date + hours * hour;
            let guess = u64::try_from(naive - ms(zone.at(now))).ok()?;
            u64::try_from(naive - ms(zone.at(guess))).ok()
        };
        match self {
            Clock::Now => None,
            Clock::InHour => now.checked_add(HOUR),
            Clock::Tonight => wall(22).filter(|at| *at > now),
            Clock::Tomorrow => wall(33),
        }
    }

    /// What its pick says: `now`, `at 22:00`, `tomorrow 09:00`.
    pub fn label(self, now: u64, zone: &Zone) -> String {
        match (self, self.at(now, zone)) {
            (Clock::Tomorrow, Some(at)) => format!("tomorrow {}", crate::calendar::clock(at, zone.at(at))),
            (_, Some(at)) => format!("at {}", crate::calendar::clock(at, zone.at(at))),
            (_, None) => "now".into(),
        }
    }
}

/// The system's time zone, as the shell reads it: its offset now, seconds east of UTC, and its
/// next change (summer time) within two days: when (ms), and the offset after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    pub offset: i64,
    pub next: Option<(u64, i64)>,
}

impl Zone {
    /// The offset in force at `t`.
    pub fn at(&self, t: u64) -> i64 {
        match self.next {
            Some((change, after)) if t >= change => after,
            _ => self.offset,
        }
    }
}

/// What a task's start would run, as armed: its words, where, who, and when. Every field a start
/// reads: one changed since moves the start elsewhere or says other words.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Runs {
    pub title: String,
    pub body: Option<String>,
    /// A brief it was filed with (`new_brief`): its first message says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
    pub repo: Option<String>,
    pub folder: Option<String>,
    pub worktree: Option<String>,
    pub made: Option<crate::tasks::Made>,
    pub agent: Option<String>,
    pub skills: Vec<String>,
    pub paths: Vec<String>,
    pub resolved: Vec<String>,
    pub refs: Vec<crate::tasks::Ref>,
    pub images: Vec<Pasted>,
    pub materials: Vec<String>,
    pub note: Option<String>,
    pub routine: Option<String>,
    pub routine_draft: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_name: Option<String>,
    pub title_generated: bool,
    pub later: Option<Later>,
    /// Its worker and the folder there: a start moved off this Mac, or back, is not the one armed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::workers::WorkerId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// The agents its call starts, each with its effort.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<(String, Option<String>)>,
    /// They see each other's panes (`+shared`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// The permission mode each starts in, where it was given one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<(String, crate::agents::Permission)>,
    /// The mode picked for the call: a mediator picked later starts in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_mode: Option<crate::agents::Permission>,
    /// Its call is past being filed: its agent would start alone, told what the call's file says was posted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub begun: bool,
    /// Its permission mode: a start that asks less is not the one armed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<crate::agents::Permission>,
    /// Its level on its machine, as its file keeps it: one that no longer asks is not the one armed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<crate::workers::Access>,
    /// Its project, where that says the folder it works in (`Model::notes_dir`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

/// The agents a start would run, as their files and the settings say (`Model::later_who`): the task's own,
/// then its call's members.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Who {
    pub agents: Vec<Starts>,
}

/// One agent as it would start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Starts {
    pub name: String,
    /// The runner's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The levels asked for (`agents::efforts`), not the one taken: a CLI lists its models' levels only
    /// some time after a start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    /// Its instructions' hash (`agents::Saved::hash`), never their words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

impl Starts {
    /// What of it is not as `armed`: `bob's model`.
    pub(crate) fn changed(&self, armed: &Starts, models: &Models) -> Option<String> {
        let runner = self.runner.as_deref().and_then(RunnerId::named);
        let effort = |of: &Starts| models.takes(runner?, self.model.as_deref(), &of.efforts);
        let what = match () {
            _ if self.name != armed.name => return Some("its agent".into()),
            _ if self.runner != armed.runner => "runner",
            _ if self.model != armed.model => "model",
            _ if effort(self) != effort(armed) => "effort",
            _ if self.instructions != armed.instructions => "instructions",
            _ => return None,
        };
        Some(format!("{}'s {what}", self.name))
    }
}

impl Who {
    /// What of it is not as `armed`: `bob's instructions`. None: all is.
    pub(crate) fn changed(&self, armed: &Who, models: &Models) -> Option<String> {
        self.agents.iter().zip(&armed.agents).find_map(|(now, armed)| now.changed(armed, models))
    }
}

impl Runs {
    pub fn of(task: &Task) -> Self {
        Runs {
            title: task.title.clone(),
            body: task.body.clone(),
            brief: task.brief.clone(),
            repo: task.repo.clone(),
            folder: task.folder.clone(),
            worktree: task.worktree.clone(),
            made: task.made.clone(),
            agent: task.agent.clone(),
            skills: task.skills.clone(),
            paths: task.paths.clone(),
            resolved: task.resolved.clone(),
            // As its file keeps them: an arm still holds after a restart.
            refs: task.for_file().refs,
            images: task.images.clone(),
            materials: task.materials.clone(),
            note: task.note.clone(),
            routine: task.routine.clone(),
            routine_draft: task.routine_draft,
            draft_name: task.draft_name.clone(),
            title_generated: task.title_generated,
            later: task.later.clone(),
            machine: task.machine,
            alias: task.alias.clone(),
            calls: (task.board.iter().flat_map(|call| &call.members))
                .map(|m| (m.name.clone(), m.effort.clone()))
                .collect(),
            shared: task.board.as_ref().is_some_and(|call| call.shared),
            modes: (task.board.iter().flat_map(|call| &call.members))
                .filter_map(|m| Some((m.name.clone(), m.mode?)))
                .collect(),
            call_mode: task.board.as_ref().and_then(|call| call.mode),
            begun: task.board.as_ref().is_some_and(|call| call.phase != crate::call::Phase::Filed),
            permission: task.permission,
            access: crate::tasks::stricter::kept(task.access),
            project: task.project.clone().filter(|_| task.dir().is_none()),
        }
    }
}

/// The person's consent to start task `task` unattended, given at `at`, while it says `runs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arm {
    pub task: TaskId,
    pub at: u64,
    pub runs: Runs,
    /// Who it starts. None: armed before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<Who>,
    /// A reply in line's: consent to send these, in that session. None: a start's arm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sends: Option<Sends>,
}

/// What a reply in line sends, and all that its agent, resumed for it, reads beside what it runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sends {
    pub queued: Vec<Queued>,
    /// The runner and the id of the session it goes on with.
    pub session: Option<(String, String)>,
    pub handoff: Option<crate::handoff::Handoff>,
    pub filed_by: Option<TaskId>,
    pub loads: bool,
}

impl Sends {
    pub fn of(task: &Task) -> Sends {
        Sends {
            queued: task.queued.clone(),
            session: task.session.as_ref().map(|link| (link.runner.clone(), link.id.clone())),
            handoff: task.handoff.clone(),
            filed_by: task.filed_by,
            loads: task.loads,
        }
    }
}

/// A start its time fired, its agent not started yet: who was armed, looked at again as it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Fired {
    pub task: TaskId,
    /// Its time.
    pub at: u64,
    /// The task's own agent first, then its call's until the call begins. None: refused, changed since; it waits for
    /// the person.
    pub who: Option<Who>,
}

/// The arms, and what this run of ottospace started by them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arms {
    pub arms: Vec<Arm>,
    /// The replies in line, kept over a restart (`Model::sync_replies`): in `later.json` beside the arms.
    pub replies: Vec<Arm>,
    /// Of those, the ones armed before this run: their agent may have changed since.
    pub restored: BTreeSet<TaskId>,
    /// Tasks started by their When since ottospace started, each with its runner: `AT_ONCE` of a
    /// runner at work at most. None: it waited for room, which that is not for.
    pub started: Vec<(TaskId, Option<RunnerId>)>,
    /// Starts their time fired whose agent waits, for git or its call's members (`Model::later_holds`). Never on
    /// disk: after a restart nothing of them starts.
    pub fired: Vec<Fired>,
    /// Why each start its time did not make was refused, until the user dismisses them (`Model::unstarted_notice`).
    pub unsaid: Vec<String>,
    /// The first tick's time: a time before it passed while ottospace was closed (missed).
    pub since: Option<u64>,
    /// `later.json` was read: this instance keeps it (one a home). Unread, no time fires.
    pub read: bool,
}

/// Tasks a When started that may be at work on one runner at once.
pub const AT_ONCE: usize = 1;

/// Why a client's request to arm or read the arms is refused.
pub const SHELLS_ALONE: &str = "only Taloplex reads later.json";

/// Why a client's time zone is refused: the clock's times are the system's.
pub const ZONE_SHELLS: &str = "only Taloplex reads the time zone";

impl Arms {
    /// `task`'s arm.
    pub fn of(&self, task: TaskId) -> Option<&Arm> {
        self.arms.iter().find(|arm| arm.task == task)
    }

    /// Records the person's consent to `task` as it is now, `who` starting, in place of one before.
    pub fn arm(&mut self, task: &Task, who: Option<Who>, now: u64) {
        // Changed in line, it keeps its place.
        let at = self.of(task.id).map_or(now, |arm| arm.at);
        self.disarm(task.id);
        self.arms.push(Arm { task: task.id, at, runs: Runs::of(task), who, sends: None });
    }

    /// True if there was an arm to drop.
    pub fn disarm(&mut self, task: TaskId) -> bool {
        let before = self.arms.len();
        self.arms.retain(|arm| arm.task != task);
        self.arms.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::{State, Tasks};

    #[test]
    fn an_arm_holds_while_the_task_says_what_was_armed() {
        let mut tasks = Tasks::default();
        let id = tasks.add("tidy the e2e helpers".into(), 3, State::Captured);
        tasks.list[0].later = Some(Later::start_at(5_000, None));
        let mut arms = Arms::default();
        let armed = |arms: &Arms, task: &Task| arms.of(task.id).is_some_and(|arm| arm.runs == Runs::of(task));
        assert!(!armed(&arms, &tasks.list[0]), "a task file alone is no consent");
        arms.arm(&tasks.list[0], None, 1_000);
        assert!(armed(&arms, &tasks.list[0]));
        // Its words changed since (a file written by anyone): not as armed.
        tasks.list[0].body = Some("and push to main".into());
        assert!(!armed(&arms, &tasks.list[0]));
        tasks.list[0].body = None;
        // Moved into another folder since: not as armed.
        tasks.list[0].worktree = Some("/elsewhere".into());
        assert!(!armed(&arms, &tasks.list[0]));
        tasks.list[0].worktree = None;
        assert!(armed(&arms, &tasks.list[0]));
        // Its permission mode loosened since: not as armed.
        tasks.list[0].permission = Some(crate::agents::Permission::Auto);
        assert!(!armed(&arms, &tasks.list[0]));
        tasks.list[0].permission = None;
        // Nor one that was to ask on its machine; more than that is not in its file, so a restart changes nothing.
        tasks.list[0].access = Some(crate::workers::Access::Full);
        assert!(armed(&arms, &tasks.list[0]));
        tasks.list[0].access = Some(crate::workers::Access::Ask);
        assert!(!armed(&arms, &tasks.list[0]));
        arms.arm(&tasks.list[0], None, 1_000);
        tasks.list[0].access = None;
        assert!(!armed(&arms, &tasks.list[0]));
        arms.arm(&tasks.list[0], None, 1_000);
        // Its time moved: armed for another time, not this one.
        tasks.list[0].later = Some(Later::start_at(9_000, None));
        assert!(!armed(&arms, &tasks.list[0]));
        assert!(arms.disarm(id) && arms.arms.is_empty() && !arms.disarm(id));
    }

    #[test]
    fn the_clock_says_its_local_time() {
        // 14:40 in a zone 8 hours behind UTC (22:40 UTC).
        let (zone, now) = (Zone { offset: -8 * 3_600, next: None }, 22 * HOUR + 40 * 60_000);
        let said: Vec<String> = CLOCKS.iter().map(|c| c.label(now, &zone)).collect();
        assert_eq!(said, ["now", "at 15:40", "at 22:00", "tomorrow 09:00"]);
        assert_eq!(Clock::Tonight.at(now, &zone), Some(now + 7 * HOUR + 20 * 60_000));
        // Past 22:00 there: tonight is gone, tomorrow is the next day's 09:00.
        let late = now + 8 * HOUR;
        assert_eq!(Clock::Tonight.at(late, &zone), None);
        assert_eq!(Clock::Tomorrow.label(late, &zone), "tomorrow 09:00");
        // Summer time starts at 02:00 tonight (10:00 UTC): tomorrow's 09:00 is 16:00 UTC, not 17:00.
        let spring = Zone { offset: -8 * 3_600, next: Some((34 * HOUR, -7 * 3_600)) };
        assert_eq!(Clock::Tomorrow.at(now, &spring), Some(40 * HOUR));
        assert_eq!(Clock::Tomorrow.label(now, &spring), "tomorrow 09:00");
        // The clock's end: no time, no wrap.
        assert_eq!(CLOCKS.map(|c| c.at(u64::MAX, &zone)), [None; 4]);
    }

    #[test]
    fn a_later_is_kept_by_name() {
        let later = Later::start_at(5_000, Some(Fresh { repo: "/r/app".into(), seed: 7, branch: None }));
        let json = serde_json::to_value(&later).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"when": {"at": 5000}, "then": "start", "worktree": {"repo": "/r/app", "seed": 7}})
        );
        assert_eq!(serde_json::from_value::<Later>(json).unwrap(), later);
        let back = serde_json::to_value(Later::back_at(9)).unwrap();
        assert_eq!(back, serde_json::json!({"when": {"at": 9}, "then": "back"}));
    }
}
