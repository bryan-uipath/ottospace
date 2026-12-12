//! The change feed: one count for every change a device can see. The shell's digest (a value
//! per topic: `tasks`, `cards`, `conversation/3`, `workspace/3`, `terminal/5`) is observed again
//! and again; each topic whose value moved, came or went is changed at the next count.

use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct Feed {
    seq: u64,
    /// Each topic's value (`None`: gone) and the count it last changed at.
    topics: BTreeMap<String, (Option<u64>, u64)>,
}

impl Feed {
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// The digest now. True if any topic changed: the count moved by one.
    pub fn observe(&mut self, digest: &[(String, u64)]) -> bool {
        let next = self.seq + 1;
        let mut changed = false;
        for (topic, value) in digest {
            let entry = self.topics.entry(topic.clone()).or_insert((None, next));
            if entry.0 != Some(*value) {
                *entry = (Some(*value), next);
                changed = true;
            }
        }
        for (topic, entry) in self.topics.iter_mut() {
            if entry.0.is_some() && !digest.iter().any(|(t, _)| t == topic) {
                *entry = (None, next);
                changed = true;
            }
        }
        if changed {
            self.seq = next;
        }
        changed
    }

    /// The topics changed after count `since`, in order.
    pub fn since(&self, since: u64) -> Vec<String> {
        self.topics.iter().filter(|(_, (_, at))| *at > since).map(|(topic, _)| topic.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(pairs: &[(&str, u64)]) -> Vec<(String, u64)> {
        pairs.iter().map(|(t, v)| (t.to_string(), *v)).collect()
    }

    #[test]
    fn a_topic_that_moves_comes_or_goes_is_changed_at_the_next_count() {
        let mut feed = Feed::default();
        assert!(feed.observe(&digest(&[("tasks", 1), ("cards", 1)])));
        assert_eq!((feed.seq(), feed.since(0)), (1, vec!["cards".to_string(), "tasks".into()]));
        // The same again: nothing.
        assert!(!feed.observe(&digest(&[("tasks", 1), ("cards", 1)])));
        assert_eq!((feed.seq(), feed.since(1)), (1, vec![]));
        // `tasks` moved, `terminal/5` came.
        assert!(feed.observe(&digest(&[("tasks", 2), ("cards", 1), ("terminal/5", 9)])));
        assert_eq!((feed.seq(), feed.since(1)), (2, vec!["tasks".to_string(), "terminal/5".into()]));
        // `cards` went: changed, once.
        assert!(feed.observe(&digest(&[("tasks", 2), ("terminal/5", 9)])));
        assert_eq!(feed.since(2), ["cards"]);
        assert!(!feed.observe(&digest(&[("tasks", 2), ("terminal/5", 9)])));
        // Back again.
        assert!(feed.observe(&digest(&[("tasks", 2), ("cards", 1), ("terminal/5", 9)])));
        assert_eq!(feed.since(3), ["cards"]);
        assert_eq!(feed.since(0).len(), 3);
    }
}
