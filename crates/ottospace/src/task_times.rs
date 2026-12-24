//! What keeping the tasks costs the main thread (`Workspace::store_tasks`, after every action):
//! comparing them all, and handing each changed one to the writer (`task_store`). Each hour
//! `tasks_stored`, with the writer's own times; a slow one at once, `tasks_store_slow`. Counts and times only.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

const HOUR: Duration = Duration::from_secs(3600);
/// A felt hitch: said at once.
const SLOW: Duration = Duration::from_millis(100);

/// The hour's sums.
#[derive(Default)]
pub(crate) struct Times {
    since: Option<Instant>,
    calls: u64,
    slow: u64,
    total: Duration,
    longest: Duration,
    saves: u64,
    save: Duration,
    save_max: Duration,
}

impl Times {
    /// The writer took `took` to write a task's file, or to fail.
    pub(crate) fn saved(&mut self, took: Duration) {
        self.saves += 1;
        self.save += took;
        self.save_max = self.save_max.max(took);
    }

    /// A `store_tasks` of `tasks` tasks ended at `now`, after `took`: the events to write, with their fields.
    pub(crate) fn add(&mut self, now: Instant, took: Duration, tasks: usize) -> Vec<(&'static str, Value)> {
        let since = *self.since.get_or_insert(now);
        self.calls += 1;
        self.total += took;
        self.longest = self.longest.max(took);
        let ms = |time: Duration| time.as_millis() as u64;
        let mut events = Vec::new();
        if took >= SLOW {
            self.slow += 1;
            events.push(("tasks_store_slow", json!({ "ms": ms(took), "tasks": tasks })));
        }
        if now - since >= HOUR {
            let hour = std::mem::replace(self, Times { since: Some(now), ..Times::default() });
            let fields = json!({
                "calls": hour.calls,
                "tasks": tasks,
                "ms": ms(hour.total),
                "max_ms": ms(hour.longest),
                "over_100": hour.slow,
                "saves": hour.saves,
                "save_ms": ms(hour.save),
                "save_max_ms": ms(hour.save_max),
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
        assert_eq!(times.add(start, ms(4), 5), []);
        times.saved(ms(90));
        times.saved(ms(3800));
        let said = json!({ "ms": 126, "tasks": 5 });
        assert_eq!(times.add(start + ms(10), ms(126), 5), [("tasks_store_slow", said)]);
        let hour = json!({ "calls": 3, "tasks": 5, "ms": 135, "max_ms": 126, "over_100": 1, "saves": 2, "save_ms": 3890, "save_max_ms": 3800 });
        assert_eq!(times.add(start + HOUR, ms(5), 5), [("tasks_stored", hour)]);
        assert_eq!(times.add(start + HOUR + ms(1), ms(5), 5), [], "a new hour begins");
    }
}
