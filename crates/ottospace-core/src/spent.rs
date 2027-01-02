//! Where a conversation's time went, for the matrix's hover in its header (the web page's): each
//! station's calls, the time spent in them (each call of the agent's own, its start to its end, as
//! `Entry::took`), its most-run labels, and the model's time between calls in a turn. Time a prompt
//! (a permission or a question) waits on the user is You's, neither the model's nor the call's. The
//! total is the time calls ran, calls at once counted once (`busy`). Folded from
//! the transcript's events with their times (`Transcript::time`): a file read with no times counts
//! calls, no time. Labels are the session reader's (`ottospace_sessions::station`): a program's
//! name, a file's last parts, a host, a skill's name; never a command line.

use serde::Serialize;

use crate::activity::Station;

/// Labels kept per station, most-run first once shown.
const MOST_LABELS: usize = 16;
/// Labels a row shows.
const SHOWN_LABELS: usize = 3;
/// Calls kept as running: a stream that starts calls and never ends them stays small.
const MAX_RUNNING: usize = 64;

#[derive(Clone, Debug, PartialEq)]
struct Account {
    station: Station,
    calls: u32,
    ms: u64,
    /// Each label and its count, in the order first seen.
    labels: Vec<(String, u32)>,
}

/// One conversation's time, by station.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spent {
    accounts: Vec<Account>,
    /// The agent's own calls that run: id, station, start.
    running: Vec<(String, Station, u64)>,
    turn: bool,
    model: u64,
    /// Since when the model has had the turn with no call running.
    model_from: Option<u64>,
    /// Time with a call running (and no prompt waiting), calls at once counted once; and since when.
    busy: u64,
    busy_from: Option<u64>,
    /// A prompt waits on the user, since when; and how many prompts have.
    waiting: bool,
    wait_from: Option<u64>,
    waits: u32,
    /// The newest event's time: what a conversation no process runs is counted to.
    last: Option<u64>,
}

/// The hover as drawn at one moment: the time calls ran (`total`, calls at once counted once), each
/// station used (not the model: the footer says it), most time first, each with its share of the
/// time in calls.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Where {
    /// `12m 40s`; none with no time known.
    pub total: Option<String>,
    pub rows: Vec<Spend>,
    pub calls: u32,
    /// The model's share of its time and the calls', in percent; none with no total.
    pub model: Option<u32>,
}

/// A station's row: its top labels, calls, share of the time in calls (percent) and its bar
/// against the largest (0 to 1). `on`: a call of it runs; `wait`: it waits on the user.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Spend {
    pub station: Station,
    pub name: &'static str,
    pub tops: String,
    pub calls: u32,
    pub pct: Option<u32>,
    pub bar: f32,
    pub on: bool,
    pub wait: bool,
}

impl Spent {
    fn account(&mut self, station: Station) -> &mut Account {
        let at = match self.accounts.iter().position(|a| a.station == station) {
            Some(at) => at,
            None => {
                self.accounts.push(Account { station, calls: 0, ms: 0, labels: Vec::new() });
                self.accounts.len() - 1
            }
        };
        &mut self.accounts[at]
    }

    /// An event happened at `at`: a conversation no process runs is counted to the newest.
    pub(crate) fn seen(&mut self, at: Option<u64>) {
        self.last = self.last.max(at);
    }

    /// The newest event's time.
    pub(crate) fn last(&self) -> Option<u64> {
        self.last
    }

    fn model_stops(&mut self, at: Option<u64>) {
        if let (Some(from), Some(at)) = (self.model_from.take(), at) {
            self.model = self.model.saturating_add(at.saturating_sub(from));
        }
    }

    fn busy_stops(&mut self, at: Option<u64>) {
        if let (Some(from), Some(at)) = (self.busy_from.take(), at) {
            self.busy = self.busy.saturating_add(at.saturating_sub(from));
        }
    }

    /// A prompt waits on the user from `at`: the model's and the running calls' clocks stop.
    pub(crate) fn ask(&mut self, at: Option<u64>) {
        self.seen(at);
        self.waits = self.waits.saturating_add(1);
        if std::mem::replace(&mut self.waiting, true) {
            return;
        }
        self.model_stops(at);
        self.busy_stops(at);
        self.wait_from = at;
    }

    /// No prompt waits any more, from `at`: the wait is You's; the calls (moved on by it) or the
    /// model go on.
    pub(crate) fn answered(&mut self, at: Option<u64>) {
        self.seen(at);
        if !std::mem::replace(&mut self.waiting, false) {
            return;
        }
        if let (Some(from), Some(at)) = (self.wait_from.take(), at) {
            let waited = at.saturating_sub(from);
            let account = self.account(Station::You);
            account.ms = account.ms.saturating_add(waited);
            // Each call moved on by the part of the wait it ran through (one started during it, from its start).
            for (_, _, since) in &mut self.running {
                *since = since.saturating_add(at.saturating_sub(from.max(*since)));
            }
        }
        if !self.running.is_empty() {
            self.busy_from = at;
        } else if self.turn {
            self.model_from = at;
        }
    }

    /// A turn starts (the user's message, or one read from a file): the model has it.
    pub(crate) fn turn(&mut self, at: Option<u64>) {
        self.seen(at);
        if !std::mem::replace(&mut self.turn, true) && self.running.is_empty() {
            self.model_from = at;
        }
    }

    /// A call starts. A sub-agent's (`parent`) is inside its agent's call: neither counted nor timed.
    pub(crate) fn start(&mut self, id: &str, parent: Option<&str>, station: Station, label: &str, at: Option<u64>) {
        self.seen(at);
        if parent.is_some() {
            return;
        }
        self.model_stops(at);
        let account = self.account(station);
        account.calls = account.calls.saturating_add(1);
        let label = label.trim();
        if !label.is_empty() {
            let full = account.labels.len() >= MOST_LABELS;
            match account.labels.iter().position(|(of, _)| of == label) {
                Some(at) => account.labels[at].1 = account.labels[at].1.saturating_add(1),
                None if !full => account.labels.push((label.to_string(), 1)),
                // Full: it takes the least-run one's place and count, plus one (space-saving), so a
                // label run often later still comes to lead.
                None => {
                    let least = account.labels.iter().enumerate().min_by_key(|(_, (_, n))| *n).map(|(at, _)| at);
                    if let Some(at) = least {
                        let n = account.labels[at].1.saturating_add(1);
                        account.labels[at] = (label.to_string(), n);
                    }
                }
            }
        }
        self.running.retain(|(of, ..)| of != id);
        if self.running.is_empty() && !self.waiting {
            self.busy_from = at;
        }
        if let Some(at) = at {
            self.running.push((id.to_string(), station, at));
            if self.running.len() > MAX_RUNNING {
                self.running.remove(0);
            }
        }
    }

    /// A call ends: its time counted; the last running, the model has the turn again.
    pub(crate) fn end(&mut self, id: &str, at: Option<u64>) {
        self.seen(at);
        let Some(place) = self.running.iter().position(|(of, ..)| of == id) else { return };
        let (_, station, since) = self.running.remove(place);
        // Ended while a prompt waits: its time stopped when the prompt came.
        let to = if self.waiting { self.wait_from.or(at) } else { at };
        if let Some(to) = to {
            let account = self.account(station);
            account.ms = account.ms.saturating_add(to.saturating_sub(since));
        }
        if self.running.is_empty() && !self.waiting {
            self.busy_stops(at);
            if self.turn {
                self.model_from = at;
            }
        }
    }

    /// The turn or the process ended: its calls end with it, and the model's time.
    pub(crate) fn settle(&mut self, at: Option<u64>) {
        self.answered(at);
        self.busy_stops(at);
        for (_, station, since) in std::mem::take(&mut self.running) {
            if let Some(at) = at {
                let account = self.account(station);
                account.ms = account.ms.saturating_add(at.saturating_sub(since));
            }
        }
        self.model_stops(at);
        self.turn = false;
    }

    /// How it was spent as of `now`: a running call and the model's turn counted to then, or with
    /// no process running it (`live` false: a file read, its process gone) to its newest event.
    /// `lit`: the station a call runs on now; `waits`: a question waits on the user. None before a call.
    pub fn view(&self, now: u64, lit: Option<Station>, waits: bool, live: bool) -> Option<Where> {
        // An old session left unsettled says the time its events saw, not the days since.
        let now = if live { now } else { self.last.map_or(now, |last| last.min(now)) };
        let mut accounts = self.accounts.clone();
        // While a prompt waits, the running calls' time stopped at its start and the wait is You's.
        let wait = self.wait_from.filter(|_| self.waiting);
        let upto = wait.unwrap_or(now);
        for (_, station, since) in &self.running {
            if let Some(a) = accounts.iter_mut().find(|a| a.station == *station) {
                a.ms = a.ms.saturating_add(upto.saturating_sub(*since));
            }
        }
        let waited = wait.map_or(0, |from| now.saturating_sub(from));
        if waited > 0 && !accounts.iter().any(|a| a.station == Station::You) {
            accounts.push(Account { station: Station::You, calls: 0, ms: 0, labels: Vec::new() });
        }
        if let Some(you) = accounts.iter_mut().find(|a| a.station == Station::You) {
            you.ms = you.ms.saturating_add(waited);
        }
        let model = self.model + self.model_from.map_or(0, |from| now.saturating_sub(from));
        let busy = self.busy + self.busy_from.map_or(0, |from| now.saturating_sub(from));
        let prompts = self.waits;
        accounts.retain(|a| (a.calls > 0 || a.ms > 0) && a.station != Station::Model);
        if accounts.is_empty() {
            return None;
        }
        // Most time first, then most calls; equal, as first used.
        accounts.sort_by(|a, b| b.ms.cmp(&a.ms).then(b.calls.cmp(&a.calls)));
        let in_calls: u64 = accounts.iter().map(|a| a.ms).sum();
        let most = accounts.first().map_or(0, |a| a.ms);
        let share = |ms: u64, of: u64| (of > 0).then(|| (ms as f64 * 100. / of as f64).round() as u32);
        let rows = accounts.iter().map(|a| Spend {
            station: a.station,
            name: a.station.name(),
            tops: tops(a, prompts),
            calls: a.calls,
            pct: share(a.ms, in_calls),
            bar: if most > 0 { (a.ms as f64 / most as f64) as f32 } else { 0. },
            on: lit == Some(a.station),
            wait: waits && a.station == Station::You,
        });
        // The time calls ran: two at once count once; neither the model's gaps nor the user's waits.
        Some(Where {
            total: (busy > 0).then(|| crate::transcript::lasted(busy)),
            rows: rows.collect(),
            calls: accounts.iter().map(|a| a.calls).sum(),
            // With no total (no call timed), no share: "model 100%" beside nothing says nothing.
            model: share(model, model + busy).filter(|_| busy > 0),
        })
    }
}

/// A row's small line: its most-run labels (`cargo · git · ffmpeg`), equal counts as first run; the
/// user's, how many prompts waited on them (a question call is one).
fn tops(a: &Account, waits: u32) -> String {
    if a.station == Station::You {
        let n = waits.max(a.calls);
        return format!("{n} {}", if n == 1 { "prompt" } else { "prompts" });
    }
    let mut labels = a.labels.clone();
    labels.sort_by(|x, y| y.1.cmp(&x.1));
    labels.iter().take(SHOWN_LABELS).map(|(label, _)| label.as_str()).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(s: &mut Spent, id: &str, station: Station, label: &str, from: u64, to: u64) {
        s.start(id, None, station, label, Some(from));
        s.end(id, Some(to));
    }

    #[test]
    fn each_station_gets_its_calls_time_and_the_model_the_rest_of_the_turn() {
        let mut s = Spent::default();
        s.turn(Some(0));
        call(&mut s, "a", Station::Shell, "cargo", 10_000, 40_000);
        call(&mut s, "b", Station::Files, "src/a.rs", 50_000, 60_000);
        call(&mut s, "c", Station::Shell, "git", 60_000, 70_000);
        s.settle(Some(100_000));
        let w = s.view(200_000, None, false, true).unwrap();
        let rows: Vec<_> = w.rows.iter().map(|r| (r.name, r.calls, r.pct, r.tops.as_str())).collect();
        assert_eq!(rows, [("Shell", 2, Some(80), "cargo · git"), ("Files", 1, Some(20), "src/a.rs")]);
        assert_eq!((w.rows[0].bar, w.rows[1].bar), (1., 0.25), "against the largest");
        // 50 s in calls, 50 s the model's (0–10, 40–50, 70–100): half; the turn over, no more.
        assert_eq!((w.total.as_deref(), w.calls, w.model), (Some("50s"), 3, Some(50)));
    }

    #[test]
    fn a_running_call_and_the_models_turn_count_to_now_and_light_their_row() {
        let mut s = Spent::default();
        s.turn(Some(0));
        s.start("a", None, Station::Skills, "xreview", Some(4_000));
        let w = s.view(10_000, Some(Station::Skills), false, true).unwrap();
        assert_eq!((w.rows[0].pct, w.rows[0].on, w.model), (Some(100), true, Some(40)));
        assert_eq!(w.total.as_deref(), Some("6s"), "the call's 6 s so far");
        s.end("a", Some(12_000));
        // The model's again from the call's end.
        let w = s.view(20_000, None, false, true).unwrap();
        assert_eq!((w.rows[0].on, w.model), (false, Some(60)));
    }

    #[test]
    fn a_sub_agents_calls_are_inside_its_agents_and_most_run_labels_lead() {
        let mut s = Spent::default();
        s.start("t", None, Station::Agents, "Explore", Some(0));
        call(&mut s, "x", Station::Shell, "ls", 1_000, 2_000);
        s.start("y", Some("t"), Station::Files, "a.rs", Some(3_000));
        s.end("y", Some(4_000));
        s.end("t", Some(10_000));
        for (n, label) in ["git", "cargo", "cargo", "ffmpeg", "cargo", "git", "make"].iter().enumerate() {
            call(&mut s, &format!("s{n}"), Station::Shell, label, 20_000, 20_000);
        }
        let w = s.view(30_000, None, false, true).unwrap();
        let rows: Vec<_> = w.rows.iter().map(|r| (r.name, r.calls)).collect();
        assert_eq!(rows, [("Agents", 1), ("Shell", 8)], "the sub-agent's read is its agent's");
        assert_eq!(w.rows[1].tops, "cargo · git · ls");
    }

    #[test]
    fn a_label_run_often_after_the_table_filled_still_leads() {
        let mut s = Spent::default();
        for n in 0..MOST_LABELS {
            call(&mut s, &format!("a{n}"), Station::Shell, &format!("tool{n}"), 0, 0);
        }
        for n in 0..100 {
            call(&mut s, &format!("c{n}"), Station::Shell, "cargo", 0, 0);
        }
        let w = s.view(1_000, None, false, true).unwrap();
        assert_eq!(w.rows[0].calls as usize, MOST_LABELS + 100);
        assert!(w.rows[0].tops.starts_with("cargo"), "{}", w.rows[0].tops);
    }

    #[test]
    fn calls_at_once_count_once_in_the_total_and_each_its_own_share() {
        let mut s = Spent::default();
        s.turn(Some(0));
        // The model 0–10 s, a shell and a read at once 10–20 s, the model again 20–30 s.
        s.start("a", None, Station::Shell, "cargo", Some(10_000));
        s.start("b", None, Station::Files, "a.rs", Some(10_000));
        s.end("a", Some(20_000));
        s.end("b", Some(20_000));
        s.settle(Some(30_000));
        let w = s.view(40_000, None, false, true).unwrap();
        // 10 s of calls, not 20; the model's 20 s two thirds of its and the calls'; each call half.
        assert_eq!((w.total.as_deref(), w.model), (Some("10s"), Some(67)));
        assert_eq!((w.rows[0].pct, w.rows[1].pct), (Some(50), Some(50)));
    }

    #[test]
    fn the_gaps_between_calls_are_not_in_the_total() {
        let mut s = Spent::default();
        s.turn(Some(0));
        call(&mut s, "a", Station::Shell, "cargo", 10_000, 20_000);
        // An hour between calls: never the calls'.
        call(&mut s, "b", Station::Files, "a.rs", 3_620_000, 3_625_000);
        s.settle(Some(3_630_000));
        let w = s.view(9_000_000, None, false, false).unwrap();
        assert_eq!(w.total.as_deref(), Some("15s"));
    }

    #[test]
    fn an_unsettled_call_with_no_process_counts_to_its_newest_event_not_to_now() {
        let mut s = Spent::default();
        s.turn(Some(0));
        call(&mut s, "a", Station::Shell, "cargo", 1_000, 3_000);
        s.start("b", None, Station::Shell, "sleep", Some(5_000));
        s.start("c", None, Station::Files, "a.rs", Some(8_000));
        // A file read a month on, its last calls never ended: 2 s, then 5–8 s; not 5 s to now.
        let month = 30 * 24 * 3_600_000;
        let w = s.view(month, None, false, false).unwrap();
        assert_eq!(w.total.as_deref(), Some("5s"));
        // Run by a live process, it counts to now.
        assert_eq!(s.view(12_000, None, false, true).unwrap().total.as_deref(), Some("9s"));
    }

    #[test]
    fn a_prompt_waiting_is_the_users_time_not_the_models_nor_its_calls() {
        let mut s = Spent::default();
        s.turn(Some(0));
        // A shell call asks leave at 5 s; the user answers at 65 s; it ends at 70 s.
        s.start("a", None, Station::Shell, "rm", Some(2_000));
        s.ask(Some(5_000));
        let w = s.view(35_000, None, true, true).unwrap();
        let you = w.rows.iter().find(|r| r.station == Station::You).unwrap();
        assert_eq!((you.tops.as_str(), you.wait), ("1 prompt", true), "waiting, counted to now");
        s.answered(Some(65_000));
        s.end("a", Some(70_000));
        // Then a prompt with no call running (the model had the turn): 80–100 s.
        s.ask(Some(80_000));
        s.answered(Some(100_000));
        s.settle(Some(110_000));
        let w = s.view(200_000, None, false, true).unwrap();
        let rows: Vec<_> = w.rows.iter().map(|r| (r.name, r.pct, r.tops.as_str())).collect();
        // You 60 + 20 s, Shell 3 + 5 s; the model 2 + 10 + 10 s: the calls ran 8 s, the waits not counted.
        assert_eq!(rows, [("You", Some(91), "2 prompts"), ("Shell", Some(9), "rm")]);
        assert_eq!((w.total.as_deref(), w.model), (Some("8s"), Some(73)));
    }

    #[test]
    fn a_call_started_while_a_prompt_waits_keeps_its_time_after_the_answer() {
        let mut s = Spent::default();
        s.turn(Some(0));
        s.ask(Some(10_000));
        s.start("a", None, Station::Shell, "ls", Some(50_000));
        s.answered(Some(60_000));
        s.end("a", Some(70_000));
        let w = s.view(70_000, None, false, true).unwrap();
        let shell = w.rows.iter().find(|r| r.station == Station::Shell).map(|r| r.pct);
        // You 50 s, Shell 10 s (after the answer).
        assert_eq!(shell, Some(Some(17)));
    }

    #[test]
    fn with_no_times_calls_count_and_no_share_is_said() {
        let mut s = Spent::default();
        assert_eq!(s.view(0, None, false, true), None, "no call yet");
        s.turn(None);
        s.start("a", None, Station::You, "question", None);
        s.end("a", None);
        s.settle(None);
        let w = s.view(9_000, None, true, true).unwrap();
        assert_eq!((w.total, w.model, w.calls), (None, None, 1));
        assert_eq!((w.rows[0].tops.as_str(), w.rows[0].pct, w.rows[0].wait), ("1 prompt", None, true));
    }
}
