//! What sent a task its words: the dispatcher's run of an ask, or one agent handing the task to the
//! next. Kept with the task (`Task::runs`), so its block (`model/dispatch_rows.rs`) opens to what the
//! dispatcher was given and what it answered. The words quote other tasks and conversations: they are
//! in a private file of ottospace's own (`written`, `put_back`), never in the state, and the task's
//! file, whose folder may be shared, has the facts alone (`Run::facts`).

use serde::{Deserialize, Serialize};

use crate::ax::truncate;
use crate::model::remote_say::{Context, Decision};
use crate::tasks::Task;
use crate::transcript::clean;

/// `Asked::why` of one made a task before its answer: ottospace's words.
pub const UNANSWERED: &str = "You made it a task before it answered.";

/// The most bytes kept of what the dispatcher was given, and of its answer.
pub const GIVEN_MOST: usize = 24_000;
pub const ANSWER_MOST: usize = 8_000;
/// The newest runs whose exact texts are kept, and the most runs kept at all: their file stays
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
    /// Lines left out as a key's (`secrets::hide_lines`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hid: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Exact {
    /// Hidden before it is cut: half a credential has no shape to know it by.
    pub fn new(text: &str, most: usize) -> Self {
        let (text, hid) = hidden(text);
        Self { hid, ..Self::told(&text, most) }
    }

    /// What was hidden as it was made (`Model::look_up`): kept as it was told.
    fn told(text: &str, most: usize) -> Self {
        let kept = &text[..text.floor_char_boundary(most)];
        Self { text: kept.to_string(), cut: text.len() - kept.len(), hid: 0 }
    }
}

/// What the router was sent for one ask, as the shell wrote it. `earlier`: the asks before it still
/// in a kept router's context. `looks`: what it looked up besides.
/// `ms`: how long it took by the clock its look-ups are timed by (0: not told; the model's own ticks once a second).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub text: String,
    pub earlier: u32,
    pub looks: Looks,
    pub ms: u64,
}

/// The most look-ups of one ask: each makes it slower.
pub const LOOKS_MOST: usize = 8;
/// The most bytes kept of one's answer: all it gives (`model::lookups::GIVES`, its head and fence).
const LOOK_MOST: usize = 9_000;

/// What the dispatcher may look up (`Model::look_up`): nothing else is asked or answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Tasks,
    Brief { task: crate::tasks::TaskId },
}

/// What it asked for, and what came of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "sought", rename_all = "snake_case")]
pub enum Sought {
    Tasks {
        found: u32,
        left: u32,
    },
    Brief {
        task: crate::tasks::TaskId,
        name: String,
    },
    /// Nobody asked for it: the tasks searched for the user's words first (`Model::ask_search`), and
    /// this one's brief given with the ask.
    Found {
        task: crate::tasks::TaskId,
        name: String,
    },
    /// As `Found`, but titles alone.
    Matched {
        found: u32,
    },
    /// Nothing given: why.
    Refused {
        why: String,
    },
}

/// One look-up: when it was answered (ms after it was heard), and the exact answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    #[serde(flatten)]
    pub sought: Sought,
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<Exact>,
    /// A part's own lines are set in (`lookup_brief`): its parts can be told apart. One kept by an older
    /// version was not, so it is shown as it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub set_in: bool,
}

impl Look {
    pub(crate) fn new(sought: Sought, at: u64, said: &str) -> Self {
        Look { sought, at, said: Some(Exact::told(said, LOOK_MOST)), set_in: true }
    }
}

/// An ask's look-ups in order. `over`: how many more it asked for, refused (`LOOKS_MOST`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Looks {
    /// What the search for the user's words gave before it was asked: none of its own look-ups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub found: Vec<Look>,
    pub list: Vec<Look>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub over: usize,
}

impl Looks {
    fn is_empty(&self) -> bool {
        self.found.is_empty() && self.list.is_empty() && self.over == 0
    }

    /// Why no more is looked up, once `LOOKS_MOST` were.
    pub fn full(&mut self) -> Option<String> {
        let full = self.list.len() >= LOOKS_MOST;
        self.over += usize::from(full);
        full.then(|| format!("no more look-ups for this request: {LOOKS_MOST} at most. Answer from what you have"))
    }

    /// It read a task's brief, or was given one.
    pub fn read_brief(&self) -> bool {
        let brief = |look: &Look| matches!(look.sought, Sought::Brief { .. } | Sought::Found { .. });
        self.found.iter().chain(&self.list).any(brief)
    }

    pub fn add(&mut self, sought: Sought, at: u64, said: &str) {
        self.list.push(Look::new(sought, at, said));
    }

    fn each(&mut self) -> impl Iterator<Item = &mut Look> {
        self.found.iter_mut().chain(&mut self.list)
    }

    /// Every word in them another wrote but the exact answers.
    fn texts(&mut self) -> impl Iterator<Item = &mut String> {
        self.each().filter_map(|look| match &mut look.sought {
            Sought::Tasks { .. } | Sought::Matched { .. } => None,
            Sought::Brief { name, .. } | Sought::Found { name, .. } => Some(name),
            Sought::Refused { why } => Some(why),
        })
    }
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
    /// Something else of ottospace's own on its way, then done: `Idea kept`.
    Doing {
        said: String,
    },
    Done {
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
        // Not `why`: flattened beside the ask's own.
        #[serde(rename = "refused")]
        why: String,
    },
    /// The user asked a question and it had no answer, only new work to start: none was.
    NoAnswer,
}

impl Did {
    /// Words for the user, or why there are none: nothing was done.
    pub fn answers(&self) -> bool {
        matches!(self, Did::Said { .. } | Did::Not { .. } | Did::NoAnswer)
    }

    fn texts(&mut self) -> Vec<&mut String> {
        match self {
            Did::Held { text, todo } => vec![text, todo],
            Did::Sent { text } | Did::Said { text, .. } | Did::Dropped { text } => vec![text],
            Did::Filing { title } | Did::Filed { title } => vec![title],
            Did::Snoozed { said } | Did::Doing { said } | Did::Done { said } => vec![said],
            Did::Not { why } => vec![why],
            Did::NoAnswer => Vec::new(),
        }
    }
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
    #[serde(default, skip_serializing_if = "Looks::is_empty")]
    pub looks: Looks,
    /// It replies to an answer that came after a brief (`Context::read`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read: bool,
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

impl Asked {
    /// A brief may be in its answer: it was read for this one, or for the one this replies to.
    pub fn after_brief(&self) -> bool {
        self.read || self.looks.read_brief()
    }

    /// Its credential-shaped parts; its exact texts were hidden as they were kept (`Exact::new`).
    fn hide(&mut self) {
        let hide = |text: &mut String| *text = hidden(text).0;
        hide(&mut self.words);
        self.on.iter_mut().for_each(|(_, name)| hide(name));
        self.here.iter_mut().for_each(|(said, _)| hide(said));
        self.why.iter_mut().for_each(hide);
        self.did.texts().into_iter().for_each(hide);
        self.looks.texts().for_each(hide);
    }

    /// `Run::bare`: an ask always has words.
    pub fn bare(&self) -> bool {
        self.words.is_empty()
    }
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

/// A proposal that waits in its task for the user's Send (`ask_bar::Dispatch`), kept over a restart. Its
/// words are whole, a credential's too: they are what Send sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Waits {
    pub words: String,
    pub context: Context,
    pub since: u64,
    pub answered: Option<u64>,
    pub offered: bool,
    pub proposal: Decision,
    pub ask: Asked,
}

/// `Waits` in the private file, an entry beside the runs: an older build reads past it. `filed`: its
/// task's `created`, as another folder's task may have the same number.
#[derive(Serialize, Deserialize)]
struct Waiting {
    filed: Option<u64>,
    waits: Waits,
}

/// A task's private file: its runs whole, their credential-shaped parts hidden, then what waits in it, and in
/// another folder's task of its number (`others`, of the file as it is).
pub fn written(task: &Task, kept: Option<&[u8]>) -> Vec<u8> {
    let mut runs = task.runs.clone();
    runs.iter_mut().for_each(Run::hide);
    let others = kept.map(|kept| others(task, kept)).unwrap_or_default();
    let mut kept: Vec<serde_json::Value> = runs.iter().filter_map(|run| serde_json::to_value(run).ok()).collect();
    if let Some(waits) = &task.waits {
        let mut waits = Waits::clone(waits);
        waits.ask.hide();
        // What the dispatcher answered before: nothing Send sends.
        waits.context.before.iter_mut().for_each(|(_, answer)| *answer = hidden(answer).0);
        kept.extend(serde_json::to_value(Waiting { filed: task.created, waits }).ok());
    }
    kept.extend(others);
    serde_json::to_vec(&kept).unwrap_or_default()
}

/// The entry is what waits in `task`; in another folder's of its number: `Some(false)`.
fn waits_in(task: &Task, entry: &serde_json::Value) -> Option<bool> {
    entry.get("waits")?;
    Some(entry.get("filed").and_then(serde_json::Value::as_u64) == task.created)
}

/// What the private file `bytes` has waiting in another folder's task of `task`'s number.
fn others(task: &Task, bytes: &[u8]) -> Vec<serde_json::Value> {
    let kept: Vec<serde_json::Value> = serde_json::from_slice(bytes).unwrap_or_default();
    kept.into_iter().filter(|entry| waits_in(task, entry) == Some(false)).collect()
}

/// The private file `bytes` without what waited in `task`, answered since. None: nothing did.
pub fn answered(task: &Task, bytes: &[u8]) -> Option<Vec<u8>> {
    let mut kept: Vec<serde_json::Value> = serde_json::from_slice(bytes).ok()?;
    let had = kept.len();
    kept.retain(|entry| waits_in(task, entry) != Some(true));
    (kept.len() < had).then(|| serde_json::to_vec(&kept).unwrap_or_default())
}

/// Puts back into a task, read from its file, what the private file `bytes` has of its runs, and what
/// waits in it. A run is known by its number and its time: another task's of the same number is left alone.
pub fn put_back(task: &mut Task, bytes: &[u8]) {
    let kept: Vec<serde_json::Value> = serde_json::from_slice(bytes).unwrap_or_default();
    let mut own = kept.iter().filter(|entry| waits_in(task, entry) == Some(true));
    task.waits = own.find_map(|entry| Waiting::deserialize(entry).ok()).map(|kept| Box::new(kept.waits));
    // Each by itself: one that does not read takes no other's words with it.
    let kept: Vec<Run> = kept.into_iter().filter_map(|run| serde_json::from_value(run).ok()).collect();
    for run in &mut task.runs {
        if let Some(whole) = kept.iter().find(|kept| (kept.n, kept.at) == (run.n, run.at)) {
            run.what = whole.what.clone();
        }
    }
}

/// `text` as drawn (`clean`), its credential-shaped parts hidden, and how many lines went as a key's.
pub(crate) fn hidden(text: &str) -> (String, usize) {
    let lines: Vec<String> = clean(text).split('\n').map(str::to_string).collect();
    let had = lines.len();
    let kept = crate::secrets::hide_lines(lines);
    let hid = had - kept.len();
    (kept.join("\n"), hid)
}

impl Run {
    /// What the task's file has of it: its lines' times and what was done, no words of anyone's.
    pub fn facts(&self) -> Run {
        let mut run = Run { fresh: false, fold: None, ..self.clone() };
        match &mut run.what {
            What::Handover(h) => {
                (h.summary, h.said) = (String::new(), None);
                // Read again, the conversation is the next agent's alone: its first message.
                run.before = if h.started.is_some() { Some(0) } else { run.before };
            }
            What::Ask(a) => {
                a.words.clear();
                (a.here, a.why, a.given, a.answer) = (None, None, None, None);
                if let Some((_, name)) = &mut a.on {
                    name.clear();
                }
                a.did.texts().into_iter().for_each(String::clear);
                a.looks.texts().for_each(String::clear);
                a.looks.each().for_each(|look| look.said = None);
            }
        }
        run
    }

    /// Its words are not here: its private file is gone, or on another machine.
    pub fn bare(&self) -> bool {
        match &self.what {
            What::Handover(h) => h.summary.is_empty() && h.said.is_none(),
            What::Ask(a) => a.bare(),
        }
    }

    fn hide(&mut self) {
        match &mut self.what {
            What::Handover(h) => h.summary = hidden(&h.summary).0,
            What::Ask(a) => a.hide(),
        }
    }

    /// Too old for its exact texts: its lines stay, their words cut.
    fn age(&mut self) {
        let old = |text: &mut String| *text = truncate(&hidden(text).0, OLD_MOST);
        match &mut self.what {
            What::Handover(h) => h.said = None,
            What::Ask(a) => {
                (a.given, a.answer) = (None, None);
                old(&mut a.words);
                a.did.texts().into_iter().for_each(old);
                a.looks.texts().for_each(old);
                a.looks.each().for_each(|look| look.said = None);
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
                looks: Looks::default(),
                read: false,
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
        assert_eq!(Exact::new("abc", 3), Exact { text: "abc".into(), cut: 0, hid: 0 });
        // `é` is two bytes: never half of one.
        assert_eq!(Exact::new("a\tb\u{1b}[0m", 9), Exact { text: "a    b".into(), cut: 0, hid: 0 });
        assert_eq!(Exact::new("aéz", 2), Exact { text: "a".into(), cut: 3, hid: 0 });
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

    /// The worst a task's runs come to: far under the 2 MiB their file is read at.
    #[test]
    fn the_longest_runs_leave_room_in_their_file() {
        let mut runs = Vec::new();
        for _ in 0..RUNS_MOST {
            let mut run = asked(&"\u{1F600}".repeat(4_000));
            let What::Ask(a) = &mut run.what else { panic!() };
            a.given = Some(Exact::new(&"\n".repeat(100_000), GIVEN_MOST));
            a.answer = Some(Exact::new(&"\"".repeat(100_000), ANSWER_MOST));
            for _ in 0..LOOKS_MOST {
                a.looks.add(Sought::Tasks { found: 1, left: 0 }, 1, &"\"".repeat(100_000));
            }
            assert!(a.looks.full().is_some());
            // The search's: 8,000 bytes of briefs and a few titles, in three at most.
            for _ in 0..3 {
                a.looks.found.push(Look::new(Sought::Matched { found: 1 }, 0, &"\"".repeat(4_500)));
            }
            keep(&mut runs, run);
        }
        assert!(written(&holding(runs), None).len() < 1_500_000);
    }

    fn holding(runs: Vec<Run>) -> Task {
        Task { runs, ..task(asked("")) }
    }

    fn task(run: Run) -> crate::tasks::Task {
        let mut tasks = crate::tasks::Tasks::default();
        let id = tasks.add("a".into(), 1, crate::tasks::State::Triaged);
        keep(&mut tasks.get_mut(id).unwrap().runs, run);
        tasks.get(id).unwrap().clone()
    }

    #[test]
    fn a_tasks_file_and_the_state_have_no_word_of_a_run() {
        let mut run = asked("tell the auth one to go on");
        let What::Ask(a) = &mut run.what else { panic!() };
        (a.here, a.did) = (Some(("Opened Slack".into(), 3)), Did::Dropped { text: "as in the auth one".into() });
        a.looks.add(Sought::Tasks { found: 6, left: 0 }, 200, "the auth crate");
        a.looks.add(Sought::Brief { task: 3, name: "Bump the auth crate".into() }, 400, "Move auth to 3.1");
        a.looks.add(Sought::Refused { why: "no auth".into() }, 500, "no auth");
        a.looks.found.push(Look::new(Sought::Found { task: 3, name: "Bump the auth crate".into() }, 0, "Move auth"));
        let mut task = task(run);
        let handover = Handover {
            from: "claude".into(),
            summary: "Auth is half done".into(),
            said: Some(Exact::new("Auth is half done\nLook at login", 100)),
            started: Some(5),
        };
        keep(&mut task.runs, Run { what: What::Handover(handover), ..asked("") });
        let file = serde_json::to_string(&task.file_json()).unwrap();
        for text in [serde_json::to_string(&task).unwrap(), file.clone()] {
            for word in ["auth", "Auth", "login", "given", "answer", "Slack", "new work"] {
                assert!(!text.contains(word), "{word} in {text}");
            }
        }
        let mut back: crate::tasks::Task = serde_json::from_str(&file).unwrap();
        assert!(back.runs.iter().all(|run| run.bare() && !run.open()));
        // Its private file puts all of it back, folded.
        put_back(&mut back, &written(&task, None));
        let folded: Vec<Run> = task.runs.iter().map(|run| Run { fresh: false, ..run.clone() }).collect();
        assert_eq!(back.runs, folded);
    }

    #[test]
    fn every_outcome_reads_back_from_both_files() {
        let text = || "x".to_string();
        let all = [
            Did::Held { text: text(), todo: text() },
            Did::Sent { text: text() },
            Did::Filing { title: text() },
            Did::Filed { title: text() },
            Did::Snoozed { said: text() },
            Did::Doing { said: text() },
            Did::Done { said: text() },
            Did::Said { text: text(), asks: true },
            Did::Dropped { text: text() },
            Did::Not { why: text() },
            Did::NoAnswer,
        ];
        for why in [None, Some("It is new work.".to_string())] {
            for did in all.clone() {
                let mut run = asked("go on");
                let What::Ask(a) = &mut run.what else { panic!() };
                (a.did, a.why) = (did, why.clone());
                let task = task(run);
                let mut back: crate::tasks::Task = serde_json::from_value(task.file_json()).unwrap();
                assert_eq!(back.runs.len(), 1, "{:?}", task.runs[0].what);
                // One beside it that does not read takes nothing with it.
                let mut kept: Vec<serde_json::Value> = serde_json::from_slice(&written(&task, None)).unwrap();
                kept.push(serde_json::json!({ "n": 2 }));
                put_back(&mut back, &serde_json::to_vec(&kept).unwrap());
                assert_eq!(back.runs[0].what, task.runs[0].what);
            }
        }
    }

    #[test]
    fn half_a_credential_is_not_kept() {
        let token = format!("ghp_{}", "a1B2".repeat(9));
        let kept = Exact::new(&format!("{} {token}", "x".repeat(20)), 40);
        assert!(!kept.text.contains("ghp_"), "{}", kept.text);
        let mut runs = Vec::new();
        for _ in 0..=WHOLE {
            keep(&mut runs, asked(&format!("{} {token}", "x".repeat(OLD_MOST - 20))));
        }
        assert!(!format!("{:?}", runs[0]).contains("ghp_"));
        // A tab or an escape hides none.
        assert!(!hidden("use --password\torchard").0.contains("orchard"));
        assert!(!hidden(&token.replace("a1", "a\u{1b}[0m1")).0.contains("ghp_"));
        assert!(!hidden(&format!("{token} Authorization: Bearer x")).0.contains("ghp_"));
    }

    #[test]
    fn another_tasks_private_file_or_a_broken_one_puts_nothing_back() {
        let task = task(asked("go on"));
        let bare = holding(vec![task.runs[0].facts()]);
        let mut other = Task { created: Some(7), ..holding(vec![Run { at: 6, ..task.runs[0].clone() }]) };
        let What::Ask(ask) = task.runs[0].what.clone() else { panic!() };
        let proposal = Decision::Todo { text: "water the plants".into() };
        let (words, context) = ("the plants".into(), Context::default());
        let waits = Waits { words, context, since: 5, answered: None, offered: false, proposal, ask };
        other.waits = Some(Box::new(waits));
        for bytes in [written(&other, None), b"[{".to_vec(), Vec::new()] {
            let mut read = bare.clone();
            put_back(&mut read, &bytes);
            assert_eq!(read, bare);
        }
        // Its own: there, then answered. Its file has no word of it.
        let mut read = Task { waits: None, ..other.clone() };
        put_back(&mut read, &written(&other, None));
        assert_eq!(read.waits, other.waits);
        assert!(!other.file_json().to_string().contains("plants"));
        // Another folder's task of its number leaves it there, whatever it writes.
        let theirs = holding(vec![task.runs[0].clone()]);
        assert_eq!(answered(&theirs, &written(&other, None)), None);
        let both = written(&theirs, Some(&written(&other, None)));
        let mut read = Task { waits: None, ..other.clone() };
        put_back(&mut read, &both);
        assert_eq!(read.waits, other.waits);
        let left = answered(&other, &written(&other, None)).unwrap();
        assert_eq!(
            (left.clone(), answered(&other, &left)),
            (written(&Task { waits: None, ..other.clone() }, None), None)
        );
    }

    #[test]
    fn a_run_is_written_with_its_credentials_hidden_and_a_keys_lines_counted() {
        let token = format!("ghp_{}", "a1B2".repeat(9));
        let mut run = asked(&format!("use {token}"));
        let What::Ask(a) = &mut run.what else { panic!() };
        let key = "-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----";
        a.given = Some(Exact::new(&format!("before\n{key}\nTOKEN={token}"), GIVEN_MOST));
        (a.why, a.did) = (Some(token.clone()), Did::Sent { text: token.clone() });
        let bytes = written(&holding(vec![run]), None);
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(!text.contains(&token) && !text.contains("abc") && text.contains("[hidden]"), "{text}");
        let back: Vec<Run> = serde_json::from_slice(&bytes).unwrap();
        let What::Ask(Asked { given: Some(given), .. }) = &back[0].what else { panic!() };
        assert_eq!((given.hid, given.text.starts_with("before\n")), (3, true));
        // Written again, still said.
        assert_eq!(written(&holding(back), None), bytes);
    }
}
