//! What a follower of the tasks is sent (`docs/ai/remote-extension/plan.md`, step 5): what is there, then what changed since it
//! last asked, in `api.ts`'s words. What it was sent is kept in it, not in the model: a slow one is sent fewer, newer ones.
//! Applied in order, they give what `tasks.list` and `tasks.conversation` do. A pass revoked since is no secret: what it was
//! hidden in may stay so, or be sent again with it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Value, json};

use super::Model;
use super::config_ts::Ask;
use super::own_conversation::{Said, Stamp, row};
use crate::status_bar::Usage;
use crate::tasks::TaskId;

/// Whose conversations it follows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Whose {
    #[default]
    None,
    Tasks(Vec<TaskId>),
    /// Those `tasks.list` gives that are not done.
    Open,
}

#[derive(Debug, Default)]
pub struct Follower {
    whose: Whose,
    lists: BTreeMap<&'static str, Value>,
    talks: BTreeMap<TaskId, Talk>,
}

/// A conversation as it was sent.
#[derive(Debug)]
struct Talk {
    at: At,
    order: Vec<u64>,
    sent: HashMap<u64, Stamp>,
}

/// It is as it was while this is: no row is looked at.
#[derive(Debug, PartialEq, Eq)]
struct At {
    run: u64,
    mode: &'static str,
    cut: bool,
    /// Its transcript's revision, its first row and how many: one can go with no other changed.
    rows: Option<(u64, Option<u64>, usize)>,
    captured: Option<(u64, usize)>,
}

impl At {
    fn of(said: &Said) -> Self {
        let rows = said.transcript.map(|t| (t.revision(), t.items().next().map(|item| item.born), t.items().count()));
        Self { run: said.run, mode: said.mode, cut: said.cut, rows, captured: said.captured }
    }
}

/// The lists it is sent, each whole as it changes: told only that one did, it could read it between two changes that
/// undo each other, and keep what was there then.
const LISTS: [(&str, Ask); 5] =
    [("tasks", Ask::Tasks), ("agents", Ask::Agents), ("cards", Ask::Cards), ("prs", Ask::Prs), ("repos", Ask::Repos)];

/// The lists as they are now: read once for all who look.
pub struct Lists(Vec<(&'static str, Value)>);

impl Lists {
    /// `hide` takes the live passes out of each.
    pub fn now(m: &Model, hide: &dyn Fn(&mut Value)) -> Self {
        let read = |(name, ask): &(&'static str, Ask)| {
            let mut rows = m.own_list(ask, 0, &Usage::default()).unwrap_or_default();
            hide(&mut rows);
            (*name, rows)
        };
        Self(LISTS.iter().map(read).collect())
    }
}

impl Follower {
    pub fn new(whose: Whose) -> Self {
        Self { whose, ..Self::default() }
    }

    /// What is new since it last asked; the first time, all. `hide` takes the live passes out of each row.
    pub fn next(&mut self, m: &Model, lists: &Lists, hide: &dyn Fn(&mut Value)) -> Vec<Value> {
        let mut out = Vec::new();
        for (name, rows) in &lists.0 {
            if self.lists.get(name) != Some(rows) {
                out.push(json!({ "type": "list", "list": name, "rows": rows }));
                self.lists.insert(name, rows.clone());
            }
        }
        let whose: BTreeSet<TaskId> = match &self.whose {
            Whose::None => BTreeSet::new(),
            Whose::Tasks(ids) => ids.iter().copied().collect(),
            Whose::Open => {
                let tasks = self.lists["tasks"].as_array().into_iter().flatten().filter(|task| task["group"] != "done");
                tasks.filter_map(|task| task["id"].as_u64()?.try_into().ok()).collect()
            }
        };
        self.talks.retain(|task, _| {
            let stays = whose.contains(task) && m.tasks.get(*task).is_some();
            if !stays {
                out.push(json!({ "type": "gone", "task": task }));
            }
            stays
        });
        for task in whose {
            let Some(said) = m.own_said(task) else { continue };
            out.extend(self.talk(task, &said, hide));
        }
        out
    }

    fn talk(&mut self, task: TaskId, said: &Said, hide: &dyn Fn(&mut Value)) -> Option<Value> {
        let at = At::of(said);
        let was = self.talks.get(&task);
        if was.is_some_and(|was| was.at == at) {
            return None;
        }
        let rows = said.rows();
        let fresh = |id: &u64, stamp: &Stamp| was.and_then(|was| was.sent.get(id)) != Some(stamp);
        let mut changed: Value =
            rows.iter().filter(|(item, stamp)| fresh(&item.id, stamp)).map(|(item, stamp)| row(item, stamp)).collect();
        hide(&mut changed);
        let order: Vec<u64> = rows.iter().map(|(item, _)| item.id).collect();
        // The runner did something no row shows.
        let same = was.is_some_and(|was| {
            (was.at.run, was.at.mode, was.at.cut) == (at.run, at.mode, at.cut) && was.order == order
        }) && changed.as_array().is_some_and(Vec::is_empty);
        let sent = rows.iter().map(|(item, stamp)| (item.id, *stamp)).collect();
        let said = json!({
            "type": "rows", "task": task, "run": at.run, "mode": at.mode, "cut": at.cut, "order": order, "changed": changed,
        });
        self.talks.insert(task, Talk { at, order, sent });
        (!same).then_some(said)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::model::remote::tests::asking;
    use crate::talk::Subject;
    use crate::tasks::Group;
    use crate::transcript::{Event, Text};

    /// A client: what it holds is what it was sent, applied, and nothing else.
    #[derive(Default)]
    pub(crate) struct Reader {
        follower: Option<Follower>,
        lists: BTreeMap<String, Value>,
        talks: BTreeMap<u64, (Value, BTreeMap<u64, Value>)>,
    }

    impl Reader {
        pub(crate) fn new(whose: Whose) -> Self {
            Self { follower: Some(Follower::new(whose)), ..Self::default() }
        }

        fn take(&mut self, event: Value) -> Result<(), String> {
            let task = event["task"].as_u64();
            match (event["type"].as_str(), task) {
                (Some("list"), _) => {
                    self.lists.insert(event["list"].as_str().unwrap().into(), event["rows"].clone());
                }
                (Some("gone"), Some(task)) => {
                    self.talks.remove(&task).ok_or_else(|| format!("{task} is gone, never sent"))?;
                }
                (Some("rows"), Some(task)) => {
                    let (head, rows) = self.talks.entry(task).or_default();
                    for row in event["changed"].as_array().unwrap() {
                        rows.insert(row["id"].as_u64().unwrap(), row.clone());
                    }
                    let order: Vec<u64> = event["order"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
                    rows.retain(|id, _| order.contains(id));
                    let shown: Option<Vec<&Value>> = order.iter().map(|id| rows.get(id)).collect();
                    let shown = shown.ok_or_else(|| format!("task {task}: a row in `order` was never sent"))?;
                    *head = json!({
                        "task": task, "run": event["run"], "mode": event["mode"], "rows": shown, "cut": event["cut"],
                    });
                }
                _ => return Err(format!("no such event: {event}")),
            }
            Ok(())
        }

        /// Takes what is new; then it must hold what the lists say. Nothing changed since: nothing is sent.
        pub(crate) fn catch_up(&mut self, m: &Model) -> Result<Vec<Value>, String> {
            let follower = self.follower.as_mut().unwrap();
            let (new, again) = (
                follower.next(m, &Lists::now(m, &|_| ()), &|_| ()),
                follower.next(m, &Lists::now(m, &|_| ()), &|_| ()),
            );
            let whose = follower.whose.clone();
            if !again.is_empty() {
                return Err(format!("sent again, with no change: {again:?}"));
            }
            new.iter().try_for_each(|event| self.take(event.clone()))?;
            for (name, ask) in &LISTS {
                let now = m.own_list(ask, 0, &Usage::default()).unwrap();
                if self.lists.get(*name) != Some(&now) {
                    return Err(format!("a follower holds the {name} {:?}, not {now}", self.lists.get(*name)));
                }
            }
            let wanted: Vec<TaskId> = match whose {
                Whose::None => Vec::new(),
                Whose::Tasks(ids) => ids,
                Whose::Open => {
                    m.remote_tasks().iter().filter(|task| task.group != Group::Done).map(|task| task.id).collect()
                }
            };
            let now: BTreeMap<u64, Value> =
                wanted.iter().filter_map(|id| Some((u64::from(*id), m.own_conversation(*id)?))).collect();
            let held: BTreeMap<u64, Value> = self.talks.iter().map(|(task, (head, _))| (*task, head.clone())).collect();
            if held != now {
                return Err(format!("a follower holds {held:?}, not {now:?}"));
            }
            Ok(new)
        }
    }

    fn said(m: &mut Model, event: Event) {
        m.chat_mut(&Subject::Task(1)).unwrap().transcript.fold(event, 2);
    }

    #[test]
    fn a_follower_is_sent_all_then_the_rows_that_changed_alone() {
        let mut m = asking();
        said(&mut m, Event::TextDelta { text: Text::new("It is") });
        let mut reader = Reader::new(Whose::Open);
        let first = reader.catch_up(&m).unwrap();
        assert_eq!(first.len(), LISTS.len() + 1, "each list, then the one conversation");
        assert_eq!(first[LISTS.len()]["changed"].as_array().map(Vec::len), Some(2));

        said(&mut m, Event::TextDelta { text: Text::new(" so") });
        said(&mut m, Event::TextDelta { text: Text::new(".") });
        let next = reader.catch_up(&m).unwrap();
        let rows: Vec<&Value> = next.iter().filter(|event| event["type"] == "rows").collect();
        assert_eq!(rows[0]["changed"].as_array().map(Vec::len), Some(1), "once, as it is now");
        assert_eq!(rows[0]["changed"][0]["text"], "It is so.");
        assert_eq!(rows[0]["order"].as_array().map(Vec::len), Some(2));
        said(&mut m, Event::Did { what: "Made up".into() });
        let next = reader.catch_up(&m).unwrap();
        assert!(next.iter().all(|event| event["type"] != "rows"), "no row shows it: {next:?}");
    }

    #[test]
    fn a_follower_keeps_up_through_a_cut_a_reread_and_a_record_made_anew() {
        let mut m = asking();
        let mut reader = Reader::new(Whose::Tasks(vec![1, 99]));
        reader.catch_up(&m).unwrap();
        // Past the most kept: the oldest go, and one added as one goes leaves as many.
        for n in 0..crate::transcript::MAX_ITEMS + 2 {
            said(&mut m, Event::Text { text: Text::new(&format!("row {n}")) });
            reader.catch_up(&m).unwrap();
        }
        assert!(m.own_said(1).unwrap().cut);
        // Read anew: ids start again, with other words.
        m.chat_mut(&Subject::Task(1)).unwrap().transcript.live = false;
        said(&mut m, Event::WatchFromStart);
        said(&mut m, Event::Text { text: Text::new("anew") });
        reader.catch_up(&m).unwrap();
        // Dropped for room, and made again between two looks, as many rows under the same ids.
        m.chats.clear();
        m.keep_chat(&Subject::Task(1));
        said(&mut m, Event::Text { text: Text::new("made again") });
        let new = reader.catch_up(&m).unwrap();
        assert!(json!(new).to_string().contains("made again"), "{new:?}");
        m.tasks.list.clear();
        let gone = reader.catch_up(&m).unwrap();
        assert!(gone.contains(&json!({ "type": "gone", "task": 1 })), "{gone:?}");
    }

    #[test]
    fn what_a_follower_is_sent_is_hidden_and_a_list_is_sent_as_it_changes() {
        let mut m = asking();
        let pass = "0123456789abcdef".repeat(2);
        said(&mut m, Event::Text { text: Text::new(&format!("env says {pass}")) });
        m.tasks.get_mut(1).unwrap().title = format!("Use {pass}");
        fn hide(said: &mut Value) {
            let text = said.to_string().replace(&"0123456789abcdef".repeat(2), "[hidden]");
            *said = serde_json::from_str(&text).unwrap();
        }
        let mut follower = Follower::new(Whose::Open);
        let sent = json!(follower.next(&m, &Lists::now(&m, &hide), &hide)).to_string();
        assert!(!sent.contains(&pass) && sent.matches("[hidden]").count() > 1, "{sent}");
        m.chat_mut(&Subject::Task(1)).unwrap().transcript.cards.clear();
        let next = follower.next(&m, &Lists::now(&m, &hide), &hide);
        assert!(next.contains(&json!({ "type": "list", "list": "cards", "rows": [] })), "{next:?}");
    }

    /// A reply that prints a pass, in pieces, with a tool, a retry, a stop or an end at any point, looked at after each.
    #[test]
    fn no_look_at_any_point_gives_more_than_a_passs_first_digits() {
        use crate::transcript::Outcome;
        let pass = "3f9a2c41b7d05e68";
        let pass = format!("{pass}{}", pass.chars().rev().collect::<String>());
        let hide = |said: &mut Value| {
            *said = serde_json::from_str(&said.to_string().replace(&pass, "[hidden]")).unwrap();
        };
        let leaks = |sent: &str| (0..=pass.len() - 13).any(|at| sent.contains(&pass[at..at + 13]));
        let found = crate::fuzz::each_seed(0, 400, |seed| {
            let mut rng = crate::fuzz::Rng::new(seed);
            let mut m = asking();
            let mut followers = vec![Follower::new(Whose::Open)];
            let (reply, mut at, mut steps) = (format!("env says {pass}\nand so on"), 0, Vec::new());
            for n in 0..40 {
                let to = (at + 1 + rng.below(9)).min(reply.len());
                let event = match rng.below(12) {
                    0 => call(n),
                    1 => Event::Error { kind: "overloaded".into(), retrying: true },
                    2 => Event::TurnFinished { outcome: Outcome::Interrupted },
                    3 => Event::Exited { code: Some(1), signal: None, details: false },
                    4 => Event::Text { text: Text::new(&reply) },
                    _ => Event::TextDelta { text: Text::new(&reply[at..to]) },
                };
                // A tool's call alone leaves the reply to go on from where it was.
                at = match &event {
                    Event::TextDelta { .. } if to < reply.len() => to,
                    Event::ToolStart { .. } => at,
                    _ => 0,
                };
                steps.push(format!("{event:?} to {at}"));
                said(&mut m, event);
                if rng.one_in(4) {
                    followers.push(Follower::new(Whose::Open));
                }
                for follower in &mut followers {
                    let sent = json!(follower.next(&m, &Lists::now(&m, &hide), &hide)).to_string();
                    if leaks(&sent) {
                        return Some(format!("seed {seed}: {sent}\n{}", steps.join("\n")));
                    }
                }
            }
            None
        });
        assert_eq!(found, None, "{}", found.as_deref().unwrap_or_default());
    }

    fn call(n: usize) -> Event {
        Event::ToolStart {
            id: format!("call {n}"),
            parent: None,
            tool: "Bash".into(),
            station: crate::activity::Station::Shell,
            label: "made up".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        }
    }

    /// What a look costs the main loop: `cargo test --release -p ottospace-core --lib follow_costs -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measure, not a check"]
    fn follow_costs() {
        let mut m = asking();
        let words = "Made-up words of a reply, as long as most are. ".repeat(20);
        for n in 0..30 {
            let id = if n == 0 { 1 } else { m.tasks.add(format!("Made up {n}"), 1, crate::tasks::State::Running) };
            m.keep_chat(&Subject::Task(id));
            let t = &mut m.chats.iter_mut().find(|chat| chat.subject == Subject::Task(id)).unwrap().transcript;
            (0..crate::transcript::MAX_ITEMS).for_each(|_| t.fold(Event::Text { text: Text::new(&words) }, 2));
        }
        let mut follower = Follower::new(Whose::Open);
        let mut timed = |what: &str, m: &Model| {
            let from = std::time::Instant::now();
            let sent = follower.next(m, &Lists::now(m, &|_| ()), &|_| ());
            println!("{what}: {:?}, {} bytes", from.elapsed(), json!(sent).to_string().len());
        };
        println!("{} conversations of {} rows", m.chats.len(), crate::transcript::MAX_ITEMS);
        timed("the first look", &m);
        timed("nothing new", &m);
        said(&mut m, Event::TextDelta { text: Text::new("a") });
        timed("one reply grew", &m);
        (0..4_000).for_each(|n| drop(m.tasks.add(format!("Idle {n}"), 1, crate::tasks::State::Captured)));
        timed("4,000 idle tasks more", &m);
        timed("nothing new", &m);
    }
}
