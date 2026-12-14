//! A task filed to start at a time starts then, by ottospace's clock (`later` flag): see
//! `crate::later` and `docs/ai/later.md` (Waking).

use super::{Effect, Model, Subject};
use crate::features::Feature;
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
    /// Task `id`'s time is taken back: the person started it. Its arm goes.
    pub(crate) fn later_drop(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if let Some(task) = self.tasks.list.iter_mut().find(|task| task.id == id) {
            task.later = None;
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
        if !self.features.on(Feature::Later) {
            return Vec::new();
        }
        let mut busy = self.later_at_work();
        let mut due = Vec::new();
        for task in self.tasks.list.iter().filter(|task| waits(task, now)) {
            let passed = self.later.since.is_none_or(|since| task.later.as_ref().and_then(Later::at) < Some(since));
            if passed || !self.later.armed(task) {
                due.push((task.id, Due::Missed));
                continue;
            }
            let Some(runner) = self.later_runner(task.id) else { continue };
            if busy.iter().filter(|r| **r == runner).count() < AT_ONCE {
                busy.push(runner);
                due.push((task.id, Due::Start(runner)));
            }
        }
        due
    }

    /// A task's time has come and something happens: `later_fires` would change the model.
    pub(crate) fn later_due(&self, now: u64) -> bool {
        !self.later_now(now).is_empty()
    }

    /// The soonest time of a task waiting to start.
    pub(crate) fn later_next(&self) -> Option<u64> {
        let waiting = self.tasks.list.iter().filter(|task| waits(task, u64::MAX));
        waiting.filter_map(|task| task.later.as_ref()?.at()).min().filter(|_| self.features.on(Feature::Later))
    }

    /// On ottospace's clock: each task whose time has come starts, armed as it is and its runner
    /// free (`AT_ONCE`), where it was filed for; or, missed, waits for the person. Never shown.
    pub(crate) fn later_fires(&mut self, effects: &mut Vec<Effect>) {
        if !self.features.on(Feature::Later) {
            return;
        }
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
            let Some(task) = self.tasks.list.iter_mut().find(|task| task.id == id) else { continue };
            let Some(later) = task.later.as_mut() else { continue };
            let Due::Start(runner) = due else {
                later.missed = true;
                continue;
            };
            let fresh = later.worktree.clone();
            task.later = None;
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
            let turn = self.chat(&subject).is_some_and(|chat| chat.transcript.turn.is_some());
            self.starting.iter().any(|(of, _)| *of == subject)
                || self.making.iter().any(|making| making.task == *id)
                || (self.agents.contains(&subject) && turn)
        };
        self.later.started.iter().filter(|(id, _)| at_work(id)).map(|(_, runner)| *runner).collect()
    }

    /// The runner task `id`'s agent would start on.
    fn later_runner(&self, id: TaskId) -> Option<RunnerId> {
        match self.agent_start(&Subject::Task(id))?.0 {
            crate::agents::Start::New(launch) => Some(launch.runner),
            crate::agents::Start::Resume { runner, .. } => Some(runner),
        }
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
    fn the_persons_own_start_takes_its_time_back() {
        let mut m = Model::default();
        tick(&mut m, 1_000);
        let id = filed(&mut m, "tidy the e2e helpers", 5_000, true);
        m.by_user = true;
        m.start_sharing(id, true, true, &mut Vec::new());
        assert!(m.later.arms.is_empty() && m.tasks.get(id).is_some_and(|t| t.later.is_none()));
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
