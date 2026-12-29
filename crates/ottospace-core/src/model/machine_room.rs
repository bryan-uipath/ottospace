//! Whether a paired machine has room for one more of this Mac's tasks, and which has the most: what Taloplex
//! goes by where it offers one itself. The user's own `%atlas` is never held to it.

use super::{Model, Subject};
use crate::workers::{Worker, WorkerId};

/// Its CPU or memory, in percent, from which it has no room.
const NO_ROOM: u8 = 70;

/// How full a machine is, the least full first: its CPU or memory, whichever is more, in tens (a point or two
/// is noise), then the agents of this Mac's tasks at work on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Full {
    load: u8,
    tasks: usize,
}

impl Model {
    /// None: on battery, too busy, or at the most tasks the user lets it run (`workers.max_running_tasks`). One
    /// that has not said its load yet comes last.
    pub(super) fn machine_room(&self, w: &Worker) -> Option<Full> {
        let load = w.vitals.as_ref().map_or(Some(NO_ROOM), |v| {
            let most = v.cpu.max(v.memory);
            (!v.on_battery && most < NO_ROOM).then_some(most)
        })?;
        let tasks = self.at_work_on(w.id);
        let most = self.workers_reach.max_running_tasks.iter().find(|(name, _)| name.eq_ignore_ascii_case(&w.name));
        let under = most.is_none_or(|(_, most)| *most == 0 || tasks < *most);
        under.then_some(Full { load: load / 10, tasks })
    }

    /// How many agents of this Mac's tasks work or start on `worker`.
    fn at_work_on(&self, worker: WorkerId) -> usize {
        let starts = |id| self.starting.iter().any(|(of, _)| *of == Subject::Task(id));
        self.worker_tasks(worker).into_iter().filter(|t| self.agent_works(t.id) || starts(t.id)).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::workers::tests::atlas;
    use crate::tasks::State;
    use crate::workers::Vitals;

    fn vitals(cpu: u8, memory: u8) -> Option<Vitals> {
        Some(Vitals { cpu, cores: Vec::new(), memory, ram: None, disk: None, on_battery: false, jobs: 0, at: 5 })
    }

    /// `atlas` and `birch`, at these loads.
    fn two(first: Option<Vitals>, second: Option<Vitals>) -> Model {
        let birch = Worker { id: WorkerId(8), name: "birch".into(), vitals: second, ..atlas() };
        Model { workers: vec![Worker { vitals: first, ..atlas() }, birch], ..Model::default() }
    }

    fn runs(m: &mut Model, on: WorkerId) {
        let id = m.tasks.add("made up".into(), 3, State::Running);
        m.tasks.set_machine(id, Some(on));
    }

    fn least(m: &Model) -> Option<&str> {
        let room = m.workers.iter().filter_map(|w| Some((m.machine_room(w)?, w)));
        room.min_by_key(|(full, _)| *full).map(|(_, w)| w.name.as_str())
    }

    #[test]
    fn the_least_loaded_machine_comes_first_then_the_one_with_fewest_tasks() {
        assert_eq!(least(&two(vitals(60, 20), vitals(10, 30))), Some("birch"));
        assert_eq!(least(&two(vitals(10, 65), vitals(40, 30))), Some("birch"), "memory counts as CPU does");
        let mut m = two(vitals(32, 20), vitals(38, 20));
        assert_eq!(least(&m), Some("atlas"), "as full: the first");
        runs(&mut m, atlas().id);
        assert_eq!(least(&m), Some("birch"), "a point or two is noise");
        assert_eq!(least(&two(None, vitals(65, 20))), Some("birch"), "one not heard of yet comes last");
        assert_eq!(least(&two(vitals(70, 20), vitals(20, 90))), None);
        let mut m = two(vitals(10, 10), None);
        m.workers[0].vitals.as_mut().unwrap().on_battery = true;
        assert_eq!(least(&m), Some("birch"));
    }

    #[test]
    fn a_machine_at_its_limit_has_no_room() {
        let mut m = two(vitals(10, 10), vitals(60, 10));
        m.workers_reach.max_running_tasks = [("Atlas".to_string(), 1), ("birch".to_string(), 0)].into();
        assert_eq!(least(&m), Some("atlas"));
        runs(&mut m, atlas().id);
        assert_eq!(least(&m), Some("birch"), "at its most");
        (0..3).for_each(|_| runs(&mut m, WorkerId(8)));
        assert_eq!(least(&m), Some("birch"), "0: no limit");
        // One that waits for the user does no work.
        let id = m.tasks.list.iter().find(|t| t.machine == Some(atlas().id)).unwrap().id;
        m.tasks.get_mut(id).unwrap().asks = true;
        assert_eq!(least(&m), Some("atlas"));
    }
}
