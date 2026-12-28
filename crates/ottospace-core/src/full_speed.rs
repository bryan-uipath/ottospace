//! Who runs at full speed (`docs/ai/full-speed.md`): of the tasks whose agents' commands load the Mac,
//! those most urgent; the rest run slower, as in call mode. Pure: the shell measures, and slows.

use serde::Serialize;

use crate::features::Feature;
use crate::model::Model;
use crate::model::spaces::Owner;
use crate::status_bar::Holder;
use crate::tasks::{Task, TaskId};

/// How many have full speed while the user works and the Mac is busy.
pub const FULL: usize = 2;
/// The CPU that makes work heavy, in millionths of the Mac's: 10%. Under 1% for `LOOKS` it is over:
/// far apart, as slowed work uses less.
pub const HEAVY: u64 = 100_000;
pub const LIGHT: u64 = 10_000;
const LOOKS: u8 = 3;
/// The Mac's CPU, in percent, that makes it busy when seen twice, and the one that ends it after
/// `CALM_LOOKS`.
const BUSY: u8 = 90;
const CALM: u8 = 50;
const BUSY_LOOKS: u8 = 2;
const CALM_LOOKS: u8 = 5;
/// The priority of work of no task: a task's default.
const NO_TASK: u8 = 3;
/// What a client's made-up load answers.
pub const LOAD_SHELLS: &str = "only Taloplex measures what agents run";

/// The sampler's memory between two looks, so that only a change is told to the model.
#[derive(Debug, Default)]
pub struct Watch {
    /// Heavy work, the first to be so first, each with its looks under `LIGHT` in a row.
    heavy: Vec<(Owner, u8)>,
    busy: bool,
    /// The looks in a row that say `busy` is over, or begins.
    turning: u8,
}

/// What a look found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub heavy: Vec<Owner>,
    pub busy: bool,
}

impl Watch {
    /// One look, every 2 s: what each one's agents' commands use, and the Mac's CPU (`None`: not read).
    pub fn look(&mut self, loads: &[(Owner, u64)], cpu: Option<u8>) -> Heard {
        let load = |of: &Owner| loads.iter().filter(|(o, _)| o == of).map(|(_, n)| n).sum::<u64>();
        for (of, light) in &mut self.heavy {
            *light = if load(of) < LIGHT { *light + 1 } else { 0 };
        }
        self.heavy.retain(|(_, light)| *light < LOOKS);
        for (of, _) in loads {
            if load(of) >= HEAVY && !self.heavy.iter().any(|(o, _)| o == of) {
                self.heavy.push((of.clone(), 0));
            }
        }
        if let Some(cpu) = cpu {
            let turns = if self.busy { cpu <= CALM } else { cpu >= BUSY };
            self.turning = if turns { self.turning + 1 } else { 0 };
            if self.turning >= if self.busy { CALM_LOOKS } else { BUSY_LOOKS } {
                (self.busy, self.turning) = (!self.busy, 0);
            }
        }
        Heard { heavy: self.heavy.iter().map(|(of, _)| of.clone()).collect(), busy: self.busy }
    }
}

/// Heavy work: one task's, or one session's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    /// Its number, never used again: a menu's item stands for it.
    pub id: u32,
    pub of: Owner,
    /// The user gave it full speed, over every rule, until it is over.
    pub pushed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FullSpeed {
    /// The first to be heavy first.
    pub works: Vec<Work>,
    pub busy: bool,
    last: u32,
}

/// What a row says of heavy work that a rule touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Slowed,
    /// At full speed by the user's push.
    Pushed,
}

impl Pace {
    pub fn word(self) -> &'static str {
        match self {
            Pace::Slowed => "slowed",
            Pace::Pushed => "full speed",
        }
    }
}

impl Model {
    /// A look that found something else than the last: a push ends with its work.
    pub(crate) fn work_heard(&mut self, heard: Heard) {
        let held = std::mem::take(&mut self.full_speed.works);
        self.full_speed.busy = heard.busy;
        for of in heard.heavy {
            let work = held.iter().find(|work| work.of == of).cloned().unwrap_or_else(|| {
                self.full_speed.last += 1;
                Work { id: self.full_speed.last, of, pushed: false }
            });
            self.full_speed.works.push(work);
        }
    }

    /// The user's push of slowed work to full speed, or its end.
    pub(crate) fn push_work(&mut self, id: u32) {
        if self.pace(id).is_some()
            && let Some(work) = self.full_speed.works.iter_mut().find(|work| work.id == id)
        {
            work.pushed = !work.pushed;
        }
    }

    /// Whether work is slowed, or pushed. `None`: it runs at full speed by the rules.
    pub fn pace(&self, id: u32) -> Option<Pace> {
        let works = &self.full_speed.works;
        let work = works.iter().find(|work| work.id == id)?;
        if work.pushed {
            return Some(Pace::Pushed);
        }
        // A call slows all; else only while the user works (no Curtain) and the Mac is busy.
        let ranked = self.features.on(Feature::FullSpeed) && self.full_speed.busy && self.curtain.is_none();
        let rank = |work: &Work| (self.work_priority(&work.of), work.id);
        let before = || works.iter().filter(|w| !w.pushed && rank(w) < rank(work)).count();
        (self.call_mode.on() || ranked && before() >= FULL).then_some(Pace::Slowed)
    }

    /// Whether what agents run for `of` runs slower now: light work too, in a call.
    pub fn gives_way(&self, of: &Owner) -> bool {
        match self.full_speed.works.iter().find(|work| work.of == *of) {
            Some(work) => self.pace(work.id) == Some(Pace::Slowed),
            None => self.call_mode.on(),
        }
    }

    /// The work slowed or pushed, the most urgent first: the phone's menu.
    pub fn paced(&self) -> Vec<(u32, Pace)> {
        let mut works: Vec<&Work> = self.full_speed.works.iter().collect();
        works.sort_by_key(|work| (self.work_priority(&work.of), work.id));
        works.into_iter().filter_map(|work| Some((work.id, self.pace(work.id)?))).collect()
    }

    /// A task's heavy work, when slowed or pushed.
    pub fn task_pace(&self, id: TaskId) -> Option<(u32, Pace)> {
        let work = self.full_speed.works.iter().find(|work| self.work_task(&work.of) == Some(id))?;
        Some((work.id, self.pace(work.id)?))
    }

    /// Its menu item: `Run at full speed: Fix the form`; pushed, checked.
    pub(crate) fn pace_label(&self, id: u32, named: bool) -> String {
        let (Some(pace), Some(work)) = (self.pace(id), self.full_speed.works.iter().find(|work| work.id == id)) else {
            return "Full speed".into();
        };
        let words = if pace == Pace::Pushed { "✓ Full speed" } else { "Run at full speed" };
        if !named {
            return words.into();
        }
        let task = self.work_task(&work.of).and_then(|id| self.tasks.get(id));
        let title =
            task.map_or_else(|| self.space_title(&work.of), |t| t.shown_name(self.briefing().names).to_string());
        format!("{words}: {}", crate::ax::truncate(&title, 48))
    }

    /// Whose work a tree of processes is: a conversation's agent's its own task's, though several
    /// share a workspace; a pane's its workspace's.
    pub fn holder_work(&self, holder: &Holder, space: &Owner) -> Owner {
        match holder {
            Holder::Agent(crate::talk::Subject::Task(id)) => Owner::Task { id: self.tasks.host(*id) },
            _ => space.clone(),
        }
    }

    /// The task heavy work is for: its own, else (done, in a workspace that goes on) its workspace's.
    fn work_task(&self, of: &Owner) -> Option<TaskId> {
        let own = of.task().filter(|id| self.tasks.get(*id).is_some_and(Task::undone));
        own.or_else(|| self.space_task(of))
    }

    fn work_priority(&self, of: &Owner) -> u8 {
        self.work_task(of).and_then(|id| self.tasks.get(id)).map_or(NO_TASK, |task| task.priority)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call_mode::{Mode, USERS_ALONE};
    use crate::model::{Action, Origin};
    use crate::row_menu::{Item, MenuOf};

    fn of(id: TaskId) -> Owner {
        Owner::Task { id }
    }

    /// Tasks of these priorities, all heavy in this order, on a busy Mac.
    fn busy(priorities: &[u8]) -> (Model, Vec<TaskId>) {
        let mut m = Model::default();
        for (n, priority) in (1..).zip(priorities) {
            let (title, state) = (format!("made up {n}"), crate::tasks::State::Running);
            let add = Action::TaskAdd { title, priority: *priority, state, tab: None, assign: Default::default() };
            m.update(add.sent_by(Origin::User));
        }
        let mut ids: Vec<TaskId> = m.tasks.inbox().into_iter().map(|(_, task)| task.id).collect();
        ids.sort();
        hear(&mut m, &ids, true);
        (m, ids)
    }

    fn hear(m: &mut Model, ids: &[TaskId], busy: bool) {
        let heavy = ids.iter().map(|id| of(*id)).collect();
        m.update(Action::WorkHeard { heavy, busy }.sent_by(Origin::System));
    }

    fn slowed(m: &Model, ids: &[TaskId]) -> Vec<bool> {
        ids.iter().map(|id| m.gives_way(&of(*id))).collect()
    }

    #[test]
    fn work_is_heavy_from_a_tenth_and_until_it_rests() {
        let mut w = Watch::default();
        let mut heavy = |load| w.look(&[(of(1), load)], None).heavy.len();
        assert_eq!([heavy(HEAVY - 1), heavy(HEAVY), heavy(LIGHT)], [0, 1, 1], "slowed, it uses less");
        assert_eq!([heavy(0), heavy(0), heavy(LIGHT)], [1, 1, 1], "a pause between two builds");
        assert_eq!([heavy(0), heavy(0), heavy(0)], [1, 1, 0]);
        // A task's agent and its terminal add up; one gone is over too.
        assert_eq!(w.look(&[(of(2), HEAVY / 2), (of(2), HEAVY / 2)], None).heavy, [of(2)]);
        assert_eq!((0..3).map(|_| w.look(&[], None).heavy.len()).collect::<Vec<_>>(), [1, 1, 0]);
    }

    #[test]
    fn the_mac_is_busy_after_two_looks_and_until_five_calm_ones() {
        let mut w = Watch::default();
        let mut busy = |cpu: &[u8]| cpu.iter().map(|n| w.look(&[], Some(*n)).busy).collect::<Vec<_>>();
        assert_eq!(busy(&[95, 60, 95, 95]), [false, false, false, true]);
        assert_eq!(busy(&[40, 40, 40, 40, 70, 40, 40, 40, 40]), [true; 9]);
        assert_eq!(busy(&[40]), [false]);
    }

    #[test]
    fn the_two_most_urgent_have_full_speed_the_first_to_be_heavy_among_equals() {
        let (mut m, ids) = busy(&[3, 3, 1, 3]);
        assert_eq!(slowed(&m, &ids), [false, true, false, true]);
        m.tasks.set_priority(ids[3], 1);
        assert_eq!(slowed(&m, &ids), [true, true, false, false], "at once");
        // The task on show has no place of its own.
        m.update(Action::TaskGo { id: Some(ids[0]) }.sent_by(Origin::User));
        assert_eq!(slowed(&m, &ids), [true, true, false, false]);
        // One done with its work: the next has its place.
        hear(&mut m, &[ids[0], ids[1], ids[2]], true);
        assert_eq!(slowed(&m, &ids[..3]), [false, true, false]);
    }

    #[test]
    fn none_is_slowed_with_room_under_the_curtain_or_the_flag_off() {
        let (mut m, ids) = busy(&[3, 3, 3]);
        assert_eq!(slowed(&m, &ids), [false, false, true]);
        m.update(Action::CurtainDraw { now: 0, seed: 0 }.sent_by(Origin::User));
        assert_eq!(slowed(&m, &ids), [false; 3]);
        // A call wins over the Curtain.
        m.update(Action::CallMode { mode: Mode::On }.sent_by(Origin::System));
        assert_eq!(slowed(&m, &ids), [true; 3]);
        let (mut m, ids) = busy(&[3, 3, 3]);
        hear(&mut m, &ids, false);
        assert_eq!(slowed(&m, &ids), [false; 3]);
        let (mut m, ids) = busy(&[3, 3, 3]);
        m.features = m.features.with(Feature::FullSpeed, false);
        assert_eq!(slowed(&m, &ids), [false; 3]);
    }

    #[test]
    fn a_push_outranks_a_call_takes_no_place_and_ends_with_its_work() {
        let (mut m, ids) = busy(&[3, 3, 3]);
        let last = m.task_pace(ids[2]).unwrap();
        assert_eq!(last.1, Pace::Slowed);
        let push = Action::WorkPush { work: last.0 };
        assert_eq!(m.refusal(&push, Origin::Socket), Some(USERS_ALONE));
        m.update(push.clone().sent_by(Origin::User));
        assert_eq!(slowed(&m, &ids), [false; 3]);
        m.update(Action::CallMode { mode: Mode::On }.sent_by(Origin::System));
        assert_eq!(slowed(&m, &ids), [true, true, false]);
        assert!(m.gives_way(&of(99)), "light work too, in a call");
        m.update(push.sent_by(Origin::User));
        assert_eq!(slowed(&m, &ids), [true; 3], "undone");
        m.push_work(last.0);
        hear(&mut m, &ids[..2], true);
        hear(&mut m, &ids, true);
        assert_eq!(slowed(&m, &ids), [true; 3], "its next work is not pushed");
    }

    #[test]
    fn the_phones_menu_and_the_tasks_own_push_it() {
        let (mut m, ids) = busy(&[3, 3, 5]);
        let (work, _) = m.task_pace(ids[2]).unwrap();
        m.open_section(crate::model::Section::Tasks, &mut Vec::new());
        for (row, label) in [
            (MenuOf::CallMode, "Run at full speed: made up 3"),
            (MenuOf::Row(crate::list::ListRow::Task(ids[2])), "Run at full speed"),
        ] {
            m.update(Action::RowMenu { row: row.clone(), dots: None, keys: false }.sent_by(Origin::User));
            let (_, items) = m.row_menu().unwrap();
            let at = items.iter().position(|item| *item == Item::FullSpeed(work)).unwrap();
            assert_eq!(m.menu_label(items[at]), label);
            let choose = Action::RowMenuChoose { index: Some(at) };
            assert_eq!(m.refusal(&choose, Origin::Socket), Some(USERS_ALONE));
            m.update(choose.sent_by(Origin::User));
            assert_eq!(m.task_pace(ids[2]), Some((work, Pace::Pushed)), "{row:?}");
            m.push_work(work);
        }
    }
}
