//! A task filed to start at a time starts then, by ottospace's clock: see
//! `crate::later` and `docs/ai/later.md` (Waking).

use super::{Effect, Model, Subject};
use crate::later::{AT_ONCE, Later, Then};
use crate::runner::RunnerId;
use crate::tasks::{Task, TaskId};

/// What a due task's time does now.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Due {
    /// Armed as it is, its runner free: it starts.
    Start(RunnerId),
    /// Passed while ottospace was closed, or not armed as it is: it waits for the person.
    Missed,
}

impl Model {
    /// The person's ↵ with a time on the clock: task `id` starts by itself then, armed as it is
    /// now. Theirs alone.
    pub(crate) fn later_file(&mut self, id: TaskId, later: Later, effects: &mut Vec<Effect>) {
        if !self.by_user {
            return;
        }
        let default = self.default_agent().to_string();
        let Some(task) = self.tasks.get_mut(id) else { return };
        task.later = Some(later);
        // Who runs it is said now: a default changed before its time does not change it.
        task.agent.get_or_insert(default);
        let task = task.clone();
        self.later.arm(&task, self.now);
        effects.push(self.save_later());
    }

    /// The user's Undo. A time to start it puts back that has passed meanwhile is missed: never
    /// a start late, unasked.
    pub(crate) fn later_undo(&mut self) {
        let Some(id) = self.tasks.undo() else { return };
        let now = self.now;
        let task = self.tasks.get_mut(id);
        let passed = |later: &&mut Later| later.then == Then::Start && later.at().is_some_and(|at| at <= now);
        if let Some(later) = task.and_then(|task| task.later.as_mut()).filter(passed) {
            later.missed = true;
        }
    }

    /// Task `id`'s time is taken back: the person started it. Its arm goes; a snooze stays.
    pub(crate) fn later_drop(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if let Some(task) = self.tasks.get_mut(id) {
            task.later = task.later.take().filter(|later| later.then == Then::Back);
        }
        if self.later.disarm(id) {
            effects.push(self.save_later());
        }
    }

    pub(crate) fn save_later(&self) -> Effect {
        Effect::SaveLaterArms { arms: self.later.arms.clone() }
    }

    /// The tasks whose time has come, and what each does now.
    fn later_now(&self, now: u64) -> Vec<(TaskId, Due)> {
        if !self.later.read {
            return Vec::new();
        }
        let mut busy = self.later_at_work();
        let mut due = Vec::new();
        // By priority, then oldest: a runner's slot goes to the most urgent.
        let mut waiting: Vec<&Task> = self.tasks.list.iter().filter(|task| waits(task, now)).collect();
        waiting.sort_by_key(|task| (task.priority, task.id));
        for task in waiting {
            let passed = self.later.since.is_none_or(|since| task.later.as_ref().and_then(Later::at) < Some(since));
            if passed || !self.later.armed(task) {
                due.push((task.id, Due::Missed));
                continue;
            }
            // An agent it cannot start (a saved agent's, a draft untold how): missed, never silent.
            let Some(runner) = self.later_runner(task.id) else {
                due.push((task.id, Due::Missed));
                continue;
            };
            // A fresh worktree it cannot have now: missed, never dropped unsaid.
            if self.later_stuck(task) {
                due.push((task.id, Due::Missed));
                continue;
            }
            if busy.iter().filter(|r| **r == runner).count() < AT_ONCE {
                busy.push(runner);
                due.push((task.id, Due::Start(runner)));
            }
        }
        due
    }

    /// The new worktree `task` was filed with cannot be made now.
    fn later_stuck(&self, task: &Task) -> bool {
        let fresh = task.later.as_ref().and_then(|later| later.worktree.as_ref());
        fresh.is_some_and(|fresh| self.worktree_of(fresh).is_none())
    }

    /// A task's time has come and something happens: `later_fires` would change the model.
    pub(crate) fn later_due(&self, now: u64) -> bool {
        !self.later_now(now).is_empty()
    }

    /// The soonest time of a task waiting to start. One past, held for its runner, is not: a
    /// tick for another reason looks again.
    pub(crate) fn later_next(&self) -> Option<u64> {
        let waiting = self.tasks.list.iter().filter(|task| waits(task, u64::MAX));
        let mut ats: Vec<u64> = waiting.filter_map(|task| task.later.as_ref()?.at()).collect();
        ats.sort_unstable();
        let ahead = ats.iter().copied().find(|at| *at > self.now);
        // Due already (a client's tick passed it unfired): since the first time that is due.
        let now = ats.iter().copied().take_while(|at| *at <= self.now).find(|at| self.later_due(*at));
        now.or(ahead).filter(|_| self.later.read)
    }

    /// The soonest time after `now` of a task armed to start by itself. One whose time passed
    /// starts, waits for its runner (at work) or is missed: never a hold of its own.
    pub(crate) fn later_armed_next(&self) -> Option<u64> {
        let armed = |task: &&Task| waits(task, u64::MAX) && self.later.armed(task);
        let ats = self.tasks.list.iter().filter(armed).filter_map(|task| task.later.as_ref()?.at());
        ats.filter(|at| *at > self.now).min().filter(|_| self.later.read)
    }

    /// On ottospace's clock: each task whose time has come starts, armed as it is and its runner
    /// free (`AT_ONCE`), where it was filed for; or, missed, waits for the person. Never shown.
    pub(crate) fn later_fires(&mut self, effects: &mut Vec<Effect>) {
        self.later.since.get_or_insert(self.now);
        let due = self.later_now(self.now);
        if due.is_empty() {
            return;
        }
        // Consent is spent before any start: a crash after it never starts the task twice.
        for (id, _) in &due {
            self.later.disarm(*id);
        }
        effects.push(self.save_later());
        for (id, due) in due {
            // Asked again: one started just now may be on the same branch.
            let stuck = self.tasks.get(id).is_some_and(|task| self.later_stuck(task));
            let Some(task) = self.tasks.get_mut(id) else { continue };
            let Some(later) = task.later.as_mut() else { continue };
            let runner = match due {
                Due::Start(runner) if !stuck => runner,
                _ => {
                    later.missed = true;
                    continue;
                }
            };
            let fresh = later.worktree.clone().filter(|_| task.machine.is_none());
            task.later = None;
            // Kept until git makes it (`worktree_made`): failing, the next Start makes it.
            task.fresh = fresh.clone();
            self.later.started.push((id, runner));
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
        self.later.started.iter().filter(|(id, _)| at_work(id)).map(|(_, runner)| *runner).collect()
    }

    /// The runner task `id`'s agent would start on.
    fn later_runner(&self, id: TaskId) -> Option<RunnerId> {
        Some(self.agent_start(&Subject::Task(id))?.0.runner())
    }
}

/// `task` waits to start at a time not after `now`: filed, never started, not missed.
fn waits(task: &Task, now: u64) -> bool {
    let at = task.later.as_ref().filter(|later| later.then == Then::Start && !later.missed).and_then(Later::at);
    at.is_some_and(|at| at <= now) && super::unstarted(task)
}

#[cfg(test)]
mod tests {
    use crate::later::{Later, Runs};
    use crate::model::{Action, Effect, Model, Origin};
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
            m.later.arm(&task, 0);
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
        m.later.arm(&task, 0);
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
        m.later.arm(&task, 0);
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
        assert!(m.later.armed(m.tasks.get(second).unwrap()), "the second waits, still armed");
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
        assert!(m.later.armed(m.tasks.get(early).unwrap()) && starts(&tick(&mut m, 7_000), early));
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
        assert!(m.later.armed(task) && m.compose.is_none());
        assert!(starts(&tick(&mut m, at), 1));
    }

    #[test]
    fn an_instance_that_does_not_keep_later_json_offers_no_clock() {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "tidy".into() });
        assert!(!m.compose_pickers().contains(&'~'), "another ottospace keeps the times");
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
        assert!(m.later.armed(m.tasks.get(1).unwrap()));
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
        assert!(m.later.armed(task));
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
        m.later.arm(&task, 0);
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
            m.later.arm(&task, 0);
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
        let arm = crate::later::Arm { task: id, at: 0, runs: Runs::of(&task) };
        m.update(Action::SetLaterArms { arms: vec![arm] }.sent_by(Origin::User));
        assert!(m.later.arms.is_empty());
    }
}
