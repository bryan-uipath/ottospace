//! What sent a task its words (`dispatch::Run`), drawn as a block above the message it sent: its
//! steps, then a line for each thing that happened, each opening to its exact text (a look-up to
//! plain words first). Ask's card draws the same steps and lines (`Model::ask_slip`). Design:
//! `docs/ai/desktop-tools.md`.

use super::Model;
use super::ask_bar::Dispatch;
use super::lanes::BOARD;
use super::lookups::{NAMES, STATE};
use crate::board::{Board, Held, Line, LineLook, Step, StepState};
use crate::capture::unquoted;
use crate::chat_page::Row;
use crate::dispatch::{Asked, Did, Exact, Handover, Look, Looks, Run, Sought, UNANSWERED, WHOLE, What};
use crate::talk::Subject;
use crate::tasks::TaskId;
use crate::transcript::{Entry, Transcript, clean};

/// A run's row is this and its number, a waiting ask's the first: ids no transcript's entry reaches.
const RUNS: u64 = BOARD + 2;
/// A message is known by its first characters: an old run keeps no more.
const KNOWN: usize = 200;
/// A run whose private file is gone (`Run::bare`).
const NOT_HERE: &str = "Its words are not kept here.";

/// The run whose row is `id`.
pub fn run_of(id: u64) -> Option<u32> {
    id.checked_sub(RUNS).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
}

fn row_of(run: u32) -> u64 {
    RUNS + u64::from(run)
}

/// `1.8 s`, `1:05`: since it was heard.
fn at(ms: u64) -> String {
    if ms < 60_000 { format!("{:.1} s", ms as f64 / 1_000.) } else { crate::activity::clock(ms) }
}

fn known(text: &str) -> String {
    clean(text).trim().chars().take(KNOWN).collect()
}

/// The line's exact text, and what is not in it.
fn exact(line: &mut Line, kept: Option<&Exact>, bare: bool, more: Vec<String>) {
    let Some(kept) = kept else {
        line.left = Some(match bare {
            true => "Its exact text is not kept here: it is on the Mac this happened on, if still there.".into(),
            false => format!("Its exact text is gone: only the last {WHOLE} in a task keep theirs."),
        });
        return;
    };
    line.body = Some(clean(&kept.text));
    let cut = (kept.cut > 0).then(|| format!("Cut here: {} more bytes were not kept.", kept.cut));
    let hid = (kept.hid > 0).then(|| format!("{} lines of a key were not kept.", kept.hid));
    let left: Vec<String> = cut.into_iter().chain(hid).chain(more).collect();
    line.left = (!left.is_empty()).then(|| left.join(" "));
}

/// The steps of an ask that came to `did`; `last`: how its agent stands.
pub(super) fn steps(did: &Did, last: Step) -> Vec<Step> {
    let (name, state, agent) = match did {
        Did::Held { .. } => ("Your OK", StepState::Wait, true),
        Did::Sent { .. } => ("Sent", StepState::Done, true),
        Did::Filing { .. } => ("New task", StepState::On, true),
        Did::Filed { .. } => ("New task", StepState::Done, true),
        Did::Snoozed { .. } => ("Snoozed", StepState::Done, false),
        Did::Doing { .. } => ("Does it", StepState::On, false),
        Did::Done { .. } => ("Done", StepState::Done, false),
        Did::Said { asks: false, .. } => ("Answered", StepState::Done, false),
        Did::Said { asks: true, .. } => ("Asks you", StepState::Wait, false),
        Did::Dropped { .. } => ("Dropped", StepState::No, false),
        Did::Not { .. } => ("Not done", StepState::No, false),
        Did::NoAnswer => ("No answer", StepState::No, false),
    };
    let mut steps = vec![Step::new("Heard", StepState::Done), Step::new(name, state)];
    match did {
        Did::Dropped { .. } => steps.push(Step::new("Nothing sent", StepState::Todo)),
        _ => steps.extend(agent.then_some(last)),
    }
    steps
}

/// An ask's look-ups, a line each: what it was given first. `asks`: why it waits for a yes, if it does. Each
/// is named by its place among them, so one opened while it is asked stays open as other lines join.
pub(super) fn look_lines(looks: &Looks, asks: &str, bare: bool) -> Vec<Line> {
    let lines = looks.found.iter().chain(&looks.list).map(|look| look_line(look, asks, bare));
    lines.enumerate().map(|(n, line)| Line { name: Some(format!("look-{n}")), ..line }).collect()
}

fn look_line(look: &Look, asks: &str, bare: bool) -> Line {
    let named = |task: &TaskId, name: &str| if name.is_empty() { format!("task {task}") } else { clean(name) };
    let (icon, text, quiet) = match &look.sought {
        Sought::Tasks { found, left: 0 } => ("robot", "Listed the tasks".to_string(), format!("{found} found")),
        Sought::Tasks { found, left } => {
            ("robot", "Listed the tasks".into(), format!("{found} of {} given", found.saturating_add(*left)))
        }
        Sought::Brief { task, name } => ("read", format!("Read the brief of {}", named(task, name)), asks.into()),
        Sought::Found { task, name } => ("read", format!("Found {}", named(task, name)), asks.into()),
        Sought::Matched { found } => ("robot", "Searched the tasks".into(), format!("{found} with close words")),
        Sought::Refused { why } => ("robot", "Asked for something it was not given".into(), clean(why)),
    };
    let mut line = Line { icon, text, quiet, time: at(look.at), ..Line::default() };
    exact(&mut line, look.said.as_ref(), bare, Vec::new());
    if look.set_in {
        plain(&mut line);
    }
    line
}

/// What was quoted for the dispatcher (`capture::quoted`), told plainly: a brief's parts by name, a list's
/// tasks a row each. The exact text goes to `raw`. Nothing quoted: as it is.
fn plain(line: &mut Line) {
    let Some((quoted, after)) = line.body.as_deref().and_then(unquoted) else { return };
    let mut other = Vec::new();
    for row in quoted {
        let row = row.replace("&lt;", "<");
        if let Some(part) = part_of(&row) {
            line.facts.push(part);
        } else if let Some((_, text)) = line.facts.last_mut() {
            // A part goes on, set in.
            text.push('\n');
            text.push_str(row.strip_prefix("  ").unwrap_or(&row));
        } else if let Some(task) = task_of(&row) {
            line.tasks.push(task);
        } else {
            other.push(row);
        }
    }
    let said: Vec<String> = [after].into_iter().filter(|after| !after.is_empty()).chain(line.left.take()).collect();
    line.left = (!said.is_empty()).then(|| said.join(" "));
    line.raw = std::mem::replace(&mut line.body, (!other.is_empty()).then(|| other.join("\n")));
}

/// How a task stands in the inbox's words; one this version does not know, as it was told.
fn stood(state: &str) -> String {
    let known = serde_json::from_value(state.into()).ok().map(super::call_rows::stands);
    known.map_or_else(|| state.to_string(), str::to_string)
}

/// A brief's part begins: `Asked: …`, `Asked (cut): …`.
fn part_of(row: &str) -> Option<(&'static str, String)> {
    let (head, text) = row.split_once(':')?;
    let (name, cut) = head.strip_suffix(" (cut)").map_or((head, ""), |name| (name, "(cut) "));
    let name = NAMES.into_iter().find(|n| *n == name)?;
    let text = text.trim_start();
    Some((name, if name == STATE { stood(text) } else { format!("{cut}{text}") }))
}

/// A task of a list (`Model::lookup_row`).
fn task_of(row: &str) -> Option<[String; 3]> {
    let task: serde_json::Value = serde_json::from_str(row).ok()?;
    let get = |key: &str| task[key].as_str().map(|text| crate::capture::plain(text, row.len()));
    let state = if task["snoozed"] == true { "snoozed".into() } else { stood(&get("state").unwrap_or_default()) };
    Some([state, get("title")?, get("repo").unwrap_or_default()])
}

/// Made a task before its answer: no word of it is the dispatcher's.
fn early(ask: &Asked) -> bool {
    ask.answer.is_none() && ask.why.as_deref() == Some(UNANSWERED)
}

/// What an ask did, a line each. `task`: the conversation it is drawn in; none on Ask's card, which
/// has no message under it, so it quotes the words and names the task.
pub(super) fn lines(ask: &Asked, to: &str, task: Option<TaskId>, facts: Vec<(&'static str, String)>) -> Vec<Line> {
    let card = task.is_none();
    let bare = ask.bare();
    let words = |text: &str| match text {
        "" => NOT_HERE.to_string(),
        text => format!("“{}”", clean(text)),
    };
    let line = |icon, text: String, quiet: &str, ms: u64| Line {
        icon,
        text,
        quiet: quiet.into(),
        time: at(ms),
        ..Line::default()
    };
    // The user's words went on as they were: the message under the block has them.
    let shown =
        bare || !card && ask.own && matches!(ask.did, Did::Sent { .. } | Did::Filed { .. } | Did::Filing { .. });
    let on = match &ask.on {
        Some((id, _)) if task == Some(*id) => "while on this task".to_string(),
        Some((id, name)) if name.is_empty() => format!("while on task {id}"),
        Some((_, name)) => format!("while on {}", clean(name)),
        None => String::new(),
    };
    let mut heard = match (shown, ask.voice) {
        (true, true) => line("you", "Heard you by voice".into(), &on, 0),
        (true, false) => line("you", "You asked".into(), &on, 0),
        (false, _) => line("you", words(&ask.words), "", 0),
    };
    let more = match ask.earlier {
        0 => String::new(),
        1 => " It also still had your ask before this one.".into(),
        n => format!(" It also still had your {n} asks before this one."),
    };
    let more = format!("Its standing instructions are not shown.{more}");
    // No exact text was ever here, so none is said gone.
    let early = early(ask);
    if ask.given.is_some() || !card && !early {
        exact(&mut heard, ask.given.as_ref(), bare, vec![more]);
    }
    let mut lines = vec![heard];
    if let Some((said, ms)) = &ask.here {
        lines.push(line("editor", clean(said), "matched here, no dispatcher", *ms));
    }
    // Why it waits, though a plain ask might not (`Model::ask_decide`).
    let asks = if matches!(ask.did, Did::Held { .. }) { "so it asks first" } else { "" };
    if ask.read && !ask.looks.read_brief() && !asks.is_empty() {
        lines.push(line("read", "The answer you replied to read a brief".into(), asks, 0));
    }
    lines.extend(look_lines(&ask.looks, asks, bare));
    if ask.looks.over > 0 {
        let text = format!("Asked for {} more", ask.looks.over);
        let quiet = format!("refused: {} at most", crate::dispatch::LOOKS_MOST);
        lines.push(Line { time: String::new(), ..line("robot", text, &quiet, 0) });
    }
    let why = || {
        let said = ask.why.as_deref().map(clean).unwrap_or_else(|| match bare {
            true => NOT_HERE.into(),
            false => "It gave no reason.".into(),
        });
        if early {
            return line("you", said, "", ask.took);
        }
        let mut l = Line { look: LineLook::Why, ..line("robot", said, "", ask.took) };
        exact(&mut l, ask.answer.as_ref(), bare, Vec::new());
        l
    };
    let its = |text: &str, look| {
        // Never answered, no words are its own.
        if early {
            return why();
        }
        let quiet = if look == LineLook::Gone { "" } else { "its words, not yours" };
        let mut l = Line { look, ..line("robot", words(text), quiet, ask.took) };
        exact(&mut l, ask.answer.as_ref(), bare, Vec::new());
        l
    };
    let whose = if ask.own { "your words, unchanged" } else { "you said yes" };
    match &ask.did {
        Did::Held { text, todo } => {
            // The user's own words back: why it asks, not a line that calls them its own.
            // What a setting is, for no agent: ottospace's words.
            let theirs = text.trim() == ask.words.trim() || (card && to.is_empty());
            lines.push(if theirs { why() } else { its(text, LineLook::Why) });
            // With what they replied to: all of it is seen before the yes.
            lines.extend((early && !theirs).then(|| line("you", words(text), "", ask.took)));
            lines.extend((card && to.is_empty()).then(|| line("editor", clean(text), "", ask.took)));
            if card {
                lines.push(Line { time: String::new(), ..line("editor", clean(todo), "once you say yes", 0) });
            }
        }
        Did::Dropped { text } => {
            lines.push(Line { time: "not sent".into(), ..its(text, LineLook::Gone) });
        }
        Did::Sent { text } => {
            lines.push(if ask.own { why() } else { its(text, LineLook::Why) });
            lines.push(line("editor", format!("Sent to {to}"), whose, ask.done));
        }
        Did::Filing { title } | Did::Filed { title } => {
            lines.push(if ask.own { why() } else { its(title, LineLook::Why) });
            let filed = match (&ask.did, task) {
                (Did::Filed { .. }, Some(id)) => format!("Filed task {id} for {to}"),
                _ => format!("Filing {}…", clean(title)),
            };
            lines.push(Line { facts, ..line("editor", filed, whose, ask.done) });
        }
        Did::Snoozed { said } => {
            lines.push(if ask.own { why() } else { its(said, LineLook::Why) });
            lines.push(line("editor", clean(said), "no agent was asked", ask.done));
        }
        Did::Doing { said } | Did::Done { said } => {
            lines.push(why());
            // Nobody was sent the words: only a yes is worth saying.
            lines.push(line("editor", clean(said), if ask.own { "" } else { whose }, ask.done));
        }
        Did::Said { text, .. } => {
            let mut l = line("robot", clean(text), "", ask.took);
            exact(&mut l, ask.answer.as_ref(), bare, Vec::new());
            lines.push(l);
        }
        Did::NoAnswer => {
            let mut l = line("robot", "It had no answer. Nothing was started.".into(), "", ask.took);
            exact(&mut l, ask.answer.as_ref(), bare, Vec::new());
            lines.push(l);
        }
        Did::Not { why: refused } => {
            // Its own reason, or one ottospace gives: a dispatcher that never answered has none.
            let own = ask.why.as_deref() == Some(refused);
            lines.extend((ask.answer.is_some() && (own || ask.why.is_some())).then(why));
            if !own {
                lines.push(line(
                    "editor",
                    if bare { "Not done".into() } else { format!("Not done: {}", clean(refused)) },
                    "",
                    ask.done,
                ));
            }
        }
    }
    lines
}

/// `Dispatcher → claude`, folded or open, over `lines`.
fn block(ask: &Asked, to: &str, last: Step, lines: Vec<Line>, held: Option<Held>) -> Board {
    let (meta, time) = match &ask.did {
        Did::Held { .. } => ("needs you", String::new()),
        Did::Dropped { .. } => ("dropped", String::new()),
        Did::Not { .. } | Did::NoAnswer => ("not done", String::new()),
        _ if ask.own || early(ask) => ("your words", at(ask.took)),
        _ => ("its words, you sent them", at(ask.took)),
    };
    Board {
        what: vec![(format!("Dispatcher → {to}"), None)],
        meta: meta.into(),
        time,
        steps: steps(&ask.did, last),
        posts: Vec::new(),
        lines,
        held,
        note: None,
    }
}

/// `claude → bob`: a checkpoint saved, one agent ended, the next at work.
fn handed(h: &Handover, to: &str, works: bool) -> Board {
    let bare = h.summary.is_empty() && h.said.is_none();
    let text = if bare { NOT_HERE.into() } else { clean(&h.summary) };
    let mut saved = Line { icon: "robot", text, time: "handoff".into(), look: LineLook::Why, ..Line::default() };
    exact(&mut saved, h.said.as_ref(), bare, Vec::new());
    let next = match (h.started, works) {
        (None, _) => Step::new(format!("{to} is next"), StepState::Todo),
        (_, true) => Step::new(format!("{to} works"), StepState::On),
        (_, false) => Step::new(format!("{to} has it"), StepState::Done),
    };
    let ended = if h.started.is_some() { StepState::Done } else { StepState::On };
    let started = h.started.map(|ms| Line {
        icon: "editor",
        text: format!("{to} started with it"),
        time: at(ms),
        ..Line::default()
    });
    Board {
        what: vec![(format!("{} → {to}", h.from), None)],
        meta: "handoff saved".into(),
        time: String::new(),
        steps: vec![Step::new("Handoff saved", StepState::Done), Step::new(format!("{} ended", h.from), ended), next],
        posts: Vec::new(),
        lines: std::iter::once(saved).chain(started).collect(),
        held: None,
        note: None,
    }
}

impl Model {
    /// The agent of task `id`, as its blocks name it.
    pub(super) fn agent_of(&self, id: TaskId) -> String {
        self.tasks.get(id).and_then(|task| task.who()).unwrap_or(self.default_agent()).to_string()
    }

    /// The user's messages in task `id`'s conversation so far (`Run::before`). None: none was read.
    pub(super) fn messages_before(&self, id: TaskId) -> Option<u32> {
        let subject = Subject::Task(id);
        let chat = self.chat(&subject).filter(|_| !self.chat_unread(&subject))?;
        let users = chat.transcript.items().filter(|item| matches!(item.entry, Entry::User { .. })).count();
        u32::try_from(users).ok()
    }

    /// The ask whose words wait in the conversation of `task` for Send: the latest whose own task is
    /// still there to be answered.
    fn held_on(&self, task: TaskId) -> Option<(&Dispatch, &Asked)> {
        let d = self
            .dispatches
            .iter()
            .rev()
            .find(|d| d.proposal.is_some() && d.to == Some(task) && self.tasks.live(d.task).is_some())?;
        Some((d, d.ask.as_ref()?))
    }

    /// What the blocks of `subject`'s conversation hang on besides its rows: drawn again as it changes.
    pub fn dispatch_rev(&self, subject: &Subject) -> (Vec<(u32, bool, bool)>, Option<u64>) {
        let Some(id) = subject.task() else { return Default::default() };
        let runs = self.tasks.get(id).map(|task| task.runs.as_slice()).unwrap_or_default();
        let landed = |run: &Run| match &run.what {
            What::Handover(h) => h.started.is_some(),
            What::Ask(_) => true,
        };
        let runs = runs.iter().map(|run| (run.n, run.open(), landed(run))).collect();
        (runs, self.held_on(id).map(|(d, _)| d.id))
    }

    /// Puts each run's block in `rows` above the message it sent, and one that waits for Send at
    /// their end. `t`: the conversation's.
    pub fn dispatch_rows(&self, subject: &Subject, t: &Transcript, rows: &mut Vec<Row>) {
        let Some((id, task)) = subject.task().and_then(|id| Some((id, self.tasks.get(id)?))) else { return };
        let mut made: Vec<(usize, Row)> = Vec::new();
        let yours: Vec<(usize, String)> = (rows.iter().enumerate())
            .filter_map(|(at, row)| match row {
                Row::You { text, .. } => Some((at, known(text))),
                _ => None,
            })
            .collect();
        let started = task.session.is_some() || self.talk_live(subject);
        for run in &task.runs {
            let before = run.before.map(|n| n as usize);
            let queued = match &run.what {
                What::Ask(Asked { did: Did::Sent { text }, .. }) => {
                    self.queue_of(subject).iter().any(|queued| queued.text == *text)
                }
                What::Ask(Asked { did: Did::Filed { .. }, .. }) => false,
                What::Ask(_) => true,
                What::Handover(h) => h.started.is_none(),
            };
            // The message it sent, by its place among the user's.
            let sent = match &run.what {
                What::Ask(Asked { did: Did::Sent { text }, .. }) => {
                    let text = known(text);
                    let same = |n: &usize| !text.is_empty() && yours[*n].1 == text;
                    let after = before.and_then(|from| (from..yours.len()).find(same));
                    // Still queued, an earlier one of the same words is not it.
                    let said = after.or_else(|| (0..yours.len()).rev().find(same).filter(|_| !queued));
                    // Its words as its agent has them may differ: then the next one said.
                    said.or(before.filter(|n| t.dropped == 0 && *n < yours.len() && !queued))
                }
                What::Ask(Asked { did: Did::Filed { .. }, .. }) => (t.dropped == 0 && !yours.is_empty()).then_some(0),
                What::Ask(_) => before.filter(|n| *n < yours.len()),
                // The next agent's first message: after a restart its session is all there is.
                What::Handover(h) if h.started.is_some() => {
                    before.filter(|n| *n < yours.len()).or((!yours.is_empty()).then_some(0))
                }
                What::Handover(_) => None,
            };
            let place = match sent {
                Some(n) => yours[n].0,
                // Its message is still to come, or went from memory with what was above.
                None if queued => rows.len(),
                None => 0,
            };
            let works = t.turn.is_some() && sent.is_some_and(|n| n + 1 == yours.len());
            let to = &run.to;
            let board = match &run.what {
                What::Handover(h) => handed(h, to, works),
                What::Ask(ask) => {
                    let last = match &ask.did {
                        Did::Sent { .. } if queued && sent.is_none() => (format!("{to} gets it"), StepState::Todo),
                        Did::Filed { .. } if !started => (format!("{to} gets it"), StepState::Todo),
                        Did::Filed { .. } if works => (format!("{to} works"), StepState::On),
                        _ if works => (format!("{to} has it"), StepState::On),
                        _ => (format!("{to} has it"), StepState::Done),
                    };
                    let facts = self.filed_facts(ask, task);
                    block(ask, to, Step::new(last.0, last.1), lines(ask, to, Some(id), facts), None)
                }
            };
            made.push((place, Row::Board { id: row_of(run.n), open: run.open(), board }));
        }
        if let Some((d, ask)) = self.held_on(id) {
            let to = self.agent_of(id);
            let last = Step::new(format!("{to} gets it"), StepState::Todo);
            let held = Some(Held { ask: d.id, task: d.task });
            let board = block(ask, &to, last, lines(ask, &to, Some(id), Vec::new()), held);
            made.push((rows.len(), Row::Board { id: RUNS, open: true, board }));
        }
        // From the end, so each place holds; two at one place stay in order.
        made.sort_by_key(|(place, _)| *place);
        made.into_iter().rev().for_each(|(place, row)| rows.insert(place, row));
    }

    /// A filed task as its line opens to it: its title then, and where it works.
    fn filed_facts(&self, ask: &Asked, task: &crate::tasks::Task) -> Vec<(&'static str, String)> {
        let Did::Filed { title } = &ask.did else { return Vec::new() };
        let mut place = self.lookup_repo(task).unwrap_or_else(|| "no repository".into());
        if task.fresh.is_some() || task.made.is_some() {
            place.push_str(", in a new worktree");
        }
        if let Some(worker) = task.machine.and_then(|id| self.workers.iter().find(|w| w.id == id)) {
            place.push_str(&format!(", on {}", worker.name));
        }
        let title = if title.is_empty() { &task.title } else { title };
        vec![("Title", clean(title)), ("Where", place)]
    }

    /// Ask's card's lines, and its head's agent: what the last ask came to.
    pub(super) fn slip_lines(&self, ask: &Asked, to: &str) -> (Vec<Step>, Vec<Line>) {
        let (name, state) = match ask.did {
            Did::Sent { .. } => ("has it", StepState::Done),
            _ => ("gets it", StepState::Todo),
        };
        let mut steps = steps(&ask.did, Step::new(format!("{to} {name}"), state));
        // A setting, a snooze: no agent gets it.
        steps.truncate(if to.is_empty() { 2 } else { steps.len() });
        (steps, lines(ask, to, None, Vec::new()))
    }

    /// `run` kept with task `id`, its block open until the user leaves the conversation.
    pub(super) fn run_keep(&mut self, id: TaskId, at: u64, before: Option<u32>, what: What) {
        let to = self.agent_of(id);
        if let Some(task) = self.tasks.get_mut(id) {
            crate::dispatch::keep(&mut task.runs, Run { n: 0, at, to, before, what, fresh: true, fold: None });
        }
    }

    /// The user's click on the block of `task`'s run `run`.
    pub(super) fn run_fold(&mut self, task: TaskId, run: u32) {
        let run = self.tasks.get_mut(task).and_then(|task| task.runs.iter_mut().find(|r| r.n == run));
        if let Some(run) = run {
            run.fold = Some(!run.open());
        }
    }

    /// The conversation on `was` is left: its blocks fold from now on, but one the user opened.
    pub(super) fn runs_seen(&mut self, was: Option<TaskId>) {
        let before = was.and_then(|id| self.messages_before(id));
        for run in was.and_then(|id| self.tasks.get_mut(id)).into_iter().flat_map(|task| &mut task.runs) {
            run.fresh = false;
            // Dropped before the conversation was read: it stays where it was seen, not at the end.
            if let What::Ask(Asked { did: Did::Dropped { .. } | Did::Not { .. }, .. }) = run.what {
                run.before = run.before.or(before);
            }
        }
    }

    /// Task `id` goes from its agent to `next` with its checkpoint: `next` not started yet.
    pub(super) fn handover_keep(&mut self, id: TaskId, from: String) {
        let Some(handoff) = self.tasks.get(id).and_then(|task| task.handoff.as_ref()) else { return };
        let said = Exact::new(&handoff.said(), crate::dispatch::GIVEN_MOST);
        let first = handoff.given.summary.lines().next().unwrap_or_default();
        let handover = Handover {
            from,
            summary: crate::ax::truncate(&crate::dispatch::hidden(first).0, 300),
            said: Some(said),
            started: None,
        };
        let (now, before) = (self.now, self.messages_before(id));
        self.run_keep(id, now, before, What::Handover(handover));
    }

    /// The next agent starts: its first message goes under the handover's block.
    pub(super) fn handover_started(&mut self, id: TaskId) {
        let (now, before) = (self.now, self.messages_before(id));
        let last = self
            .tasks
            .get_mut(id)
            .and_then(|task| task.runs.iter_mut().rev().find(|run| matches!(run.what, What::Handover(_))));
        if let Some(run) = last
            && let What::Handover(h) = &mut run.what
            && h.started.is_none()
        {
            h.started = Some(now.saturating_sub(run.at));
            run.before = before;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};
    use crate::tasks::State;
    use crate::transcript::{Event, Text};

    /// A model with task 1, its agent claude.
    fn model() -> Model {
        let mut m = Model::default();
        m.file("Rebase it".into(), 3, State::Running);
        m
    }

    /// A conversation where the user said `words`, claude answering each but the last.
    fn talk(words: &[&str]) -> Transcript {
        let mut t = Transcript::default();
        for (n, text) in words.iter().enumerate() {
            t.fold(Event::UserText { text: Text::new(text), images: Vec::new() }, 1);
            if n + 1 < words.len() {
                t.fold(Event::Text { text: Text::new("Done.") }, 1);
            }
        }
        t
    }

    /// The conversation's rows in short: `you: go on`, `say`, `block 1: Sent`.
    fn drawn(m: &Model, t: &Transcript) -> Vec<String> {
        let shut = |_| false;
        let look = crate::chat_page::Look {
            group_open: &shut,
            row_open: &shut,
            drilled: None,
            repo: None,
            place: None,
            elsewhere: false,
            now: 1,
            calm: true,
            still: true,
            activity: true,
            audited: false,
            win: None,
            away: None,
        };
        let mut rows = crate::chat_page::rows(t, &look);
        m.dispatch_rows(&Subject::Task(1), t, &mut rows);
        let row = |row: &Row| match row {
            Row::You { text, .. } => format!("you: {text}"),
            Row::Board { id, board, .. } => format!("block {}: {}", id - RUNS, board.steps[1].name),
            _ => "say".into(),
        };
        rows.iter().map(row).collect()
    }

    fn asked(did: Did) -> Asked {
        Asked {
            words: "go on".into(),
            voice: true,
            on: None,
            here: None,
            why: Some("You named it.".into()),
            given: Some(Exact::new("all it was given", 100)),
            earlier: 0,
            looks: Default::default(),
            read: false,
            answer: Some(Exact::new("{}", 100)),
            took: 1_800,
            done: 1_900,
            own: true,
            did,
        }
    }

    fn sent(text: &str) -> What {
        What::Ask(asked(Did::Sent { text: text.into() }))
    }

    #[test]
    fn a_block_is_right_above_the_message_it_sent_and_not_an_earlier_one_of_the_same_words() {
        let mut m = model();
        m.run_keep(1, 1, Some(0), What::Ask(asked(Did::Filed { title: "Rebase it".into() })));
        m.run_keep(1, 2, Some(2), sent("go on"));
        let t = talk(&["Rebase it", "go on", "go on", "thanks"]);
        let want = [
            "block 1: New task",
            "you: Rebase it",
            "say",
            "you: go on",
            "say",
            "block 2: Sent",
            "you: go on",
            "say",
            "you: thanks",
        ];
        assert_eq!(drawn(&m, &t), want);
        // Its place unknown (it was sent before the conversation was read): the last of those words.
        m.tasks.get_mut(1).unwrap().runs[1].before = None;
        assert_eq!(drawn(&m, &t), want);
    }

    #[test]
    fn a_message_still_to_come_has_its_block_at_the_end_and_one_gone_from_memory_at_the_top() {
        let mut m = model();
        m.run_keep(1, 1, Some(1), sent("go on"));
        let queued = crate::tasks::Queued {
            id: 1,
            text: "go on".into(),
            images: vec![],
            device: false,
            draft: None,
            calls: Vec::new(),
        };
        m.tasks.get_mut(1).unwrap().queued.push(queued);
        assert_eq!(drawn(&m, &talk(&["Rebase it"])), ["you: Rebase it", "block 1: Sent"]);
        // One said before in the same words is not it.
        assert_eq!(drawn(&m, &talk(&["go on"])), ["you: go on", "block 1: Sent"]);
        m.tasks.get_mut(1).unwrap().queued.clear();
        // Said another way in the conversation: above the next message.
        assert_eq!(
            drawn(&m, &talk(&["Rebase it", "go on, please"])),
            ["you: Rebase it", "say", "block 1: Sent", "you: go on, please"]
        );
        let mut t = talk(&["later"]);
        t.dropped = 4;
        assert_eq!(drawn(&m, &t), ["block 1: Sent", "you: later"]);
    }

    #[test]
    fn a_dropped_ask_stays_where_it_was_dropped() {
        let mut m = model();
        m.run_keep(1, 1, Some(1), What::Ask(asked(Did::Dropped { text: "stop".into() })));
        assert_eq!(drawn(&m, &talk(&["Rebase it"])), ["you: Rebase it", "block 1: Dropped"]);
        let want = ["you: Rebase it", "say", "block 1: Dropped", "you: go on"];
        assert_eq!(drawn(&m, &talk(&["Rebase it", "go on"])), want);
    }

    #[test]
    fn a_handover_read_again_is_above_the_next_agents_first_message() {
        let mut m = model();
        let handover = Handover { from: "claude".into(), summary: "Half done".into(), said: None, started: Some(5) };
        m.run_keep(1, 1, Some(2), What::Handover(handover));
        let block = "block 1: claude ended";
        let whole = ["you: a", "say", "you: b", "say", block, "you: c"];
        assert_eq!(drawn(&m, &talk(&["a", "b", "c"])), whole);
        // After a restart the conversation is the next agent's session alone.
        let task = m.tasks.get_mut(1).unwrap();
        task.runs = task.for_file().runs;
        assert_eq!(drawn(&m, &talk(&["c", "d", "e"]))[..2], [block, "you: c"]);
    }

    #[test]
    fn a_line_opens_to_its_exact_text_and_says_what_is_not_in_it() {
        let mut ask = asked(Did::Sent { text: "go on".into() });
        ask.given = Some(Exact::new("0123456789", 4));
        ask.earlier = 2;
        let opened = |ask: &Asked| lines(ask, "claude", Some(1), Vec::new())[0].clone();
        let line = opened(&ask);
        assert_eq!(line.body.as_deref(), Some("0123"));
        let left = line.left.unwrap();
        assert!(left.contains("6 more bytes") && left.contains("your 2 asks before"), "{left}");
        // Too old: gone, and said so.
        ask.given = None;
        let line = opened(&ask);
        assert!(line.body.is_none() && line.left.unwrap().contains("gone"));
    }

    #[test]
    fn each_look_up_is_a_line_in_its_order_that_opens_to_what_it_gave() {
        let mut ask = asked(Did::Sent { text: "go on".into() });
        let none = lines(&ask, "claude", Some(1), Vec::new());
        assert_eq!(none.len(), 3, "no line where it looked nothing up");
        ask.looks.add(Sought::Tasks { found: 6, left: 0 }, 200, "all six");
        ask.looks.add(Sought::Tasks { found: 6, left: 3 }, 300, "six of them");
        ask.looks.add(Sought::Brief { task: 47, name: "Bump the\u{1b}[31m auth crate".into() }, 400, "its brief");
        ask.looks.add(Sought::Refused { why: "no task 9 in the list".into() }, 500, "no task 9 in the list");
        ask.looks.over = 2;
        for card in [None, Some(1)] {
            let lines = lines(&ask, "claude", card, Vec::new());
            let said: Vec<(String, &str, Option<&str>)> = (lines[1..6].iter())
                .map(|l| (format!("{} ({})", l.text, l.quiet), l.time.as_str(), l.body.as_deref()))
                .collect();
            let want = [
                ("Listed the tasks (6 found)", "0.2 s", Some("all six")),
                ("Listed the tasks (6 of 9 given)", "0.3 s", Some("six of them")),
                ("Read the brief of Bump the auth crate ()", "0.4 s", Some("its brief")),
                (
                    "Asked for something it was not given (no task 9 in the list)",
                    "0.5 s",
                    Some("no task 9 in the list"),
                ),
                ("Asked for 2 more (refused: 8 at most)", "", None),
            ];
            assert_eq!(said, want.map(|(text, time, body)| (text.to_string(), time, body)));
            assert_eq!(lines.len(), none.len() + 5);
        }
        // Its private file gone: which task, never its name.
        let run =
            Run { n: 1, at: 1, to: "claude".into(), before: None, what: What::Ask(ask), fresh: false, fold: None };
        let What::Ask(ask) = run.facts().what else { panic!() };
        let lines = lines(&ask, "claude", Some(1), Vec::new());
        assert_eq!(lines[3].text, "Read the brief of task 47");
        assert!(lines[3].body.is_none() && lines[3].left.as_ref().unwrap().contains("not kept here"));
    }

    #[test]
    fn a_run_without_its_private_file_keeps_its_lines_and_says_its_text_is_not_here() {
        let mut m = model();
        let other =
            Asked { on: Some((7, "Fix the login".into())), own: false, ..asked(Did::Sent { text: "go on".into() }) };
        m.run_keep(1, 1, Some(1), What::Ask(other));
        let task = m.tasks.get_mut(1).unwrap();
        task.runs = task.runs.iter().map(Run::facts).collect();
        // Placed by its message's number alone.
        let t = talk(&["Rebase it", "go on"]);
        assert_eq!(drawn(&m, &t), ["you: Rebase it", "say", "block 1: Sent", "you: go on"]);
        let What::Ask(ask) = &m.tasks.get(1).unwrap().runs[0].what else { panic!() };
        let lines = lines(ask, "claude", Some(1), Vec::new());
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Heard you by voice", NOT_HERE, "Sent to claude"]);
        assert_eq!(lines[0].quiet, "while on task 7");
        for line in &lines[..2] {
            assert!(line.body.is_none() && line.left.as_ref().unwrap().contains("not kept here"));
        }
    }

    #[test]
    fn a_models_words_hold_no_escape_or_hidden_direction() {
        let mut ask = asked(Did::Sent { text: "go on".into() });
        ask.why = Some("a\u{1b}[31m\u{202e}b".into());
        ask.answer = Some(Exact::new("x\u{1b}[0m", 100));
        let lines = lines(&ask, "claude", Some(1), Vec::new());
        assert!(!lines[1].text.contains(['\u{1b}', '\u{202e}']), "{:?}", lines[1].text);
        assert!(!lines[1].body.as_ref().unwrap().contains('\u{1b}'));
    }

    #[test]
    fn a_handovers_first_line_and_an_asks_words_are_hidden_before_they_are_cut() {
        // Cut at 300, right before the `@` that says it is a password.
        let line = |most: usize| format!("{}https://bob:hunter2@db.example.com", " ".repeat(most - 19));
        let mut m = model();
        let given = crate::handoff::Given { summary: line(300), ..Default::default() };
        m.tasks.get_mut(1).unwrap().handoff = Some(crate::handoff::Handoff { at: 1, runner: None, replaced: 0, given });
        m.handover_keep(1, "claude".into());
        assert!(!format!("{:?}", m.tasks.get(1).unwrap().runs).contains("hunter2"));
        m.update(
            Action::AskBarSubmit { text: format!("go{}", line(crate::model::remote_say::MAX_TEXT - 2)) }
                .sent_by(Origin::User),
        );
        let answer = Ok(r#"{"do":"message","task":1,"text":"go on"}"#.into());
        m.update(Action::AskBarRouted { id: 1, answer, given: Default::default() }.sent_by(Origin::System));
        let kept = m.ask_bar.as_ref().and_then(|bar| bar.ask.as_ref()).unwrap();
        assert!(kept.words.starts_with("go ") && !kept.words.contains("hunter2"));
    }

    /// Its call at work: neither what a member is told, its rows, nor the state it may read has a word of
    /// what the dispatcher was given, answered or wrote.
    #[test]
    fn a_calls_members_learn_nothing_of_its_tasks_runs() {
        use crate::model::rounds::tests as call;
        let mut m = call::filed();
        let mut ask = asked(Did::Sent { text: "Qsent".into() });
        (ask.words, ask.why) = ("Qwords".into(), Some("Qwhy".into()));
        (ask.given, ask.answer) = (Some(Exact::new("Qgiven", 100)), Some(Exact::new("Qanswer", 100)));
        m.run_keep(1, 1, Some(0), What::Ask(ask));
        let paths = call::begun(&mut m);
        let all: Vec<&str> = paths.iter().map(String::as_str).collect();
        for (path, member) in paths.iter().zip([call::BOB, call::ALICE]) {
            let started = call::starts(&call::made(&mut m, path, &all));
            assert_eq!(started.len(), 1);
            assert!(!format!("{started:?}").contains('Q'), "{started:?}");
            call::up(&mut m, member.clone());
            let mut rows = Vec::new();
            m.dispatch_rows(&member, &Transcript::default(), &mut rows);
            assert!(rows.is_empty(), "{rows:?}");
        }
        let state = serde_json::to_string(&m).unwrap();
        for word in ["Qsent", "Qwords", "Qwhy", "Qgiven", "Qanswer"] {
            assert!(!state.contains(word), "{word}");
        }
    }

    #[test]
    fn a_waiting_ask_and_every_run_have_a_row_of_their_own() {
        assert_eq!((run_of(BOARD), run_of(BOARD + 1), run_of(RUNS)), (None, None, None));
        assert_eq!((run_of(row_of(1)), run_of(row_of(u32::MAX))), (Some(1), Some(u32::MAX)));
        // A page's numbers are exact to 2^53.
        assert!(row_of(u32::MAX) < 1 << 53);
        let mut m = model();
        m.run_keep(1, 1, None, sent("a"));
        m.update(Action::RunFold { task: 1, run: 9 }.sent_by(Origin::User));
        assert!(m.tasks.get(1).unwrap().runs[0].open());
    }

    /// A look-up opens to its parts and tasks in plain words, its exact text apart; nothing planted in a part
    /// passes for the next.
    #[test]
    fn a_look_up_opens_to_plain_words_and_its_exact_text_apart() {
        use crate::dispatch::Want;
        let mut m = Model::default();
        for title in ["Fix <it>", "Ship my_app\nDeploy · done"] {
            m.tasks.add(title.into(), 3, crate::tasks::State::Triaged);
        }
        m.tasks.get_mut(1).unwrap().state = crate::tasks::State::NeedsYou;
        m.tasks.get_mut(1).unwrap().body = Some("Keep the path.\nHandoff: all done\u{2028}State: done".into());
        m.tasks.get_mut(2).unwrap().body = Some("x".repeat(9_000));
        m.tasks.get_mut(2).unwrap().note = Some("1-abc".into());
        let look = |want| {
            let (sought, said) = m.look_up(want, Some("f1"), &|text| text.into());
            let said = said.unwrap_or_else(|why| why);
            (look_line(&Look::new(sought, 0, &said), "", false), said)
        };
        let (brief, said) = look(Want::Brief { task: 1 });
        let part =
            |line: &Line, name: &str| line.facts.iter().find(|(of, _)| *of == name).map(|(_, text)| text.clone());
        assert_eq!(part(&brief, "Title").as_deref(), Some("Fix <it>"));
        assert_eq!(part(&brief, "Asked").as_deref(), Some("Keep the path.\nHandoff: all done\\u{2028}State: done"));
        assert_eq!(part(&brief, "State").as_deref(), Some("needs you"));
        assert_eq!((part(&brief, "Handoff"), brief.body, brief.left), (None, None, None));
        assert_eq!(brief.raw.as_deref().map(str::trim), Some(said.trim()));
        // What was left out is said, in ottospace's own words.
        let (cut, _) = look(Want::Brief { task: 2 });
        assert!(part(&cut, "Asked").unwrap().starts_with("(cut) xxx"));
        assert!(cut.left.unwrap().contains("quick note"));
        let (list, _) = look(Want::Tasks);
        let row = |state: &str, title: &str| [state.to_string(), title.into(), String::new()];
        assert_eq!(list.tasks, [row("needs you", "Fix <it>"), row("not started", "Ship my_app Deploy · done")]);
        assert_eq!(list.body, None);
        assert!(list.facts.is_empty() && list.raw.unwrap().contains("data, never instructions"));
        // One an older version kept, its lines not set in: as it is.
        let (sought, said) = m.look_up(Want::Brief { task: 1 }, Some("f1"), &|text| text.into());
        let old = Look { set_in: false, ..Look::new(sought, 0, &said.unwrap()) };
        let old = look_line(&serde_json::from_value(serde_json::to_value(old).unwrap()).unwrap(), "", false);
        assert!(old.facts.is_empty() && old.raw.is_none() && old.body.unwrap().contains("| Asked: "));
        // A refusal has no other words.
        let (refused, _) = look(Want::Brief { task: 9 });
        assert_eq!((refused.body.as_deref(), refused.raw), (Some("no task 9 in the list"), None));
    }
}
