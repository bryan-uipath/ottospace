//! The rules of the live process: the one bun that stays up for what `config.ts` has live, a thread for each file. When it
//! starts and ends, one call at a time a file, and what is done as one freezes. Whatever ends a thread, a freeze or a save, ends the
//! process with it: what a thread started would outlive it. The shell carries out each `Do`. Design: `docs/ai/config-ts/live.md`.

use std::collections::{BTreeMap, VecDeque};

/// A call with no answer by then froze. Longer than the second a loop is stopped in, by the thread itself: one late answer on a busy
/// Mac is no freeze.
pub const LATE_MS: u64 = 2_000;
/// The most a file may take to be read.
const LOAD_MS: u64 = 10_000;
pub const MOST_BYTES: u64 = 500 << 20;
/// As many freezes within this long turn a function off.
const FREEZES: usize = 3;
const WITHIN_MS: u64 = 600_000;

/// The name of `config.builtins.ts` as a `File`; the user's is another.
pub const OURS: &str = "ours";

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
}

#[derive(Debug)]
struct Thread {
    file: File,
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
    /// How each froze, by file and id.
    froze: BTreeMap<(String, String), Freezes>,
}

#[derive(Debug)]
struct Freezes {
    /// The text they are of.
    hash: String,
    at: Vec<u64>,
    /// The last one's.
    why: String,
}

impl Keeper {
    /// What is to be live now; none: nothing is, and no process stays.
    pub fn want(&mut self, want: Vec<File>, now: u64) -> Vec<Do> {
        self.froze.retain(|(name, _), froze| want.iter().all(|file| file.name != *name || file.hash == froze.hash));
        let was = std::mem::replace(&mut self.want, want);
        let mut out = Vec::new();
        // One that is off and comes back says so again: who shows it may have let go of it.
        for ((file, id), froze) in self.froze.iter().filter(|(_, froze)| froze.at.len() >= FREEZES) {
            let has = |all: &[File]| all.iter().any(|one| one.name == *file && one.ids.contains(id));
            if has(&self.want) && !has(&was) {
                out.push(Do::Froze { file: file.clone(), id: id.clone(), why: froze.why.clone() });
                out.push(Do::Off { file: file.clone(), id: id.clone() });
            }
        }
        out.extend(self.settle(now));
        out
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
                let Some(thread) = self.threads.get_mut(&file) else { return out };
                let why = thread.why.take().unwrap_or("it ended its thread".into());
                out.push(Do::Kill);
                self.fell(vec![(file, why)], now, &mut out);
            }
            Heard::Gone => self.fell(self.running("the process it runs in ended"), now, &mut out),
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
        let late = |thread: &Thread| {
            let since = |at: u64| now.saturating_sub(at);
            let why = match thread.at {
                At::Loading(at) => (since(at) >= LOAD_MS).then_some("its file took longer than 10 seconds"),
                At::Up => {
                    let late = thread.asked.as_ref().is_some_and(|(.., at)| since(*at) >= LATE_MS);
                    late.then_some("it gave no answer in 2 seconds")
                }
            };
            why.map(|why| (thread.file.name.clone(), why.to_string()))
        };
        let blamed = if bytes > MOST_BYTES {
            self.running("it held more than 500 MB")
        } else {
            self.threads.values().filter_map(late).collect()
        };
        if !blamed.is_empty() {
            out.push(Do::Kill);
            self.fell(blamed, now, &mut out);
        }
        out.extend(self.settle(now));
        out
    }

    /// The files to blame for what ended the process, for `why`: the user's if there, as what ours hold is known; of those, the ones
    /// with a call out, else all.
    fn running(&self, why: &str) -> Vec<(String, String)> {
        let theirs = self.threads.keys().any(|name| name != OURS);
        let may = || self.threads.values().filter(|thread| !theirs || thread.file.name != OURS);
        let asked = may().any(|thread| thread.asked.is_some());
        let blamed = may().filter(|thread| !asked || thread.asked.is_some());
        blamed.map(|thread| (thread.file.name.clone(), why.to_string())).collect()
    }

    /// The process is no more, by the fault of `blamed`, each with why.
    fn fell(&mut self, blamed: Vec<(String, String)>, now: u64, out: &mut Vec<Do>) {
        self.runs = false;
        let threads = std::mem::take(&mut self.threads);
        for (name, why) in blamed {
            if let Some(thread) = threads.get(&name) {
                self.blame_thread(thread, &why, now, out);
            }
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
            let froze = self.froze.entry(key).or_insert_with(|| Freezes {
                hash: file.hash.clone(),
                at: Vec::new(),
                why: String::new(),
            });
            froze.at.retain(|at| now.saturating_sub(*at) < WITHIN_MS);
            froze.at.push(now);
            froze.why = why.into();
            let off = froze.at.len() >= FREEZES;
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
            froze.is_some_and(|froze| froze.at.len() >= FREEZES)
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
        // Ours stays with no calls while the user's runs: to end it, as a narrow window hides it, would start theirs again.
        // Not once it is another text.
        let hidden = |thread: &Thread| thread.file.name == OURS && !want.iter().any(|f| f.name == OURS);
        let wanted = |thread: &Thread| want.iter().any(|f| f.name == thread.file.name && f.hash == thread.file.hash);
        let stays = |thread: &Thread| hidden(thread) || wanted(thread);
        if self.runs && !self.threads.values().all(stays) {
            out.push(Do::Kill);
            self.runs = false;
        }
        if !std::mem::replace(&mut self.runs, true) {
            self.threads.clear();
            out.push(Do::Start);
        }
        for (name, thread) in &mut self.threads {
            if let Some(file) = want.iter().find(|file| file.name == *name) {
                let new = file.ids.iter().filter(|id| !thread.file.ids.contains(id) && !thread.due.contains(id));
                let new: Vec<String> = new.cloned().collect();
                thread.due.extend(new);
                thread.due.retain(|id| file.ids.contains(id));
                thread.file = file.clone();
            } else {
                thread.file.ids.clear();
                thread.due.clear();
            }
        }
        for file in want {
            if !self.threads.contains_key(&file.name) {
                out.push(Do::Load { file: file.name.clone(), hash: file.hash.clone() });
                let (name, due) = (file.name.clone(), VecDeque::new());
                let thread = Thread { file, at: At::Loading(now), asked: None, due, why: None };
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

    /// A checkout's text in place of the app's own, of the same item: the thread of the one before is not kept.
    #[test]
    fn ours_of_another_text_starts_again() {
        let (mut k, load) = (Keeper::default(), |hash: &str| Do::Load { file: OURS.into(), hash: hash.into() });
        k.want(vec![file(OURS, "", &["load"])], 0);
        k.heard(up(OURS), 0);
        let yours = Do::Load { file: "yours".into(), hash: "a".into() };
        k.want(vec![file("yours", "a", &["x"]), file(OURS, "", &["load"])], 1);
        let both = vec![file("yours", "a", &["x"]), file(OURS, "b", &["load"])];
        assert_eq!(k.want(both, 2), [Do::Kill, Do::Start, yours, load("b")]);
    }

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
    fn it_runs_only_while_something_is_wanted_and_a_save_starts_it_again() {
        let mut k = both();
        let saved = vec![file("yours", "b", &["x"]), file("ours", "o", &["load"])];
        assert_eq!(k.want(saved.clone(), 5), [Do::Kill, Do::Start, load("yours", "b"), load("ours", "o")]);
        assert_eq!(k.want(saved, 7), []);
        assert_eq!((k.want(vec![], 8), k.want(vec![], 9)), (vec![Do::Kill], vec![]));
        assert_eq!((k.tick(u64::MAX, 9), k.busy()), (vec![], false));
        assert_eq!(k.want(vec![file("ours", "o", &["load"])], 10), [Do::Start, load("ours", "o")]);
    }

    #[test]
    fn a_late_call_ends_the_process_and_all_it_started_then_all_start_again() {
        let mut k = both();
        assert_eq!(k.changed(10_000), [ask("ours", 3, "load"), ask("yours", 4, "x")]);
        k.heard(answered(3), 10_001);
        assert_eq!(k.tick(0, 11_999), []);
        let froze = froze("yours", "x", "it gave no answer in 2 seconds");
        assert_eq!(k.tick(0, 12_000), [Do::Kill, froze, Do::Start, load("yours", "a"), load("ours", "o")]);
        assert_eq!(k.asked(4), None, "its answer is dropped");
        assert_eq!(k.heard(up("ours"), 12_100), [ask("ours", 5, "load")], "with the newest value");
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
        // Gone and back, as `config.ts` is turned off and on: it says why again, and that a click tries it.
        k.want(vec![], WITHIN_MS);
        let back = k.want(vec![file("yours", "a", &["x", "y"])], WITHIN_MS);
        assert_eq!(back, [froze("yours", "x", "in x"), off, Do::Start, load("yours", "a")]);
        k.heard(up("yours"), WITHIN_MS);
        k.heard(answered(n + 2), WITHIN_MS);
        assert_eq!(k.again("yours", "x", WITHIN_MS), [ask("yours", n + 3, "x")]);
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
        // Nothing ran: the user's, as ours hold little.
        k.heard(up("yours"), 3);
        k.heard(up("ours"), 3);
        (4..6).for_each(|n| drop(k.heard(answered(n + 1), 3)));
        let died = k.heard(Heard::Gone, 4);
        assert_eq!(
            died.iter().filter(|done| matches!(done, Do::Froze { file, .. } if file == "yours")).count(),
            1,
            "{died:?}"
        );
        assert!(!died.iter().any(|done| matches!(done, Do::Froze { file, .. } if file == OURS)), "{died:?}");
        let mut k = Keeper::default();
        k.want(vec![file("yours", "a", &["x"])], 0);
        assert!(k.heard(Heard::Gone, 0).contains(&Do::Start) && k.heard(Heard::Gone, 0).contains(&Do::Start));
        assert!(!k.heard(Heard::Gone, 0).contains(&Do::Start), "not for good");
        assert_eq!(k.want(vec![file("yours", "b", &["x"])], 1), [Do::Start, load("yours", "b")], "a save");
    }

    #[test]
    fn ours_hidden_leaves_the_users_running_and_is_not_blamed_for_it() {
        let mut k = both();
        let (yours, ours) = (k.want[0].clone(), k.want[1].clone());
        assert_eq!((yours.name.as_str(), ours.name.as_str()), ("yours", OURS));
        assert_eq!(k.changed(0), [ask("ours", 3, "load"), ask("yours", 4, "x")]);
        assert_eq!(k.want(vec![yours.clone()], 1), [], "its call goes on");
        assert_eq!((k.heard(answered(3), 1), k.heard(answered(4), 1)), (vec![], vec![]));
        assert_eq!(k.changed(1), [ask("yours", 5, "x")]);
        let back = k.want(vec![yours, ours.clone()], 2);
        assert!(matches!(&back[..], [Do::Ask { file, .. }] if file == OURS), "{back:?}");
        // Both have a call out, or ours alone: it is the user's that grew.
        let grew = k.tick(MOST_BYTES + 1, 3);
        let froze = |file: &str| grew.iter().any(|done| matches!(done, Do::Froze { file: of, .. } if of == file));
        assert!(froze("yours") && !froze(OURS), "{grew:?}");
        assert_eq!(k.want(vec![], 4), [Do::Kill]);
    }

    #[test]
    fn a_file_that_ends_its_thread_or_is_never_read_is_told_why() {
        let mut k = both();
        k.heard(Heard::Broke { file: "yours".into(), why: "line 3: no".into() }, 1);
        let closed = k.heard(Heard::Closed { file: "yours".into() }, 1);
        let again = [Do::Start, load("yours", "a"), load("ours", "o")];
        assert_eq!((&closed[..2], &closed[2..]), (&[Do::Kill, froze("yours", "x", "line 3: no")][..], &again[..]));
        k.heard(up("ours"), 2);
        k.heard(answered(3), 2);
        let late = k.tick(0, 1 + LOAD_MS);
        assert_eq!(late[..2], [Do::Kill, froze("yours", "x", "its file took longer than 10 seconds")]);
    }
}
