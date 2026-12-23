//! What writing the tasks costs the main thread (`Workspace::store_tasks`, after every action):
//! comparing them all, then each changed one's file, synced to disk. Each hour `tasks_stored`; a
//! slow one at once, `tasks_store_slow`. Counts and times only.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

const HOUR: Duration = Duration::from_secs(3600);
/// A felt hitch: said at once.
const SLOW: Duration = Duration::from_millis(100);

/// One `store_tasks`: how many tasks, and the files it wrote.
#[derive(Default)]
pub(crate) struct Store {
    pub(crate) tasks: usize,
    saves: u64,
    save: Duration,
    save_max: Duration,
}

impl Store {
    /// A task's file took `took` to write, or to fail.
    pub(crate) fn saved(&mut self, took: Duration) {
        self.saves += 1;
        self.save += took;
        self.save_max = self.save_max.max(took);
    }
}

/// The hour's sums.
#[derive(Default)]
pub(crate) struct Times {
    since: Option<Instant>,
    calls: u64,
    slow: u64,
    total: Duration,
    longest: Duration,
    saves: Store,
}

impl Times {
    /// `store` ended at `now`, after `took`: the events to write, with their fields.
    pub(crate) fn add(&mut self, now: Instant, took: Duration, store: &Store) -> Vec<(&'static str, Value)> {
        let since = *self.since.get_or_insert(now);
        self.calls += 1;
        self.total += took;
        self.longest = self.longest.max(took);
        self.saves.saves += store.saves;
        self.saves.save += store.save;
        self.saves.save_max = self.saves.save_max.max(store.save_max);
        let ms = |time: Duration| time.as_millis() as u64;
        let mut events = Vec::new();
        if took >= SLOW {
            self.slow += 1;
            let (save, longest) = (ms(store.save), ms(store.save_max));
            let fields = json!({ "ms": ms(took), "tasks": store.tasks, "saves": store.saves, "save_ms": save, "save_max_ms": longest });
            events.push(("tasks_store_slow", fields));
        }
        if now - since >= HOUR {
            let hour = std::mem::replace(self, Times { since: Some(now), ..Times::default() });
            let fields = json!({
                "calls": hour.calls,
                "tasks": store.tasks,
                "ms": ms(hour.total),
                "max_ms": ms(hour.longest),
                "over_100": hour.slow,
                "saves": hour.saves.saves,
                "save_ms": ms(hour.saves.save),
                "save_max_ms": ms(hour.saves.save_max),
            });
            events.push(("tasks_stored", fields));
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_slow_store_is_said_at_once_and_each_hour_is_summed() {
        let (mut times, start) = (Times::default(), Instant::now());
        let quick = Store { tasks: 5, ..Store::default() };
        assert_eq!(times.add(start, ms(4), &quick), []);
        let mut slow = Store { tasks: 5, ..Store::default() };
        slow.saved(ms(90));
        slow.saved(ms(30));
        let said = json!({ "ms": 126, "tasks": 5, "saves": 2, "save_ms": 120, "save_max_ms": 90 });
        assert_eq!(times.add(start + ms(10), ms(126), &slow), [("tasks_store_slow", said)]);
        let hour = json!({ "calls": 3, "tasks": 5, "ms": 135, "max_ms": 126, "over_100": 1, "saves": 2, "save_ms": 120, "save_max_ms": 90 });
        assert_eq!(times.add(start + HOUR, ms(5), &quick), [("tasks_stored", hour)]);
        assert_eq!(times.add(start + HOUR + ms(1), ms(5), &quick), [], "a new hour begins");
    }
}
