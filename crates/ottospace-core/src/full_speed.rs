//! Who runs at full speed (`docs/ai/full-speed.md`): of the tasks whose agents' commands load the Mac,
//! those most urgent; the rest run slower, as in call mode. Pure: the shell measures, and slows.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::features::Feature;
use crate::model::Model;
use crate::model::spaces::Owner;
use crate::row_menu::MENU_TITLE;
use crate::status_bar::Holder;
use crate::talk::Subject;
use crate::tasks::{State, Task, TaskId};

/// How many have full speed while the user works and the Mac is busy.
pub const FULL: usize = 2;
/// The CPU that makes work heavy, in millionths of the Mac's: 10%. Under 1% for `LOOKS` it is over:
/// far apart, as slowed work uses less.
pub const HEAVY: u64 = 100_000;
pub const LIGHT: u64 = 10_000;
/// Work already slowed is heavy from 2%: the efficiency cores are all it has.
const HEAVY_SLOWED: u64 = 20_000;
const LOOKS: u8 = 3;
/// The Mac's CPU, in percent, that makes it busy when seen twice, and the one that ends it after
/// `CALM_LOOKS`.
const BUSY: u8 = 90;
const CALM: u8 = 50;
const BUSY_LOOKS: u8 = 2;
const CALM_LOOKS: u8 = 5;
/// From this priority on (P4, P5) work has no full speed on a busy Mac while the user works, a place free or not.
const LOW: u8 = 4;
/// The priority of work of no task: a task's default.
const NO_TASK: u8 = 3;
/// What a client's made-up load answers.
pub const LOAD_SHELLS: &str = "only Taloplex measures what agents run";

/// One root's load: what its agents' commands use, for whose work, and whether they run slower now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Load {
    pub pid: i32,
    pub of: Owner,
    pub slow: bool,
    pub cpu: u64,
}

/// The sampler's memory between two looks, so that only a change is told to the model.
#[derive(Debug, Default)]
pub struct Watch {
    /// Heavy work, the first to be so first: its number, whose, and its looks under `LIGHT` in a row.
    heavy: Vec<(u32, Owner, u8)>,
    /// The last number given.
    last: u32,
    /// Whose each root was at the last look.
    roots: Vec<(i32, Owner)>,
    busy: bool,
    /// The looks in a row that say `busy` is over, or begins.
    turning: u8,
}

/// What a look found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// Each one's number, never given again, and whose it is.
    pub heavy: Vec<(u32, Owner)>,
    pub busy: bool,
}

impl Watch {
    /// One look, every 2 s: each root's load, and the Mac's CPU (`None`: not read).
    pub fn look(&mut self, loads: &[Load], cpu: Option<u8>) -> Heard {
        // A terminal's work goes on for another task (its own done, its workspace joined): the same work.
        for (pid, was) in std::mem::take(&mut self.roots) {
            let now = loads.iter().find(|l| l.pid == pid).map(|l| &l.of).filter(|now| **now != was);
            if let Some(now) = now
                && !loads.iter().any(|l| l.of == was)
                && !self.heavy.iter().any(|(_, of, _)| of == now)
                && let Some(work) = self.heavy.iter_mut().find(|(_, of, _)| *of == was)
            {
                work.1 = now.clone();
            }
        }
        self.roots = loads.iter().map(|l| (l.pid, l.of.clone())).collect();
        let load = |of: &Owner| loads.iter().filter(|l| l.of == *of).map(|l| l.cpu).sum::<u64>();
        for (_, of, light) in &mut self.heavy {
            *light = if load(of) < LIGHT { *light + 1 } else { 0 };
        }
        self.heavy.retain(|(_, _, light)| *light < LOOKS);
        for l in loads {
            let least = if l.slow { HEAVY_SLOWED } else { HEAVY };
            if load(&l.of) >= least && !self.heavy.iter().any(|(_, of, _)| *of == l.of) {
                self.last += 1;
                self.heavy.push((self.last, l.of.clone(), 0));
            }
        }
        if let Some(cpu) = cpu {
            let turns = if self.busy { cpu <= CALM } else { cpu >= BUSY };
            self.turning = if turns { self.turning + 1 } else { 0 };
            if self.turning >= if self.busy { CALM_LOOKS } else { BUSY_LOOKS } {
                (self.busy, self.turning) = (!self.busy, 0);
            }
        }
        Heard { heavy: self.heavy.iter().map(|(id, of, _)| (*id, of.clone())).collect(), busy: self.busy }
    }
}

/// Heavy work: one task's, or one session's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    /// Its number (`Heard::heavy`): a menu's item stands for it.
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
    /// The work the open menu lists, as it opened: a look must not close it under the pointer.
    pub(crate) listed: Vec<u32>,
    /// The tasks the user slowed, until undone, pushed, done, on a machine or a restart.
    slower: BTreeSet<TaskId>,
}

/// What a row says of work that a rule touches.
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
        let pushed = |id| held.iter().any(|work| work.id == id && work.pushed);
        // Work come to a task the user slowed (another's terminal) leaves its push behind.
        let slower = |of: &Owner| of.task().is_some_and(|id| self.full_speed.slower.contains(&id));
        let works = heard.heavy.into_iter().map(|(id, of)| Work { id, pushed: pushed(id) && !slower(&of), of });
        self.full_speed.works = works.collect();
    }

    /// `Run slower` ends once its task is done or on a machine: back, it is not slowed by itself.
    pub(crate) fn settle_slower(&mut self) {
        let tasks = &self.tasks;
        let here = |task: &Task| task.undone() && task.machine.is_none();
        self.full_speed.slower.retain(|id| tasks.get(*id).is_some_and(here));
    }

    /// The user's push of slowed work to full speed, or its end.
    pub(crate) fn push_work(&mut self, id: u32) {
        if self.pace(id).is_some()
            && let Some(work) = self.full_speed.works.iter_mut().find(|work| work.id == id)
        {
            work.pushed = !work.pushed;
            // The last pick wins.
            if let Some(task) = work.of.task() {
                self.full_speed.slower.remove(&task);
            }
        }
    }

    /// The user's `Run slower` on a task, or its end: over every rule, the Curtain and priority too.
    pub(crate) fn slow_task(&mut self, id: TaskId) {
        if self.full_speed.slower.remove(&id) || !self.slowable(id) {
            return;
        }
        self.full_speed.slower.insert(id);
        for work in self.full_speed.works.iter_mut().filter(|work| work.of.task() == Some(id)) {
            work.pushed = false;
        }
    }

    /// Whether a task's menu offers `Run slower`: begun, and on this Mac.
    pub(crate) fn slowable(&self, id: TaskId) -> bool {
        let begun = |task: &Task| task.undone() && !matches!(task.shown(), State::Captured | State::Triaged);
        let here = |task: &Task| task.machine.is_none() && task.member_of.is_none();
        let on = self.features.on(Feature::FullSpeed);
        on && (self.slower(id) || self.tasks.get(id).is_some_and(|task| begun(task) && here(task)))
    }

    /// Whether the user slowed this task.
    pub(crate) fn slower(&self, id: TaskId) -> bool {
        self.features.on(Feature::FullSpeed) && self.full_speed.slower.contains(&id)
    }

    /// Whether priority decides who has full speed: the Mac is busy while the user works (no Curtain).
    fn ranks(&self) -> bool {
        self.features.on(Feature::FullSpeed) && self.full_speed.busy && self.curtain.is_none()
    }

    /// Slowed whatever else runs: by the user, or low on a busy Mac while the user works (no Curtain).
    fn held_back(&self, of: &Owner) -> bool {
        let low = || self.ranks() && self.work_priority(of) >= LOW;
        of.task().is_some_and(|id| self.slower(id)) || low()
    }

    /// Whether work is slowed, or pushed. `None`: it runs at full speed by the rules.
    pub fn pace(&self, id: u32) -> Option<Pace> {
        let works = &self.full_speed.works;
        let work = works.iter().find(|work| work.id == id)?;
        if work.pushed {
            return Some(Pace::Pushed);
        }
        // A call slows all, as a hold does its task; else only while the user works (no Curtain) and the Mac is busy.
        let rank = |work: &Work| (self.work_priority(&work.of), work.id);
        let before = || works.iter().filter(|w| !w.pushed && !self.held_back(&w.of) && rank(w) < rank(work)).count();
        (self.call_mode.on() || self.held_back(&work.of) || self.ranks() && before() >= FULL).then_some(Pace::Slowed)
    }

    /// Whether what agents run for `of` runs slower now: light work too, in a call or held back.
    pub fn gives_way(&self, of: &Owner) -> bool {
        match self.full_speed.works.iter().find(|work| work.of == *of) {
            Some(work) => self.pace(work.id) == Some(Pace::Slowed),
            None => self.call_mode.on() || self.held_back(of),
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
        let work = self.full_speed.works.iter().find(|work| work.of.task() == Some(id))?;
        Some((work.id, self.pace(work.id)?))
    }

    /// What its row says. One held back says so while its work is light too: on a full Mac, slowed work
    /// may get too little of it to be heavy.
    pub(crate) fn row_pace(&self, id: TaskId) -> Option<Pace> {
        // A call's host has its members' state while they work.
        let runs = |task: &Task| [task.state, task.shown()].contains(&State::Running) && task.machine.is_none();
        let held = || self.tasks.get(id).is_some_and(runs) && self.held_back(&Owner::Task { id });
        let pace = self.task_pace(id).map(|(_, pace)| pace);
        pace.or_else(|| (self.slower(id) || held()).then_some(Pace::Slowed))
    }

    /// Its menu item: `Run at full speed: Fix the form`; pushed, checked.
    pub(crate) fn pace_label(&self, id: u32, named: bool) -> String {
        let words = match self.pace(id) {
            Some(Pace::Slowed) => "Run at full speed",
            Some(Pace::Pushed) => "✓ Full speed",
            // Since the menu opened.
            None => "No longer slowed",
        };
        let Some(work) = self.full_speed.works.iter().find(|work| work.id == id).filter(|_| named) else {
            return words.into();
        };
        let task = work.of.task().and_then(|id| self.tasks.get(id));
        let title =
            task.map_or_else(|| self.space_title(&work.of), |t| t.shown_name(self.briefing().names).to_string());
        format!("{words}: {}", crate::ax::truncate(&title, MENU_TITLE))
    }

    /// Whose work a tree of processes is: its conversation's task's while not done, else the task in
    /// front in its workspace; a session's or a workspace's of no task.
    pub(crate) fn holder_work(&self, holder: &Holder, space: &Owner) -> Owner {
        let own = match holder {
            Holder::Agent(Subject::Task(id)) => Some(self.tasks.host(*id)),
            _ => None,
        };
        let own = own.filter(|id| self.tasks.get(*id).is_some_and(Task::undone));
        own.or_else(|| self.space_task(space)).map_or_else(|| space.clone(), |id| Owner::Task { id })
    }

    fn work_priority(&self, of: &Owner) -> u8 {
        of.task().and_then(|id| self.tasks.get(id)).map_or(NO_TASK, |task| task.priority)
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
        let heavy = ids.iter().map(|id| (*id as u32, of(*id))).collect();
        m.update(Action::WorkHeard { heavy, busy }.sent_by(Origin::System));
    }

    fn slowed(m: &Model, ids: &[TaskId]) -> Vec<bool> {
        ids.iter().map(|id| m.gives_way(&of(*id))).collect()
    }

    fn load(pid: i32, id: TaskId, cpu: u64) -> Load {
        Load { pid, of: of(id), slow: false, cpu }
    }

    #[test]
    fn work_is_heavy_from_a_tenth_and_until_it_rests() {
        let mut w = Watch::default();
        let mut heavy = |cpu| w.look(&[load(1, 1, cpu)], None).heavy.len();
        assert_eq!([heavy(HEAVY - 1), heavy(HEAVY), heavy(LIGHT)], [0, 1, 1], "slowed, it uses less");
        assert_eq!([heavy(0), heavy(0), heavy(LIGHT)], [1, 1, 1], "a pause between two builds");
        assert_eq!([heavy(0), heavy(0), heavy(0)], [1, 1, 0]);
        // A task's agent and its terminal add up; one gone is over too, and its next has a new number.
        let two = [load(1, 2, HEAVY / 2), load(2, 2, HEAVY / 2)];
        assert_eq!(w.look(&two, None).heavy, [(2, of(2))]);
        let light = [load(1, 2, LIGHT / 2), load(2, 2, LIGHT / 2)];
        assert!((0..4).all(|_| w.look(&light, None).heavy.len() == 1), "together, not at rest");
        assert_eq!((0..3).map(|_| w.look(&[], None).heavy.len()).collect::<Vec<_>>(), [1, 1, 0]);
        assert_eq!(w.look(&two, None).heavy, [(3, of(2))]);
        // Begun in a call: it has a share of four cores.
        let slow = Load { slow: true, ..load(3, 4, HEAVY_SLOWED) };
        assert_eq!(w.look(&[slow], None).heavy.last(), Some(&(4, of(4))));
    }

    #[test]
    fn work_that_changes_task_is_the_same_work() {
        let mut w = Watch::default();
        w.look(&[load(1, 1, HEAVY)], None);
        assert_eq!(w.look(&[load(1, 2, HEAVY)], None).heavy, [(1, of(2))], "its task done, the next in front");
        // Task 1's other terminal still its own: another work.
        w.look(&[load(1, 1, HEAVY), load(2, 1, HEAVY)], None);
        let heavy = w.look(&[load(1, 1, HEAVY), load(2, 3, HEAVY)], None).heavy;
        assert_eq!(heavy.iter().map(|(_, of)| of.clone()).collect::<Vec<_>>(), [of(1), of(3)]);
    }

    #[test]
    fn a_done_tasks_terminal_works_for_the_one_left_in_its_workspace() {
        let (mut m, ids) = busy(&[3, 1]);
        m.update(Action::TaskGo { id: Some(ids[0]) }.sent_by(Origin::User));
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::Kind::Terminal }.sent_by(Origin::User));
        let space = m.spaces.iter_mut().find(|space| space.of == of(ids[0])).expect("its space");
        space.joined.push(ids[1]);
        let agent = |id| Holder::Agent(Subject::Task(id));
        assert_eq!(m.holder_work(&agent(ids[1]), &of(ids[0])), of(ids[1]), "each its own");
        assert_eq!(m.holder_work(&Holder::Pane(1), &of(ids[0])), of(ids[0]));
        m.tasks.set_state(ids[0], crate::tasks::State::Done);
        for holder in [agent(ids[0]), agent(ids[1]), Holder::Pane(1)] {
            assert_eq!(m.holder_work(&holder, &of(ids[0])), of(ids[1]), "one task, one place: {holder:?}");
        }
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
    fn low_work_is_slowed_once_the_mac_is_busy_and_back_once_it_is_not() {
        let (mut m, ids) = busy(&[4, 5, 3]);
        assert_eq!(slowed(&m, &ids), [true, true, false], "though a place is free");
        hear(&mut m, &ids, false);
        assert_eq!(slowed(&m, &ids), [false; 3], "the Mac not busy");
        assert_eq!(m.row_pace(ids[0]), None);
        hear(&mut m, &ids, true);
        assert_eq!(slowed(&m, &ids), [true, true, false], "at full speed as the Mac became busy");
        hear(&mut m, &[], true);
        assert_eq!(slowed(&m, &ids), [true, true, false], "light work");
        assert_eq!(m.row_pace(ids[0]), Some(Pace::Slowed), "and its row says so");
        m.tasks.set_state(ids[0], State::NeedsYou);
        assert_eq!(m.row_pace(ids[0]), None, "nothing runs");
        m.tasks.set_priority(ids[0], 3);
        assert_eq!(slowed(&m, &ids), [false, true, false], "at once");
        m.update(Action::CurtainDraw { now: 0, seed: 0 }.sent_by(Origin::User));
        assert_eq!(slowed(&m, &ids), [false; 3]);
        let (mut m, ids) = busy(&[4]);
        let (work, _) = m.task_pace(ids[0]).unwrap();
        m.push_work(work);
        assert_eq!(slowed(&m, &ids), [false], "a push is over it");
        m.push_work(work);
        m.features = m.features.with(Feature::FullSpeed, false);
        assert_eq!(slowed(&m, &ids), [false]);
    }

    #[test]
    fn the_user_slows_a_task_until_undone_pushed_or_done() {
        let (mut m, ids) = busy(&[1, 3, 3]);
        let slow = Action::TaskSlow { id: ids[0] };
        assert_eq!(m.refusal(&slow, Origin::Socket), Some(USERS_ALONE));
        m.update(slow.clone().sent_by(Origin::User));
        assert_eq!(slowed(&m, &ids), [true, false, false], "its place is the next one's");
        hear(&mut m, &[], false);
        m.update(Action::CurtainDraw { now: 0, seed: 0 }.sent_by(Origin::User));
        assert_eq!(slowed(&m, &ids), [true, false, false], "over the Curtain, light work too");
        assert_eq!((m.row_pace(ids[0]), m.row_pace(ids[1])), (Some(Pace::Slowed), None));
        m.update(slow.clone().sent_by(Origin::User));
        assert_eq!(slowed(&m, &ids), [false; 3], "undone");
        // The last pick wins, either way.
        hear(&mut m, &ids, false);
        m.slow_task(ids[0]);
        let (work, _) = m.task_pace(ids[0]).unwrap();
        m.push_work(work);
        assert_eq!((m.task_pace(ids[0]), m.slower(ids[0])), (Some((work, Pace::Pushed)), false));
        m.slow_task(ids[0]);
        assert_eq!(m.task_pace(ids[0]), Some((work, Pace::Slowed)));
        // Done, then back, with no look between.
        m.update(Action::TaskSetState { id: ids[0], state: State::Done }.sent_by(Origin::User));
        m.update(Action::TaskSetState { id: ids[0], state: State::Running }.sent_by(Origin::User));
        assert!(!m.slower(ids[0]));
        // Another task's pushed terminal, now a slowed one's.
        let of_first = |id| Action::WorkHeard { heavy: vec![(1, of(id))], busy: false }.sent_by(Origin::System);
        m.update(of_first(ids[1]));
        m.slow_task(ids[1]);
        m.push_work(1);
        m.slow_task(ids[2]);
        m.update(of_first(ids[2]));
        assert_eq!(m.task_pace(ids[2]), Some((1, Pace::Slowed)));
        // On a machine: nothing here is slowed.
        m.tasks.get_mut(ids[2]).unwrap().machine = Some(crate::workers::WorkerId(1));
        m.settle_slower();
        assert_eq!((m.slower(ids[2]), m.slowable(ids[2])), (false, false));
    }

    #[test]
    fn a_calls_host_is_slowed_while_its_members_work() {
        let (mut m, ids) = busy(&[4, 3]);
        hear(&mut m, &[], true);
        for id in &ids {
            let task = m.tasks.get_mut(*id).unwrap();
            (task.state, task.call) = (State::Captured, Some(State::Running));
        }
        assert_eq!(m.row_pace(ids[0]), Some(Pace::Slowed));
        assert!(m.slowable(ids[1]));
    }

    #[test]
    fn a_tasks_menu_slows_it_the_users_alone() {
        let (mut m, ids) = busy(&[3]);
        m.open_section(crate::model::Section::Tasks, &mut Vec::new());
        let row = MenuOf::Row(crate::list::ListRow::Task(ids[0]));
        for (label, slow) in [("Run slower", true), ("✓ Run slower", false)] {
            m.update(Action::RowMenu { row: row.clone(), dots: None, keys: false }.sent_by(Origin::User));
            let (_, items) = m.row_menu().unwrap();
            let at = items.iter().position(|item| *item == Item::RunSlower).unwrap();
            assert_eq!(m.menu_label(items[at]), label);
            let choose = Action::RowMenuChoose { index: Some(at) };
            assert_eq!(m.refusal(&choose, Origin::Socket), Some(USERS_ALONE));
            m.update(choose.sent_by(Origin::User));
            assert_eq!(m.slower(ids[0]), slow);
        }
        m.features = m.features.with(Feature::FullSpeed, false);
        assert!(!m.menu_items(&row).contains(&Item::RunSlower));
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
        // The end missed (two looks taken as one): the next work has another number.
        let next = [(1, of(ids[0])), (2, of(ids[1])), (9, of(ids[2]))];
        m.push_work(last.0);
        m.update(Action::WorkHeard { heavy: next.into(), busy: true }.sent_by(Origin::System));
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
            // A look while it is open leaves it, its items in place.
            m.update(Action::RowMenu { row: row.clone(), dots: None, keys: false }.sent_by(Origin::User));
            hear(&mut m, &[], false);
            assert_eq!(m.menu_label(m.row_menu().expect("still open").1[at]), "No longer slowed");
            m.update(Action::RowMenuClose.sent_by(Origin::User));
            hear(&mut m, &ids, true);
        }
    }
}
