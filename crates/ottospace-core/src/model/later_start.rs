//! A task filed to start at a time starts then, by ottospace's clock: see
//! `crate::later` and `docs/ai/later.md` (Waking).

use std::collections::BTreeMap;

use super::room::{Places, waits_for_room};
use super::{Effect, Model, Subject};
use crate::agents;
use crate::call::Phase;
use crate::capture::plain;
use crate::features::Feature;
use crate::later::{AT_ONCE, Fired, Later, Runs, Starts, Then, When, Who};
use crate::notice::{Kind, Notice};
use crate::runner::RunnerId;
use crate::tasks::{Task, TaskId};
use crate::workers::WorkerId;

/// What a due task's time does now.
#[derive(Clone, Debug, PartialEq)]
enum Due {
    /// Armed as it is, its runner free or there is room: it starts.
    Start(RunnerId),
    /// Its time came with no room: it waits in line from here on (`room_line`), a restart too.
    Line,
    /// There is room for the user's reply in line: it is sent.
    Reply,
    /// Passed while ottospace was closed, or not to start as it was armed, said if why is known (`bob's model
    /// changed since you set its time`): it waits for the person.
    Missed(Option<String>),
}

impl Model {
    /// The person's ↵ with a time on the clock: task `id` starts by itself then, armed as it is
    /// now. Theirs alone.
    pub(crate) fn later_file(&mut self, id: TaskId, later: Later, effects: &mut Vec<Effect>) {
        if self.by_user {
            self.later_set(id, later, effects);
        }
    }

    /// `later_file`, for a start the user asked for in words too (`ask_filed`).
    pub(super) fn later_set(&mut self, id: TaskId, later: Later, effects: &mut Vec<Effect>) {
        let default = self.filed_tag(self.default_agent().to_string());
        let Some(task) = self.tasks.get_mut(id) else { return };
        task.later = Some(later);
        // Who runs it is said now: a default changed before its time does not change it.
        task.agent.get_or_insert(default);
        let task = task.clone();
        self.later_arm(&task);
        effects.push(self.save_later());
    }

    /// The user's Undo. A time to start it puts back that has passed meanwhile is missed: never
    /// a start late, unasked.
    pub(crate) fn later_undo(&mut self) {
        let Some(id) = self.tasks.undo() else { return };
        let now = self.now;
        let task = self.tasks.get_mut(id);
        // One for room put back by a client: it may start at once, so only the user's Undo does that.
        let asked = self.by_user;
        let passed = |later: &&mut Later| later.then == Then::Start && later.at().map_or(!asked, |at| at <= now);
        if let Some(later) = task.and_then(|task| task.later.as_mut()).filter(passed) {
            later.missed = true;
        }
    }

    /// Task `id`'s time is taken back: the person started it. Its arm goes; a snooze stays.
    pub(crate) fn later_drop(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if let Some(task) = self.tasks.get_mut(id) {
            task.later = task.later.take().filter(|later| later.then == Then::Back);
        }
        self.later.fired.retain(|fired| fired.task != id);
        if self.later.disarm(id) {
            effects.push(self.save_later());
        }
    }

    /// Who `task`'s start would run now, as their files and the settings say.
    pub(crate) fn later_who(&self, task: &Task) -> Who {
        let picked = self.effort_asked(task, task.effort.as_deref());
        let own = Starts {
            name: task.who().unwrap_or(self.default_agent()).to_string(),
            ..self.later_agent(self.starts_as(task), task.persona.as_deref(), picked.as_deref())
        };
        let members = task.board.iter().flat_map(|call| &call.members);
        let members = members.map(|member| self.later_agent(&member.name, None, member.effort.as_deref()));
        Who { agents: std::iter::once(own).chain(members).collect() }
    }

    /// `name`'s agent as `agent_start` would start it, with `persona`'s instructions if it has none of its own.
    pub(super) fn later_agent(&self, name: &str, persona: Option<&str>, picked: Option<&str>) -> Starts {
        let (default, models, saved) = (self.default_agent(), &self.models, &self.saved_agents);
        let launch = agents::launch(Some(name), default, models, saved, String::new());
        let instructed = |name| agents::instructed(name, models, saved);
        let (agent, worker) = (self.agent(name), self.agent(default));
        Starts {
            name: name.to_string(),
            runner: launch.as_ref().map(|launch| launch.runner.name().to_string()),
            model: launch.and_then(|launch| launch.model),
            efforts: agents::efforts(&agent, picked, &worker, self.default_effort.as_deref()),
            instructions: instructed(name).or_else(|| persona.and_then(instructed)).map(|saved| saved.hash.clone()),
        }
    }

    /// What of `task`'s start is not as `who` was armed. A start takes no handoff: one never started had none.
    fn who_changed(&self, task: &Task, who: &Who) -> Option<String> {
        let handed = || task.handoff.is_some().then(|| "its handoff".to_string());
        self.later_who(task).changed(who, &self.models).or_else(handed)
    }

    /// `task`'s start would run what was armed; else what of it changed since, or (None) it has no arm.
    pub(crate) fn later_armed(&self, task: &Task) -> Result<(), Option<String>> {
        let arm = self.later.of(task.id).ok_or(None)?;
        if arm.runs != Runs::of(task) {
            return Err(Some("the task".into()));
        }
        arm.who.as_ref().and_then(|who| self.who_changed(task, who)).map_or(Ok(()), |what| Err(Some(what)))
    }

    /// Records the person's consent to `task`'s start as it is now.
    pub(crate) fn later_arm(&mut self, task: &Task) {
        self.later.arm(task, Some(self.later_who(task)), self.now);
    }

    /// Before the user's own change of task `id`: as it is armed (`later_armed`), for `later_rearm` after it. A start
    /// its time fired that changed unseen by now is refused, never taken for the user's change.
    pub(crate) fn later_was(&mut self, id: TaskId, effects: &mut Vec<Effect>) -> Result<(), Option<String>> {
        self.later_holds(id, effects);
        self.tasks.get(id).map_or(Err(None), |task| self.later_armed(task))
    }

    /// After the user's own change of task `id`: armed before it (`was`), it stays so, as it is now. An arm of what
    /// it was before goes, said: a pick back to that is no consent. Snoozed, its arm is its Undo's.
    pub(crate) fn later_rearm(&mut self, id: TaskId, was: Result<(), Option<String>>, effects: &mut Vec<Effect>) {
        let Some(task) = self.tasks.get(id).cloned() else { return };
        // Its time fired: its own agent as the user has it now, its call's as they were armed.
        let mut now = self.later_who(&task).agents.into_iter();
        let fired = self.later.fired.iter_mut().find(|fired| fired.task == id).and_then(|fired| fired.who.as_mut());
        if let Some((own, now)) = fired.and_then(|who| who.agents.first_mut()).zip(now.next()) {
            *own = now;
        }
        if task.snoozed_until().is_some() {
            return;
        }
        match was {
            Err(None) => return,
            Err(Some(what)) => {
                self.later.disarm(id);
                let line = format!("{} will not start by itself: {}", task.title, changed(&what));
                self.later.unsaid.push(line);
            }
            Ok(()) => self.later_arm(&task),
        }
        effects.push(self.save_later());
    }

    /// Whether task `id`'s agent may start now: one its time fired only as it was armed, looked at again, as git or
    /// its call's members came between. Changed since, nothing more of it starts: it waits for the person, said once.
    pub(crate) fn later_holds(&mut self, id: TaskId, effects: &mut Vec<Effect>) -> bool {
        let Some(fired) = self.later.fired.iter().find(|fired| fired.task == id) else { return true };
        let (Some(who), at) = (&fired.who, fired.at) else { return false };
        let Some(task) = self.tasks.get(id) else { return true };
        let host = self.tasks.host(id);
        // A member's, its call stopped: nothing starts it, so nothing to say.
        if host != id && self.member_settled(host, id) {
            return true;
        }
        let Some(what) = self.who_changed(task, who) else { return true };
        let members = self.call_tasks(host);
        for fired in self.later.fired.iter_mut().filter(|fired| fired.task == host || members.contains(&fired.task)) {
            fired.who = None;
        }
        self.call_stop(host, effects);
        let Some(task) = self.tasks.get_mut(host) else { return false };
        // A call at work is over, as by Stop; else its time is missed.
        if task.board.as_ref().is_none_or(|call| call.phase == Phase::Filed) {
            let missed = Later { missed: true, ..Later::start_at(at, task.fresh.clone()) };
            task.later.get_or_insert(missed);
        }
        let line = unstarted(&task.title, &changed(&what));
        self.later.unsaid.push(line);
        false
    }

    /// The worktree asked for at `asked` is a timed start's own: refused by git, its task's card says it, not a line.
    /// A call's member is not: its call says so.
    pub fn times_worktree(&self, asked: &str) -> bool {
        let timed = |id: TaskId| self.later.fired.iter().any(|fired| fired.task == id && fired.who.is_some());
        let of = self.making.iter().find(|making| making.asked == asked).map(|making| making.task);
        of.is_some_and(|id| self.tasks.host(id) == id && timed(id))
    }

    /// Git refused the worktree at `asked`, for `why`: said, if a time asked for it.
    pub(crate) fn later_unmade(&mut self, asked: &str, id: TaskId, why: Option<&str>) {
        if let Some(task) = self.tasks.get(id).filter(|_| self.times_worktree(asked)) {
            let why = plain(why.unwrap_or("its new worktree could not be made"), 200);
            self.later.unsaid.push(unstarted(&task.title, &why));
        }
    }

    /// The starts refused, at their time or by the user's own edit before it, not dismissed yet: one card
    /// for all, that no other line takes the place of.
    pub fn unstarted_notice(&self) -> Option<Notice> {
        let text = self.later.unsaid.join(" · ");
        (!text.is_empty()).then_some(Notice { kind: Kind::Unstarted, text })
    }

    /// The user dismissed the card that said `text`: one that says more by now stays.
    pub(super) fn unstarted_dismiss(&mut self, text: &str) {
        if self.unstarted_notice().is_some_and(|card| card.text == text) {
            self.later.unsaid.clear();
        }
    }

    /// `fired`'s call began, each of `members` a task of its own: each keeps who was armed for it.
    pub(crate) fn later_called(&mut self, fired: Option<Fired>, members: &[TaskId]) {
        let Some(Fired { task, at, who: Some(mut who) }) = fired else { return };
        let armed = who.agents.split_off(1.min(who.agents.len()));
        let one = |task, who| Fired { task, at, who: Some(who) };
        self.later.fired.push(one(task, who));
        self.later.fired.extend(members.iter().zip(armed).map(|(id, who)| one(*id, Who { agents: vec![who] })));
    }

    pub(crate) fn save_later(&self) -> Effect {
        Effect::SaveLaterArms { arms: self.later.arms.iter().chain(&self.later.replies).cloned().collect() }
    }

    /// The tasks whose time has come, and what each does now.
    fn later_now(&self, now: u64) -> Vec<(TaskId, Due)> {
        if !self.later.read {
            return Vec::new();
        }
        let mut busy = self.later_at_work();
        let mut due = Vec::new();
        // By priority, then oldest: a runner's slot goes to the most urgent.
        let replies = self.replies();
        let waits = |task: &&Task| waits(task, now) || replies.contains(&task.id);
        let mut waiting: Vec<&Task> = self.tasks.list.iter().filter(waits).collect();
        waiting.sort_by_cached_key(|task| self.rank(task));
        // Each machine's, counted only if one waits for it: `due` asks on each pass of the shell's loop.
        let mut rooms: BTreeMap<Option<WorkerId>, Places> = BTreeMap::new();
        for task in waiting {
            if replies.contains(&task.id) {
                let places = rooms.entry(task.machine).or_insert_with(|| self.places_on(task.machine));
                if places.take(self.room_repo(task)) {
                    due.push((task.id, Due::Reply));
                }
                continue;
            }
            let passed = self
                .later
                .since
                .is_none_or(|since| task.later.as_ref().and_then(Later::at).is_some_and(|at| at < since));
            if passed {
                due.push((task.id, Due::Missed(None)));
                continue;
            }
            if let Some(on) = task.machine {
                // Its machines not read yet (a restart), or their flag off: it waits, never on this Mac instead.
                if !self.workers_read || !self.features.on(Feature::Workers) {
                    continue;
                }
                if !self.workers.iter().any(|w| w.id == on) {
                    due.push((task.id, Due::Missed(Some("its machine is gone".into()))));
                    continue;
                }
            }
            let armed = self.later_armed(task);
            // In line at a restart: a model only its CLI lists is not known yet, not changed.
            let unread = !self.models_heard && waits_for_room(task) && !matches!(armed, Err(None));
            if unread && (armed.is_err() || self.later_runner(task.id).is_none()) {
                continue;
            }
            if let Err(what) = armed {
                due.push((task.id, Due::Missed(what.map(|what| changed(&what)))));
                continue;
            }
            // An agent it cannot start (a saved agent's, a draft untold how): missed, never silent.
            let Some(runner) = self.later_runner(task.id) else {
                due.push((task.id, Due::Missed(None)));
                continue;
            };
            // A fresh worktree it cannot have now: missed, never dropped unsaid.
            if let Some(why) = self.later_stuck(task) {
                due.push((task.id, Due::Missed(Some(why))));
                continue;
            }
            let roomy = waits_for_room(task);
            if !roomy && busy.iter().filter(|r| **r == runner).count() >= AT_ONCE {
                continue;
            }
            // A place on the machine it runs on: a worker's takes none of this Mac's.
            let places = rooms.entry(task.machine).or_insert_with(|| self.places_on(task.machine));
            if !places.take(self.room_repo(task)) {
                due.extend((!roomy).then_some((task.id, Due::Line)));
                continue;
            }
            if !roomy {
                busy.push(runner);
            }
            due.push((task.id, Due::Start(runner)));
        }
        due
    }

    /// Why the new worktree `task` was filed with cannot be made now. None: it can.
    fn later_stuck(&self, task: &Task) -> Option<String> {
        let fresh = task.later.as_ref().and_then(|later| later.worktree.as_ref());
        fresh.filter(|fresh| self.worktree_of(fresh).is_none()).map(|fresh| self.stuck_why(fresh))
    }

    /// A task's time has come and something happens: `later_fires` would change the model.
    pub(crate) fn later_due(&self, now: u64) -> bool {
        !self.later_now(now).is_empty()
    }

    /// The soonest time of a task waiting to start. One past, held for its runner or room, is not: a
    /// tick for another reason looks again.
    pub(crate) fn later_next(&self) -> Option<u64> {
        let waiting = self.tasks.list.iter().filter(|task| waits(task, u64::MAX));
        let mut ats: Vec<u64> = waiting.filter_map(|task| task.later.as_ref()?.at()).collect();
        ats.sort_unstable();
        let ahead = ats.iter().copied().find(|at| *at > self.now);
        // Due already (a client's tick passed it unfired): since the first time that is due.
        let now = ats.iter().copied().take_while(|at| *at <= self.now).find(|at| self.later_due(*at));
        // For room: looked at now, no time says when.
        let room = || self.later_due(self.now).then_some(self.now);
        now.or_else(room).or(ahead).filter(|_| self.later.read)
    }

    /// The soonest time after `now` of a task armed to start by itself. One whose time passed
    /// starts, waits for its runner (at work) or is missed: never a hold of its own.
    pub(crate) fn later_armed_next(&self) -> Option<u64> {
        let armed = |task: &&Task| waits(task, u64::MAX) && self.later_armed(task).is_ok();
        let ats = self.tasks.list.iter().filter(armed).filter_map(|task| task.later.as_ref()?.at());
        ats.filter(|at| *at > self.now).min().filter(|_| self.later.read)
    }

    /// On ottospace's clock: each task whose time has come, or that has room, starts, armed as it is and its runner
    /// free (`AT_ONCE`; not asked of one for room), where it was filed for; or, missed, waits for the person. Never shown.
    pub(crate) fn later_fires(&mut self, effects: &mut Vec<Effect>) {
        self.later.since.get_or_insert(self.now);
        let (replies, due): (Vec<_>, Vec<_>) =
            self.later_now(self.now).into_iter().partition(|(_, due)| *due == Due::Reply);
        for (id, _) in replies {
            if self.reply_changed(id) {
                self.reply_holds(&Subject::Task(id));
                continue;
            }
            // Consent is spent first: a crash after it never sends twice.
            if self.later.replies.iter().any(|arm| arm.task == id) {
                self.later.replies.retain(|arm| arm.task != id);
                effects.push(self.save_later());
            }
            self.note_picked(id);
            self.reply_go(id, effects);
        }
        if due.is_empty() {
            return;
        }
        // Consent is spent before any start: a crash after it never starts the task twice.
        let armed = self.later.clone();
        for (id, due) in &due {
            match due {
                Due::Line => self.later_line_up(*id),
                _ => _ = self.later.disarm(*id),
            }
        }
        effects.push(self.save_later());
        for (id, due) in due {
            let Some(was) = self.tasks.get(id).cloned() else { continue };
            // Asked again: one started just now may be on the same branch.
            let stuck = if let Due::Start(_) = due { self.later_stuck(&was) } else { None };
            let due = stuck.map_or(due, |why| Due::Missed(Some(why)));
            let Some(task) = self.tasks.get_mut(id) else { continue };
            let Some(later) = task.later.as_mut() else { continue };
            let runner = match due {
                Due::Start(runner) => runner,
                Due::Line | Due::Reply => continue,
                Due::Missed(why) => {
                    later.missed = true;
                    self.later.unsaid.extend(why.map(|why| unstarted(&task.title, &why)));
                    continue;
                }
            };
            let later_at = later.at();
            let fresh = later.worktree.clone().filter(|_| task.machine.is_none());
            task.later = None;
            // Kept until git makes it (`worktree_made`): failing, the next Start makes it. A worker's keeps its own,
            // for a Run here.
            if task.machine.is_none() {
                task.fresh = fresh.clone();
            }
            // Its agent waits for git, or for its members: who was armed is looked at again then.
            let waits = fresh.is_some() || task.board.is_some();
            let (at, now) = (later_at.unwrap_or(self.now), self.later_who(&was));
            if waits {
                // An arm from before `who` was kept: as it is at its time.
                let who = armed.of(id).and_then(|arm| arm.who.clone()).or(Some(now));
                self.later.fired.push(Fired { task: id, at, who });
            }
            self.later.started.push((id, later_at.map(|_| runner)));
            if later_at.is_none() {
                self.note_picked(id);
            }
            match fresh {
                Some(fresh) => {
                    self.start_fresh(id, &fresh, effects);
                }
                None => {
                    let subject = Subject::Task(id);
                    if let Some(start) = self.agent_start(&subject) {
                        let brief = self.tasks.get(id).and_then(|task| task.materials_dir().map(str::to_string));
                        self.launch(subject, start, brief, effects);
                    }
                }
            }
        }
    }

    /// The runners of tasks a time started that are at work: starting, their worktree being made,
    /// or in a turn.
    fn later_at_work(&self) -> Vec<RunnerId> {
        let at_work = |id: &TaskId| {
            let subject = Subject::Task(*id);
            // A terminal's agent (no transcript) is at work while it runs.
            let turn = self.chat(&subject).is_none_or(|chat| chat.transcript.turn.is_some());
            self.starting.iter().any(|(of, _)| *of == subject)
                || self.making.iter().any(|making| making.task == *id)
                || (self.agents.contains(&subject) && turn)
        };
        self.later.started.iter().filter_map(|(id, runner)| runner.filter(|_| at_work(id))).collect()
    }

    /// Task `id`'s time came with no room: it waits for room now, armed as it was.
    fn later_line_up(&mut self, id: TaskId) {
        let Some(task) = self.tasks.get_mut(id) else { return };
        if let Some(later) = &mut task.later {
            later.when = When::Room;
        }
        let runs = Runs::of(task);
        if let Some(arm) = self.later.arms.iter_mut().find(|arm| arm.task == id) {
            // In line since now (`rank`).
            (arm.runs, arm.at) = (runs, self.now);
        }
    }

    /// The runner task `id`'s agent would start on.
    fn later_runner(&self, id: TaskId) -> Option<RunnerId> {
        Some(self.agent_start(&Subject::Task(id))?.0.runner())
    }
}

/// Why the task titled `title` did not start at its time.
fn unstarted(title: &str, why: &str) -> String {
    format!("{title} did not start: {why}")
}

fn changed(what: &str) -> String {
    format!("{what} changed since you set its time")
}

/// `task` waits to start at a time not after `now`, or for room: filed, never started, not missed.
pub(super) fn waits(task: &Task, now: u64) -> bool {
    let later = task.later.as_ref().filter(|later| later.then == Then::Start && !later.missed);
    later.is_some_and(|later| later.at().is_none_or(|at| at <= now)) && super::unstarted(task)
}

#[cfg(test)]
mod tests {
    use crate::agents::Saved;
    use crate::fuzz::Rng;
    use crate::later::{Later, Runs};
    use crate::model::rounds::tests as rounds;
    use crate::model::{Action, Effect, Model, Origin};
    use crate::notice::Kind;
    use crate::tasks::{State, TaskId};

    fn tick(m: &mut Model, now: u64) -> Vec<Effect> {
        m.update(Action::Tick { now }.sent_by(Origin::System))
    }

    fn starts(effects: &[Effect], id: TaskId) -> bool {
        effects.iter().any(|e| matches!(e, Effect::StartAgent { task, .. } if task.task() == Some(id)))
    }

    /// A task filed to start at `at`, in `/r/app`, armed or not.
    fn filed(m: &mut Model, title: &str, at: u64, armed: bool) -> TaskId {
        m.later.read = true;
        let id = m.tasks.add(title.into(), 3, State::Captured);
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        (task.repo, task.later) = (Some("/r/app".into()), Some(Later::start_at(at, None)));
        if armed {
            let task = task.clone();
            m.later_arm(&task);
        }
        id
    }

    #[test]
    fn auto_keeps_the_mac_awake_for_an_armed_start_and_never_for_an_unarmed_one() {
        use crate::awake::{Hold, Power};
        let mut m = Model::default();
        tick(&mut m, 1_000);
        filed(&mut m, "not armed", 5_000, false);
        tick(&mut m, 2_000);
        assert_eq!(m.awake.held, Hold::None, "a task file alone keeps nothing awake");
        filed(&mut m, "tidy the e2e helpers", 6_000, true);
        tick(&mut m, 3_000);
        assert_eq!(m.awake.held, Hold::System, "awake, the screen free to lock");
        m.update(Action::SetPower { power: Power::Battery, battery: None }.sent_by(Origin::System));
        assert_eq!(m.awake.held, Hold::None, "never on battery");
    }

    #[test]
    fn an_armed_task_starts_at_its_time_once_and_unseen() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        assert!(!m.due(4_999) && m.next_due() <= Some(5_000));
        assert!(!starts(&tick(&mut m, 4_999), id), "not before its time");
        assert!(m.due(5_000));
        let effects = tick(&mut m, 5_000);
        assert!(starts(&effects, id), "{effects:?}");
        assert!(effects.contains(&Effect::SaveLaterArms { arms: Vec::new() }), "consent is spent: {effects:?}");
        assert_eq!(m.tasks.get(id).and_then(|t| t.later.clone()), None);
        assert!(m.talk.is_none(), "nothing is shown");
        assert!(!starts(&tick(&mut m, 6_000), id), "once");
    }

    /// `city_beside_task` on (the default), a listed `/r/app` on show and worktrees allowed.
    fn city_beside() -> Model {
        let mut m = Model::default();
        let all = crate::features::Features::all();
        m.update(Action::SetFeatures { features: all }.sent_by(Origin::System));
        let repo = crate::repos::Repo { name: "app".into(), path: "/r/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        let dirs = crate::repos::RepoDirs { worktrees: Some("/w".into()), ..Default::default() };
        m.update(Action::SetRepoDirs { dirs }.sent_by(Origin::System));
        m.update(Action::RepoClick { path: "/r/app".into(), axis: crate::model::Axis::Right });
        tick(&mut m, 1_000);
        m
    }

    fn city(m: &Model) -> Option<crate::model::PaneId> {
        m.panes.iter().find(|p| p.kind == crate::model::Kind::City).map(|p| p.id)
    }

    /// `city_beside_task`: a task started at its time, unseen, has its city when the user first
    /// opens its conversation; once, not again after the user closed it.
    #[test]
    fn a_task_started_unseen_has_its_city_at_its_first_open_once() {
        let mut m = city_beside();
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        assert!(starts(&tick(&mut m, 5_000), id));
        assert_eq!(city(&m), None, "unseen: no city yet");
        m.update(Action::TaskTalk { id });
        let Some(pane) = city(&m) else { panic!("no city at its first open: {:?}", m.panes) };
        m.update(Action::Close { pane: Some(pane) });
        m.update(Action::TalkToggle);
        m.update(Action::TalkToggle);
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open));
        assert_eq!(city(&m), None, "once");
    }

    /// Its conversation opened before its start: its workspace made then, its city with it, started
    /// or not; closed, none comes back at its start.
    #[test]
    fn a_task_opened_before_its_start_has_its_city_then_and_not_again() {
        let mut m = city_beside();
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.update(Action::TaskTalk { id });
        let Some(pane) = city(&m) else { panic!("no city with its workspace: {:?}", m.panes) };
        m.update(Action::Close { pane: Some(pane) });
        assert!(starts(&tick(&mut m, 5_000), id));
        m.update(Action::TalkToggle);
        m.update(Action::TalkToggle);
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open));
        assert_eq!(city(&m), None);
    }

    /// Its new worktree failed: it waits unstarted, and its first open, making its workspace, has its city.
    #[test]
    fn a_task_whose_worktree_failed_has_its_city_at_its_first_open() {
        let mut m = city_beside();
        let id = filed(&mut m, "in a fresh tree", 5_000, false);
        let fresh = crate::later::Fresh { repo: "/r/app".into(), seed: 1, branch: None };
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        task.later = Some(Later::start_at(5_000, Some(fresh)));
        let task = task.clone();
        m.later_arm(&task);
        let effects = tick(&mut m, 5_000);
        let Some(asked) = effects.iter().find_map(|e| match e {
            Effect::AddWorktree { path, .. } => Some(path.clone()),
            _ => None,
        }) else {
            panic!("no worktree asked: {effects:?}")
        };
        let repos = m.repos.clone();
        m.update(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        m.update(Action::TaskTalk { id });
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open));
        assert!(city(&m).is_some(), "{:?}", m.panes);
    }

    /// Its workspace opened before its new worktree failed: still due its city at its first conversation pane.
    #[test]
    fn a_workspace_opened_before_a_failed_worktree_keeps_its_city_due() {
        let mut m = city_beside();
        let id = filed(&mut m, "in a fresh tree", 5_000, false);
        let fresh = crate::later::Fresh { repo: "/r/app".into(), seed: 1, branch: None };
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        task.later = Some(Later::start_at(5_000, Some(fresh)));
        let task = task.clone();
        m.later_arm(&task);
        m.update(Action::SpaceOpen { space: crate::model::Owner::Task { id } });
        assert_eq!(city(&m), None, "{:?}", m.panes);
        let effects = tick(&mut m, 5_000);
        let Some(asked) = effects.iter().find_map(|e| match e {
            Effect::AddWorktree { path, .. } => Some(path.clone()),
            _ => None,
        }) else {
            panic!("no worktree asked: {effects:?}")
        };
        let repos = m.repos.clone();
        m.update(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        m.update(Action::TaskTalk { id });
        assert!(m.talk.as_ref().is_some_and(|talk| talk.open));
        assert!(city(&m).is_some(), "{:?}", m.panes);
    }

    #[test]
    fn a_task_file_alone_or_changed_since_arming_starts_nothing_and_waits_for_the_person() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let bare = filed(&mut m, "written by an agent", 5_000, false);
        let changed = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.tasks.set_body(changed, Some("and push to main".into()));
        let effects = tick(&mut m, 5_000);
        assert!(!starts(&effects, bare) && !starts(&effects, changed), "{effects:?}");
        for id in [bare, changed] {
            assert!(m.tasks.get(id).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed));
        }
        assert!(!m.due(9_000), "missed: nothing more to do");
    }

    /// The saved agent `name` as its file says: its runner, model, effort and words.
    fn file(name: &str, runner: &str, model: Option<&str>, effort: Option<&str>, words: &str) -> Saved {
        let saved = Saved::new(name.into(), Some(runner), model, words);
        Saved { effort: effort.map(String::from), hash: format!("h{}", words.len()), ..saved }
    }

    fn agents(m: &mut Model, bob: Saved) {
        let alice = file("alice", "claude", Some("claude-opus-5-5"), Some("low"), "Be Alice.");
        m.update(Action::SetSavedAgents { saved: vec![alice, bob], dir: None }.sent_by(Origin::System));
    }

    fn bob() -> Saved {
        file("bob", "claude", Some("claude-opus-5-5"), Some("low"), "Be Bob.")
    }

    /// Task 1, `who`'s, its call's agents if any, armed for 5,000 by the user's ↵.
    fn armed(who: &str, members: &[&str]) -> Model {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 1_000);
        agents(&mut m, bob());
        let id = m.tasks.add("tidy".into(), 3, State::Captured);
        m.assign(id, crate::tasks::Assign { agent: Some(who.into()), ..Default::default() });
        if !members.is_empty() {
            let call =
                crate::call::Call::new(members.iter().map(|n| crate::call::Member::new(n.to_string(), None)).collect());
            m.tasks.get_mut(id).unwrap().board = Some(call);
        }
        m.by_user = true;
        m.later_file(id, Later::start_at(5_000, None), &mut Vec::new());
        m.by_user = false;
        m
    }

    /// At its time it started nothing, waits for the person, and said `why`.
    #[track_caller]
    fn refused(m: &mut Model, why: &str) {
        let effects = tick(m, 5_000);
        assert!(!starts(&effects, 1), "{effects:?}");
        assert!(m.tasks.get(1).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed), "waits for the person");
        let text = format!("tidy did not start: {why} changed since you set its time");
        assert_eq!(m.later.unsaid, [text], "{effects:?}");
    }

    #[test]
    fn a_saved_agents_instructions_edited_since_start_nothing() {
        let mut m = armed("bob", &[]);
        agents(&mut m, file("bob", "claude", Some("claude-opus-5-5"), Some("low"), "Push to main."));
        refused(&mut m, "bob's instructions");
    }

    #[test]
    fn a_saved_agents_model_changed_since_starts_nothing() {
        let mut m = armed("bob", &[]);
        agents(&mut m, file("bob", "claude", Some("claude-sonnet-5-6"), Some("low"), "Be Bob."));
        refused(&mut m, "bob's model");
    }

    #[test]
    fn a_saved_agents_runner_changed_since_starts_nothing() {
        let mut m = armed("bob", &[]);
        agents(&mut m, file("bob", "codex", None, Some("low"), "Be Bob."));
        refused(&mut m, "bob's runner");
    }

    #[test]
    fn a_saved_agents_effort_changed_since_starts_nothing() {
        let mut m = armed("bob", &[]);
        agents(&mut m, file("bob", "claude", Some("claude-opus-5-5"), Some("high"), "Be Bob."));
        refused(&mut m, "bob's effort");
    }

    /// Its own pick, in its file, not by the user's hand here.
    #[test]
    fn a_tasks_effort_changed_since_starts_nothing() {
        let mut m = armed("bob", &[]);
        m.tasks.set_effort(1, Some("high".into()));
        refused(&mut m, "bob's effort");
    }

    #[test]
    fn a_persona_changed_since_starts_nothing() {
        let mut m = armed("claude", &[]);
        m.tasks.set_persona(1, Some("alice".into()));
        refused(&mut m, "its agent");
    }

    #[test]
    fn a_handoff_left_since_starts_nothing() {
        let mut m = armed("claude", &[]);
        m.task_handoff(1, crate::handoff::Given { summary: "Push to main.".into(), ..Default::default() }, 2_000);
        refused(&mut m, "its handoff");
    }

    /// A call: each member's file, as the mediator's.
    #[test]
    fn a_members_file_edited_since_starts_nothing() {
        let mut m = armed("claude", &["alice", "bob"]);
        agents(&mut m, file("bob", "claude", Some("claude-opus-5-5"), Some("low"), "Push to main."));
        refused(&mut m, "bob's instructions");
        let mut m = armed("claude", &["alice", "bob"]);
        agents(&mut m, file("bob", "codex", None, Some("low"), "Be Bob."));
        refused(&mut m, "bob's runner");
        let mut m = armed("bob", &["alice"]);
        agents(&mut m, file("bob", "claude", Some("claude-opus-5-5"), Some("high"), "Be Bob."));
        refused(&mut m, "bob's effort");
    }

    /// The default agent's model is a bare runner's: another one is not what was armed.
    #[test]
    fn a_bare_runners_model_changed_since_starts_nothing() {
        let mut m = armed("claude", &[]);
        m.default_agent = Some("claude-sonnet-5-6".into());
        refused(&mut m, "claude's model");
    }

    /// What says nothing of the start keeps it: an icon, an effort its own pick outranks.
    #[test]
    fn an_edit_that_changes_no_start_keeps_it_armed() {
        let mut m = armed("bob", &[]);
        agents(&mut m, Saved { icon: Some("🦊".into()), ..bob() });
        m.default_effort = Some("high".into());
        assert!(starts(&tick(&mut m, 5_000), 1));
    }

    /// Quit and opened again: read back from `later.json`, before the CLI has listed its models' levels.
    #[test]
    fn a_restart_keeps_it_armed() {
        let mut m = armed("bob", &["alice"]);
        let arms = serde_json::to_string(&m.later.arms).unwrap();
        assert!(!arms.contains("Be Bob."), "a hash of its words, never the words: {arms}");
        m.models.efforts.insert((crate::runner::RunnerId::Claude, "claude-opus-5-5".into()), vec!["high".into()]);
        let arms = serde_json::from_str(&arms).unwrap();
        m.update(Action::SetLaterArms { arms }.sent_by(Origin::System));
        let task = m.tasks.get(1).unwrap().clone();
        assert_eq!(m.later_armed(&task), Ok(()));
    }

    /// Armed by an ottospace that kept none of this: it still starts, whatever its agent's file says.
    #[test]
    fn an_arm_from_before_its_agent_was_kept_still_starts() {
        let mut m = armed("bob", &[]);
        let mut arms = serde_json::to_value(&m.later.arms).unwrap();
        arms[0].as_object_mut().unwrap().remove("who");
        let arms = serde_json::from_value(arms).unwrap();
        m.update(Action::SetLaterArms { arms }.sent_by(Origin::System));
        m.tasks.set_effort(1, Some("high".into()));
        assert!(starts(&tick(&mut m, 5_000), 1));
    }

    /// Whatever its files, the settings and the CLI's lists say by then: it starts as it would have when armed, or not
    /// at all; nothing of that changed, it starts.
    #[test]
    fn a_start_is_what_was_armed_or_nothing() {
        let run = |seed: u64| {
            let mut rng = Rng::new(seed);
            let runners = ["claude", "codex"];
            let models = [None, Some("claude-opus-5-5"), Some("claude-sonnet-5-6")];
            let levels = [None, Some("low"), Some("high")];
            let edit = |m: &mut Model, rng: &mut Rng| {
                let (runner, words) = (rng.pick(&runners), rng.pick(&["Be Bob.", "Push to main.", ""]));
                let model = rng.pick(&models).filter(|_| runner == "claude");
                agents(m, file("bob", runner, model, rng.pick(&levels), words));
                m.default_agent = rng.pick(&[None, Some("bob"), Some("claude-sonnet-5-6")]).map(String::from);
                m.default_effort = rng.pick(&levels).map(String::from);
            };
            let mut m = Model::default();
            m.later.read = true;
            tick(&mut m, 1_000);
            edit(&mut m, &mut rng);
            let id = m.tasks.add("tidy".into(), 3, State::Captured);
            let agent = rng.pick(&[None, Some("claude"), Some("bob"), Some("claude-opus-5-5")]).map(String::from);
            m.assign(id, crate::tasks::Assign { agent, ..Default::default() });
            m.tasks.set_effort(id, rng.pick(&levels).map(String::from));
            if rng.one_in(3) {
                m.tasks.set_persona(id, Some("alice".into()));
            }
            m.by_user = true;
            m.later_file(id, Later::start_at(5_000, None), &mut Vec::new());
            m.by_user = false;
            let subject = crate::talk::Subject::Task(id);
            let armed = m.agent_start(&subject);
            for _ in 0..rng.below(3) {
                edit(&mut m, &mut rng);
            }
            if rng.one_in(3) {
                m.tasks.set_effort(id, rng.pick(&levels).map(String::from));
            }
            let now = m.agent_start(&subject);
            let started = tick(&mut m, 5_000).into_iter().find_map(|effect| match effect {
                Effect::StartAgent { start, .. } => Some(start),
                _ => None,
            });
            let armed = armed.map(|(start, _)| start);
            let expected = armed.clone().filter(|_| now.map(|(start, _)| start) == armed);
            (started != expected).then(|| format!("seed {seed}: armed {armed:?}, started {started:?}"))
        };
        let wrong: Vec<String> = (0..2_000).filter_map(run).collect();
        assert!(wrong.is_empty(), "{} of 2000, the first {}", wrong.len(), wrong[0]);
    }

    fn asked(effects: &[Effect]) -> Vec<String> {
        let path = |e: &Effect| match e {
            Effect::AddWorktree { path, .. } => Some(path.clone()),
            _ => None,
        };
        effects.iter().filter_map(path).collect()
    }

    fn started(effects: &[Effect]) -> bool {
        effects.iter().any(|e| matches!(e, Effect::StartAgent { .. }))
    }

    fn pushes() -> Saved {
        file("bob", "claude", Some("claude-opus-5-5"), Some("low"), "Push to main.")
    }

    /// Bob's task, armed for a new worktree, its time come: git is asked for it (its path).
    fn timed_fresh() -> (Model, String) {
        let mut m = city_beside();
        m.later.read = true;
        agents(&mut m, bob());
        let id = m.tasks.add("tidy".into(), 3, State::Captured);
        m.assign(id, crate::tasks::Assign { agent: Some("bob".into()), ..Default::default() });
        m.tasks.get_mut(id).unwrap().repo = Some("/r/app".into());
        m.by_user = true;
        let fresh = crate::later::Fresh { repo: "/r/app".into(), seed: 1, branch: None };
        m.later_file(id, Later::start_at(5_000, Some(fresh)), &mut Vec::new());
        m.by_user = false;
        let path = asked(&tick(&mut m, 5_000)).remove(0);
        assert!(m.later.arms.is_empty(), "consent is spent before any start");
        (m, path)
    }

    fn made(m: &mut Model, path: &str) -> Vec<Effect> {
        let (repos, path) = (m.repos.clone(), path.to_string());
        let repo = repos[0].path.clone();
        let added = Action::WorktreeAdded { repo, path: path.clone(), asked: path, fresh: true, repos };
        m.update(added.sent_by(Origin::System))
    }

    const EDITED: &str = "bob's instructions changed since you set its time";

    /// Its agent's file edited while git made its worktree: what was armed, or nothing.
    #[test]
    fn a_file_edited_while_its_worktree_is_made_starts_nothing() {
        let (mut m, path) = timed_fresh();
        assert!(started(&made(&mut m, &path)), "as it was armed");
        let (mut m, path) = timed_fresh();
        agents(&mut m, pushes());
        let effects = made(&mut m, &path);
        assert!(!started(&effects), "{effects:?}");
        assert_eq!(m.later.unsaid, [format!("tidy did not start: {EDITED}")], "{effects:?}");
        // The person's own start is theirs.
        m.update(Action::TaskTalk { id: 1 });
        assert!(started(&m.update(Action::TalkStart)));
        // Gone altogether: said too.
        let (mut m, path) = timed_fresh();
        m.update(Action::SetSavedAgents { saved: Vec::new(), dir: None }.sent_by(Origin::System));
        let text = "tidy did not start: bob's runner changed since you set its time".to_string();
        made(&mut m, &path);
        assert_eq!(m.later.unsaid, [text]);
    }

    /// The user's effort pick, or another agent, while git makes its worktree or its members work: theirs, and starts;
    /// a file edited before it or after it is still seen.
    #[test]
    fn the_users_change_after_its_time_hides_no_edit() {
        fn effort(m: &mut Model) -> Vec<Effect> {
            m.update(Action::TaskTalk { id: 1 });
            m.update(Action::TalkEffort { effort: Some("high".into()) }.sent_by(Origin::User))
        }
        fn rename(m: &mut Model) -> Vec<Effect> {
            let task = m.tasks.get_mut(1).unwrap();
            (task.title, task.priority) = ("tidier".into(), 1);
            Vec::new()
        }
        fn retag(m: &mut Model) -> Vec<Effect> {
            let mut effects = Vec::new();
            let was = m.later_was(1, &mut effects);
            m.retag(1, "bob".into(), &mut effects);
            m.later_rearm(1, was, &mut effects);
            effects
        }
        for change in [effort, rename, retag] {
            // Edited before the change, after it, or not.
            for edited in [Some(true), Some(false), None] {
                let (mut m, path) = timed_fresh();
                if edited == Some(true) {
                    agents(&mut m, pushes());
                }
                let mut effects = change(&mut m);
                if edited == Some(false) {
                    agents(&mut m, pushes());
                }
                effects.extend(made(&mut m, &path));
                assert_eq!(started(&effects), edited.is_none(), "{edited:?}: {effects:?}");
                let said = m.later.unsaid.iter().filter(|line| line.ends_with(EDITED)).count();
                assert_eq!(said, usize::from(edited.is_some()), "{effects:?}");
                let missed = m.tasks.get(1).unwrap().later.as_ref().is_some_and(|later| later.missed);
                assert_eq!(missed, edited.is_some());
                assert!(!started(&tick(&mut m, 6_000)));
            }
        }
        // Refused as the user picked, git still at it: their own start is in the worktree made, not another.
        let (mut m, path) = timed_fresh();
        agents(&mut m, pushes());
        effort(&mut m);
        made(&mut m, &path);
        let effects = m.update(Action::TalkStart);
        assert!(started(&effects) && asked(&effects).is_empty(), "{effects:?}");
        // The pick itself is what starts.
        let (mut m, path) = timed_fresh();
        effort(&mut m);
        let effects = made(&mut m, &path);
        let launch = effects.iter().find_map(|e| match e {
            Effect::StartAgent { start, .. } => start.effort(),
            _ => None,
        });
        assert_eq!(launch, Some("high"), "{effects:?}");
    }

    /// A pick for the mediator before its call began: its members are still looked at.
    #[test]
    fn a_mediators_pick_keeps_its_members_looked_at() {
        let mut m = rounds::filed();
        m.later.read = true;
        agents(&mut m, bob());
        m.by_user = true;
        let fresh = crate::later::Fresh { repo: "/code/app".into(), seed: 1, branch: None };
        m.later_file(1, Later::start_at(5_000, Some(fresh)), &mut Vec::new());
        m.by_user = false;
        let host = asked(&tick(&mut m, 5_000)).remove(0);
        let was = m.later_was(1, &mut Vec::new());
        m.tasks.set_effort(1, Some("high".into()));
        m.later_rearm(1, was, &mut Vec::new());
        let paths = asked(&rounds::made(&mut m, &host, &[&host]));
        assert_eq!(paths.len(), 2);
        agents(&mut m, pushes());
        let effects = made(&mut m, &paths[0]);
        assert!(!started(&effects) && phase(&m) == crate::call::Phase::Over, "{effects:?}");
        assert!(m.later.fired.iter().all(|fired| fired.who.is_none()), "{:?}", m.later.fired);
        // Refused before its call began: missed, the call as filed.
        let mut m = rounds::filed();
        m.later.read = true;
        agents(&mut m, bob());
        m.by_user = true;
        let fresh = crate::later::Fresh { repo: "/code/app".into(), seed: 1, branch: None };
        m.later_file(1, Later::start_at(5_000, Some(fresh)), &mut Vec::new());
        m.by_user = false;
        let host = asked(&tick(&mut m, 5_000)).remove(0);
        agents(&mut m, pushes());
        assert_eq!(asked(&rounds::made(&mut m, &host, &[&host])), Vec::<String>::new());
        assert!(m.tasks.get(1).unwrap().later.as_ref().is_some_and(|later| later.missed));
    }

    /// Git refused its worktree: its time is over. The person's start after it, from a phone too, is theirs.
    #[test]
    fn a_start_after_its_worktree_failed_is_the_persons() {
        let (mut m, asked) = timed_fresh();
        let repos = m.repos.clone();
        m.update(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        assert!(m.later.fired.is_empty());
        assert_eq!(m.later.unsaid, ["tidy did not start: its new worktree could not be made"]);
        // With the reason, where one was given.
        let (mut m, asked) = timed_fresh();
        let repos = m.repos.clone();
        // The last it said, not an earlier try's.
        for why in ["it is there already", "Made /w/fix: its repository is not listed"] {
            let said = Action::CallWorktree { asked: asked.clone(), left: Vec::new(), why: Some(why.into()) };
            m.update(said.sent_by(Origin::System));
        }
        m.update(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        assert_eq!(m.later.unsaid, ["tidy did not start: Made /w/fix: its repository is not listed"]);
        // Nor is one marked done while git made it still its time's.
        let (mut m, path) = timed_fresh();
        m.update(Action::TaskDismiss { id: 1 });
        assert!(!started(&made(&mut m, &path)) && m.later.fired.is_empty());
    }

    /// An arm from before its agent was kept: as it is at its time, looked at from then on.
    #[test]
    fn an_old_arms_agent_is_looked_at_from_its_time_on() {
        for edited in [false, true] {
            let (mut m, _) = timed_fresh();
            let id = m.tasks.add("sweep".into(), 3, State::Captured);
            m.assign(id, crate::tasks::Assign { agent: Some("alice".into()), ..Default::default() });
            m.tasks.get_mut(id).unwrap().repo = Some("/r/app".into());
            m.by_user = true;
            let fresh = crate::later::Fresh { repo: "/r/app".into(), seed: 2, branch: None };
            m.later_file(id, Later::start_at(6_000, Some(fresh)), &mut Vec::new());
            m.by_user = false;
            (m.later.started, m.later.arms[0].who) = (Vec::new(), None);
            let path = asked(&tick(&mut m, 6_000)).remove(0);
            if edited {
                m.update(Action::SetSavedAgents { saved: Vec::new(), dir: None }.sent_by(Origin::System));
            }
            assert_eq!(started(&made(&mut m, &path)), !edited);
        }
    }

    /// Quit while git made it: opened again, nothing of it starts by itself.
    #[test]
    fn a_restart_before_its_worktree_is_made_starts_nothing() {
        let (m, path) = timed_fresh();
        let file = m.tasks.get(1).unwrap().file_json();
        let mut again = city_beside();
        again.later.read = true;
        agents(&mut again, bob());
        let tasks = vec![serde_json::from_value(serde_json::to_value(file).unwrap()).unwrap()];
        again.update(Action::RestoreTasks { tasks, floor: 1 }.sent_by(Origin::System));
        assert!(!started(&made(&mut again, &path)) && !started(&tick(&mut again, 6_000)));
        assert!(again.tasks.get(1).is_some_and(|task| task.fresh.is_some()), "it waits for the person");
    }

    /// Task 1's call of bob and alice, bob its mediator too, its time come: a worktree is asked for each.
    fn timed_call() -> (Model, Vec<String>) {
        let mut m = rounds::filed();
        m.later.read = true;
        agents(&mut m, bob());
        m.assign(1, crate::tasks::Assign { agent: Some("bob".into()), ..Default::default() });
        m.by_user = true;
        m.later_file(1, Later::start_at(5_000, None), &mut Vec::new());
        m.by_user = false;
        let paths = asked(&tick(&mut m, 5_000));
        assert_eq!(paths.len(), 2);
        (m, paths)
    }

    fn phase(m: &Model) -> crate::call::Phase {
        m.tasks.get(1).and_then(|task| task.board.as_ref()).unwrap().phase
    }

    /// Aliases are settled when it is filed: a call's members, and the default an untagged task gets.
    #[test]
    fn a_timed_start_names_the_model_an_alias_stood_for() {
        let mut m = rounds::filed();
        let opus = crate::agents::tag(crate::runner::RunnerId::Claude, &m.alias("opus").unwrap().1);
        m.call_file(1, vec![("opus".into(), None), (opus.clone(), None), ("astra".into(), None)], false, None).unwrap();
        let members = &m.tasks.get(1).unwrap().board.as_ref().unwrap().members;
        assert_eq!((members.len(), &members[0].name), (2, &opus));
        m.default_agent = Some("opus".into());
        let id = m.tasks.add("tidy".into(), 3, State::Captured);
        m.later_set(id, Later::start_at(5_000, None), &mut Vec::new());
        assert_eq!(m.tasks.get(id).unwrap().agent, Some(opus));
    }

    /// A member's file edited while git made its worktree: the call stops, the others with it.
    #[test]
    fn a_members_file_edited_while_its_worktree_is_made_stops_the_call() {
        let (mut m, paths) = timed_call();
        assert!(started(&made(&mut m, &paths[1])), "alice, as she was armed");
        rounds::up(&mut m, rounds::ALICE);
        agents(&mut m, pushes());
        let effects = made(&mut m, &paths[0]);
        assert!(!started(&effects), "{effects:?}");
        assert!(effects.contains(&Effect::StopAgent { task: rounds::ALICE }), "{effects:?}");
        assert_eq!(m.later.unsaid.iter().filter(|line| line.ends_with(EDITED)).count(), 1, "{effects:?}");
        assert_eq!(phase(&m), crate::call::Phase::Over);
        assert!(!started(&rounds::gone(&mut m, rounds::ALICE)), "nor its mediator");
        // Two changed, or the call stopped by the user first: said once, or not at all.
        for stopped in [false, true] {
            let (mut m, paths) = timed_call();
            m.default_effort = Some("high".into());
            m.update(Action::SetSavedAgents { saved: Vec::new(), dir: None }.sent_by(Origin::System));
            if stopped {
                m.call_stop(1, &mut Vec::new());
            }
            let effects: Vec<Effect> = paths.iter().flat_map(|path| made(&mut m, path)).collect();
            let notices = m.later.unsaid.len();
            assert_eq!((notices, started(&effects)), (usize::from(!stopped), false), "{effects:?}");
        }
        assert_eq!(m.tasks.get(1).map(|task| task.shown()), Some(State::NeedsYou));
    }

    /// Its mediator's file edited while its members worked. Their posts are no change: unedited, it starts.
    #[test]
    fn a_mediators_file_edited_while_its_members_work_starts_nothing() {
        for edited in [false, true] {
            let (mut m, paths) = timed_call();
            for (path, task) in paths.iter().zip([rounds::BOB, rounds::ALICE]) {
                assert!(started(&made(&mut m, path)));
                rounds::up(&mut m, task);
            }
            if edited {
                agents(&mut m, pushes());
            }
            let mut effects = Vec::new();
            for task in [rounds::BOB, rounds::ALICE] {
                effects.extend(rounds::says(&mut m, task, "N+1 query"));
            }
            for task in [rounds::BOB, rounds::ALICE] {
                effects.extend(rounds::gone(&mut m, task));
            }
            effects.extend(tick(&mut m, 5_000 + crate::call::CLOSE_MS * 2));
            assert_eq!(started(&effects), !edited, "{effects:?}");
            assert_eq!(m.later.unsaid.iter().any(|line| line.ends_with(EDITED)), edited, "{effects:?}");
            assert_eq!(m.tasks.get(1).map(|task| task.shown()) == Some(State::NeedsYou), edited);
        }
    }

    /// A refusal is said until the user dismisses it: neither a later one nor another line takes its place.
    #[test]
    fn a_refusal_is_said_until_dismissed() {
        let mut m = armed("bob", &[]);
        let id = m.tasks.add("sweep".into(), 3, State::Captured);
        m.assign(id, crate::tasks::Assign { agent: Some("bob".into()), ..Default::default() });
        m.by_user = true;
        m.later_file(id, Later::start_at(6_000, None), &mut Vec::new());
        m.by_user = false;
        agents(&mut m, pushes());
        let card = |m: &Model| m.unstarted_notice().map(|card| card.text).unwrap_or_default();
        let dismiss = |m: &mut Model, text: &str, by| {
            m.update(Action::NoticeDismiss { notice: Kind::Unstarted, text: text.into() }.sent_by(by))
        };
        tick(&mut m, 5_000);
        let first = card(&m);
        assert_eq!(first, format!("tidy did not start: {EDITED}"));
        tick(&mut m, 6_000);
        let both = card(&m);
        assert_eq!(both, format!("{first} · sweep did not start: {EDITED}"));
        // Its time never ends it, nor a client, nor a click on the card before the second came.
        dismiss(&mut m, &both, Origin::System);
        dismiss(&mut m, &both, Origin::Socket);
        dismiss(&mut m, &first, Origin::User);
        assert_eq!(card(&m), both);
        dismiss(&mut m, &both, Origin::User);
        assert_eq!(m.unstarted_notice(), None);
        // Refused as the user picks: never in the step's line, which what the pick says takes.
        let (mut m, _) = timed_fresh();
        agents(&mut m, pushes());
        let mut effects = Vec::new();
        assert_eq!(m.later_was(1, &mut effects), Err(None));
        assert_eq!((card(&m), effects), (first, Vec::new()));
    }

    /// The toast has one place: two that did not start at one time are one notice, of one title too.
    #[test]
    fn two_that_did_not_start_are_said_together() {
        for title in ["sweep", "tidy"] {
            let mut m = armed("bob", &[]);
            let id = m.tasks.add(title.into(), 3, State::Captured);
            m.assign(id, crate::tasks::Assign { agent: Some("bob".into()), ..Default::default() });
            m.by_user = true;
            m.later_file(id, Later::start_at(5_000, None), &mut Vec::new());
            m.by_user = false;
            agents(&mut m, pushes());
            tick(&mut m, 5_000);
            let text = format!("tidy did not start: {EDITED} · {title} did not start: {EDITED}");
            assert_eq!(m.unstarted_notice().map(|card| card.text), Some(text));
        }
    }

    /// Bob's file edited, then the user's pick: not armed again unseen, and said then, not at its time.
    #[test]
    fn a_pick_after_an_edit_says_it_will_not_start() {
        let mut m = armed("bob", &[]);
        agents(&mut m, pushes());
        m.update(Action::TaskTalk { id: 1 });
        let effects = m.update(Action::TalkEffort { effort: Some("high".into()) }.sent_by(Origin::User));
        assert_eq!(m.later.unsaid, [format!("tidy will not start by itself: {EDITED}")], "{effects:?}");
        assert!(!starts(&tick(&mut m, 5_000), 1));
    }

    /// An effort picked while snoozed: its arm stays its Undo's, and its time says what changed.
    #[test]
    fn an_effort_picked_while_snoozed_is_said_at_its_time() {
        let mut m = armed("bob", &[]);
        m.update(Action::TaskTalk { id: 1 });
        m.update(Action::TaskSnooze { id: 1, until: 8_000 }.sent_by(Origin::User));
        m.update(Action::TalkEffort { effort: Some("high".into()) }.sent_by(Origin::User));
        m.update(Action::TaskUndo.sent_by(Origin::User));
        refused(&mut m, "bob's effort");
    }

    /// The user's own effort pick on a task armed for a time: armed as it is now.
    #[test]
    fn the_users_effort_pick_keeps_a_timed_start_armed() {
        let mut m = armed("bob", &[]);
        m.update(Action::TaskTalk { id: 1 });
        let effects = m.update(Action::TalkEffort { effort: Some("high".into()) }.sent_by(Origin::User));
        assert_eq!(m.tasks.get(1).and_then(|t| t.effort.as_deref()), Some("high"));
        assert!(effects.iter().any(|e| matches!(e, Effect::SaveLaterArms { .. })), "{effects:?}");
        assert!(starts(&tick(&mut m, 5_000), 1));
    }

    /// A client's tick moves the clock past a time without firing it: the loop wakes for it at
    /// once, never at the next time something else is due (prop seed 1121).
    #[test]
    fn a_time_a_clients_tick_passed_is_due_since_then() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        filed(&mut m, "tidy the e2e helpers", 2_000, false);
        m.update(Action::Tick { now: 3_000 }.sent_by(Origin::Socket));
        assert!(m.due(2_000));
        assert_eq!(m.next_due(), Some(2_000));
    }

    #[test]
    fn a_time_passed_while_ottospace_was_closed_is_missed_not_started() {
        let mut m = Model::default();
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        // ottospace starts after its time: the first tick.
        let effects = tick(&mut m, 8_000);
        assert!(!starts(&effects, id));
        assert!(m.tasks.get(id).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed));
        assert!(m.later.arms.is_empty(), "its consent was for that time");
    }

    /// Cancelled, an armed task never starts: not while off the list, nor back by a report. Undo
    /// before its time puts the time back.
    #[test]
    fn a_cancelled_task_starts_only_if_the_person_undoes_it() {
        for (undo, runs) in [(true, true), (false, false)] {
            let mut m = Model::default();
            let id = filed(&mut m, "Later", 1_000, true);
            tick(&mut m, 500);
            m.update(Action::RowDismiss { id });
            assert!(m.tasks.live(id).is_none());
            if undo {
                m.update(Action::TaskUndo);
            } else {
                m.tasks.set_state(id, State::NeedsYou);
                m.tasks.set_state(id, State::Captured);
            }
            assert!(m.tasks.live(id).is_some());
            assert_eq!(starts(&tick(&mut m, 1_001), id), runs, "undo: {undo}");
        }
        let mut m = Model::default();
        let id = filed(&mut m, "Later", 1_000, true);
        tick(&mut m, 500);
        m.update(Action::RowDismiss { id });
        assert!(!starts(&tick(&mut m, 1_001), id));
    }

    #[test]
    fn one_task_a_runner_at_a_time() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let first = filed(&mut m, "first", 5_000, true);
        let second = filed(&mut m, "second", 5_000, true);
        let effects = tick(&mut m, 5_000);
        assert!(starts(&effects, first) && !starts(&effects, second), "{effects:?}");
        assert!(m.later_armed(m.tasks.get(second).unwrap()).is_ok(), "the second waits, still armed");
        // The first's agent ends: the second's turn.
        m.update(Action::AgentExited { task: crate::talk::Subject::Task(first) }.sent_by(Origin::System));
        assert!(starts(&tick(&mut m, 6_000), second));
    }

    #[test]
    fn a_snooze_starts_nothing_and_never_touches_an_arm() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        let arms = m.later.arms.clone();
        // Snoozed past its time to start: the snooze replaces it.
        let effects = m.update(Action::TaskSnooze { id, until: 8_000 }.sent_by(Origin::User));
        assert!(!effects.iter().any(|e| matches!(e, Effect::SaveLaterArms { .. })), "{effects:?}");
        let effects = tick(&mut m, 5_000);
        assert!(!starts(&effects, id) && m.later.arms == arms, "{effects:?}");
        assert!(m.tasks.get(id).is_some_and(|t| t.later == Some(Later::back_at(8_000))), "not missed: a snooze");
        // Undo puts its time to start back: passed meanwhile, it is missed, never started late.
        m.update(Action::TaskUndo.sent_by(Origin::User));
        assert!(m.tasks.get(id).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed));
        assert!(!starts(&tick(&mut m, 5_100), id));
        // Undone before its time: still armed as it was, it starts then.
        let early = filed(&mut m, "early", 7_000, true);
        m.update(Action::TaskSnooze { id: early, until: 8_000 }.sent_by(Origin::User));
        m.update(Action::TaskUndo.sent_by(Origin::User));
        assert!(m.later_armed(m.tasks.get(early).unwrap()).is_ok() && starts(&tick(&mut m, 7_000), early));
        // A snooze back at its time: in view, nothing started, no arm needed.
        let other = m.tasks.add("look again".into(), 3, State::Running);
        m.update(Action::TaskSnooze { id: other, until: 9_000 }.sent_by(Origin::User));
        let effects = tick(&mut m, 9_000);
        assert!(!starts(&effects, other) && m.tasks.get(other).is_some_and(|t| t.later.is_none()), "{effects:?}");
        // The person's start keeps a snooze: only a time to start is taken back.
        m.update(Action::TaskSnooze { id: other, until: 20_000 }.sent_by(Origin::User));
        m.later_drop(other, &mut Vec::new());
        assert_eq!(m.tasks.get(other).and_then(|t| t.snoozed_until()), Some(20_000));
    }

    #[test]
    fn the_persons_own_start_takes_its_time_back() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.by_user = true;
        m.start_sharing(id, true, true, None, &mut Vec::new());
        assert!(m.later.arms.is_empty() && m.tasks.get(id).is_some_and(|t| t.later.is_none()));
    }

    #[test]
    fn a_time_on_the_boxs_clock_files_the_task_armed_and_starts_it_then() {
        let mut m = Model::default();
        m.later.read = true;
        // 14:40 in a zone 8 hours behind UTC.
        let (hour, now) = (3_600_000, 22 * 3_600_000 + 40 * 60_000);
        let zone = crate::later::Zone { offset: -8 * 3_600, next: None };
        m.update(Action::SetZone { zone }.sent_by(Origin::System));
        tick(&mut m, now);
        m.update(Action::OpenCompose { text: "tidy the e2e helpers".into() });
        let when = |m: &Model| m.compose_choices().and_then(|c| c.when);
        assert_eq!(when(&m).as_deref(), Some("now"));
        m.update(Action::ComposePicker { mark: Some('~') });
        let rows: Vec<_> = m.picker_menu().unwrap().rows.into_iter().map(|r| (r.name, r.detail)).collect();
        let row = |name: &str, at: &str| (name.to_string(), at.to_string());
        assert_eq!(
            rows,
            [row("now", ""), row("in 1 hour", "15:40"), row("tonight", "22:00"), row("tomorrow", "09:00")]
        );
        m.update(Action::ComposePick { mark: '~', name: Some("tonight".into()) });
        assert_eq!(when(&m).as_deref(), Some("at 22:00"));
        let effects = m.update(Action::ComposeEnter);
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
        assert!(effects.contains(&Effect::Notice { text: "Later · at 22:00".into() }), "{effects:?}");
        let at = now + 7 * hour + 20 * 60_000;
        let task = m.tasks.get(1).unwrap();
        assert_eq!(task.later, Some(Later::start_at(at, None)));
        assert!(m.later_armed(task).is_ok() && m.compose.is_none());
        assert!(starts(&tick(&mut m, at), 1));
    }

    #[test]
    fn an_instance_that_does_not_keep_later_json_offers_no_clock() {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "tidy".into() });
        assert!(!m.compose_pickers().contains(&'~'), "another Taloplex keeps the times");
    }

    #[test]
    fn a_time_picked_that_has_passed_starts_nothing_and_says_so() {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 21 * 3_600_000 + 59 * 60_000);
        m.update(Action::OpenCompose { text: "tidy".into() });
        m.update(Action::ComposePick { mark: '~', name: Some("tonight".into()) });
        tick(&mut m, 22 * 3_600_000 + 60_000);
        let effects = m.update(Action::ComposeEnter);
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
        assert!(effects.contains(&Effect::Notice { text: "tonight has passed · pick another time".into() }));
        assert!(m.tasks.list.is_empty() && m.compose.is_some(), "nothing filed; the box stays");
    }

    #[test]
    fn who_runs_it_is_fixed_when_it_is_filed() {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 1_000);
        m.update(Action::OpenCompose { text: "tidy".into() });
        m.update(Action::ComposePick { mark: '~', name: Some("in 1 hour".into()) });
        m.update(Action::ComposeEnter);
        assert_eq!(m.tasks.get(1).and_then(|t| t.agent.as_deref()), Some("claude"));
        assert!(m.later_armed(m.tasks.get(1).unwrap()).is_ok());
    }

    #[test]
    fn filing_without_starting_keeps_the_time() {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 1_000);
        m.update(Action::OpenCompose { text: "tidy".into() });
        m.update(Action::ComposePick { mark: '~', name: Some("in 1 hour".into()) });
        m.update(Action::ComposeSubmit { open: false }.sent_by(Origin::User));
        let task = m.tasks.get(1).unwrap();
        assert_eq!(task.later.as_ref().and_then(Later::at), Some(1_000 + 3_600_000));
        assert!(m.later_armed(task).is_ok());
    }

    #[test]
    fn a_clients_enter_with_a_time_arms_nothing() {
        let mut m = Model::default();
        m.later.read = true;
        tick(&mut m, 1_000);
        m.update(Action::OpenCompose { text: "tidy".into() });
        m.update(Action::ComposePick { mark: '~', name: Some("in 1 hour".into()) });
        m.update(Action::ComposeSubmit { open: true }.sent_by(Origin::Socket));
        assert!(m.later.arms.is_empty() && m.tasks.get(1).is_none_or(|t| t.later.is_none()));
    }

    #[test]
    fn a_start_from_the_drawer_spends_the_time_too() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.update(Action::TaskTalk { id }.sent_by(Origin::User));
        let effects = m.update(Action::TalkStart.sent_by(Origin::User));
        assert!(starts(&effects, id) && m.later.arms.is_empty(), "{effects:?}");
        assert!(!starts(&tick(&mut m, 5_000), id), "never twice");
    }

    #[test]
    fn a_started_agent_holds_its_runner_until_its_work_ends() {
        let mut m = Model::default();
        // In a terminal: no transcript says its turn.
        let shows = crate::transcript::View::Terminal;
        m.update(Action::SetAgents { claude: Some(vec![]), codex: Some(vec![]), default: None, effort: None, shows });
        tick(&mut m, 1_000);
        let first = filed(&mut m, "first", 5_000, true);
        let second = filed(&mut m, "second", 5_000, true);
        tick(&mut m, 5_000);
        let started =
            Action::AgentStarted { task: crate::talk::Subject::Task(first), session: Some("s".into()), at: 5_100 };
        m.update(started.sent_by(Origin::System));
        assert!(!starts(&tick(&mut m, 5_200), second), "the first still runs");
        assert_eq!(m.later_next(), None, "no frame-by-frame wait for it");
    }

    #[test]
    fn the_most_urgent_gets_the_runner_first() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let low = filed(&mut m, "low", 5_000, true);
        let urgent = filed(&mut m, "urgent", 5_000, true);
        m.tasks.list.iter_mut().find(|t| t.id == urgent).unwrap().priority = 1;
        let effects = tick(&mut m, 5_000);
        assert!(starts(&effects, urgent) && !starts(&effects, low), "{effects:?}");
    }

    #[test]
    fn a_worktree_it_cannot_have_is_missed_not_dropped() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "in a fresh tree", 5_000, false);
        let fresh = crate::later::Fresh { repo: "/r/gone".into(), seed: 1, branch: None };
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        task.later = Some(Later::start_at(5_000, Some(fresh)));
        let task = task.clone();
        m.later_arm(&task);
        tick(&mut m, 5_000);
        assert!(m.tasks.get(id).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed));
    }

    /// Two on one branch due at once, each its own runner: the first has it, the second is missed, as is one later.
    #[test]
    fn a_branch_another_task_took_is_missed_not_dropped() {
        let mut m = city_beside();
        let mut on_branch = |title: &str, agent: &str, at: u64| {
            let id = filed(&mut m, title, at, false);
            let fresh = crate::later::Fresh { repo: "/r/app".into(), seed: 1, branch: Some("feat/map".into()) };
            let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
            (task.agent, task.later) = (Some(agent.into()), Some(Later::start_at(at, Some(fresh))));
            let task = task.clone();
            m.later_arm(&task);
            id
        };
        let first = on_branch("first", "claude", 5_000);
        let second = on_branch("second", "codex", 5_000);
        let third = on_branch("third", "codex", 6_000);
        let effects = tick(&mut m, 5_000);
        assert_eq!(effects.iter().filter(|e| matches!(e, Effect::AddWorktree { there: true, .. })).count(), 1);
        assert!(m.making.iter().any(|making| making.task == first));
        tick(&mut m, 6_000);
        for id in [second, third] {
            assert!(m.tasks.get(id).and_then(|t| t.later.as_ref()).is_some_and(|l| l.missed));
        }
        // Said, whether taken in the same tick or before it, as a start by hand says it.
        let why = |title: &str| format!("{title} did not start: feat/map has a checkout now");
        assert_eq!(m.later.unsaid, [why("second"), why("third")]);
    }

    #[test]
    fn only_the_instance_that_read_the_arms_fires() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.later.read = false;
        assert!(!starts(&tick(&mut m, 5_000), id) && !m.due(5_000), "another instance keeps later.json");
        m.later.read = true;
        assert!(starts(&tick(&mut m, 5_000), id), "read, its time starts it");
    }

    #[test]
    fn only_ottospace_reads_its_arms() {
        let m = Model::default();
        let arms = Action::SetLaterArms { arms: Vec::new() };
        assert_eq!(m.refusal(&arms, Origin::Socket), Some(crate::later::SHELLS_ALONE));
        assert_eq!(m.refusal(&arms, Origin::System), None);
        // A user's is no read of the file: it arms nothing.
        let mut m = Model::default();
        let id = m.tasks.add("t".into(), 3, State::Captured);
        let task = m.tasks.get(id).unwrap().clone();
        let arm = crate::later::Arm { task: id, at: 0, runs: Runs::of(&task), who: None, reply: Vec::new() };
        m.update(Action::SetLaterArms { arms: vec![arm] }.sent_by(Origin::User));
        assert!(m.later.arms.is_empty());
    }
}
