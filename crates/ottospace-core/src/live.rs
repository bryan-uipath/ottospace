//! The rules of the live process: the one bun that stays up for what `config.ts` has live, a thread for each file. When it
//! starts and ends, one call at a time a file, and what is done as one freezes: its thread is ended, and the whole process
//! where that does not close. The shell carries out each `Do`. Design: `docs/ai/config-ts/live.md`.

use std::collections::{BTreeMap, VecDeque};

/// A call with no answer by then froze. Longer than the second a loop is stopped in, by the thread itself: one late answer on a busy
/// Mac is no freeze.
pub const LATE_MS: u64 = 2_000;
/// A thread told to end that has not by then takes the process with it.
const CLOSE_MS: u64 = 1_000;
/// The most a file may take to be read.
const LOAD_MS: u64 = 10_000;
pub const MOST_BYTES: u64 = 500 << 20;
/// As many freezes within this long turn a function off.
const FREEZES: usize = 3;
const WITHIN_MS: u64 = 600_000;

/// A file with something live, and the ids of that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub hash: String,
    pub ids: Vec<String>,
}

/// For the shell to carry out, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    /// Start the process, with no thread.
    Start,
    /// End the process with all it started. What it said is not heard after.
    Kill,
    /// Start the thread of `file`, of its text of `hash`.
    Load { file: String, hash: String },
    /// Tell the thread to end.
    End { file: String },
    /// Call `id` with the newest value.
    Ask { file: String, n: u64, id: String },
    /// It froze, or its file did.
    Froze { file: String, id: String, why: String },
    /// It froze too often: not called until `again`, or another text.
    Off { file: String, id: String },
}

/// What the process says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The file was read: its thread takes calls.
    Up {
        file: String,
    },
    /// The call `n` ended. `froze`: it was stopped, for this.
    Answered {
        n: u64,
        froze: Option<String>,
    },
    /// The file threw by itself; its thread closes next.
    Broke {
        file: String,
        why: String,
    },
    Closed {
        file: String,
    },
    /// The process is gone.
    Gone,
}

#[derive(Debug, PartialEq)]
enum At {
    Loading(u64),
    Up,
    Ending(u64),
}

#[derive(Debug)]
struct Thread {
    file: File,
    /// The text it was started with is another by now.
    old: bool,
    at: At,
    asked: Option<(u64, String, u64)>,
    due: VecDeque<String>,
    why: Option<String>,
}

#[derive(Debug, Default)]
pub struct Keeper {
    want: Vec<File>,
    threads: BTreeMap<String, Thread>,
    runs: bool,
    /// The last call's number.
    last: u64,
    /// When each froze, by file and id, of the text of that hash.
    froze: BTreeMap<(String, String), (String, Vec<u64>)>,
}

impl Keeper {
    /// What is to be live now; none: nothing is, and no process stays.
    pub fn want(&mut self, want: Vec<File>, now: u64) -> Vec<Do> {
        self.froze.retain(|(name, _), (hash, _)| want.iter().all(|file| file.name != *name || file.hash == *hash));
        self.want = want;
        self.settle(now)
    }

    /// The value changed: each is called with it. One still waiting for its turn is called once.
    pub fn changed(&mut self, now: u64) -> Vec<Do> {
        for thread in self.threads.values_mut() {
            for id in &thread.file.ids {
                if !thread.due.contains(id) {
                    thread.due.push_back(id.clone());
                }
            }
        }
        self.settle(now)
    }

    /// The user asks for `id` again.
    pub fn again(&mut self, file: &str, id: &str, now: u64) -> Vec<Do> {
        self.froze.remove(&(file.into(), id.into()));
        self.settle(now)
    }

    /// Whether a call is out: the process is looked at more often.
    pub fn busy(&self) -> bool {
        self.threads.values().any(|thread| thread.asked.is_some() || thread.at != At::Up)
    }

    /// Whether the call `n` is still waited for, and of which file and id: an answer that is late is dropped.
    pub fn asked(&self, n: u64) -> Option<(&File, &str)> {
        self.threads.values().find_map(|thread| {
            let (_, id, _) = thread.asked.as_ref().filter(|(asked, ..)| *asked == n)?;
            Some((&thread.file, id.as_str()))
        })
    }

    pub fn heard(&mut self, heard: Heard, now: u64) -> Vec<Do> {
        let mut out = Vec::new();
        match heard {
            Heard::Up { file } => {
                if let Some(thread) = self.threads.get_mut(&file).filter(|thread| matches!(thread.at, At::Loading(_))) {
                    thread.at = At::Up;
                    thread.due = thread.file.ids.iter().cloned().collect();
                }
            }
            Heard::Answered { n, froze } => {
                let asked = self.asked(n).map(|(file, id)| (file.clone(), id.to_string()));
                let Some((file, id)) = asked else { return out };
                if let Some(thread) = self.threads.get_mut(&file.name) {
                    thread.asked = None;
                }
                if let Some(why) = froze {
                    self.blame(&file, vec![id], &why, now, &mut out);
                }
            }
            Heard::Broke { file, why } => {
                if let Some(thread) = self.threads.get_mut(&file) {
                    thread.why = Some(why);
                }
            }
            Heard::Closed { file } => {
                let Some(thread) = self.threads.remove(&file) else { return out };
                if !matches!(thread.at, At::Ending(_)) {
                    let why = thread.why.clone().unwrap_or("it ended its thread".into());
                    self.blame_thread(&thread, &why, now, &mut out);
                }
            }
            Heard::Gone => self.fell("the process it runs in ended", now, &mut out),
        }
        out.extend(self.settle(now));
        out
    }

    /// Looks for what froze. `bytes`: what the process and all it started hold.
    pub fn tick(&mut self, bytes: u64, now: u64) -> Vec<Do> {
        let mut out = Vec::new();
        if !self.runs {
            return out;
        }
        let since = |at: u64| now.saturating_sub(at);
        if bytes > MOST_BYTES {
            out.push(Do::Kill);
            self.fell("it held more than 500 MB", now, &mut out);
        } else if self.threads.values().any(|t| matches!(t.at, At::Ending(at) if since(at) >= CLOSE_MS)) {
            // What froze is told already.
            out.push(Do::Kill);
            (self.runs, self.threads) = (false, BTreeMap::new());
        } else {
            let late = |thread: &Thread| match thread.at {
                At::Loading(at) => since(at) >= LOAD_MS,
                At::Up => thread.asked.as_ref().is_some_and(|(.., at)| since(*at) >= LATE_MS),
                At::Ending(_) => false,
            };
            let names: Vec<String> = self.threads.values().filter(|t| late(t)).map(|t| t.file.name.clone()).collect();
            for name in names {
                let Some(mut thread) = self.threads.remove(&name) else { continue };
                let loading = matches!(thread.at, At::Loading(_));
                let why =
                    if loading { "its file took longer than 10 seconds" } else { "it gave no answer in 2 seconds" };
                self.blame_thread(&thread, why, now, &mut out);
                (thread.at, thread.asked) = (At::Ending(now), None);
                out.push(Do::End { file: name.clone() });
                self.threads.insert(name, thread);
            }
        }
        out.extend(self.settle(now));
        out
    }

    /// The process fell: those with a call out are to blame, else all but ours, which hold little.
    fn fell(&mut self, why: &str, now: u64, out: &mut Vec<Do>) {
        self.runs = false;
        let threads = std::mem::take(&mut self.threads);
        let mut blamed: Vec<&Thread> = threads.values().filter(|thread| thread.asked.is_some()).collect();
        if blamed.is_empty() {
            blamed = threads.values().filter(|thread| !matches!(thread.at, At::Ending(_))).collect();
        }
        for thread in blamed {
            self.blame_thread(thread, why, now, out);
        }
    }

    /// The one it was called for; none: the file, so all it has.
    fn blame_thread(&mut self, thread: &Thread, why: &str, now: u64, out: &mut Vec<Do>) {
        let ids = match &thread.asked {
            Some((_, id, _)) => vec![id.clone()],
            None => thread.file.ids.clone(),
        };
        self.blame(&thread.file, ids, why, now, out);
    }

    fn blame(&mut self, file: &File, ids: Vec<String>, why: &str, now: u64, out: &mut Vec<Do>) {
        for id in ids {
            // Of a text that is another by now: it says nothing of the new one.
            let same = |want: &File| want.name == file.name && want.hash == file.hash && want.ids.contains(&id);
            if !self.want.iter().any(same) {
                continue;
            }
            let key = (file.name.clone(), id.clone());
            let (_, times) = self.froze.entry(key).or_insert_with(|| (file.hash.clone(), Vec::new()));
            times.retain(|at| now.saturating_sub(*at) < WITHIN_MS);
            times.push(now);
            let off = times.len() >= FREEZES;
            out.push(Do::Froze { file: file.name.clone(), id: id.clone(), why: why.into() });
            if off {
                out.push(Do::Off { file: file.name.clone(), id });
            }
        }
    }

    /// The process and its threads as what is wanted has them, then the next call of each.
    fn settle(&mut self, now: u64) -> Vec<Do> {
        let off = |file: &File, id: &String| {
            let froze = self.froze.get(&(file.name.clone(), id.clone()));
            froze.is_some_and(|(_, times)| times.len() >= FREEZES)
        };
        let live =
            |file: &File| File { ids: file.ids.iter().filter(|id| !off(file, id)).cloned().collect(), ..file.clone() };
        let want: Vec<File> = self.want.iter().map(live).filter(|file| !file.ids.is_empty()).collect();
        let mut out = Vec::new();
        if want.is_empty() {
            if std::mem::take(&mut self.runs) {
                self.threads.clear();
                out.push(Do::Kill);
            }
            return out;
        }
        if !std::mem::replace(&mut self.runs, true) {
            self.threads.clear();
            out.push(Do::Start);
        }
        for (name, thread) in &mut self.threads {
            let wanted = want.iter().find(|file| file.name == *name);
            thread.old |= wanted.is_none_or(|file| file.hash != thread.file.hash);
            if thread.old {
                if !matches!(thread.at, At::Ending(_)) {
                    (thread.at, thread.asked) = (At::Ending(now), None);
                    out.push(Do::End { file: name.clone() });
                }
            } else if let Some(file) = wanted {
                let new = file.ids.iter().filter(|id| !thread.file.ids.contains(id) && !thread.due.contains(id));
                let new: Vec<String> = new.cloned().collect();
                thread.due.extend(new);
                thread.due.retain(|id| file.ids.contains(id));
                thread.file = file.clone();
            }
        }
        for file in want {
            if !self.threads.contains_key(&file.name) {
                out.push(Do::Load { file: file.name.clone(), hash: file.hash.clone() });
                let (name, due) = (file.name.clone(), VecDeque::new());
                let thread = Thread { file, old: false, at: At::Loading(now), asked: None, due, why: None };
                self.threads.insert(name, thread);
            }
        }
        for (name, thread) in &mut self.threads {
            if thread.at == At::Up
                && thread.asked.is_none()
                && let Some(id) = thread.due.pop_front()
            {
                self.last += 1;
                thread.asked = Some((self.last, id.clone(), now));
                out.push(Do::Ask { file: name.clone(), n: self.last, id });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, hash: &str, ids: &[&str]) -> File {
        File { name: name.into(), hash: hash.into(), ids: ids.iter().map(|id| id.to_string()).collect() }
    }

    fn up(name: &str) -> Heard {
        Heard::Up { file: name.into() }
    }

    fn answered(n: u64) -> Heard {
        Heard::Answered { n, froze: None }
    }

    fn load(name: &str, hash: &str) -> Do {
        Do::Load { file: name.into(), hash: hash.into() }
    }

    fn ask(name: &str, n: u64, id: &str) -> Do {
        Do::Ask { file: name.into(), n, id: id.into() }
    }

    fn end(name: &str) -> Do {
        Do::End { file: name.into() }
    }

    fn froze(name: &str, id: &str, why: &str) -> Do {
        Do::Froze { file: name.into(), id: id.into(), why: why.into() }
    }

    /// Yours and ours, up and answered: the calls 1 (ours) and 2 (yours) are over.
    fn both() -> Keeper {
        let mut k = Keeper::default();
        let all = vec![file("yours", "a", &["x"]), file("ours", "o", &["load"])];
        assert_eq!(k.want(all, 0), [Do::Start, load("yours", "a"), load("ours", "o")]);
        assert_eq!(k.heard(up("ours"), 0), [ask("ours", 1, "load")]);
        assert_eq!(k.heard(up("yours"), 0), [ask("yours", 2, "x")]);
        assert_eq!((k.heard(answered(1), 0), k.heard(answered(2), 0), k.busy()), (vec![], vec![], false));
        k
    }

    #[test]
    fn a_file_is_asked_one_call_at_a_time_and_a_newer_value_takes_the_place_of_one_that_waits() {
        let mut k = Keeper::default();
        k.want(vec![file("yours", "a", &["x", "y"])], 0);
        assert_eq!(k.changed(0), [], "nothing is asked before the file is read");
        assert_eq!(k.heard(up("yours"), 0), [ask("yours", 1, "x")]);
        assert_eq!((k.changed(10), k.changed(20)), (vec![], vec![]));
        assert_eq!(k.asked(1).map(|(file, id)| (file.hash.as_str(), id)), Some(("a", "x")));
        assert_eq!(k.heard(answered(1), 30), [ask("yours", 2, "y")]);
        assert_eq!(k.heard(answered(2), 30), [ask("yours", 3, "x")], "once for the two changes");
        assert_eq!((k.heard(answered(3), 30), k.heard(answered(3), 30)), (vec![], vec![]));
    }

    #[test]
    fn it_runs_only_while_something_is_wanted_and_a_save_starts_that_files_thread_alone() {
        let mut k = both();
        let saved = vec![file("yours", "b", &["x"]), file("ours", "o", &["load"])];
        assert_eq!(k.want(saved.clone(), 5), [end("yours")]);
        assert_eq!(k.heard(Heard::Closed { file: "yours".into() }, 6), [load("yours", "b")]);
        assert_eq!(k.want(saved, 7), []);
        assert_eq!((k.want(vec![], 8), k.want(vec![], 9)), (vec![Do::Kill], vec![]));
        assert_eq!((k.tick(u64::MAX, 9), k.busy()), (vec![], false));
        assert_eq!(k.want(vec![file("ours", "o", &["load"])], 10), [Do::Start, load("ours", "o")]);
    }

    #[test]
    fn a_late_call_ends_its_thread_and_one_that_does_not_close_the_process() {
        let mut k = both();
        assert_eq!(k.changed(10_000), [ask("ours", 3, "load"), ask("yours", 4, "x")]);
        k.heard(answered(3), 10_001);
        assert_eq!(k.tick(0, 11_999), []);
        let why = "it gave no answer in 2 seconds";
        assert_eq!(k.tick(0, 12_000), [froze("yours", "x", why), end("yours")]);
        assert_eq!(k.asked(4), None, "its answer is dropped");
        // It closes: only its own thread starts again.
        assert_eq!(k.heard(Heard::Closed { file: "yours".into() }, 12_500), [load("yours", "a")]);
        assert_eq!(k.heard(up("yours"), 12_600), [ask("yours", 5, "x")]);
        assert_eq!(k.tick(0, 14_600), [froze("yours", "x", why), end("yours")]);
        // It does not.
        assert_eq!(k.tick(0, 15_599), []);
        assert_eq!(k.tick(0, 15_600), [Do::Kill, Do::Start, load("yours", "a"), load("ours", "o")]);
    }

    #[test]
    fn the_third_freeze_in_ten_minutes_turns_that_one_off_until_the_user_or_a_save_says_so() {
        let mut k = Keeper::default();
        k.want(vec![file("yours", "a", &["x", "y"])], 0);
        k.heard(up("yours"), 0);
        k.heard(answered(1), 0);
        k.heard(answered(2), 0);
        let mut n = 2;
        let mut loops = |k: &mut Keeper, now: u64| {
            k.changed(now);
            let stopped = k.heard(Heard::Answered { n: n + 1, froze: Some("in x".into()) }, now);
            k.heard(answered(n + 2), now);
            n += 2;
            stopped
        };
        let off = Do::Off { file: "yours".into(), id: "x".into() };
        for now in [0, 1, WITHIN_MS] {
            assert!(!loops(&mut k, now).contains(&off), "the first is long ago by the third");
        }
        assert!(loops(&mut k, WITHIN_MS).contains(&off));
        assert_eq!(k.changed(WITHIN_MS), [ask("yours", n + 1, "y")], "the other goes on");
        k.heard(answered(n + 1), WITHIN_MS);
        assert_eq!(k.again("yours", "x", WITHIN_MS), [ask("yours", n + 2, "x")]);
    }

    #[test]
    fn a_process_that_dies_or_grows_is_blamed_on_what_ran_and_all_off_ends_it() {
        let mut k = both();
        k.changed(1);
        k.heard(answered(3), 1);
        let why = "it held more than 500 MB";
        let again = [Do::Start, load("yours", "a"), load("ours", "o")];
        let said = k.tick(MOST_BYTES + 1, 2);
        assert_eq!((&said[..2], &said[2..]), (&[Do::Kill, froze("yours", "x", why)][..], &again[..]));
        // Nothing ran: whoever it was, both.
        k.heard(up("yours"), 3);
        k.heard(up("ours"), 3);
        (4..6).for_each(|n| drop(k.heard(answered(n + 1), 3)));
        let died = k.heard(Heard::Gone, 4);
        assert_eq!(died.iter().filter(|done| matches!(done, Do::Froze { .. })).count(), 2, "{died:?}");
        let mut k = Keeper::default();
        k.want(vec![file("yours", "a", &["x"])], 0);
        assert!(k.heard(Heard::Gone, 0).contains(&Do::Start) && k.heard(Heard::Gone, 0).contains(&Do::Start));
        assert!(!k.heard(Heard::Gone, 0).contains(&Do::Start), "not for good");
        assert_eq!(k.want(vec![file("yours", "b", &["x"])], 1), [Do::Start, load("yours", "b")], "a save");
    }

    #[test]
    fn a_file_that_ends_its_thread_or_is_never_read_is_told_why() {
        let mut k = both();
        k.heard(Heard::Broke { file: "yours".into(), why: "line 3: no".into() }, 1);
        let closed = k.heard(Heard::Closed { file: "yours".into() }, 1);
        assert_eq!(closed, [froze("yours", "x", "line 3: no"), load("yours", "a")]);
        let why = "its file took longer than 10 seconds";
        assert_eq!(k.tick(0, 1 + LOAD_MS), [froze("yours", "x", why), end("yours")]);
    }
}
