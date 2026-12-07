//! Where a conversation's time went, for the matrix's hover in its header (the web page's): each
//! station's calls, the time spent in them (each call of the agent's own, its start to its end, as
//! `Entry::took`), its most-run labels, and the model's time between calls in a turn. Folded from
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
}

/// The hover as drawn at one moment: the time in calls and the model's (`total`), each station
/// used (not the model: the footer says it), most time first.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Where {
    /// `12m 40s`; none with no time known.
    pub total: Option<String>,
    pub rows: Vec<Spend>,
    pub calls: u32,
    /// The model's share of the total, in percent.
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

    fn model_stops(&mut self, at: Option<u64>) {
        if let (Some(from), Some(at)) = (self.model_from.take(), at) {
            self.model += at.saturating_sub(from);
        }
    }

    /// A turn starts (the user's message, or one read from a file): the model has it.
    pub(crate) fn turn(&mut self, at: Option<u64>) {
        if !std::mem::replace(&mut self.turn, true) && self.running.is_empty() {
            self.model_from = at;
        }
    }

    /// A call starts. A sub-agent's (`parent`) is inside its agent's call: neither counted nor timed.
    pub(crate) fn start(&mut self, id: &str, parent: Option<&str>, station: Station, label: &str, at: Option<u64>) {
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
        if let Some(at) = at {
            self.running.push((id.to_string(), station, at));
            if self.running.len() > MAX_RUNNING {
                self.running.remove(0);
            }
        }
    }

    /// A call ends: its time counted; the last running, the model has the turn again.
    pub(crate) fn end(&mut self, id: &str, at: Option<u64>) {
        let Some(place) = self.running.iter().position(|(of, ..)| of == id) else { return };
        let (_, station, since) = self.running.remove(place);
        if let Some(at) = at {
            self.account(station).ms += at.saturating_sub(since);
        }
        if self.turn && self.running.is_empty() {
            self.model_from = at;
        }
    }

    /// The turn or the process ended: its calls end with it, and the model's time.
    pub(crate) fn settle(&mut self, at: Option<u64>) {
        for (_, station, since) in std::mem::take(&mut self.running) {
            if let Some(at) = at {
                self.account(station).ms += at.saturating_sub(since);
            }
        }
        self.model_stops(at);
        self.turn = false;
    }

    /// How it was spent as of `now`: a running call and the model's turn counted to then. `lit`:
    /// the station a call runs on now; `waits`: a question waits on the user. None before a call.
    pub fn view(&self, now: u64, lit: Option<Station>, waits: bool) -> Option<Where> {
        let mut accounts = self.accounts.clone();
        for (_, station, since) in &self.running {
            if let Some(a) = accounts.iter_mut().find(|a| a.station == *station) {
                a.ms += now.saturating_sub(*since);
            }
        }
        let model = self.model + self.model_from.map_or(0, |from| now.saturating_sub(from));
        accounts.retain(|a| a.calls > 0 && a.station != Station::Model);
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
            tops: tops(a),
            calls: a.calls,
            pct: share(a.ms, in_calls),
            bar: if most > 0 { (a.ms as f64 / most as f64) as f32 } else { 0. },
            on: lit == Some(a.station),
            wait: waits && a.station == Station::You,
        });
        let total = in_calls + model;
        Some(Where {
            total: (total > 0).then(|| crate::transcript::lasted(total)),
            rows: rows.collect(),
            calls: accounts.iter().map(|a| a.calls).sum(),
            model: share(model, total),
        })
    }
}

/// A row's small line: its most-run labels (`cargo · git · ffmpeg`), equal counts as first run; the
/// user's, how many questions.
fn tops(a: &Account) -> String {
    if a.station == Station::You {
        return format!("{} {}", a.calls, if a.calls == 1 { "question" } else { "questions" });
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
        let w = s.view(200_000, None, false).unwrap();
        let rows: Vec<_> = w.rows.iter().map(|r| (r.name, r.calls, r.pct, r.tops.as_str())).collect();
        assert_eq!(rows, [("Shell", 2, Some(80), "cargo · git"), ("Files", 1, Some(20), "src/a.rs")]);
        assert_eq!((w.rows[0].bar, w.rows[1].bar), (1., 0.25), "against the largest");
        // 50 s in calls, 50 s the model's (0–10, 40–50, 70–100): half; the turn over, no more.
        assert_eq!((w.total.as_deref(), w.calls, w.model), (Some("1m 40s"), 3, Some(50)));
    }

    #[test]
    fn a_running_call_and_the_models_turn_count_to_now_and_light_their_row() {
        let mut s = Spent::default();
        s.turn(Some(0));
        s.start("a", None, Station::Skills, "xreview", Some(4_000));
        let w = s.view(10_000, Some(Station::Skills), false).unwrap();
        assert_eq!((w.rows[0].pct, w.rows[0].on, w.model), (Some(100), true, Some(40)));
        assert_eq!(w.total.as_deref(), Some("10s"));
        s.end("a", Some(12_000));
        // The model's again from the call's end.
        let w = s.view(20_000, None, false).unwrap();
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
        let w = s.view(30_000, None, false).unwrap();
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
        let w = s.view(1_000, None, false).unwrap();
        assert_eq!(w.rows[0].calls as usize, MOST_LABELS + 100);
        assert!(w.rows[0].tops.starts_with("cargo"), "{}", w.rows[0].tops);
    }

    #[test]
    fn with_no_times_calls_count_and_no_share_is_said() {
        let mut s = Spent::default();
        assert_eq!(s.view(0, None, false), None, "no call yet");
        s.turn(None);
        s.start("a", None, Station::You, "question", None);
        s.end("a", None);
        s.settle(None);
        let w = s.view(9_000, None, true).unwrap();
        assert_eq!((w.total, w.model, w.calls), (None, None, 1));
        assert_eq!((w.rows[0].tops.as_str(), w.rows[0].pct, w.rows[0].wait), ("1 question", None, true));
    }
}
