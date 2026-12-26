//! What sent a task its words: the dispatcher's run of an ask, or one agent handing the task to the
//! next. Kept with the task (`Task::runs`), so its block (`model/dispatch_rows.rs`) opens to what the
//! dispatcher was given and what it answered. The words are in the task's file alone (`file_json`):
//! the state has nothing of them.

use serde::{Deserialize, Serialize};

/// The most bytes kept of what the dispatcher was given, and of its answer.
pub const GIVEN_MOST: usize = 24_000;
pub const ANSWER_MOST: usize = 8_000;
/// The newest runs whose exact texts are kept, and the most runs kept at all: a task's file stays
/// far under the 2 MiB it is read at.
pub const WHOLE: usize = 5;
pub const RUNS_MOST: usize = 20;
/// The most characters of the dispatcher's `why`, and of words an older run quotes.
pub const WHY_MOST: usize = 200;
const OLD_MOST: usize = 300;

/// A text as it was, cut at its end to a bound: `cut`, the bytes left out, is said where it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exact {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cut: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Exact {
    pub fn new(text: &str, most: usize) -> Self {
        let kept = &text[..text.floor_char_boundary(most)];
        Self { text: kept.to_string(), cut: text.len() - kept.len() }
    }
}

/// What the router was sent for one ask, as the shell wrote it. `earlier`: the asks before it still
/// in a kept router's context.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub text: String,
    pub earlier: u32,
}

/// What an ask came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "did", rename_all = "snake_case")]
pub enum Did {
    /// The dispatcher's words wait for Send. `todo`: what Send does (`New task: Fix it in app`).
    Held {
        text: String,
        todo: String,
    },
    /// A message to the task's agent.
    Sent {
        text: String,
    },
    /// A new task on its way, then filed.
    Filing {
        title: String,
    },
    Filed {
        title: String,
    },
    Snoozed {
        said: String,
    },
    /// Words back to the user: an answer, or (`asks`) a question.
    Said {
        text: String,
        asks: bool,
    },
    Dropped {
        text: String,
    },
    /// Nothing done: why.
    Not {
        why: String,
    },
}

/// One ask of the dispatcher's. Times are ms after it was heard (`Run::at`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub words: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub voice: bool,
    /// The task looked at as it was asked, and its name then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<(crate::tasks::TaskId, String)>,
    /// A local match done while it waited: `Opened Slack`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub here: Option<(String, u64)>,
    /// The dispatcher's own reason: a model's words, one line, `WHY_MOST` characters at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// None: never came, or too old to keep (`WHOLE`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<Exact>,
    #[serde(default)]
    pub earlier: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Exact>,
    /// When its answer came, and when it was carried out, dropped or refused.
    pub took: u64,
    pub done: u64,
    /// The words sent are the user's own.
    pub own: bool,
    #[serde(flatten)]
    pub did: Did,
}

/// One agent handing its task to the next, from the checkpoint it saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handover {
    pub from: String,
    /// The checkpoint's first line, and all of it. An agent's words.
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<Exact>,
    /// When the next agent started, ms after `Run::at`. None: not yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    Ask(Asked),
    Handover(Handover),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Its number in its task, never given again: what a click on its block names.
    pub n: u32,
    /// When it was heard, or the handover began (ms since 1970).
    pub at: u64,
    /// The agent it went to, as named then.
    pub to: String,
    /// The user's messages in the conversation before it: its block goes above the next. None: not
    /// known (nothing of the conversation was read yet).
    #[serde(default)]
    pub before: Option<u32>,
    pub what: What,
    /// Its block is open until the user leaves the conversation it ended in; `fold`: their click on it.
    #[serde(skip)]
    pub fresh: bool,
    #[serde(skip)]
    pub fold: Option<bool>,
}

impl Run {
    pub fn open(&self) -> bool {
        self.fold.unwrap_or(self.fresh)
    }
}

/// `runs` with `run` last, numbered: only the newest keep their exact texts, and the oldest go.
pub fn keep(runs: &mut Vec<Run>, mut run: Run) {
    run.n = runs.last().map_or(1, |last| last.n.saturating_add(1));
    runs.push(run);
    let old = runs.len().saturating_sub(WHOLE);
    runs[..old].iter_mut().for_each(Run::age);
    runs.drain(..runs.len().saturating_sub(RUNS_MOST));
}

/// `text` cut to `most` characters, `…` said for the rest.
pub fn short(text: &str, most: usize) -> String {
    let cut: String = text.chars().take(most).collect();
    if cut.len() == text.len() { cut } else { format!("{cut}…") }
}

impl Run {
    /// Too old for its exact texts: its lines stay, their words cut.
    fn age(&mut self) {
        let old = |text: &mut String| *text = short(text, OLD_MOST);
        match &mut self.what {
            What::Handover(h) => h.said = None,
            What::Ask(a) => {
                (a.given, a.answer) = (None, None);
                old(&mut a.words);
                match &mut a.did {
                    Did::Held { text, .. } | Did::Sent { text } | Did::Said { text, .. } | Did::Dropped { text } => {
                        old(text)
                    }
                    Did::Filing { .. } | Did::Filed { .. } | Did::Snoozed { .. } | Did::Not { .. } => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(words: &str) -> Run {
        Run {
            n: 0,
            at: 5,
            to: "claude".into(),
            before: Some(0),
            what: What::Ask(Asked {
                words: words.into(),
                voice: true,
                on: Some((1, "Why is login slow?".into())),
                here: None,
                why: Some("It is new work.".into()),
                given: Some(Exact::new("all it was given", GIVEN_MOST)),
                earlier: 0,
                answer: Some(Exact::new("{}", ANSWER_MOST)),
                took: 1_800,
                done: 1_900,
                own: true,
                did: Did::Sent { text: words.into() },
            }),
            fresh: true,
            fold: None,
        }
    }

    #[test]
    fn a_text_is_cut_on_a_character_and_says_how_much_went() {
        assert_eq!(Exact::new("abc", 3), Exact { text: "abc".into(), cut: 0 });
        // `é` is two bytes: never half of one.
        assert_eq!(Exact::new("aéz", 2), Exact { text: "a".into(), cut: 3 });
    }

    #[test]
    fn only_the_newest_runs_keep_their_exact_texts_and_the_oldest_go() {
        let mut runs = Vec::new();
        for _ in 0..RUNS_MOST + 3 {
            keep(&mut runs, asked(&"x".repeat(1_000)));
        }
        assert_eq!((runs.len(), runs[0].n, runs.last().unwrap().n), (RUNS_MOST, 4, RUNS_MOST as u32 + 3));
        let whole = runs.iter().filter(|r| matches!(&r.what, What::Ask(a) if a.given.is_some())).count();
        assert_eq!(whole, WHOLE);
        let What::Ask(old) = &runs[0].what else { panic!() };
        assert_eq!(old.words.chars().count(), OLD_MOST + 1);
        assert!(old.words.ends_with('…'));
    }

    /// The worst a task's runs come to: far under the 2 MiB its file is read at.
    #[test]
    fn the_longest_runs_leave_room_in_a_tasks_file() {
        let mut runs = Vec::new();
        for _ in 0..RUNS_MOST {
            let mut run = asked(&"\u{1F600}".repeat(4_000));
            let What::Ask(a) = &mut run.what else { panic!() };
            a.given = Some(Exact::new(&"\n".repeat(100_000), GIVEN_MOST));
            a.answer = Some(Exact::new(&"\"".repeat(100_000), ANSWER_MOST));
            keep(&mut runs, run);
        }
        assert!(serde_json::to_vec(&runs).unwrap().len() < 700_000);
    }

    #[test]
    fn a_run_is_in_its_tasks_file_and_not_in_the_state() {
        let mut tasks = crate::tasks::Tasks::default();
        let id = tasks.add("a".into(), 1, crate::tasks::State::Triaged);
        let task = tasks.get_mut(id).unwrap();
        keep(&mut task.runs, asked("the auth tests are failing"));
        let state = serde_json::to_string(&task).unwrap();
        assert!(!state.contains("runs") && !state.contains("auth"), "{state}");
        let back: crate::tasks::Task = serde_json::from_value(task.file_json()).unwrap();
        let mut kept = task.runs[0].clone();
        // Read back, it is folded.
        kept.fresh = false;
        assert_eq!(back.runs, [kept]);
        assert!(!back.runs[0].open());
    }
}
