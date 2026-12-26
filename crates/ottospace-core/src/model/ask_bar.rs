//! Ask: the pop-up ⌥Space opens over any app, for quick asks. Words a local match
//! knows ("open Slack", "tile Slack and Zoom", "Zoom left", "undo") are done at once as the user's
//! own desktop actions; the rest go to the dispatcher (`Effect::AskDispatch`), whose decision is
//! checked by say's rule (`remote_say_decide`): the user's own words at once, the rest proposed.
//! Design: `docs/ai/desktop-tools.md`, "The front door: Ask".

use super::desktop::{self, Region, Window};
use super::remote::Grants;
use super::remote_say::{Context, Decision};
use super::{Action, Effect, Model, Origin};
use crate::compose;
use crate::dictation::{Press, Target};
use crate::talk::Subject;
use crate::tasks::{State, TaskId};

/// Why only the user opens, sends, confirms or closes Ask: its words are the user's.
pub const USERS_ALONE: &str = "only the user asks";
/// Why no client answers an ask: the dispatcher's answer comes through the shell.
pub const SHELLS_ALONE: &str = "only the dispatcher answers an ask";

/// What an ask's dispatcher is told while one already waits: no second router.
pub const STILL_ASKING: &str = "Still asking the dispatcher…";

/// How long a receipt (`Opened Slack`) shows before the card closes. An answer, a question or a
/// failure stays until the user closes it.
pub const RECEIPT_MS: u64 = 4_000;

/// How long a proposal shows before ↵ or ⌘↵ sends it: a key already on its way never does.
pub const ARM_MS: u64 = 500;

/// How long a proposal waits on the card: then it goes on in a task that needs you (`ask_bar_keep`).
pub const PROPOSAL_MS: u64 = 30_000;

/// How long the card still shows, as it says it: `closes in 3 s`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Life {
    /// Whole seconds left, of `of`.
    pub left: u64,
    pub of: u64,
    /// The pointer is over the card: the time stands still.
    pub paused: bool,
    /// It then moves to Needs you (a proposal), else it closes.
    pub keeps: bool,
}

/// The keys Ask's panel takes now (`Action::AskBarKey`): Esc and ↵ in ottospace; ⌘↵ (`send`)
/// from any app, never a plain key another app is typing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AskKeys {
    pub escape: bool,
    pub enter: bool,
    pub send: bool,
    /// ⌥Esc closes the card, from any app: a wait is cancelled, a proposal dropped.
    pub dismiss: bool,
    /// The panel holds the keyboard (say anything listens), from any app: ↵ and Esc reach it. Once
    /// false the shell gives the keyboard back to the app in front before ⌘⌘.
    pub hold: bool,
}

/// The user, as strong as every grant a device may hold.
pub const USER: Grants = Grants { read: true, answer: true, start: true, control: true };

/// The open panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AskBar {
    /// What the last ask did, for the panel's line: `Opened Slack`. Never the words asked.
    pub said: Option<String>,
    /// The words of the last ask, shown over its outcome: `You said: open slack`.
    pub(crate) heard: Option<String>,
    /// Its line is a local match's: done here, no dispatcher.
    pub(crate) here: bool,
    /// The ask waiting for the dispatcher.
    pub(crate) asked: Option<Asked>,
    /// What the dispatcher proposes: carried out on ↵ (`AskBarConfirm`), dropped on close.
    pub proposal: Option<Decision>,
    /// When its time is up (`life_ms`), set by the first tick that sees it.
    pub(crate) until: Option<u64>,
    /// The pointer is over it: its time stands still, `left` ms of it to go.
    pub(crate) over: bool,
    pub(crate) left: Option<u64>,
    /// When its proposal first showed, set by the first tick that sees it: ↵ and ⌘↵ send it
    /// `ARM_MS` on.
    pub(crate) shown: Option<u64>,
    /// The ask its proposal or outcome answers (`Asked::id`): the slip's Send and Drop name it.
    pub(crate) id: u64,
    /// What it carried out, and whose words: the slip's Will do line.
    pub(crate) decided: Option<(Decision, By)>,
    /// How long the dispatcher took, in ms.
    pub(crate) took: Option<u64>,
    /// What it made, once made: the card's Open.
    pub(crate) went: Option<Went>,
    /// What the user looked at as they asked: a pick or a task of its words is of that.
    pub(crate) context: Context,
    /// The answer the user is replying to (⌘⌘ on it): what they say next goes with it; Esc, or
    /// nothing heard, goes back to it.
    pub(crate) back: Option<Box<AskBar>>,
}

/// What the card offers after the dispatcher's answer, besides a reply (⌘⌘).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// The task it started or the idea it kept, shown; the card closes.
    Open,
    /// Its words made a task after all, no dispatcher: whatever it answered.
    Task,
    /// Which task it meant (`Decision::Ask`): its words said again, that one looked at.
    Pick(TaskId),
}

/// What an ask made: a task filed (started or not), or an idea's file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Went {
    /// `detail`: where it works, as it was filed (`app · new worktree`); `started`: its agent starts.
    Task {
        task: TaskId,
        detail: Option<String>,
        started: bool,
    },
    Idea(String),
}

/// A task on its way to be filed for an ask (`Effect::AskFile`), and what becomes of it then.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Route {
    route: u64,
    /// The ask's id (`Asked::id`): its card says it.
    ask: u64,
    /// The worker the user sent it to, which they saw before sending it.
    worker: Option<crate::workers::WorkerId>,
    /// Filed only: the user said later.
    later: bool,
}

impl AskBar {
    /// An ask waits for the dispatcher.
    pub fn waiting(&self) -> bool {
        self.asked.is_some()
    }

    /// The dispatcher's answer, question or no: the user may reply to it.
    pub(crate) fn answers(&self) -> bool {
        let words =
            matches!(self.decided, Some((Decision::Reply { .. } | Decision::Ask { .. } | Decision::Nothing { .. }, _)));
        words && self.asked.is_none() && self.proposal.is_none() && self.went.is_none() && self.heard.is_some()
    }

    /// Nothing in it yet: opened, nothing asked, said or proposed.
    pub(super) fn empty(&self) -> bool {
        self.said.is_none() && self.proposal.is_none() && self.asked.is_none()
    }

    /// How long it shows: a proposal, or a receipt of something done. None: until the user closes it.
    fn life_ms(&self) -> Option<u64> {
        if self.proposal.is_some() {
            return Some(PROPOSAL_MS);
        }
        let done = self.went.is_some()
            || matches!(
                self.decided,
                Some((Decision::Message { .. } | Decision::NewTask { .. } | Decision::Snooze { .. }, _))
                    | Some((Decision::Setting { .. } | Decision::Windows(_) | Decision::Command { .. }, _))
            );
        (self.said.is_some() && self.asked.is_none() && (self.here || done)).then_some(RECEIPT_MS)
    }
}

/// An ask sent to the dispatcher: its id, and the words and context its answer is checked against.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Asked {
    pub(crate) id: u64,
    words: String,
    pub(crate) context: Context,
    /// When it was sent (`Model::now`): the card counts the seconds since.
    since: u64,
}

/// What Ask's card shows now (`Model::ask_step`), one step of an ask at a time.
#[derive(Clone, Debug, PartialEq)]
pub enum Step<'a> {
    /// Say anything listens: the meter and the words heard so far.
    Listening,
    /// The dispatcher has the words: `Asking the dispatcher… 3s`, a one-line pill. `said`: a line
    /// shown meanwhile (`Still asking…`, a local match done while it waits).
    Asking { words: &'a str, secs: u64, said: Option<&'a str> },
    /// The dispatcher's proposal, for ↵ or ⌘↵.
    Proposal { words: Option<&'a str>, decision: &'a Decision },
    /// What the ask did: `here`, a local match's, no dispatcher.
    Outcome { words: Option<&'a str>, said: &'a str, here: bool },
}

/// An ask moved into a task of its own as its card went (`Model::ask_bar_park`): what that task's
/// conversation shows first (`Model::ask_preamble`). Kept while the app runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Dispatch {
    pub(crate) task: TaskId,
    pub(crate) words: String,
    /// `words` with those they replied to (`Context::whole`).
    pub(crate) whole: String,
    /// Still waiting for the dispatcher: its answer lands here (`AskBarRouted`).
    pub(crate) asked: Option<Asked>,
    pub(crate) since: u64,
    /// When its answer came.
    pub(crate) answered: Option<u64>,
    /// What the dispatcher proposes: carried out only on Send (`AskTaskAnswer`).
    pub(crate) proposal: Option<Decision>,
    /// What it did, or why not: `Sent to Rebase it`, a reply, a failure.
    pub(crate) outcome: Option<String>,
    /// The task it went on in: messaged, snoozed or filed.
    pub(crate) target: Option<TaskId>,
    /// The task its proposal or decision aimed at, kept when Send is refused: its slip says so.
    pub(crate) to: Option<TaskId>,
    /// The ask's id (`Asked::id`): the page's clicks name it.
    pub(crate) id: u64,
    /// A local match done while it waited: `Opened Slack`.
    pub(crate) here: Option<String>,
    /// What it carried out or dropped, and whose words they were.
    pub(crate) decided: Option<(Decision, By)>,
    /// The snooze it made, for Undo.
    pub(crate) snoozed: Option<Snoozed>,
    /// Its preamble opened (`true`) or folded by the user's click; else open until seen ended.
    pub(crate) fold: Option<bool>,
    /// Shown ended in the conversation it went on in, which the user then left: it folds.
    pub(crate) seen: bool,
}

impl Dispatch {
    /// Ask `id`'s `words`, said at `since`, in `task`: nothing asked or done yet.
    fn new(task: TaskId, words: String, id: u64, since: u64) -> Self {
        Dispatch {
            task,
            whole: words.clone(),
            words,
            asked: None,
            since,
            answered: None,
            proposal: None,
            outcome: None,
            target: None,
            to: None,
            id,
            here: None,
            decided: None,
            snoozed: None,
            fold: None,
            seen: false,
        }
    }
}

/// Whose words a moved ask's decision carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// The user's own words: carried out at once.
    Yours,
    /// The dispatcher's, on the user's Send.
    Sent,
    /// The dispatcher's, dropped: nothing done.
    Dropped,
}

/// A moved ask's snooze: Undo wakes the task while it is still that snooze; Redo snoozes again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Snoozed {
    pub(crate) task: TaskId,
    pub(crate) minutes: u32,
    pub(crate) until: u64,
    pub(crate) undone: bool,
    /// Snoozed or woken by anything else since: never undone or redone again.
    pub(crate) lost: bool,
}

/// What a dispatcher's line may do without asking: the core's rule on what it does, never the
/// model's say. A read is `Look`; a move on screen or in the list, undoable, `Arrange`; words to an
/// agent or a task filed, `Send`; any of them the dispatcher wrote, until the user sends it, `Held`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    Look,
    Arrange,
    Send,
    Held,
}

impl Trust {
    /// What carrying out `decision` is; none for words alone (a reply, a question, nothing).
    pub fn of(decision: &Decision) -> Option<Trust> {
        match decision {
            Decision::Message { .. } | Decision::NewTask { .. } => Some(Trust::Send),
            Decision::Snooze { .. } | Decision::Idea { .. } => Some(Trust::Arrange),
            Decision::Setting { .. } | Decision::Windows(_) | Decision::Command { .. } => Some(Trust::Arrange),
            Decision::Reply { .. } | Decision::Ask { .. } | Decision::Nothing { .. } => None,
        }
    }
}

/// What a moved ask's task shows before its conversation, top to bottom. Drawn, never in the state.
#[derive(Clone, Debug, PartialEq)]
pub struct Preamble {
    /// `You said: …`.
    pub words: String,
    /// `Asking the dispatcher… 4s`, then `The dispatcher answered in 1.2 s`.
    pub asking: String,
    pub waiting: bool,
    /// What it proposes, for Send or Drop: `Send to Rebase it: “hurry up”`.
    pub proposal: Option<String>,
    pub outcome: Option<String>,
    /// The task it went on in, and its name.
    pub target: Option<(TaskId, String)>,
}

/// What a local match makes of the words.
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Open { app: String, region: Option<Region> },
    Place { app: String, region: Region },
    Tile { apps: Vec<String> },
    Undo,
}

/// `left`, `right`, `full` and their ways of saying it, at the end of `words`: the rest, and it.
fn region_at_end(words: &str) -> (&str, Option<Region>) {
    const SAID: &[(&str, Region)] = &[
        ("on the left", Region::Left),
        ("on the right", Region::Right),
        ("to the left", Region::Left),
        ("to the right", Region::Right),
        ("full screen", Region::Full),
        ("fullscreen", Region::Full),
        ("left", Region::Left),
        ("right", Region::Right),
        ("full", Region::Full),
    ];
    for (said, region) in SAID {
        if let Some(rest) = words.strip_suffix(said).filter(|rest| rest.is_empty() || rest.ends_with(' ')) {
            return (rest.trim_end(), Some(*region));
        }
    }
    (words, None)
}

/// Words that close the panel at once, no dispatcher: `clear the card`, `never mind`.
fn clears(words: &str) -> bool {
    const SAID: &[&str] =
        &["clear", "clear it", "clear the card", "cancel", "close", "close it", "dismiss", "never mind", "nevermind"];
    let words = words.trim().trim_end_matches(['.', '!']).to_lowercase();
    SAID.contains(&words.as_str())
}

/// The idea the words say to keep, no dispatcher: `idea: …`, `new idea …`, `file an idea: …`. Only
/// what leads with it: `I have an idea, tell the login task to…` is the dispatcher's.
fn idea(words: &str) -> Option<&str> {
    const SAID: &[&str] = &["new idea", "file an idea", "save an idea", "add an idea", "note an idea", "idea"];
    let words = words.trim();
    let rest = SAID.iter().find_map(|said| {
        let head = words.get(..said.len()).filter(|head| head.eq_ignore_ascii_case(said))?;
        Some(&words[head.len()..])
    })?;
    let bare = rest.trim_start_matches([':', ',', '.', '-', '–', '—', ' ']);
    // Its pause is needed: "add an idea button" asks for work. Without one the dispatcher tells.
    let paused = rest.starts_with([':', ',', '.', '-', '–', '—']) || rest.starts_with(" -");
    paused.then_some(bare).filter(|idea| !idea.is_empty())
}

/// The words as an intent, if a local match knows them: `open slack on the left`,
/// `tile slack and zoom`, `put zoom right`, `zoom full`, `undo`. Case and a trailing `.` ignored.
/// Apps are names as typed; `Model::ask_bar_submit` finds their windows.
pub(crate) fn intent(words: &str) -> Option<Intent> {
    let words = words.trim().trim_end_matches(['.', '!']).to_lowercase();
    let words = words.as_str();
    if words == "undo" || words == "undo that" {
        return Some(Intent::Undo);
    }
    if let Some(rest) = words.strip_prefix("open ") {
        let (app, region) = region_at_end(rest.trim());
        return (!app.is_empty()).then(|| Intent::Open { app: app.into(), region });
    }
    let rest = words.strip_prefix("put ").or_else(|| words.strip_prefix("move ")).unwrap_or(words);
    if let Some(list) = rest.strip_prefix("tile ") {
        let (list, region) = region_at_end(list.trim());
        let apps: Vec<String> =
            list.split([',', ' ']).filter(|w| !w.is_empty() && *w != "and").map(String::from).collect();
        return match (apps.len(), region) {
            (0, _) => None,
            (1, Some(region)) => Some(Intent::Place { app: apps[0].clone(), region }),
            (1, None) => None,
            (_, None) => Some(Intent::Tile { apps }),
            (_, Some(_)) => None,
        };
    }
    match region_at_end(rest) {
        (app, Some(region)) if !app.is_empty() && !app.contains(' ') => Some(Intent::Place { app: app.into(), region }),
        _ => None,
    }
}

/// The window an app's name stands for: its front window, else its first.
fn window_of<'a>(windows: &'a [Window], app: &str) -> Option<&'a Window> {
    let of = |w: &&Window| desktop::names(w, app);
    windows.iter().filter(of).find(|w| w.front).or_else(|| windows.iter().find(of))
}

impl Model {
    /// Ask's panel, while open.
    pub fn ask_bar(&self) -> Option<&AskBar> {
        self.ask_bar.as_ref()
    }

    /// Why `origin` may not send `action`, an Ask one: only the user may; the answer, no client.
    pub(super) fn ask_bar_refusal(&self, action: &Action, origin: Origin) -> Option<&'static str> {
        match action {
            Action::AskBarOpen
            | Action::AskBarClose
            | Action::AskBarLater
            | Action::AskBarHover { .. }
            | Action::AskBarSubmit { .. }
            | Action::AskBarConfirm
            | Action::AskBarKey { .. }
            | Action::AskBarAnswer { .. }
            | Action::AskTaskAnswer { .. }
            | Action::AskPreFold { .. }
            | Action::AskUndo { .. }
            | Action::AskBarOffer { .. }
                if origin != Origin::User =>
            {
                Some(USERS_ALONE)
            }
            Action::AskBarRouted { .. }
            | Action::AskTaskFiled { .. }
            | Action::AskIdeaFiled { .. }
            | Action::SettingUnwritten { .. }
            | Action::HereLoad { .. }
                if origin == Origin::Socket =>
            {
                Some(SHELLS_ALONE)
            }
            _ => None,
        }
    }

    pub(super) fn ask_bar_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::AskBarOpen => {
                self.ask_bar = Some(AskBar::default());
                self.ask_warm(effects);
            }
            // Closed while it waits: cancelled, its answer dropped as it comes.
            Action::AskBarClose => self.ask_bar = None,
            Action::AskBarLater if self.ask_bar.as_ref().is_some_and(AskBar::waiting) => {
                self.ask_bar_park(effects);
                self.ask_bar = None;
            }
            Action::AskBarHover { over } => self.ask_bar_hover(over),
            Action::HereLoad { cpu, memory, settings } => {
                (self.here_load, self.here_settings) = ((cpu, memory), settings);
            }
            Action::AskBarSubmit { text } => self.ask_bar_submit(text, effects),
            Action::AskBarRouted { id, answer } => self.ask_bar_routed(id, answer, effects),
            Action::AskBarConfirm => self.ask_bar_confirm(effects),
            Action::AskBarKey { enter, chord } => self.ask_bar_key(enter, chord, effects),
            Action::AskBarAnswer { ask, send } => self.ask_bar_answer(ask, send, effects),
            Action::AskTaskAnswer { task, send } => self.ask_task_answer(task, send, effects),
            Action::AskPreFold { ask } => {
                let open = self.dispatches.iter().find(|d| d.id == ask).map(|d| self.pre_open(d));
                if let (Some(open), Some(d)) = (open, self.dispatches.iter_mut().find(|d| d.id == ask)) {
                    d.fold = Some(!open);
                }
            }
            Action::AskUndo { ask, redo } => self.ask_undo(ask, redo),
            Action::AskBarOffer { ask, offer } => self.ask_bar_offer(ask, offer, effects),
            Action::SettingUnwritten { key, why } => self.ask_setting_lost(&key, why),
            Action::AskIdeaFiled { ask, text, filed } => self.ask_idea_filed(ask, text, filed, effects),
            Action::AskTaskFiled { ask, task } => {
                if let Some(at) = self.dispatches.iter().position(|d| d.task == ask && d.target.is_none()) {
                    self.dispatches[at].target = Some(task);
                    self.dispatches[at].outcome = Some(format!("Filed {}", self.named(&Subject::Task(task))));
                    self.ask_task_follow(ask, task, effects);
                }
            }
            _ => {}
        }
    }

    /// Ask opened or listening: the kept router started now, ready when the words come.
    pub(super) fn ask_warm(&self, effects: &mut Vec<Effect>) {
        effects.push(Effect::AskWarm);
    }

    fn ask_bar_confirm(&mut self, effects: &mut Vec<Effect>) {
        let proposal = self.ask_bar.as_mut().and_then(|bar| bar.proposal.take());
        if let Some(decision) = proposal {
            // Checked again: the model may have moved since it was proposed.
            let bar = self.ask_bar.take().unwrap_or_default();
            let words = bar.context.whole(bar.heard.as_deref().unwrap_or_default());
            let checked = self.ask_sent(decision, bar.heard.as_deref().unwrap_or_default(), &words);
            let decided = Some((checked.clone(), By::Sent));
            let (heard, id, took, context) = (bar.heard, bar.id, bar.took, bar.context);
            let said = self.ask_bar_carry(checked, id, None, effects);
            self.ask_bar = Some(AskBar { said: Some(said), heard, id, decided, took, context, ..AskBar::default() });
        }
    }

    /// The proposal `decision` as the user's yes finds it, `words` said last and `whole` all of it: checked
    /// again, as the model may have moved since; a toggle that stands as asked by now left alone.
    fn ask_sent(&self, decision: Decision, words: &str, whole: &str) -> Decision {
        match decision {
            Decision::Command { command, .. } if self.ask_here_stands(command, words).is_some() => {
                let text = self.ask_here_stands(command, words).unwrap_or_default().into();
                Decision::Reply { task: None, text }
            }
            decision => self.balanced(self.remote_say_check(decision, USER), whole),
        }
    }

    /// Ask listening: its dictation, not yet closing.
    fn ask_listening(&self) -> Option<Press> {
        self.dictation.as_ref().filter(|on| on.target == Target::Ask).map(|on| on.press)
    }

    /// What Ask's card shows now; none while closed or empty.
    pub fn ask_step(&self) -> Option<Step<'_>> {
        let bar = self.ask_bar.as_ref()?;
        if self.ask_listening().is_some() {
            return Some(Step::Listening);
        }
        let words = bar.heard.as_deref();
        if let Some(decision) = &bar.proposal {
            return Some(Step::Proposal { words, decision });
        }
        if let Some(asked) = &bar.asked {
            let secs = self.now.saturating_sub(asked.since) / 1_000;
            return Some(Step::Asking { words: &asked.words, secs, said: bar.said.as_deref() });
        }
        let said = bar.said.as_deref()?;
        Some(Step::Outcome { words, said, here: bar.here })
    }

    /// The keys Ask's panel takes: Esc while it listens or proposes; ↵ to ask the words heard
    /// hands-free; ↵ or ⌘↵ to send a proposal shown `ARM_MS`. A line or a wait takes none. Under
    /// the curtain, or while other dictation or its command card has the keys, none. It holds the
    /// keyboard only while it listens: never through a wait or a proposal (⌘↵ there).
    pub fn ask_keys(&self) -> AskKeys {
        let others = self.dictate_card.is_some() || self.dictation.as_ref().is_some_and(|on| on.target != Target::Ask);
        let Some(bar) = self.ask_bar.as_ref().filter(|_| self.curtain.is_none() && !others) else {
            return AskKeys::default();
        };
        let listening = self.ask_listening();
        let armed = listening.is_none()
            && bar.proposal.is_some()
            && bar.shown.is_some_and(|at| at.saturating_add(ARM_MS) <= self.now);
        // Waiting, or a line shown: Esc closes it, unless a terminal, an app or a mode has the keys
        // (vim's Esc, a palette's); ⌥Esc does there.
        let free = self.mode() == super::Mode::Normal
            && !self.focused.and_then(|id| self.pane(id)).is_some_and(|p| p.kind == super::Kind::Terminal);
        AskKeys {
            escape: listening.is_some() || bar.proposal.is_some() || (!bar.empty() && free),
            enter: listening == Some(Press::HandsFree) || armed,
            send: armed,
            dismiss: listening.is_some() || !bar.empty(),
            hold: listening == Some(Press::HandsFree),
        }
    }

    /// ↵ or Esc on the panel, or ⌘↵ or ⌥Esc (`chord`) from any app, if it takes that key now (`ask_keys`).
    fn ask_bar_key(&mut self, enter: bool, chord: bool, effects: &mut Vec<Effect>) {
        let keys = self.ask_keys();
        let taken = match (enter, chord) {
            (true, true) => keys.send,
            (true, false) => keys.enter,
            (false, false) => keys.escape,
            (false, true) => keys.dismiss,
        };
        if !taken {
            return;
        }
        match (self.ask_listening(), enter) {
            (Some(_), true) => self.dictate_stop(true, effects),
            // Its words dropped, and Ask with them.
            (Some(_), false) => self.act(Action::DictateCancel, effects),
            (None, true) => self.ask_bar_confirm(effects),
            (None, false) => self.ask_bar = None,
        }
    }

    /// Send or Drop clicked on the card's proposal of ask `ask`: only while it still shows that one
    /// (not listening again, no curtain over it), and Send only once armed (`ARM_MS`), as ↵: a click
    /// on its way as it appeared sends nothing.
    fn ask_bar_answer(&mut self, ask: u64, send: bool, effects: &mut Vec<Effect>) {
        let shows = self.curtain.is_none() && self.ask_listening().is_none();
        let Some(bar) = self.ask_bar.as_ref().filter(|bar| shows && bar.proposal.is_some() && bar.id == ask) else {
            return;
        };
        let armed = bar.shown.is_some_and(|at| at.saturating_add(ARM_MS) <= self.now);
        match send {
            true if armed => self.ask_bar_confirm(effects),
            true => {}
            false => self.ask_bar = None,
        }
    }

    /// What the card of ask `ask` offers, clicked: only while it shows it.
    fn ask_bar_offer(&mut self, ask: u64, offer: Offer, effects: &mut Vec<Effect>) {
        let shows = self.curtain.is_none() && self.ask_listening().is_none();
        let Some(bar) = self.ask_bar.clone().filter(|bar| shows && bar.id == ask && bar.asked.is_none()) else {
            return;
        };
        match offer {
            Offer::Open => {
                let Some(went) = bar.went else { return };
                self.ask_bar = None;
                match went {
                    Went::Task { task, .. } if self.tasks.live(task).is_some() => {
                        self.talk_to(Subject::Task(task), false, effects)
                    }
                    Went::Task { .. } => {}
                    Went::Idea(path) => self.act(Action::ProjectOpen { path, axis: super::Axis::Right }, effects),
                }
            }
            Offer::Task if bar.answers() => {
                let words = bar.context.whole(bar.heard.as_deref().unwrap_or_default());
                let decision = self.remote_say_check(super::remote_say::task_of(&words, &bar.context), USER);
                let decision = self.balanced(decision, &words);
                let decided = Some((decision.clone(), By::Yours));
                let said = self.ask_bar_carry(decision, ask, None, effects);
                let (heard, context) = (bar.heard, bar.context);
                self.ask_bar = Some(AskBar { said: Some(said), heard, id: ask, decided, context, ..AskBar::default() });
            }
            Offer::Pick(task) if self.ask_choices().iter().any(|(id, _)| *id == task) => {
                let context = Context { task: Some(task), ..bar.context };
                self.ask_dispatch(bar.heard.unwrap_or_default(), context, effects);
            }
            Offer::Task | Offer::Pick(_) => {}
        }
    }

    /// The tasks the card's question may mean, still open, each with its name.
    pub fn ask_choices(&self) -> Vec<(TaskId, String)> {
        let decided = self.ask_bar.as_ref().filter(|bar| bar.answers()).and_then(|bar| bar.decided.as_ref());
        let Some((Decision::Ask { tasks, .. }, _)) = decided else { return Vec::new() };
        let open = tasks.iter().filter(|id| self.tasks.live(**id).is_some_and(|task| task.undone()));
        open.map(|id| (*id, self.named(&Subject::Task(*id)))).collect()
    }

    /// `words` to the dispatcher, said with `context`: the card waits for it.
    fn ask_dispatch(&mut self, words: String, context: Context, effects: &mut Vec<Effect>) {
        self.ask_bar_asks += 1;
        let (id, since) = (self.ask_bar_asks, self.now);
        effects.push(Effect::AskDispatch { id, words: words.clone(), context: context.clone() });
        self.ask_bar = Some(AskBar { asked: Some(Asked { id, words, context, since }), ..AskBar::default() });
    }

    /// Say anything starts: over the dispatcher's answer it is a reply to it; else it is anew, and
    /// what the card held or waited for goes on in a task.
    pub(super) fn ask_bar_listen(&mut self, effects: &mut Vec<Effect>) {
        let back = self.ask_bar.take_if(|bar| bar.answers()).map(Box::new);
        // A proposal unanswered waits in Needs you, as one timed out.
        self.ask_bar_keep(effects);
        // An ask still waiting goes on in a task of its own.
        self.ask_bar_park(effects);
        self.ask_bar = Some(AskBar { back, ..AskBar::default() });
    }

    /// Say anything ended with nothing to ask: back to the answer it was a reply to, else closed.
    pub(super) fn ask_bar_unsaid(&mut self) {
        self.ask_bar = self.ask_bar.take().and_then(|bar| bar.back).map(|back| *back);
    }

    /// Each tick: a proposal's time to arm starts (`ARM_MS`); a card whose time is up (`life_ms`)
    /// closes, a proposal kept in a task that needs you. Not while it listens again, nor under
    /// the pointer.
    pub(super) fn ask_bar_tick(&mut self, now: u64, effects: &mut Vec<Effect>) {
        self.ask_tasks_tick();
        let listening = self.ask_listening().is_some();
        let Some(bar) = self.ask_bar.as_mut().filter(|_| !listening) else { return };
        if bar.proposal.is_some() {
            bar.shown.get_or_insert(now);
        }
        let Some(life) = bar.life_ms().filter(|_| !bar.over) else { return };
        if *bar.until.get_or_insert(now.saturating_add(life)) <= now {
            self.ask_bar_keep(effects);
            self.ask_bar = None;
        }
    }

    /// The pointer came over the card, or left it: its time stands still meanwhile.
    fn ask_bar_hover(&mut self, over: bool) {
        let now = self.now;
        let Some(bar) = self.ask_bar.as_mut().filter(|bar| bar.over != over) else { return };
        bar.over = over;
        match over {
            true => bar.left = bar.until.take().map(|until| until.saturating_sub(now)),
            false => bar.until = bar.left.take().map(|left| now.saturating_add(left)),
        }
    }

    /// How long the card still shows; none: until the user closes it.
    pub fn ask_life(&self) -> Option<Life> {
        let bar = self.ask_bar.as_ref().filter(|_| self.ask_listening().is_none())?;
        let life = bar.life_ms()?;
        let left = bar.left.or(bar.until.map(|until| until.saturating_sub(self.now))).unwrap_or(life);
        let secs = |ms: u64| ms.div_ceil(1_000);
        Some(Life { left: secs(left), of: secs(life), paused: bar.over, keeps: bar.proposal.is_some() })
    }

    /// When the panel's line closes it, or its proposal arms or is dropped, next: now, for one no
    /// tick has timed yet.
    pub(super) fn ask_bar_due(&self) -> Option<u64> {
        // A moved ask waiting: its preamble's next whole second.
        let moved = self.dispatches.iter().filter(|d| d.asked.is_some()).map(|d| self.next_second(d.since)).min();
        let card = self.ask_card_due();
        card.into_iter().chain(moved).min()
    }

    /// The next whole second of a wait begun at `since`: when its count changes.
    fn next_second(&self, since: u64) -> u64 {
        let secs = self.now.saturating_sub(since) / 1_000;
        since.saturating_add(secs.saturating_add(1).saturating_mul(1_000))
    }

    /// `ask_bar_due` of the card alone.
    fn ask_card_due(&self) -> Option<u64> {
        let bar = self.ask_bar.as_ref().filter(|_| self.ask_listening().is_none())?;
        // Waiting: the next whole second, for the card's count.
        if let Some(asked) = bar.asked.as_ref() {
            return Some(self.next_second(asked.since));
        }
        let arms = match (&bar.proposal, bar.shown) {
            (Some(_), None) => Some(0),
            (Some(_), Some(shown)) => Some(shown.saturating_add(ARM_MS)).filter(|at| *at > self.now),
            _ => None,
        };
        // The next whole second of its time left, which it says.
        let ends = bar.life_ms().filter(|_| !bar.over).map(|_| {
            let Some(until) = bar.until else { return 0 };
            let secs = until.saturating_sub(self.now).div_ceil(1_000);
            until.saturating_sub(secs.saturating_sub(1).saturating_mul(1_000))
        });
        arms.into_iter().chain(ends).min()
    }

    /// What the user looks at as they ask: the conversation shown (a session's: no task), else
    /// the tab's task; the focused pane; the task's repository.
    fn ask_context(&self) -> Context {
        // An open conversation is what the user looks at: a past session's is no task's.
        let task = match self.talk.as_ref().filter(|talk| talk.open) {
            Some(talk) => talk.task.task(),
            None => self.tab_task(),
        };
        let path = task.and_then(|id| self.tasks.get(id)).and_then(|task| task.repo.clone());
        // Its repository (a worktree's: the one it is of), else the workspace's: where its new task starts.
        let path = path.or_else(|| self.shared_place().0);
        let of = |path: &String| self.repos.iter().find(|r| super::worktrees::paths(r).any(|p| p == path));
        let repo = path.as_ref().and_then(of).map(|repo| repo.name.clone());
        Context { task, pane: self.focused, repo, note: None, machines: true, before: None }
    }

    /// The dispatcher's answer to ask `id`, if still the one waiting: the user's own words carried
    /// out at once, the router's kept as a proposal, a reply or why not said.
    fn ask_bar_routed(&mut self, id: u64, answer: Result<String, String>, effects: &mut Vec<Effect>) {
        if let Some(at) = self.dispatches.iter().position(|d| d.asked.as_ref().is_some_and(|asked| asked.id == id)) {
            return self.ask_task_routed(at, answer, effects);
        }
        let Some(asked) = self.ask_bar.as_mut().and_then(|bar| bar.asked.take_if(|asked| asked.id == id)) else {
            return;
        };
        let (said, proposal, decided) = match answer {
            // No answer: its words may still be made a task (`Offer::Task`).
            Err(why) => (Some(format!("The dispatcher: {why}")), None, Some((Decision::Nothing { why }, By::Yours))),
            Ok(answer) => match self.remote_say_decide(&answer, &asked.words, &asked.context, USER) {
                (decision, false) if Trust::of(&decision).is_some() => (None, Some(decision), None),
                (decision, _) => {
                    let decided = Some((decision.clone(), By::Yours));
                    (Some(self.ask_bar_carry(decision, asked.id, None, effects)), None, decided)
                }
            },
        };
        let took = Some(self.now.saturating_sub(asked.since));
        let (heard, context) = (Some(asked.words), asked.context);
        self.ask_bar =
            Some(AskBar { said, proposal, heard, id: asked.id, decided, took, context, ..AskBar::default() });
    }

    /// Carries out a checked `decision` of ask `id` as the user's: what the panel says of it. `ask`:
    /// the task the ask moved into, told a new task's id.
    fn ask_bar_carry(&mut self, decision: Decision, id: u64, ask: Option<TaskId>, effects: &mut Vec<Effect>) -> String {
        let named = |m: &Model, task| m.named(&Subject::Task(task));
        match decision {
            Decision::Message { task, text } => {
                self.remote_act(Action::RemoteMessage { task, text }, USER, effects);
                format!("Sent to {}", named(self, task))
            }
            Decision::Snooze { task, minutes } => {
                let until = self.snooze_ends(minutes);
                self.remote_act(Action::RemoteSnooze { task, until }, USER, effects);
                format!("Snoozed {}", named(self, task))
            }
            Decision::NewTask { ref title, ref repo, ref machine, later, .. } => {
                let line = decision.line().unwrap_or_default();
                let line = match repo {
                    Some(name) => format!(">{} {line}", compose::escape(name)),
                    None => line,
                };
                self.next_route += 1;
                let (route, worker) = (self.next_route, machine.as_deref().and_then(|name| self.worker_named(name)));
                let worker = worker.map(|w| w.id);
                self.ask_routes.push(Route { route, ask: id, worker, later });
                effects.push(Effect::AskFile { line, ask, route });
                // The tags reader files it after: never said started before it is (`ask_filed`).
                format!("{} {title}…", if later { "Filing" } else { "Starting" })
            }
            Decision::Idea { text } => {
                effects.push(Effect::AskIdea { ask: id, text });
                "Keeping your idea…".into()
            }
            here @ (Decision::Setting { .. } | Decision::Windows(_) | Decision::Command { .. }) => {
                self.ask_here_carry(here, effects)
            }
            Decision::Reply { text, .. } | Decision::Ask { text, .. } => text,
            Decision::Nothing { why } => why,
        }
    }

    #[cfg(test)]
    pub(crate) fn ask_bar_carry_for_test(&mut self, decision: Decision, effects: &mut Vec<Effect>) -> String {
        self.ask_bar_carry(decision, 1, None, effects)
    }

    /// Route `route`'s task was just filed (`line_filed`), taken once: on the worker the user sent it
    /// to, and started now, unless they said later. The card says so, if it still shows its ask.
    pub(super) fn ask_filed(&mut self, route: u64, effects: &mut Vec<Effect>) {
        let Some(at) = self.ask_routes.iter().position(|r| r.route == route) else { return };
        let Route { ask, worker, later, .. } = self.ask_routes.remove(at);
        let Some(task) = self.line_filed.take() else { return };
        let wanted = worker.is_some();
        if let Some(worker) = worker.filter(|w| {
            self.features.on(crate::features::Feature::Workers) && self.workers.iter().any(|known| known.id == *w)
        }) && !self.task_started(task)
        {
            self.tasks.set_machine(task, Some(worker));
            self.keep_alias(task);
        }
        // Its machine removed since the user said yes: filed, never started on this Mac instead.
        let lost = wanted && self.tasks.get(task).is_none_or(|task| task.machine.is_none());
        self.ask_fresh(task);
        // Read before it starts: its new worktree, once made, is what it is in.
        let detail = self.ask_where(task);
        let started = !later && !lost && self.ask_start(task, effects);
        let title = self.named(&Subject::Task(task));
        let said = match (started, later) {
            (true, _) => format!("Started {title}"),
            (false, true) => format!("Filed for later: {title}"),
            (false, false) if lost => format!("Filed {title}: its machine is gone"),
            (false, false) => format!("Filed {title}: no agent could start it"),
        };
        self.ask_went(ask, Went::Task { task, detail, started }, said, effects);
    }

    /// A task Ask filed is for a new worktree of its repository, now or when it is started later: no two
    /// agents share a checkout, and its Done removes it. With none to make, where it was filed.
    fn ask_fresh(&mut self, id: TaskId) {
        let Some(task) = self.tasks.get(id) else { return };
        let of = |path: &String| self.repos.iter().find(|r| super::worktrees::paths(r).any(|p| p == path));
        let repo = task.repo.as_ref().filter(|_| task.machine.is_none()).and_then(of).map(|repo| repo.path.clone());
        let fresh = repo.map(|repo| crate::later::Fresh { repo, seed: self.now.wrapping_add(id.into()) });
        if let Some(fresh) = fresh.filter(|fresh| self.fresh_ok(fresh))
            && let Some(task) = self.tasks.get_mut(id)
        {
            task.fresh = Some(fresh);
        }
    }

    /// Starts a task Ask filed, never shown: the user may be in another app. False: no agent can start it.
    fn ask_start(&mut self, id: TaskId, effects: &mut Vec<Effect>) -> bool {
        let subject = Subject::Task(id);
        let Some(start) = self.agent_start(&subject) else { return false };
        if let Some(fresh) = self.tasks.get(id).and_then(|task| task.fresh.clone()) {
            return self.start_fresh(id, &fresh, effects);
        }
        self.launch(subject, start, None, effects);
        true
    }

    /// Ask `ask` made `went`: its card says so and offers Open, its time from now. Its card gone: a
    /// toast. A moved ask's own task says it (`AskTaskFiled`).
    fn ask_went(&mut self, ask: u64, went: Went, said: String, effects: &mut Vec<Effect>) {
        if let Some(bar) = self.ask_bar.as_mut().filter(|bar| bar.id == ask) {
            (bar.said, bar.went, bar.until, bar.left) = (Some(said), Some(went), None, None);
        } else if let Some(d) = self.dispatches.iter_mut().find(|d| d.id == ask) {
            d.outcome = Some(said);
        } else {
            effects.push(Effect::Told { text: said });
        }
    }

    /// The idea of ask `ask` was written, or not: then its words, `text`, stay on the card, else in a
    /// task that needs you.
    fn ask_idea_filed(&mut self, ask: u64, text: String, filed: Result<String, String>, effects: &mut Vec<Effect>) {
        match filed {
            Ok(path) => {
                // Listed at once: the next read finds the file.
                let title = crate::projects::idea_title(&text).or_else(|| Some("Idea".into()));
                self.projects.idea_saved(&path, title, self.now);
                self.ask_went(ask, Went::Idea(path), "Idea kept".into(), effects);
            }
            Err(why) => {
                let said = format!("Idea not kept: {why}");
                if let Some(bar) = self.ask_bar.as_mut().filter(|bar| bar.id == ask) {
                    (bar.here, bar.said) = (false, Some(said));
                    bar.decided = Some((Decision::Nothing { why }, By::Yours));
                    return;
                }
                effects.push(Effect::Told { text: said.clone() });
                let moved = self.dispatches.iter().find(|d| d.id == ask).map(|d| d.task);
                let task = moved.unwrap_or_else(|| {
                    let task = self.file(ask_quote(&text), 3, State::NeedsYou);
                    self.tasks.mark_dispatched(task);
                    self.dispatches.push(Dispatch::new(task, text, ask, self.now));
                    task
                });
                self.ask_task_end(task, said, State::NeedsYou);
            }
        }
    }

    /// The ask waiting, moved into a task of its own as its card goes (Finish in background, ⌘⌘ again): its
    /// answer lands there (`Dispatch`), a notice says where. Under Running, the dispatcher's.
    pub(super) fn ask_bar_park(&mut self, effects: &mut Vec<Effect>) {
        let here = self.ask_bar.as_ref().filter(|bar| bar.here).and_then(|bar| bar.said.clone());
        let Some(asked) = self.ask_bar.as_mut().and_then(|bar| bar.asked.take()) else { return };
        let title = ask_quote(&asked.words);
        let task = self.file(title.clone(), 3, State::Running);
        self.tasks.mark_dispatched(task);
        effects.push(Effect::Told { text: format!("Still asking: the answer goes to its task, “{title}”") });
        let (words, since, id) = (asked.words.clone(), asked.since, asked.id);
        let whole = asked.context.whole(&words);
        self.dispatches.push(Dispatch { asked: Some(asked), here, whole, ..Dispatch::new(task, words, id, since) });
    }

    /// The proposal on the card, unanswered, kept in a task of its own that needs you: sent only by
    /// its Send there, as a moved ask's.
    pub(super) fn ask_bar_keep(&mut self, effects: &mut Vec<Effect>) {
        let Some(bar) = self.ask_bar.as_mut() else { return };
        let Some(proposal) = bar.proposal.take() else { return };
        let (words, id, took) = (bar.heard.take().unwrap_or_default(), bar.id, bar.took.unwrap_or_default());
        let whole = bar.context.whole(&words);
        let title = ask_quote(&words);
        let task = self.file(title.clone(), 3, State::NeedsYou);
        self.tasks.mark_dispatched(task);
        effects.push(Effect::Told { text: format!("Ask's proposal waits in “{title}”: ⌘J") });
        self.dispatches.push(Dispatch {
            answered: Some(self.now),
            to: proposal.task(),
            proposal: Some(proposal),
            whole,
            ..Dispatch::new(task, words, id, self.now.saturating_sub(took))
        });
    }

    /// The dispatcher's answer to the ask moved into `self.dispatches[at]`: carried out as on the
    /// card, its proposal kept for Send in its task, which then needs you (⌘J).
    fn ask_task_routed(&mut self, at: usize, answer: Result<String, String>, effects: &mut Vec<Effect>) {
        let Some(asked) = self.dispatches[at].asked.take() else { return };
        let task = self.dispatches[at].task;
        // Its task gone or dismissed meanwhile: nothing to land in, nothing done.
        if self.tasks.live(task).is_none() {
            self.dispatches.remove(at);
            return;
        }
        self.dispatches[at].answered = Some(self.now);
        let decision = match answer {
            Err(why) => {
                let why = format!("The dispatcher: {why}");
                effects.push(Effect::Told { text: why.clone() });
                return self.ask_task_end(task, why, State::NeedsYou);
            }
            Ok(answer) => self.remote_say_decide(&answer, &asked.words, &asked.context, USER),
        };
        match decision {
            (decision, false) if Trust::of(&decision).is_some() => {
                let title = self.named(&Subject::Task(task));
                effects.push(Effect::Told { text: format!("Ask's proposal waits in “{title}”: ⌘J") });
                if let Some(d) = self.dispatches.iter_mut().find(|d| d.task == task) {
                    d.to = decision.task();
                    d.proposal = Some(decision);
                }
                self.tasks.set_state(task, State::NeedsYou);
            }
            (decision, _) => self.ask_task_carry(task, decision, By::Yours, effects),
        }
    }

    /// Send or Drop on a moved ask's proposal: checked again, as the model may have moved.
    fn ask_task_answer(&mut self, task: TaskId, send: bool, effects: &mut Vec<Effect>) {
        if self.tasks.live(task).is_none() {
            return;
        }
        let Some(decision) = self.dispatches.iter_mut().find(|d| d.task == task).and_then(|d| d.proposal.take()) else {
            return;
        };
        match send {
            true => {
                let said = self.dispatches.iter().find(|d| d.task == task).map(|d| (d.words.clone(), d.whole.clone()));
                let (words, whole) = said.unwrap_or_default();
                let decision = self.ask_sent(decision, &words, &whole);
                self.ask_task_carry(task, decision, By::Sent, effects)
            }
            false => {
                if let Some(d) = self.dispatches.iter_mut().find(|d| d.task == task) {
                    d.decided = Some((decision, By::Dropped));
                }
                self.ask_task_end(task, "Dropped: nothing sent".into(), State::Done)
            }
        }
    }

    /// Carries out a moved ask's checked `decision`, `by` whose words: said in a notice and its
    /// preamble, its task done; after the user's Send a conversation on it goes over to the task it
    /// went on in.
    fn ask_task_carry(&mut self, task: TaskId, decision: Decision, by: By, effects: &mut Vec<Effect>) {
        let follow = by == By::Sent;
        let target = decision.task();
        let snooze = match decision {
            Decision::Snooze { task, minutes } => Some((task, minutes, self.snooze_ends(minutes))),
            _ => None,
        };
        let kept = decision.clone();
        // Refused (no decision read, or one the model no longer allows): the person's to see.
        let state = if matches!(decision, Decision::Nothing { .. }) { State::NeedsYou } else { State::Done };
        let id = self.dispatches.iter().find(|d| d.task == task).map_or(0, |d| d.id);
        let said = self.ask_bar_carry(decision, id, Some(task), effects);
        let cut: String = said.chars().take(160).collect();
        effects.push(Effect::Told { text: if cut == said { said.clone() } else { format!("{cut}…") } });
        // Snoozed only if the task now is: a refused snooze leaves nothing to undo.
        let snoozed = snooze
            .filter(|(of, _, until)| self.tasks.get(*of).and_then(crate::tasks::Task::snoozed_until) == Some(*until))
            .map(|(task, minutes, until)| Snoozed { task, minutes, until, undone: false, lost: false });
        if let Some(d) = self.dispatches.iter_mut().find(|d| d.task == task) {
            (d.target, d.decided, d.snoozed) = (target, Some((kept, by)), snoozed);
            d.to = d.to.or(target);
        }
        self.ask_task_end(task, said, state);
        if let Some(target) = target.filter(|_| follow) {
            self.ask_task_follow(task, target, effects);
        }
    }

    /// A moved ask's end: what it says, its task `state` (done, under Dispatcher; or needs you).
    fn ask_task_end(&mut self, task: TaskId, outcome: String, state: State) {
        if let Some(d) = self.dispatches.iter_mut().find(|d| d.task == task) {
            d.outcome = Some(outcome);
        }
        self.tasks.set_state(task, state);
        if state == State::Done {
            self.tasks.set_dispatched(task, self.now);
        }
    }

    /// The conversation shown is the moved ask's: it goes over to `target`, the task it went on in.
    /// Only after the user's Send: an answer that comes by itself moves nothing (Open → does).
    fn ask_task_follow(&mut self, ask: TaskId, target: TaskId, effects: &mut Vec<Effect>) {
        // Filed late, as the user writes a new task: the box stays, and Open → goes there.
        let writing = !self.by_user && self.compose.is_some();
        if !writing && self.talk.as_ref().is_some_and(|talk| talk.open && talk.task == Subject::Task(ask)) {
            self.talk_to(Subject::Task(target), false, effects);
        }
    }

    /// What the task a moved ask went into shows first: the words, the dispatcher's step, its
    /// proposal or outcome, the task it went on in. None: no ask's.
    pub fn ask_preamble(&self, task: TaskId) -> Option<Preamble> {
        let d = self.dispatches.iter().find(|d| d.task == task)?;
        let asking = match answered_in(d) {
            None => format!("Asking the dispatcher… {}s", self.now.saturating_sub(d.since) / 1_000),
            Some(took) => format!("The dispatcher answered in {took}"),
        };
        let proposal = d.proposal.as_ref().map(|decision| {
            let (what, _) = self.ask_proposal_what(decision);
            format!("{what}: “{}”", self.remote_say_shown(decision, USER).text)
        });
        let target = d.target.filter(|t| self.tasks.get(*t).is_some()).map(|t| (t, self.named(&Subject::Task(t))));
        Some(Preamble {
            words: d.words.clone(),
            asking,
            waiting: d.asked.is_some(),
            proposal,
            outcome: d.outcome.clone(),
            target,
        })
    }

    /// What a proposal does, as the card and a moved ask's preamble say it ("Send to Fix the login";
    /// a new task's tags and repository, as Send files them), and its action (`Shown::action`).
    pub fn ask_proposal_what(&self, decision: &Decision) -> (String, &'static str) {
        let shown = self.remote_say_shown(decision, USER);
        let title = shown.title.unwrap_or_default();
        let tags = decision.line().and_then(|line| line.lines().next().map(str::to_string));
        let repo = match decision {
            Decision::NewTask { repo: Some(repo), .. } => format!(" in {repo}"),
            _ => String::new(),
        };
        let repo = match decision {
            Decision::NewTask { machine: Some(machine), .. } => format!("{repo} on {machine}"),
            _ => repo,
        };
        let what = match shown.action {
            "message" => format!("Send to {title}"),
            "new_task" => {
                let later = matches!(decision, Decision::NewTask { later: true, .. });
                format!("{}: {}{repo}", if later { "File for later" } else { "Start task" }, tags.unwrap_or(title))
            }
            "idea" => "Keep the idea".into(),
            "here" => title,
            "snooze" => format!("Snooze {title}"),
            other => other.to_string(),
        };
        (what, shown.action)
    }

    /// The moved ask whose preamble the conversation of `task` shows first: the latest that went
    /// on in it, or proposes or proposed to. Not a proposal whose own task was dismissed (its Send
    /// is gone with it).
    fn dispatch_on(&self, task: TaskId) -> Option<&Dispatch> {
        self.dispatches.iter().rev().find(|d| {
            let lost = d.proposal.is_some() && self.tasks.live(d.task).is_none();
            d.to.or(d.target) == Some(task) && !lost
        })
    }

    /// When a snooze of `minutes` from now ends.
    fn snooze_ends(&self, minutes: u32) -> u64 {
        self.now + u64::from(minutes) * 60_000
    }

    /// Its preamble shows its lines: always while it holds words for Send; else as the user's
    /// click left it, else until seen ended.
    fn pre_open(&self, d: &Dispatch) -> bool {
        d.proposal.is_some() || d.fold.unwrap_or(!d.seen)
    }

    /// Undo or Redo on a moved ask's snooze, `redo` as offered: woken only while it is still that
    /// snooze; snoozed again only as a device's snooze may (`remote_snooze_check`).
    fn ask_undo(&mut self, ask: u64, redo: bool) {
        let Some(s) = self.dispatches.iter().find(|d| d.id == ask).and_then(|d| d.snoozed.clone()) else { return };
        let undone = match s.undone {
            _ if s.undone != redo || self.snooze_undo(&s).is_none() => None,
            false => {
                self.tasks.wake_unsaid(s.task, s.until);
                Some((true, s.until))
            }
            true => {
                let until = self.snooze_ends(s.minutes);
                self.tasks.snooze_unsaid(s.task, until);
                Some((false, until))
            }
        };
        let snoozed = self.dispatches.iter_mut().find(|d| d.id == ask).and_then(|d| d.snoozed.as_mut());
        if let (Some((undone, until)), Some(s)) = (undone, snoozed) {
            (s.undone, s.until) = (undone, until);
        }
    }

    /// The task is still asleep from this snooze: nothing woke or snoozed it since.
    fn snooze_undoable(&self, s: &Snoozed) -> bool {
        self.tasks.live(s.task).and_then(crate::tasks::Task::snoozed_until) == Some(s.until)
    }

    /// The snooze's Undo or Redo as it may act now; none when it may not.
    fn snooze_undo(&self, s: &Snoozed) -> Option<&'static str> {
        if s.lost {
            return None;
        }
        match s.undone {
            false => self.snooze_undoable(s).then_some("Undo"),
            true => self.remote_snooze_check(s.task).is_ok().then_some("Redo"),
        }
    }

    /// A moved ask's preamble in the conversation of `task`, the page's (`chat_page::Dispatched`):
    /// heard, done here, looked up, what it did or holds, each tagged by `Trust`, and its outcome.
    /// None: no ask went on in it, or it only arranged (`dispatch_note`).
    pub fn dispatched(&self, task: TaskId) -> Option<crate::chat_page::Dispatched> {
        use crate::chat_page::{DispatchLine, Dispatched};
        let d = self.dispatch_on(task).filter(|d| d.snoozed.is_none() || d.proposal.is_some())?;
        let held = d.proposal.as_ref();
        let by = d.decided.as_ref().map(|(_, by)| *by);
        let shown = held.or(d.decided.as_ref().map(|(decision, _)| decision))?;
        let time = answered_in(d).unwrap_or_default();
        let (state, status, did) = match (held, by) {
            (Some(_), _) => ("held", "Holding its words for you", "Holding its words"),
            (None, Some(By::Dropped)) => ("dropped", "Dropped", "Dropped its words"),
            (None, _) if matches!(shown, Decision::Nothing { .. }) => ("failed", "Not done", "Nothing done"),
            (None, Some(By::Sent)) => ("done", "Done", "You sent its words"),
            (None, _) => ("done", "Done", "Done as you said"),
        };
        let here = d.here.clone().map(|words| DispatchLine {
            icon: "editor",
            words,
            code: "matched here · no model".into(),
            trust: Some(Trust::Arrange),
            state: "ok",
        });
        let wills = self.will_line(shown, held.is_some(), by).into_iter().collect();
        let quoted = ask_quote(&d.words);
        Some(Dispatched {
            id: d.id,
            task: d.task,
            open: self.pre_open(d),
            state,
            status: status.into(),
            fold: [did.into(), time.clone(), format!("“{quoted}”")],
            time,
            heard: d.words.clone(),
            here,
            looks: Vec::new(),
            wills,
            held: held.map(|decision| self.remote_say_shown(decision, USER).text),
            outcome: d.outcome.clone(),
        })
    }

    /// The line of what a moved ask did or holds: what it is, whose words, its trust. No Undo: a
    /// message sent or a task filed cannot be taken back, and a snooze is its note's (`dispatch_note`).
    fn will_line(&self, decision: &Decision, held: bool, by: Option<By>) -> Option<crate::chat_page::DispatchLine> {
        let trust = Trust::of(decision)?;
        let (what, _) = self.ask_proposal_what(decision);
        let words = match decision {
            Decision::Message { .. } => what.replacen("Send to ", "Message ", 1),
            _ => what,
        };
        let code = match (held, by) {
            (true, _) => "the dispatcher's words",
            (false, Some(By::Sent)) => "the dispatcher's words · you sent them",
            (false, Some(By::Dropped)) => "the dispatcher's words · dropped",
            (false, _) => "your words, as said",
        };
        let code = match decision {
            Decision::Snooze { .. } => format!("{} · {code}", self.remote_say_shown(decision, USER).text),
            _ => code.to_string(),
        };
        let mine = !held && by == Some(By::Yours);
        Some(crate::chat_page::DispatchLine {
            icon: match decision {
                Decision::Snooze { .. } => "clock",
                _ if mine => "you",
                _ => "agent",
            },
            words,
            code,
            trust: Some(if held || by == Some(By::Dropped) { Trust::Held } else { trust }),
            state: match (held, by) {
                (true, _) => "held",
                (_, Some(By::Dropped)) => "gone",
                _ => "ok",
            },
        })
    }

    /// The one line a moved ask that only arranged (a snooze) leaves under the conversation of the
    /// task it touched, with its Undo: no preamble that pretends a conversation happened.
    pub fn dispatch_note(&self, task: TaskId) -> Option<crate::chat_page::DispatchNote> {
        let d = self.dispatch_on(task).filter(|d| d.proposal.is_none())?;
        let s = d.snoozed.as_ref()?;
        let quoted = ask_quote(&d.words);
        let did = if s.undone { "Snooze undone" } else { d.outcome.as_deref().unwrap_or("Snoozed") };
        Some(crate::chat_page::DispatchNote {
            id: d.id,
            text: format!("{did} · you said “{quoted}”"),
            undo: self.snooze_undo(s),
        })
    }

    /// Ask's card as the page draws it (`chat_page::AskSlip`), by its step (`ask_step`): the words
    /// heard, what was done here, what it will do or holds, each tagged by `Trust`, its outcome.
    pub fn ask_slip(&self) -> Option<crate::chat_page::AskSlip> {
        use crate::chat_page::{AskSlip, DispatchLine};
        let bar = self.ask_bar.as_ref()?;
        let slip = |step, status: &str, heard: Option<&str>| AskSlip {
            id: bar.id,
            life: self.ask_life(),
            step,
            status: status.into(),
            time: String::new(),
            heard: heard.unwrap_or_default().into(),
            guess: String::new(),
            here: None,
            wills: Vec::new(),
            held: None,
            outcome: None,
            line: None,
            replies: None,
            about: None,
            choices: Vec::new(),
            offers: Vec::new(),
            verb: "",
            detail: None,
            cheer: None,
        };
        Some(match self.ask_step()? {
            Step::Listening => {
                let on = self.dictation.as_ref()?;
                let status = if on.press == Press::Closing { "Finishing" } else { "Listening" };
                let mut s = slip("listening", status, Some(on.settled()));
                s.guess = on.volatile().into();
                s.replies = bar.back.as_ref().and_then(|back| back.said.clone());
                s.about = self.ask_about().filter(|_| s.replies.is_none());
                s
            }
            Step::Asking { words, secs, said } => {
                let mut s = slip("asking", "Asking", Some(words));
                s.time = if secs > 0 { format!("{secs} s") } else { String::new() };
                s.line = Some(said.unwrap_or("Asking the dispatcher…").into());
                s
            }
            Step::Proposal { words, decision } => {
                let (status, verb) = match decision {
                    Decision::NewTask { later: true, .. } => ("File this task for later?", "File task"),
                    Decision::NewTask { .. } => ("Start this task?", "Start task"),
                    Decision::Message { .. } => ("Send this message?", "Send message"),
                    Decision::Snooze { .. } => ("Snooze it?", "Snooze"),
                    Decision::Setting { .. } => ("Change this setting?", "Change it"),
                    _ => ("Do this?", "Do it"),
                };
                let mut s = slip("held", status, words);
                s.verb = verb;
                s.wills = self.will_line(decision, true, None).into_iter().collect();
                // Its head asks to start or file it already.
                for will in &mut s.wills {
                    if let Some((_, what)) = will.words.split_once(": ").filter(|_| verb.ends_with(" task")) {
                        will.words = what.into();
                    }
                }
                s.held = Some(self.remote_say_shown(decision, USER).text);
                s
            }
            Step::Outcome { words, said, here: true } => {
                let mut s = slip("done", "Done here", words);
                s.here = Some(DispatchLine {
                    icon: "editor",
                    words: said.into(),
                    code: "matched here · no model".into(),
                    trust: Some(Trust::Arrange),
                    state: "ok",
                });
                s.offers = bar.went.iter().map(|_| "open").collect();
                (s.detail, s.cheer) = self.ask_made(bar.went.as_ref());
                s
            }
            Step::Outcome { words, said, here: false } => {
                let decided = bar.decided.as_ref();
                // Done, with its seal, only for what was carried out: a filing still on its way, an
                // answer or a question back is not.
                let (step, status) = match decided.map(|(d, _)| d) {
                    None | Some(Decision::Nothing { .. }) => ("failed", "Not done"),
                    _ if bar.went.is_some() => ("done", "Done"),
                    Some(Decision::NewTask { later: true, .. }) => ("sent", "Filing"),
                    Some(Decision::NewTask { .. }) => ("sent", "Starting"),
                    Some(Decision::Idea { .. }) => ("sent", "Keeping"),
                    Some(Decision::Reply { .. }) => ("answer", "Answer"),
                    Some(Decision::Ask { .. }) => ("answer", "Which one?"),
                    Some(Decision::Message { .. } | Decision::Snooze { .. }) => ("done", "Done"),
                    Some(Decision::Setting { .. } | Decision::Windows(_) | Decision::Command { .. }) => {
                        ("done", "Done")
                    }
                };
                let mut s = slip(step, status, words);
                s.wills = decided.and_then(|(d, by)| self.will_line(d, false, Some(*by))).into_iter().collect();
                s.outcome = Some(said.into());
                (s.detail, s.cheer) = self.ask_made(bar.went.as_ref());
                s.choices = self.ask_choices();
                s.offers = match (bar.answers(), &bar.went) {
                    (true, _) => vec!["reply", "task"],
                    (_, Some(_)) => vec!["open"],
                    _ => Vec::new(),
                };
                s
            }
        })
    }

    /// The task on show as the user speaks: the dispatcher is told it. Its box is one key away.
    fn ask_about(&self) -> Option<String> {
        let task = self.tasks.get(self.ask_context().task?)?;
        let key = if self.dictate_target() == Some(Target::Reply(Subject::Task(task.id))) {
            " · Right ⌥ dictates into it"
        } else {
            ""
        };
        Some(format!("Over “{}”{key}", task.title))
    }

    /// Where what an ask made is, and what its card cheers: a task only once its agent starts.
    fn ask_made(&self, went: Option<&Went>) -> (Option<String>, Option<&'static str>) {
        match went {
            None => (None, None),
            Some(Went::Idea(_)) => (Some("in your notes".into()), Some("idea")),
            Some(Went::Task { detail, started, .. }) => (detail.clone(), started.then_some("go")),
        }
    }

    /// Where a task just filed is to work, as its card says it: `app · new worktree`.
    fn ask_where(&self, id: TaskId) -> Option<String> {
        let task = self.tasks.get(id)?;
        let repo =
            task.repo.as_ref().and_then(|p| self.repos.iter().find(|r| super::worktrees::paths(r).any(|q| q == p)));
        let heard = self.ask_bar.as_ref().and_then(|bar| bar.heard.clone()).unwrap_or_default().to_lowercase();
        let machine = task.machine.and_then(|m| self.workers.iter().find(|w| w.id == m));
        let busy = machine.filter(|w| self.here_busy() && !heard.contains(&w.name.to_lowercase()));
        let parts = [
            repo.map(|repo| repo.name.clone()),
            task.fresh.as_ref().map(|_| "new worktree".to_string()),
            machine.map(|w| format!("on {}", w.name)),
            busy.map(|_| "this Mac is busy".into()),
        ];
        let detail = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        (!detail.is_empty()).then_some(detail)
    }

    /// The moved asks already ended, before an action: only those can have been shown ended.
    pub(super) fn asks_ended(&self) -> Vec<u64> {
        self.dispatches.iter().filter(|d| d.outcome.is_some()).map(|d| d.id).collect()
    }

    /// The conversation on `was` is left: a moved ask's preamble shown ended there (of `ended`, so
    /// not one this very action ended, as Send does as it goes over) folds from now on.
    pub(super) fn ask_seen(&mut self, was: Option<TaskId>, ended: &[u64]) {
        let Some(was) = was else { return };
        let shown = self.dispatch_on(was).map(|d| d.id);
        for d in self.dispatches.iter_mut().filter(|d| Some(d.id) == shown || d.task == was) {
            d.seen |= ended.contains(&d.id);
        }
    }

    /// A moved ask's snooze that anything else since snoozed again or woke is lost: its Undo
    /// would act on a snooze it never made.
    pub(super) fn ask_snoozes_watch(&mut self) {
        for d in &mut self.dispatches {
            let Some(s) = d.snoozed.as_mut().filter(|s| !s.lost) else { continue };
            let until = self.tasks.get(s.task).and_then(crate::tasks::Task::snoozed_until);
            s.lost = if s.undone { until.is_some() } else { until != Some(s.until) };
        }
    }

    /// Each tick: a moved ask whose task is gone is forgotten, and a task of the dispatcher's left
    /// Running with no ask (the app quit before its answer) is done; one that needed you (its
    /// proposal unanswered) is an open task, for you to start or close.
    fn ask_tasks_tick(&mut self) {
        let gone: Vec<TaskId> =
            self.dispatches.iter().map(|d| d.task).filter(|t| self.tasks.get(*t).is_none()).collect();
        self.dispatches.retain(|d| !gone.contains(&d.task));
        let left: Vec<TaskId> = (self.tasks.list.iter())
            .filter(|t| t.dispatched && matches!(t.state, State::Running | State::NeedsYou) && t.session.is_none())
            .map(|t| t.id)
            .filter(|id| !self.dispatches.iter().any(|d| d.task == *id) && !self.agent_runs(&Subject::Task(*id)))
            .collect();
        for id in left {
            if let Some(task) = self.tasks.get_mut(id).filter(|task| task.state == State::NeedsYou) {
                task.dispatched = false;
                self.tasks.set_state(id, State::Triaged);
                continue;
            }
            self.tasks.set_state(id, State::Done);
            self.tasks.set_dispatched(id, self.now);
        }
    }

    /// The user's words: done here if the local match knows them and their windows are there,
    /// else the dispatcher's.
    pub(super) fn ask_bar_submit(&mut self, text: String, effects: &mut Vec<Effect>) {
        if text.trim().is_empty() {
            return;
        }
        // "Clear the card": closed, what it held and waited for with it.
        if clears(&text) {
            self.ask_bar = None;
            return;
        }
        // "Idea: …": kept in the notes as said, no dispatcher.
        if let Some(idea) = idea(&text).filter(|_| self.projects.on) {
            self.ask_bar_asks += 1;
            let id = self.ask_bar_asks;
            effects.push(Effect::AskIdea { ask: id, text: idea.into() });
            let asked = self.ask_bar.as_mut().and_then(|bar| bar.asked.take());
            let said = Some("Keeping your idea…".into());
            self.ask_bar = Some(AskBar { said, asked, id, heard: Some(text), here: true, ..AskBar::default() });
            return;
        }
        // Said to the dispatcher's answer: it goes with what was asked and answered.
        let before = self.ask_bar.as_mut().and_then(|bar| bar.back.take()).and_then(|back| {
            let (heard, said) = (back.heard?, back.said?);
            Some((back.context.whole(&heard), said))
        });
        // An ask still waiting: kept, done locally or not at all. One router at a time.
        let asked = self.ask_bar.as_mut().and_then(|bar| bar.asked.take());
        let local = intent(&text);
        let bar = match local.and_then(|intent| self.ask_move(intent, effects)) {
            Some(said) => AskBar { said: Some(said), asked, heard: Some(text), here: true, ..AskBar::default() },
            None if asked.is_some() => AskBar { said: Some(STILL_ASKING.into()), asked, ..AskBar::default() },
            None => {
                let context = Context { before, ..self.ask_context() };
                return self.ask_dispatch(text, context, effects);
            }
        };
        self.ask_bar = Some(bar);
    }

    /// Arranges windows as the user asked: what the card says of it. None: one it names is not there.
    pub(super) fn ask_move(&mut self, intent: Intent, effects: &mut Vec<Effect>) -> Option<String> {
        let (action, said) = self.ask_bar_action(intent)?;
        let before = effects.len();
        self.desktop_act(action, Origin::User, effects);
        // Nothing moved (no undo left, already there): it says so, never that it did.
        Some(if effects.len() > before { said } else { "Nothing to move".into() })
    }

    /// Setting `key` as Ask wrote it was read back: its card, or its moved ask, says `said`.
    pub(super) fn ask_setting_saved(&mut self, key: &str, said: &str) {
        let saving = super::ask_here::saving(key);
        if let Some(bar) = self.ask_bar.as_mut().filter(|bar| bar.said.as_ref() == Some(&saving)) {
            (bar.said, bar.until, bar.left) = (Some(said.into()), None, None);
        }
        for d in self.dispatches.iter_mut().filter(|d| d.outcome.as_ref() == Some(&saving)) {
            d.outcome = Some(said.into());
        }
    }

    /// Setting `key` was not written: Ask's card, or its moved ask, says why and stays.
    fn ask_setting_lost(&mut self, key: &str, why: String) {
        self.here_saving.retain(|saving| saving.key != key);
        let (saving, said) = (super::ask_here::saving(key), format!("{key} not saved: {why}"));
        if let Some(bar) = self.ask_bar.as_mut().filter(|bar| bar.said.as_ref() == Some(&saving)) {
            (bar.said, bar.decided) = (Some(said.clone()), Some((Decision::Nothing { why }, By::Yours)));
        }
        let moved = self.dispatches.iter().filter(|d| d.outcome.as_ref() == Some(&saving)).map(|d| d.task);
        for task in moved.collect::<Vec<_>>() {
            self.ask_task_end(task, said.clone(), State::NeedsYou);
        }
    }

    /// The desktop action an intent is, and what the panel says of it; none when a window it
    /// names is not there.
    pub(super) fn ask_bar_action(&self, intent: Intent) -> Option<(Action, String)> {
        let windows = &self.desktop.windows;
        match intent {
            Intent::Undo => Some((Action::LayoutUndo, "Undid the last move".into())),
            // Only an app ottospace knows: installed, running or with a window. Else the words are
            // the dispatcher's ("open the PR Sam sent").
            Intent::Open { app, region } => {
                // Running ones by their bundle's name: `/Applications/Slack.app` is `Slack`.
                let (installed, running) = &self.installed;
                let bundle = |path: &String| std::path::Path::new(path).file_stem()?.to_str().map(str::to_string);
                let names = (installed.iter().map(|i| i.name.clone())).chain(running.iter().filter_map(bundle));
                let listed = names.into_iter().find(|n| n.eq_ignore_ascii_case(&app));
                let shown = window_of(windows, &app).map(|w| w.name.clone()).or(listed)?;
                Some((Action::AppOpen { app, region }, format!("Opened {shown}")))
            }
            Intent::Place { app, region } => {
                let window = window_of(windows, &app)?;
                let said = format!("Moved {}", window.name);
                Some((Action::WindowPlace { window: window.id, display: None, region }, said))
            }
            Intent::Tile { apps } => {
                let found: Vec<&Window> = apps.iter().map(|app| window_of(windows, app)).collect::<Option<_>>()?;
                // One window named twice ("slack and slack") is no tile.
                if found.iter().enumerate().any(|(i, w)| found[..i].iter().any(|v| v.id == w.id)) {
                    return None;
                }
                let names: Vec<&str> = found.iter().map(|w| w.name.as_str()).collect();
                let said = format!("Tiled {}", names.join(" and "));
                Some((Action::WindowTile { windows: found.iter().map(|w| w.id).collect(), display: None }, said))
            }
        }
    }
}

/// An ask's words as its task's title and its slip's quote: one line, 80 characters.
fn ask_quote(words: &str) -> String {
    crate::spoken::one_line(words).chars().take(80).collect()
}

/// How long the dispatcher took to answer a moved ask: `1.8 s`; none while it waits.
fn answered_in(d: &Dispatch) -> Option<String> {
    d.answered.map(|at| format!("{:.1} s", at.saturating_sub(d.since) as f64 / 1_000.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ax::Frame;
    use crate::model::displays::Display;

    #[test]
    fn the_local_match_knows_open_tile_place_and_undo() {
        let open = |app: &str, region| Some(Intent::Open { app: app.into(), region });
        assert_eq!(intent("Open Slack"), open("slack", None));
        assert_eq!(intent("open slack on the left."), open("slack", Some(Region::Left)));
        assert_eq!(intent("open visual studio code"), open("visual studio code", None));
        let apps = |a: &[&str]| Some(Intent::Tile { apps: a.iter().map(|s| s.to_string()).collect() });
        assert_eq!(intent("tile Slack and Zoom"), apps(&["slack", "zoom"]));
        assert_eq!(intent("tile slack, zoom, notes"), apps(&["slack", "zoom", "notes"]));
        let place = |app: &str, region| Some(Intent::Place { app: app.into(), region });
        assert_eq!(intent("tile Zoom left"), place("zoom", Region::Left));
        assert_eq!(intent("put zoom to the right"), place("zoom", Region::Right));
        assert_eq!(intent("Zoom full screen"), place("zoom", Region::Full));
        assert_eq!(intent("undo"), Some(Intent::Undo));
        // Anything else is the dispatcher's.
        for words in ["what did Sam ask me in Slack?", "open", "tile", "tile zoom and slack left", "bright"] {
            assert_eq!(intent(words), None, "{words}");
        }
    }

    fn model() -> Model {
        let mut m = Model::default();
        let displays =
            vec![Display { uid: "a".into(), frame: Frame::new(0., 0., 1600., 1000.), scale: 2., visible: None }];
        m.update(Action::SetDisplays { displays, main: Some("a".into()) }.sent_by(Origin::System));
        let window = |id: u32, name: &str, front| Window {
            id,
            pid: id as i32,
            app: format!("com.example.{}", name.to_lowercase()),
            name: name.into(),
            frame: Frame::new(100., 100., 500., 400.),
            title: String::new(),
            front,
        };
        let windows = vec![window(1, "Slack", false), window(2, "Zoom", true)];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        m.update(Action::AskBarOpen.sent_by(Origin::User));
        m
    }

    fn submit(m: &mut Model, text: &str) -> Vec<Effect> {
        m.update(Action::AskBarSubmit { text: text.into() }.sent_by(Origin::User))
    }

    /// The effects are one ask of `words` to the dispatcher.
    fn dispatched(effects: &[Effect], words: &str) -> bool {
        matches!(effects, [Effect::AskDispatch { words: asked, .. }] if asked == words)
    }

    fn routed(m: &mut Model, id: u64, answer: &str) -> Vec<Effect> {
        m.update(Action::AskBarRouted { id, answer: Ok(answer.into()) }.sent_by(Origin::System))
    }

    fn said(m: &Model) -> Option<&str> {
        m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref())
    }

    /// Ask open with one task, "Rebase it" (1), that takes a message.
    fn with_task() -> Model {
        let mut m = model();
        let task = Action::TaskAdd {
            title: "Rebase it".into(),
            priority: 3,
            state: crate::tasks::State::Triaged,
            tab: None,
            assign: Default::default(),
        };
        m.update(task.sent_by(Origin::User));
        m.update(Action::AskBarOpen.sent_by(Origin::User));
        m
    }

    #[test]
    fn the_users_own_words_are_carried_out_at_once() {
        let mut m = with_task();
        let words = "fix the flaky test";
        assert!(dispatched(&submit(&mut m, words), words));
        let filed = r#"{"do":"new_task","title":"Fix the flaky test","text":"fix the flaky test"}"#;
        let line = "Fix the flaky test\nfix the flaky test".to_string();
        assert_eq!(routed(&mut m, 1, filed), [Effect::AskFile { line, ask: None, route: 1 }]);
        assert_eq!(said(&m), Some("Starting Fix the flaky test…"));
        // In a listed repository: `>repo` first, as the box reads it.
        m.update(Action::SetRepos { repos: vec![app()] }.sent_by(Origin::System));
        submit(&mut m, "fix it");
        let filed = r#"{"do":"new_task","title":"Fix it","text":"fix it","repo":"app"}"#;
        assert_eq!(
            routed(&mut m, 2, filed),
            [Effect::AskFile { line: ">app Fix it\nfix it".into(), ask: None, route: 2 }]
        );
    }

    /// What the shell does with `Effect::AskFile`, its tags read: filed, then its route taken.
    fn file(m: &mut Model, effects: &[Effect]) -> Vec<Effect> {
        let Some(Effect::AskFile { line, route, .. }) = effects.iter().find(|e| matches!(e, Effect::AskFile { .. }))
        else {
            panic!("nothing filed: {effects:?}")
        };
        let line =
            Action::TaskFromLine { line: line.clone(), known: Default::default(), open: false, body: None, by: None };
        m.update(line.sent_by(Origin::System));
        m.update(Action::AskRouted { route: *route }.sent_by(Origin::System))
    }

    fn slip(m: &Model) -> crate::chat_page::AskSlip {
        m.ask_slip().expect("a card")
    }

    fn offer(m: &mut Model, offer: Offer) -> Vec<Effect> {
        let ask = m.ask_bar.as_ref().map_or(0, |bar| bar.id);
        m.update(Action::AskBarOffer { ask, offer }.sent_by(Origin::User))
    }

    /// `app` and `web` listed, new worktrees made in `/wt`.
    fn with_repos() -> Model {
        let mut m = with_task();
        let web = crate::repos::Repo { name: "web".into(), path: "/code/web".into(), ..app() };
        m.update(Action::SetRepos { repos: vec![app(), web] }.sent_by(Origin::System));
        m.repo_dirs.worktrees = Some("/wt".into());
        m
    }

    #[test]
    fn a_dispatched_task_starts_at_once_in_a_new_worktree_unseen() {
        let mut m = with_repos();
        // Remote workers are another feature: with it off, a task still starts here.
        let off = crate::features::Features::all().with(crate::features::Feature::Workers, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        submit(&mut m, "fix the flaky test in app");
        let filed = r#"{"do":"new_task","title":"Fix the flaky test","text":"fix the flaky test","repo":"app"}"#;
        let filed = routed(&mut m, 1, filed);
        assert_eq!(slip(&m).step, "sent", "not started yet");
        let started = file(&mut m, &filed);
        let made = |e: &Effect| matches!(e, Effect::AddWorktree { repo, fresh: true, .. } if repo == "/code/app");
        assert!(started.iter().any(made), "{started:?}");
        assert!(m.talk.as_ref().is_none_or(|talk| !talk.open), "the user's view stays");
        assert_eq!((said(&m), slip(&m).step), (Some("Started Fix the flaky test"), "done"));
        assert_eq!(slip(&m).offers, ["open"]);
        assert_eq!((slip(&m).detail.as_deref(), slip(&m).cheer), (Some("app · new worktree"), Some("go")));
        offer(&mut m, Offer::Open);
        assert_eq!((m.ask_bar.is_none(), m.talk.as_ref().map(|t| t.task.task())), (true, Some(Some(2))));
    }

    #[test]
    fn a_dispatched_task_said_for_later_waits_and_one_in_no_repository_still_starts() {
        let mut m = with_repos();
        submit(&mut m, "fix the flaky test in app but not yet");
        let filed = r#"{"do":"new_task","title":"Fix the flaky test","text":"fix it","repo":"app","later":true}"#;
        let filed = filed.replace("fix it", "fix the flaky test");
        let filed = routed(&mut m, 1, &filed);
        assert_eq!(file(&mut m, &filed), []);
        assert_eq!(said(&m), Some("Filed for later: Fix the flaky test"));
        assert_eq!(slip(&m).cheer, None, "nothing started");
        assert_eq!(m.tasks.get(2).and_then(|t| t.fresh.as_ref()).map(|f| f.repo.as_str()), Some("/code/app"));
        let mut m = with_task();
        submit(&mut m, "plan my week");
        let filed = routed(&mut m, 1, r#"{"do":"new_task","title":"Plan my week","text":"plan my week"}"#);
        let started = file(&mut m, &filed);
        assert!(started.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{started:?}");
    }

    #[test]
    fn a_repository_the_router_chose_unsaid_is_a_proposal() {
        let mut m = with_repos();
        submit(&mut m, "fix the flaky test");
        let filed = r#"{"do":"new_task","title":"Fix the flaky test","text":"fix the flaky test","repo":"web"}"#;
        assert_eq!(routed(&mut m, 1, filed), []);
        assert_eq!(slip(&m).step, "held");
    }

    #[test]
    fn what_the_router_adds_to_the_words_is_a_proposal() {
        let step = |words: &str, more: &str| {
            let mut m = with_repos();
            submit(&mut m, words);
            let answer = format!(r#"{{"do":"new_task","title":"{words}","text":"{words}"{more}}}"#);
            routed(&mut m, 1, &answer);
            slip(&m).step
        };
        // Put off, yet it would start; the repository named only to rule it out; an agent only mentioned.
        assert_eq!(step("fix the test later", ""), "held");
        assert_eq!(step("fix the test later", r#","later":true"#), "sent");
        assert_eq!(step("fix the test not in web", r#","repo":"web""#), "held");
        assert_eq!(step("fix the test in web", r#","repo":"web""#), "sent");
        // Put off though they say no such thing, or say it is not.
        assert_eq!(step("fix the test", r#","later":true"#), "held");
        assert_eq!(step("fix the test now, not later", ""), "sent");
        assert_eq!(step("fix the test tomorrow", ""), "held");
        assert_eq!(step("fix the test, not now, later", ""), "held");
        assert_eq!(step("don’t start the migration", ""), "held");
        for off in ["fix the test tomorrow morning", "tomorrow please fix the test", "fix the test an hour later"] {
            assert_eq!(step(off, ""), "held", "{off}");
        }
        for now in ["fix the tomorrow button", "fix the reminder due tomorrow", "add a next week button"] {
            assert_eq!(step(now, ""), "sent", "{now}");
        }
        // The repository in view, ruled out.
        let (app, words) =
            (Context { repo: Some("app".into()), machines: true, ..Context::default() }, "fix it, but not in the app");
        let answer = format!(r#"{{"do":"new_task","title":"{words}","text":"{words}","repo":"app"}}"#);
        assert!(!with_repos().remote_say_decide(&answer, words, &app, USER).1);
        let words = "fix it, no changes in app";
        let answer = format!(r#"{{"do":"new_task","title":"{words}","text":"{words}","repo":"app"}}"#);
        assert!(!with_repos().remote_say_decide(&answer, words, &app, USER).1);
        let words = "there are no tests in app for login, add some";
        let answer = format!(r#"{{"do":"new_task","title":"{words}","text":"{words}","repo":"app"}}"#);
        assert!(with_repos().remote_say_decide(&answer, words, &app, USER).1, "it rules nothing out");
        // A priority they did not say is left out; a title that drops their no is not used.
        let line = |words: &str, answer: &str| {
            let mut m = with_repos();
            submit(&mut m, words);
            match &routed(&mut m, 1, answer)[..] {
                [Effect::AskFile { line, .. }] => line.clone(),
                other => panic!("{other:?}"),
            }
        };
        let ranked = |words: &str| {
            line(words, &format!(r#"{{"do":"new_task","title":"{words}","text":"{words}","priority":1}}"#))
        };
        assert!(!ranked("fix the test").contains("p1") && ranked("fix the test, it is urgent").contains("p1"));
        let words = "do not deploy production, fix staging";
        let line = line(words, &format!(r#"{{"do":"new_task","title":"deploy production","text":"{words}"}}"#));
        assert!(line.contains("do not deploy"), "{line}");
    }

    #[test]
    fn a_tag_the_router_puts_in_a_title_never_reaches_the_task() {
        for title in ["$deploy the docs", "^deploy the docs", "/deploy the docs", "%deploy the docs"] {
            let mut m = with_repos();
            submit(&mut m, "deploy the docs");
            let answer = format!(r#"{{"do":"new_task","title":"{title}","text":"deploy the docs"}}"#);
            let filed = routed(&mut m, 1, &answer);
            assert!(matches!(&filed[..], [Effect::AskFile { line, .. }] if line.starts_with("deploy")), "{filed:?}");
        }
    }

    #[test]
    fn a_task_is_told_the_users_words_whole_its_title_theirs() {
        let mut m = with_task();
        let words = "could it pause the music when I dispatch, but never a call";
        submit(&mut m, words);
        let filed = r#"{"do":"new_task","title":"Music pausing","text":"pause the music when I dispatch"}"#;
        let line = format!("{words}\n{words}");
        let filed = routed(&mut m, 1, filed);
        assert!(matches!(&filed[..], [Effect::AskFile { line: l, .. }] if l.ends_with(words)), "{filed:?} not {line}");
    }

    #[test]
    fn an_idea_is_kept_as_said_and_offers_its_page() {
        assert_eq!(idea("Idea: a city with weather"), Some("a city with weather"));
        assert_eq!(idea("new idea, a city with weather"), Some("a city with weather"));
        let work = ["add an idea button to the toolbar", "new idea board page is slow", "idea board needs a fix"];
        let none = ["ideas for the release?", "idea:", "I have an idea, tell the login task"];
        for not in work.into_iter().chain(none) {
            assert_eq!(idea(not), None, "{not}");
        }
        let mut m = with_task();
        m.projects.on = true;
        let kept = submit(&mut m, "Idea: a city with weather");
        assert_eq!(kept, [Effect::AskIdea { ask: 1, text: "a city with weather".into() }]);
        let filed =
            Action::AskIdeaFiled { ask: 1, text: "a city with weather".into(), filed: Ok("/raw/ideas/1.md".into()) };
        m.update(filed.sent_by(Origin::System));
        assert_eq!((said(&m), slip(&m).step), (Some("Idea kept"), "done"));
        assert_eq!(m.projects.ideas[0].title, "a city with weather");
        // The dispatcher's answer: the user's words, whatever it wrote.
        submit(&mut m, "remember the city could have weather");
        let kept = routed(&mut m, 2, r#"{"do":"idea","text":"buy a boat"}"#);
        assert_eq!(kept, [Effect::AskIdea { ask: 2, text: "remember the city could have weather".into() }]);
        // Not written: said, its words still on the card.
        m.update(
            Action::AskIdeaFiled { ask: 2, text: "w".into(), filed: Err("no room".into()) }.sent_by(Origin::System),
        );
        assert_eq!((slip(&m).step, slip(&m).life), ("failed", None));
        assert_eq!(slip(&m).heard, "remember the city could have weather");
        // Its card closed meanwhile: its words in a task that needs you.
        submit(&mut m, "Idea: a made-up lighthouse");
        m.update(Action::AskBarClose.sent_by(Origin::User));
        let lost = Action::AskIdeaFiled { ask: 3, text: "a made-up lighthouse".into(), filed: Err("no room".into()) };
        m.update(lost.sent_by(Origin::System));
        let d = m.dispatches.last().expect("kept");
        assert_eq!((d.words.as_str(), d.outcome.as_deref()), ("a made-up lighthouse", Some("Idea not kept: no room")));
        assert_eq!(state(&m, d.task), Some((State::NeedsYou, true)));
    }

    #[test]
    fn a_new_request_over_an_answer_is_told_alone_and_a_correction_never_sends_what_was_said_before() {
        let over = |now: &str| {
            let mut m = with_task();
            submit(&mut m, "what happens later?");
            routed(&mut m, 1, r#"{"do":"reply","task":null,"text":"Nothing planned."}"#);
            m.update(Action::SayToggle { id: "d1".into(), at: 0, unseen: false }.sent_by(Origin::User));
            submit(&mut m, now);
            m
        };
        let mut m = over("fix the flaky build");
        let new = r#"{"do":"new_task","title":"Fix the flaky build","text":"fix the flaky build"}"#;
        let filed = routed(&mut m, 2, new);
        assert!(matches!(&filed[..], [Effect::AskFile { line, .. }] if !line.contains("later")), "{filed:?}");
        let mut m = over("no, leave it");
        assert_eq!(routed(&mut m, 2, r#"{"do":"message","task":1,"text":"what happens later?"}"#), []);
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()), "it waits for a yes");
        let mut m = over("no, leave it");
        let both = r#"{"do":"message","task":1,"text":"what happens later? no, leave it"}"#;
        assert_eq!(routed(&mut m, 2, both), []);
        // A short answer goes on with what it answers.
        let mut m = over("yes, do it");
        let filed = routed(&mut m, 2, r#"{"do":"new_task","title":"Yes, do it","text":"yes, do it"}"#);
        assert!(!matches!(&filed[..], [Effect::AskFile { line, .. }] if !line.contains("later")), "{filed:?}");
    }

    #[test]
    fn an_answer_is_replied_to_with_what_was_said_before() {
        let mut m = with_task();
        submit(&mut m, "could it pause music");
        routed(&mut m, 1, r#"{"do":"none","why":"Do you want that built?"}"#);
        assert_eq!(slip(&m).offers, ["reply", "task"]);
        let say = |m: &mut Model, id: &str| {
            m.update(Action::SayToggle { id: id.into(), at: 0, unseen: false }.sent_by(Origin::User))
        };
        // Esc goes back to the question.
        say(&mut m, "d1");
        assert_eq!(slip(&m).replies.as_deref(), Some("Do you want that built?"));
        m.update(Action::DictateCancel.sent_by(Origin::User));
        m.update(Action::DictateClosed { id: "d1".into() }.sent_by(Origin::System));
        assert_eq!(said(&m), Some("Do you want that built?"));
        // Said: both go to the dispatcher, and its task is told both.
        say(&mut m, "d2");
        let asked = submit(&mut m, "yes please");
        let before = Some(("could it pause music".to_string(), "Do you want that built?".to_string()));
        assert!(matches!(&asked[..], [Effect::AskDispatch { context, .. }] if context.before == before), "{asked:?}");
        let filed = routed(&mut m, 2, r#"{"do":"new_task","title":"Pause music","text":"could it pause music"}"#);
        let line = "Pause music\ncould it pause music\nyes please";
        assert!(matches!(&filed[..], [Effect::AskFile { line: l, .. }] if l == line), "{filed:?}");
    }

    #[test]
    fn a_no_makes_a_task_after_all_and_a_question_takes_a_pick() {
        let mut m = with_task();
        submit(&mut m, "could it pause music");
        routed(&mut m, 1, r#"{"do":"none","why":"Out of reach."}"#);
        let filed = offer(&mut m, Offer::Task);
        assert!(matches!(&filed[..], [Effect::AskFile { line, .. }] if line == "could it pause music"), "{filed:?}");
        assert_eq!(offer(&mut m, Offer::Task), [], "once");
        let assign = Default::default();
        let other = Action::TaskAdd { title: "Ship it".into(), priority: 3, state: State::Triaged, tab: None, assign };
        m.update(other.sent_by(Origin::User));
        submit(&mut m, "tell it to hurry");
        routed(&mut m, 2, r#"{"do":"ask","text":"Which one?","tasks":[1,2]}"#);
        assert_eq!(slip(&m).choices, [(1, "Rebase it".to_string()), (2, "Ship it".to_string())]);
        assert_eq!(offer(&mut m, Offer::Pick(9)), []);
        let asked = offer(&mut m, Offer::Pick(2));
        let picked = |e: &Effect| matches!(e, Effect::AskDispatch { words, context, .. } if words == "tell it to hurry" && context.task == Some(2));
        assert!(asked.iter().any(picked), "{asked:?}");
    }

    fn app() -> crate::repos::Repo {
        crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] }
    }

    #[test]
    fn the_routers_words_are_a_proposal_carried_out_on_enter() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        // Words the router wrote, to a task the user did not look at: proposed, nothing sent.
        assert_eq!(routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#), []);
        let proposal = Some(Decision::Message { task: 1, text: "hurry up".into() });
        assert_eq!(m.ask_bar.as_ref().map(|bar| &bar.proposal), Some(&proposal));
        assert_eq!(said(&m), None);
        assert!(!m.update(Action::AskBarConfirm.sent_by(Origin::User)).is_empty());
        assert_eq!(said(&m), Some("Sent to Rebase it"));
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_none()));
        // Closed with a proposal: dropped, and ↵ after it sends nothing.
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 2, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(m.update(Action::AskBarConfirm.sent_by(Origin::User)), []);
    }

    #[test]
    fn a_reply_or_a_failure_is_said_and_a_stale_answer_dropped() {
        let mut m = with_task();
        submit(&mut m, "what is next?");
        assert_eq!(routed(&mut m, 1, r#"{"do":"reply","task":1,"text":"Rebase it waits on you."}"#), []);
        assert_eq!(said(&m), Some("Rebase it waits on you."));
        submit(&mut m, "what is next?");
        let failed = Action::AskBarRouted { id: 2, answer: Err("it took too long".into()) };
        m.update(failed.sent_by(Origin::System));
        assert_eq!(said(&m), Some("The dispatcher: it took too long"));
        // An answer to no ask waiting is dropped.
        assert_eq!(routed(&mut m, 1, r#"{"do":"new_task","title":"Fix it","text":"fix it"}"#), []);
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("The dispatcher: it took too long"));
    }

    #[test]
    fn an_open_conversation_is_what_an_ask_looks_at_a_past_sessions_no_tasks() {
        let mut m = with_task();
        m.update(Action::TaskTalk { id: 1 }.sent_by(Origin::User));
        assert_eq!(m.ask_context().task, Some(1));
        // A past session open over the task's space: no task, never the tab's.
        let session = Subject::Session { runner: "claude".into(), id: "s1".into() };
        m.talk = Some(crate::talk::Talk { task: session, open: true, keys: false });
        assert_eq!(m.tab_task(), Some(1));
        assert_eq!(m.ask_context().task, None);
        // Folded: the tab's task.
        m.talk.as_mut().unwrap().open = false;
        assert_eq!(m.ask_context().task, Some(1));
    }

    #[test]
    fn the_card_names_the_task_it_is_said_over_and_the_key_into_its_box() {
        let say = |m: &mut Model| drop(m.update(Action::SayToggle { id: "s".into(), at: 1, unseen: false }));
        let mut m = super::super::chat::tests::two_live();
        let title = m.tasks.get(m.ask_context().task.unwrap()).unwrap().title.clone();
        say(&mut m);
        assert_eq!(slip(&m).about, Some(format!("Over “{title}” · Right ⌥ dictates into it")));
        // Its conversation folded, no box to dictate into: the task alone. No task: nothing.
        let mut m = super::super::chat::tests::two_live();
        m.update(Action::TalkToggle.sent_by(Origin::User));
        let task = m.ask_context().task.and_then(|id| m.tasks.get(id)).map(|t| format!("Over “{}”", t.title));
        assert!(task.is_some());
        say(&mut m);
        assert_eq!(slip(&m).about, task);
        let mut m = Model::default();
        say(&mut m);
        assert_eq!(slip(&m).about, None);
    }

    #[test]
    fn one_ask_waits_at_a_time_and_a_local_one_keeps_it() {
        let mut m = with_task();
        assert!(dispatched(&submit(&mut m, "fix it"), "fix it"));
        // A second while it waits: no router, the first still waited for.
        assert_eq!(submit(&mut m, "fix it now"), []);
        assert_eq!(said(&m), Some(STILL_ASKING));
        // Done here: the first still waited for too.
        assert!(!submit(&mut m, "tile slack and zoom").is_empty());
        assert_eq!(said(&m), Some("Tiled Slack and Zoom"));
        let filed = r#"{"do":"new_task","title":"Fix it","text":"fix it"}"#;
        assert_eq!(routed(&mut m, 1, filed), [Effect::AskFile { line: "Fix it\nfix it".into(), ask: None, route: 1 }]);
        // Answered, the next goes to a router of its own.
        assert!(dispatched(&submit(&mut m, "fix it now"), "fix it now"));
    }

    #[test]
    fn only_the_shell_answers_an_ask() {
        let m = with_task();
        let answer = Action::AskBarRouted { id: 1, answer: Ok(String::new()) };
        assert_eq!(m.refusal(&answer, Origin::Socket), Some(SHELLS_ALONE));
        assert_eq!(m.refusal(&answer, Origin::System), None);
        assert_eq!(m.refusal(&Action::AskBarConfirm, Origin::Socket), Some(USERS_ALONE));
        assert_eq!(m.refusal(&Action::AskBarKey { enter: true, chord: false }, Origin::Socket), Some(USERS_ALONE));
    }

    fn key(m: &mut Model, enter: bool) -> Vec<Effect> {
        m.update(Action::AskBarKey { enter, chord: false }.sent_by(Origin::User))
    }

    fn keys(m: &Model) -> (bool, bool) {
        let keys = m.ask_keys();
        (keys.escape, keys.enter)
    }

    fn tick(m: &mut Model, now: u64) {
        m.update(Action::Tick { now }.sent_by(Origin::System));
    }

    /// ⌘⌘ with `words` heard: Ask listening hands-free.
    fn listening(words: &str) -> Model {
        let mut m = with_task();
        m.update(Action::AskBarLater.sent_by(Origin::User));
        m.update(Action::SayToggle { id: "d1".into(), at: 0, unseen: false }.sent_by(Origin::User));
        let heard = Action::DictateHeard { id: "d1".into(), settled: words.into(), volatile: String::new() };
        m.update(heard.sent_by(Origin::System));
        m
    }

    fn mic_closed(m: &mut Model) -> Vec<Effect> {
        m.update(Action::DictateClosed { id: "d1".into() }.sent_by(Origin::System))
    }

    #[test]
    fn the_panel_takes_esc_and_enter_only_while_it_has_something_to_answer() {
        let mut m = listening("what is next?");
        assert_eq!(keys(&m), (true, true), "listening");
        // ↵ asks the words heard.
        key(&mut m, true);
        assert_eq!(keys(&m), (true, false), "closing");
        assert!(matches!(&mic_closed(&mut m)[..], [Effect::AskDispatch { words, .. }] if words == "what is next?"));
        // Waiting: Esc cancels it; ↵ is not the card's.
        assert_eq!(keys(&m), (true, false), "waiting");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        // ↵ only once it has shown: one typed just as it lands sends nothing.
        assert_eq!(keys(&m), (true, false), "a proposal, just landed");
        tick(&mut m, 1_000);
        tick(&mut m, 1_000 + ARM_MS);
        assert_eq!(keys(&m), (true, true), "a proposal");
        assert!(!key(&mut m, true).is_empty(), "↵ sends it");
        assert_eq!(said(&m), Some("Sent to Rebase it"));
        // A receipt: Esc closes it; ↵ reaches the app under it.
        assert_eq!(keys(&m), (true, false));
        assert_eq!(key(&mut m, true), []);
        assert!(m.ask_bar.is_some());
        key(&mut m, false);
        assert_eq!((m.ask_bar.is_none(), keys(&m)), (true, (false, false)), "closed");
    }

    #[test]
    fn the_panel_holds_the_keyboard_only_while_say_anything_listens() {
        let hold = |m: &Model| m.ask_keys().hold;
        let toggle = |m: &mut Model, at| {
            m.update(Action::SayToggle { id: "d2".into(), at, unseen: false }.sent_by(Origin::User));
        };
        // ↵ ends listening: the keyboard goes back while it asks.
        let mut m = listening("tell the rebase to hurry");
        assert!(hold(&m), "listening");
        key(&mut m, true);
        assert!(!hold(&m), "closing");
        mic_closed(&mut m);
        assert!(!hold(&m), "waiting");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        // A ↵ still held as the proposal lands sends nothing.
        assert_eq!(key(&mut m, true), []);
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()));
        tick(&mut m, 1_000);
        tick(&mut m, 1_000 + ARM_MS);
        let keys = m.ask_keys();
        assert!(keys.send && !keys.hold, "a proposal: ⌘↵ from another app, no keyboard held");
        // ⌘⌘ listens anew and holds it; ⌘⌘ again stops and sends.
        toggle(&mut m, 5_000);
        assert!(hold(&m));
        toggle(&mut m, 5_000 + crate::dictation::AGAIN_MS);
        assert!(!hold(&m));
        // Esc cancels, Ask closed.
        let mut m = listening("open slack");
        key(&mut m, false);
        assert!(!hold(&m) && m.ask_bar.is_none());
        // ↵ with nothing heard closes it.
        let mut m = listening("");
        key(&mut m, true);
        mic_closed(&mut m);
        assert!(!hold(&m) && m.ask_bar.is_none());
        // The mic failed.
        let mut m = listening("open slack");
        let failed = Action::DictateEnded { id: "d1".into(), why: crate::dictation::Ended::Failed };
        m.update(failed.sent_by(Origin::System));
        assert!(!hold(&m));
        // The curtain drawn, or the dictation command card taking over: never.
        let mut m = listening("open slack");
        m.update(Action::CurtainDraw { now: 2_000, seed: 7 }.sent_by(Origin::User));
        assert!(!hold(&m));
        let mut m = listening("open slack");
        let stage = crate::dictation::Stage::Ask;
        m.dictate_card = Some(crate::dictation::Card { id: 0, pane: 1, words: "ls".into(), stage });
        assert!(!hold(&m));
    }

    #[test]
    fn esc_drops_what_the_panel_holds_and_closes_it() {
        // Listening: nothing is asked.
        let mut m = listening("open slack");
        key(&mut m, false);
        assert_eq!(m.ask_bar, None);
        assert_eq!(mic_closed(&mut m), []);
        // Waiting: cancelled, no task of it; its answer, late, does nothing.
        let mut m = listening("what is next?");
        key(&mut m, true);
        mic_closed(&mut m);
        key(&mut m, false);
        assert_eq!((m.ask_bar.is_none(), m.dispatches.len()), (true, 0));
        let words = r#"{"do":"new_task","title":"What is next","text":"what is next?"}"#;
        assert_eq!((routed(&mut m, 1, words), m.ask_bar.is_none()), (vec![], true));
        // A proposal: dropped, nothing sent.
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        assert_eq!(key(&mut m, false), []);
        assert_eq!(m.ask_bar, None);
    }

    /// A receipt on show, first seen at 1 s: the user's message sent.
    fn receipt() -> Model {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        m.update(Action::AskBarConfirm.sent_by(Origin::User));
        tick(&mut m, 1_000);
        m
    }

    fn hover(m: &mut Model, over: bool) {
        m.update(Action::AskBarHover { over }.sent_by(Origin::User));
    }

    #[test]
    fn a_receipt_closes_by_itself_saying_when_and_an_answer_stays() {
        let mut m = receipt();
        let life = |left| Some(Life { left, of: 4, paused: false, keeps: false });
        assert_eq!((m.ask_life(), m.ask_bar_due()), (life(4), Some(2_000)));
        tick(&mut m, 2_000);
        assert_eq!((m.ask_life(), m.ask_bar_due()), (life(3), Some(3_000)));
        tick(&mut m, 1_000 + RECEIPT_MS - 1);
        assert_eq!((m.ask_life(), m.ask_bar_due()), (life(1), Some(1_000 + RECEIPT_MS)));
        tick(&mut m, 1_000 + RECEIPT_MS);
        assert_eq!(m.ask_bar, None);
        // An answer, a question back, a failure: until the user closes it.
        let answers = [
            Ok(r#"{"do":"reply","task":null,"text":"Rebase it waits."}"#.to_string()),
            Ok(r#"{"do":"none","why":"unsure"}"#.to_string()),
            Err("it took too long".to_string()),
        ];
        for (n, answer) in answers.into_iter().enumerate() {
            submit_open(&mut m, "what is next?");
            // Waiting: never closed by time; due each whole second, for the card's count.
            assert!(m.ask_bar_due().is_some() && m.ask_life().is_none());
            m.update(Action::AskBarRouted { id: 2 + n as u64, answer }.sent_by(Origin::System));
            tick(&mut m, 1_000_000 * (n as u64 + 1));
            assert!(said(&m).is_some());
            assert_eq!((m.ask_life(), m.ask_bar_due()), (None, None));
            m.update(Action::AskBarClose.sent_by(Origin::User));
        }
    }

    #[test]
    fn the_pointer_over_the_card_stops_its_time() {
        let mut m = receipt();
        tick(&mut m, 2_500);
        hover(&mut m, true);
        tick(&mut m, 60_000);
        assert_eq!(m.ask_life(), Some(Life { left: 3, of: 4, paused: true, keeps: false }));
        assert_eq!(m.ask_bar_due(), None);
        // Left: what was left of it goes on.
        hover(&mut m, false);
        tick(&mut m, 62_499);
        assert!(m.ask_bar.is_some());
        tick(&mut m, 62_500);
        assert_eq!(m.ask_bar, None);
        // Over it before its first tick: whole once left.
        let mut m = with_task();
        submit(&mut m, "tile slack and zoom");
        hover(&mut m, true);
        tick(&mut m, 90_000);
        hover(&mut m, false);
        tick(&mut m, 90_000);
        assert_eq!(m.ask_life().map(|life| life.left), Some(4));
        // Only the user's pointer.
        assert_eq!(m.refusal(&Action::AskBarHover { over: true }, Origin::Socket), Some(USERS_ALONE));
    }

    #[test]
    fn a_proposal_unanswered_waits_in_a_task_that_needs_you() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        tick(&mut m, 100_000);
        assert_eq!(m.ask_bar_due(), Some(100_000 + ARM_MS));
        tick(&mut m, 100_000 + ARM_MS);
        assert_eq!(m.ask_life(), Some(Life { left: 30, of: 30, paused: false, keeps: true }));
        tick(&mut m, 100_000 + PROPOSAL_MS - 1);
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()));
        let kept = m.update(Action::Tick { now: 100_000 + PROPOSAL_MS }.sent_by(Origin::System));
        let told = Effect::Told { text: "Ask's proposal waits in “tell the rebase to hurry”: ⌘J".into() };
        assert!(kept.contains(&told), "{kept:?}");
        assert_eq!((m.ask_bar.is_none(), m.ask_keys()), (true, AskKeys::default()));
        assert_eq!(state(&m, 2), Some((State::NeedsYou, true)));
        assert_eq!(m.ask_preamble(2).unwrap().proposal.as_deref(), Some("Send to Rebase it: “hurry up”"));
        // Sent from there, once.
        let sent = m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        assert!(sent.contains(&Effect::Told { text: "Sent to Rebase it".into() }), "{sent:?}");
        assert_eq!(state(&m, 2), Some((State::Done, true)));
    }

    #[test]
    fn option_esc_closes_the_card_from_any_app_at_every_step() {
        let chord = |m: &mut Model| m.update(Action::AskBarKey { enter: false, chord: true }.sent_by(Origin::User));
        let mut m = listening("what is next?");
        chord(&mut m);
        assert!(m.dictation.as_ref().is_none_or(|on| !on.keep), "its words dropped");
        let mut m = listening("what is next?");
        key(&mut m, true);
        mic_closed(&mut m);
        assert!(m.ask_keys().dismiss, "waiting");
        chord(&mut m);
        assert_eq!((m.ask_bar.is_none(), m.dispatches.len()), (true, 0));
        let mut m = receipt();
        chord(&mut m);
        assert_eq!((m.ask_bar.is_none(), m.ask_keys()), (true, AskKeys::default()));
        // A proposal: dropped, kept nowhere.
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        assert_eq!(chord(&mut m), []);
        assert_eq!((m.ask_bar.is_none(), m.dispatches.len()), (true, 0));
        // Under the curtain it takes none.
        let mut m = receipt();
        m.update(Action::CurtainDraw { now: 2_000, seed: 7 }.sent_by(Origin::User));
        assert!(!m.ask_keys().dismiss);
    }

    #[test]
    fn from_another_app_only_cmd_enter_sends_and_only_once_the_proposal_has_shown() {
        let chord = |m: &mut Model| m.update(Action::AskBarKey { enter: true, chord: true }.sent_by(Origin::User));
        let mut m = with_task();
        tick(&mut m, 1_000);
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        // A ⌘↵ already on its way sends nothing.
        assert!(!m.ask_keys().send);
        assert_eq!(chord(&mut m), []);
        assert_eq!(m.ask_bar_due(), Some(0));
        tick(&mut m, 1_100);
        assert_eq!(m.ask_bar_due(), Some(1_100 + ARM_MS));
        tick(&mut m, 1_100 + ARM_MS - 1);
        assert_eq!(chord(&mut m), []);
        tick(&mut m, 1_100 + ARM_MS);
        assert!(m.ask_keys().send);
        assert_eq!(m.ask_bar_due(), Some(2_100), "its next second");
        // Under the curtain no key reaches it.
        m.update(Action::CurtainDraw { now: 2_000, seed: 7 }.sent_by(Origin::User));
        assert_eq!(m.ask_keys(), AskKeys::default());
        assert_eq!(chord(&mut m), []);
        m.curtain = None;
        // Nor while other dictation, or its command card, has the keys.
        m.dictation = Some(crate::dictation::On::new("d3".into(), Target::Compose, Press::HandsFree, 2_100));
        assert_eq!(m.ask_keys(), AskKeys::default());
        m.dictation = None;
        let stage = crate::dictation::Stage::Ask;
        m.dictate_card = Some(crate::dictation::Card { id: 0, pane: 1, words: "ls".into(), stage });
        assert_eq!(m.ask_keys(), AskKeys::default());
        m.dictate_card = None;
        assert!(!chord(&mut m).is_empty(), "⌘↵ sends it");
        assert_eq!(said(&m), Some("Sent to Rebase it"));
    }

    #[test]
    fn cmd_cmd_listens_at_once_in_place_of_what_the_panel_shows_and_nothing_heard_closes_it() {
        let toggle =
            |m: &mut Model| m.update(Action::SayToggle { id: "d2".into(), at: 0, unseen: false }.sent_by(Origin::User));
        let listens = |m: &Model| m.dictation.as_ref().is_some_and(|on| on.target == Target::Ask);
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        let effects = toggle(&mut m);
        let kept = Effect::Told { text: "Ask's proposal waits in “tell the rebase to hurry”: ⌘J".into() };
        assert!(effects.contains(&kept), "{effects:?}");
        assert!(listens(&m) && m.ask_bar.as_ref().is_some_and(AskBar::empty));
        assert_eq!(state(&m, 2), Some((State::NeedsYou, true)));
        // A wait: it goes on in a task of its own, a notice saying where; its answer lands there.
        let mut m = with_task();
        submit(&mut m, "what is next?");
        let notice = Effect::Told { text: "Still asking: the answer goes to its task, “what is next?”".into() };
        assert!(toggle(&mut m).contains(&notice));
        assert!(listens(&m) && m.ask_bar.as_ref().is_some_and(|bar| !bar.waiting()));
        let filed = routed(&mut m, 1, r#"{"do":"new_task","title":"What is next","text":"what is next?"}"#);
        assert!(
            filed.contains(&Effect::AskFile { line: "What is next\nwhat is next?".into(), ask: Some(2), route: 1 }),
            "{filed:?}"
        );
        // Nothing heard: the empty panel goes with the mic.
        let mut m = listening("");
        key(&mut m, true);
        mic_closed(&mut m);
        assert_eq!(m.ask_bar, None);
    }

    #[test]
    fn the_card_shows_each_step_of_an_ask() {
        let mut m = listening("tell the rebase to hurry");
        tick(&mut m, 10_000);
        assert_eq!(m.ask_step(), Some(Step::Listening));
        key(&mut m, true);
        mic_closed(&mut m);
        let words = "tell the rebase to hurry";
        assert_eq!(m.ask_step(), Some(Step::Asking { words, secs: 0, said: None }));
        // Seconds counted, the next one due.
        tick(&mut m, 12_500);
        assert_eq!(m.ask_step(), Some(Step::Asking { words, secs: 2, said: None }));
        assert_eq!(m.ask_bar_due(), Some(13_000));
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        let decision = &Decision::Message { task: 1, text: "hurry up".into() };
        assert_eq!(m.ask_step(), Some(Step::Proposal { words: Some(words), decision }));
        m.update(Action::AskBarConfirm.sent_by(Origin::User));
        assert_eq!(m.ask_step(), Some(Step::Outcome { words: Some(words), said: "Sent to Rebase it", here: false }));
        // A local match: done here.
        submit(&mut m, "tile slack and zoom");
        let said = "Tiled Slack and Zoom";
        assert_eq!(m.ask_step(), Some(Step::Outcome { words: Some("tile slack and zoom"), said, here: true }));
        // Empty, or closed: nothing.
        m.update(Action::AskBarOpen.sent_by(Origin::User));
        assert_eq!(m.ask_step(), None);
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(m.ask_step(), None);
    }

    #[test]
    fn the_slip_shows_each_step_its_trust_the_held_words_and_the_outcome() {
        let mut m = listening("tell the rebase");
        let heard = Action::DictateHeard { id: "d1".into(), settled: String::new(), volatile: "to h".into() };
        m.update(heard.sent_by(Origin::System));
        tick(&mut m, 10_000);
        let slip = m.ask_slip().unwrap();
        assert_eq!((slip.step, slip.status.as_str()), ("listening", "Listening"));
        assert_eq!((slip.heard.as_str(), slip.guess.as_str()), ("tell the rebase", "to h"));
        key(&mut m, true);
        mic_closed(&mut m);
        tick(&mut m, 12_500);
        let slip = m.ask_slip().unwrap();
        assert_eq!(
            (slip.step, slip.time.as_str(), slip.line.as_deref()),
            ("asking", "2 s", Some("Asking the dispatcher…"))
        );
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        let slip = m.ask_slip().unwrap();
        assert_eq!((slip.step, slip.id, slip.held.as_deref()), ("held", 1, Some("hurry up")));
        assert_eq!(slip.life.map(|life| (life.left, life.keeps)), Some((30, true)));
        let will = &slip.wills[0];
        assert_eq!((will.trust, will.state, will.words.as_str()), (Some(Trust::Held), "held", "Message Rebase it"));
        // Sent by the user's ↵: the dispatcher's words, now Send, and the outcome.
        tick(&mut m, 13_000);
        tick(&mut m, 13_000 + ARM_MS);
        key(&mut m, true);
        let slip = m.ask_slip().unwrap();
        assert_eq!(
            (slip.step, slip.status.as_str(), slip.outcome.as_deref()),
            ("done", "Done", Some("Sent to Rebase it"))
        );
        let will = &slip.wills[0];
        assert_eq!((will.trust, will.code.as_str()), (Some(Trust::Send), "the dispatcher's words · you sent them"));
        assert_eq!(slip.held, None);
        // A local match: done here, no dispatcher, no outcome's seal.
        submit(&mut m, "tile slack and zoom");
        let slip = m.ask_slip().unwrap();
        assert_eq!((slip.step, slip.status.as_str(), slip.outcome), ("done", "Done here", None));
        assert_eq!(
            slip.here.map(|here| (here.words, here.trust)),
            Some(("Tiled Slack and Zoom".into(), Some(Trust::Arrange)))
        );
        // The dispatcher failed: not done.
        submit(&mut m, "what now");
        m.update(Action::AskBarRouted { id: 2, answer: Err("timed out".into()) }.sent_by(Origin::System));
        let slip = m.ask_slip().unwrap();
        assert_eq!((slip.step, slip.outcome.as_deref()), ("failed", Some("The dispatcher: timed out")));
        // A filing on its way, an answer or a question back: not done, no seal.
        submit(&mut m, "fix the flaky test");
        routed(&mut m, 3, r#"{"do":"new_task","title":"Fix the flaky test","text":"fix the flaky test"}"#);
        assert_eq!(m.ask_slip().map(|s| (s.step, s.status)), Some(("sent", "Starting".into())));
        submit(&mut m, "what waits");
        routed(&mut m, 4, r#"{"do":"reply","task":1,"text":"Rebase it waits on you."}"#);
        assert_eq!(m.ask_slip().map(|s| (s.step, s.status)), Some(("answer", "Answer".into())));
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(m.ask_slip(), None);
    }

    #[test]
    fn a_slips_send_or_drop_answers_only_the_proposal_it_drew_once_armed() {
        let answer = |m: &mut Model, ask, send| m.update(Action::AskBarAnswer { ask, send }.sent_by(Origin::User));
        let mut m = with_task();
        tick(&mut m, 1_000);
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        tick(&mut m, 1_100);
        // A click on its way as it appeared sends nothing; nor one of another ask's.
        assert_eq!(answer(&mut m, 1, true), []);
        tick(&mut m, 1_100 + ARM_MS);
        assert_eq!(answer(&mut m, 2, true), []);
        assert_eq!(answer(&mut m, 2, false), []);
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()));
        // Only the user's.
        let refused = m.update(Action::AskBarAnswer { ask: 1, send: true }.sent_by(Origin::Socket));
        assert!(refused.iter().all(|e| !matches!(e, Effect::AgentSend { .. })));
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()));
        // Under the curtain: nothing.
        m.update(Action::CurtainDraw { now: 1_700, seed: 7 }.sent_by(Origin::User));
        assert_eq!(answer(&mut m, 1, true), []);
        m.curtain = None;
        assert!(!answer(&mut m, 1, true).is_empty(), "sent");
        assert_eq!(said(&m), Some("Sent to Rebase it"));
        // Drop: closed, nothing sent.
        submit(&mut m, "tell the rebase to stop");
        routed(&mut m, 2, r#"{"do":"message","task":1,"text":"stop"}"#);
        answer(&mut m, 2, false);
        assert_eq!(m.ask_bar, None);
    }

    #[test]
    fn opening_ask_warms_the_router() {
        let mut m = model();
        assert_eq!(m.update(Action::AskBarOpen.sent_by(Origin::User)), [Effect::AskWarm]);
    }

    fn state(m: &Model, id: TaskId) -> Option<(State, bool)> {
        m.tasks.get(id).map(|task| (task.state, task.dispatched))
    }

    #[test]
    fn an_ask_closed_while_it_waits_goes_on_in_a_task_its_proposal_sent_only_from_there() {
        let mut m = with_task();
        tick(&mut m, 1_000);
        submit(&mut m, "tell the rebase to hurry");
        let moved = m.update(Action::AskBarLater.sent_by(Origin::User));
        let notice =
            Effect::Told { text: "Still asking: the answer goes to its task, “tell the rebase to hurry”".into() };
        assert!(moved.contains(&notice), "{moved:?}");
        assert_eq!((m.ask_bar.is_none(), state(&m, 2)), (true, Some((State::Running, true))));
        let preamble = m.ask_preamble(2).unwrap();
        assert_eq!((preamble.words.as_str(), preamble.waiting), ("tell the rebase to hurry", true));
        tick(&mut m, 2_500);
        assert_eq!(m.ask_preamble(2).unwrap().asking, "Asking the dispatcher… 1s");
        assert_eq!(m.ask_bar_due(), Some(3_000));
        // The router's words: a proposal in the task, which needs you; nothing sent.
        let proposed = routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        assert_eq!(proposed, [Effect::Told { text: "Ask's proposal waits in “tell the rebase to hurry”: ⌘J".into() }]);
        assert_eq!(state(&m, 2), Some((State::NeedsYou, true)));
        let preamble = m.ask_preamble(2).unwrap();
        assert_eq!(preamble.proposal.as_deref(), Some("Send to Rebase it: “hurry up”"));
        assert_eq!((preamble.waiting, preamble.asking.as_str()), (false, "The dispatcher answered in 1.5 s"));
        // ⌘J goes there; a client's Send is refused.
        m.update(Action::TaskGo { id: None }.sent_by(Origin::User));
        assert_eq!(m.talk.as_ref().map(|talk| talk.task.clone()), Some(Subject::Task(2)));
        let send = Action::AskTaskAnswer { task: 2, send: true };
        assert_eq!(m.refusal(&send, Origin::Socket), Some(USERS_ALONE));
        assert_eq!(m.update(send.clone().sent_by(Origin::Socket)), []);
        // The user's Send: carried out, the task done under Dispatcher, the conversation goes over.
        let sent = m.update(send.clone().sent_by(Origin::User));
        assert!(sent.contains(&Effect::Told { text: "Sent to Rebase it".into() }), "{sent:?}");
        let preamble = m.ask_preamble(2).unwrap();
        assert_eq!(
            (preamble.outcome.as_deref(), preamble.target),
            (Some("Sent to Rebase it"), Some((1, "Rebase it".into())))
        );
        assert_eq!(state(&m, 2), Some((State::Done, true)));
        assert_eq!(m.talk.as_ref().map(|talk| talk.task.clone()), Some(Subject::Task(1)));
        // Sent once: again, or a late answer, does nothing.
        assert_eq!(m.update(send.sent_by(Origin::User)), []);
        assert_eq!(routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#), []);
    }

    #[test]
    fn a_moved_asks_proposal_dropped_its_own_words_filed_and_its_task_gone_takes_nothing() {
        let mut m = with_task();
        let close = |m: &mut Model| m.update(Action::AskBarLater.sent_by(Origin::User));
        submit(&mut m, "tell the rebase to hurry");
        close(&mut m);
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        assert_eq!(m.update(Action::AskTaskAnswer { task: 2, send: false }.sent_by(Origin::User)), []);
        let preamble = m.ask_preamble(2).unwrap();
        assert_eq!((preamble.outcome.as_deref(), preamble.proposal), (Some("Dropped: nothing sent"), None));
        assert_eq!(state(&m, 2), Some((State::Done, true)));
        // The user's own words: filed at once, the new task named in the preamble once filed.
        submit_open(&mut m, "fix it");
        close(&mut m);
        let filed = routed(&mut m, 2, r#"{"do":"new_task","title":"Fix it","text":"fix it"}"#);
        assert!(
            filed.contains(&Effect::AskFile { line: "Fix it\nfix it".into(), ask: Some(3), route: 1 }),
            "{filed:?}"
        );
        let new = Action::AskTaskFiled { ask: 3, task: 1 };
        assert_eq!(m.refusal(&new, Origin::Socket), Some(SHELLS_ALONE));
        m.update(new.sent_by(Origin::System));
        assert_eq!(m.ask_preamble(3).unwrap().target, Some((1, "Rebase it".into())));
        // A failure: said, and the task needs you.
        submit_open(&mut m, "what is next?");
        close(&mut m);
        let failed = Action::AskBarRouted { id: 3, answer: Err("it took too long".into()) };
        assert_eq!(
            m.update(failed.sent_by(Origin::System)),
            [Effect::Told { text: "The dispatcher: it took too long".into() }]
        );
        assert_eq!(state(&m, 4), Some((State::NeedsYou, true)));
        // Its task gone meanwhile: the answer lands nowhere, does nothing.
        submit_open(&mut m, "tell the rebase to hurry");
        close(&mut m);
        m.tasks.list.retain(|task| task.id != 5);
        assert_eq!(routed(&mut m, 4, r#"{"do":"message","task":1,"text":"tell the rebase to hurry"}"#), []);
        assert!(m.ask_preamble(5).is_none());
    }

    #[test]
    fn a_dispatchers_task_left_running_with_no_ask_is_done() {
        let mut m = with_task();
        submit(&mut m, "what is next?");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        // As after a restart: the task kept, its ask not.
        m.dispatches.clear();
        tick(&mut m, 5_000);
        assert_eq!(state(&m, 2), Some((State::Done, true)));
    }

    #[test]
    fn a_moved_ask_is_no_target_its_refusal_needs_you_and_a_restart_ends_its_proposal() {
        let mut m = with_task();
        let close = |m: &mut Model| m.update(Action::AskBarLater.sent_by(Origin::User));
        submit(&mut m, "what is next?");
        close(&mut m);
        // Its own task is no candidate, and a message to it is refused: the refusal needs you.
        submit_open(&mut m, "tell it to hurry");
        assert!(!m.remote_say_input("x", &m.ask_context(), USER, &|s: &str| s.to_string()).contains(r#""id":2"#));
        close(&mut m);
        routed(&mut m, 2, r#"{"do":"message","task":2,"text":"hurry"}"#);
        assert_eq!(state(&m, 3), Some((State::NeedsYou, true)));
        // An answer that comes by itself moves no conversation; the user's Send does.
        m.update(Action::TaskTalk { id: 2 }.sent_by(Origin::User));
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"what is next?"}"#);
        assert_eq!(m.talk.as_ref().map(|talk| talk.task.clone()), Some(Subject::Task(2)));
        // After a restart a proposal's task, its record gone, is an open one: never done unasked.
        submit_open(&mut m, "tell the rebase to hurry");
        close(&mut m);
        routed(&mut m, 3, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        assert_eq!(state(&m, 4), Some((State::NeedsYou, true)));
        m.dispatches.clear();
        tick(&mut m, 5_000);
        assert_eq!(state(&m, 4), Some((State::Triaged, false)));
    }

    #[test]
    fn trust_is_the_cores_rule_on_what_a_decision_does() {
        let message = Decision::Message { task: 1, text: "hi".into() };
        assert_eq!(Trust::of(&message), Some(Trust::Send));
        assert_eq!(Trust::of(&Decision::Snooze { task: 1, minutes: 60 }), Some(Trust::Arrange));
        assert_eq!(Trust::of(&Decision::Reply { task: None, text: "x".into() }), None);
    }

    #[test]
    fn a_moved_asks_own_words_open_its_targets_preamble_which_folds_once_left() {
        let mut m = with_task();
        m.update(Action::TaskTalk { id: 1 }.sent_by(Origin::User));
        m.update(Action::AskBarOpen.sent_by(Origin::User));
        submit(&mut m, "hurry up");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        assert!(m.dispatched(1).is_none(), "nothing went on in it yet");
        tick(&mut m, 1_800);
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        let pre = m.dispatched(1).unwrap();
        assert_eq!((pre.state, pre.open, pre.heard.as_str(), pre.time.as_str()), ("done", true, "hurry up", "1.8 s"));
        assert_eq!((pre.outcome.as_deref(), pre.held, pre.task), (Some("Sent to Rebase it"), None, 2));
        let line = &pre.wills[0];
        assert_eq!((line.words.as_str(), line.code.as_str()), ("Message Rebase it", "your words, as said"));
        assert_eq!((line.trust, line.state, line.icon), (Some(Trust::Send), "ok", "you"));
        assert_eq!(pre.fold, ["Done as you said".to_string(), "1.8 s".into(), "“hurry up”".into()]);
        assert!(m.dispatch_note(1).is_none());
        // Left, it folds; the user's click opens it again, and only the user's.
        m.update(Action::TaskTalk { id: 2 }.sent_by(Origin::User));
        assert!(!m.dispatched(1).unwrap().open);
        let fold = Action::AskPreFold { ask: 1 };
        assert_eq!(m.refusal(&fold, Origin::Socket), Some(USERS_ALONE));
        m.update(fold.clone().sent_by(Origin::User));
        assert!(m.dispatched(1).unwrap().open);
        m.update(fold.sent_by(Origin::User));
        assert!(!m.dispatched(1).unwrap().open);
    }

    #[test]
    fn a_send_from_the_asks_own_task_opens_its_slip_in_the_task_it_went_on_in() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        m.update(Action::TaskTalk { id: 2 }.sent_by(Origin::User));
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        assert_eq!(m.talk.as_ref().map(|talk| talk.task.clone()), Some(Subject::Task(1)));
        // Ended as the conversation went over: never shown ended, so open.
        assert_eq!(m.dispatched(1).map(|pre| (pre.state, pre.open)), Some(("done", true)));
    }

    #[test]
    fn a_refused_send_says_so_in_its_slip_and_a_dismissed_proposal_shows_none() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        // Its own task dismissed: its Send is gone, so is its slip.
        m.tasks.dismiss(2);
        assert!(m.dispatched(1).is_none());
        m.tasks.undo();
        assert!(m.dispatched(1).is_some());
        // Its target done meanwhile: Send is refused, and the slip stays, saying so.
        m.tasks.set_state(1, State::Done);
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        let pre = m.dispatched(1).unwrap();
        assert_eq!((pre.state, pre.status.as_str(), pre.held), ("failed", "Not done", None));
    }

    #[test]
    fn a_held_proposal_shows_open_with_its_words_then_says_whose_they_were() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        let pre = m.dispatched(1).unwrap();
        assert_eq!((pre.state, pre.open, pre.held.as_deref()), ("held", true, Some("hurry up")));
        assert_eq!((pre.wills[0].trust, pre.wills[0].state), (Some(Trust::Held), "held"));
        assert_eq!(pre.wills[0].code, "the dispatcher's words");
        // Held, it cannot fold: its words are the point.
        m.update(Action::AskPreFold { ask: 1 }.sent_by(Origin::User));
        assert!(m.dispatched(1).unwrap().open);
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        let pre = m.dispatched(1).unwrap();
        assert_eq!((pre.state, pre.held, pre.wills[0].trust), ("done", None, Some(Trust::Send)));
        assert_eq!(
            (pre.wills[0].code.as_str(), pre.wills[0].icon),
            ("the dispatcher's words · you sent them", "agent")
        );
        // Dropped: said so, its line gone dim, still Held.
        submit_open(&mut m, "tell it to stop");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 2, r#"{"do":"message","task":1,"text":"stop"}"#);
        m.update(Action::AskTaskAnswer { task: 3, send: false }.sent_by(Origin::User));
        let pre = m.dispatched(1).unwrap();
        assert_eq!((pre.id, pre.state, pre.outcome.as_deref()), (2, "dropped", Some("Dropped: nothing sent")));
        assert_eq!((pre.wills[0].trust, pre.wills[0].state), (Some(Trust::Held), "gone"));
    }

    #[test]
    fn a_moved_asks_snooze_leaves_one_line_with_undo_and_redo() {
        let mut m = with_task();
        submit(&mut m, "snooze the rebase");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 1, r#"{"do":"snooze","task":1,"minutes":60}"#);
        // Held: the slip, open, with its words.
        assert_eq!(m.dispatched(1).unwrap().held.as_deref(), Some("snooze for 1 hour"));
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        let until = m.tasks.get(1).and_then(crate::tasks::Task::snoozed_until);
        assert_eq!(until, Some(3_600_000));
        // Arranged only: no preamble, one line with its Undo.
        assert!(m.dispatched(1).is_none());
        let note = m.dispatch_note(1).unwrap();
        assert_eq!((note.text.as_str(), note.undo), ("Snoozed Rebase it · you said “snooze the rebase”", Some("Undo")));
        let (undo, redo) = (Action::AskUndo { ask: 1, redo: false }, Action::AskUndo { ask: 1, redo: true });
        assert_eq!(m.update(undo.clone().sent_by(Origin::Socket)), []);
        // A Redo not offered does nothing.
        m.update(redo.clone().sent_by(Origin::User));
        assert!(m.tasks.get(1).and_then(crate::tasks::Task::snoozed_until).is_some());
        m.update(undo.clone().sent_by(Origin::User));
        assert_eq!(m.tasks.get(1).and_then(crate::tasks::Task::snoozed_until), None);
        assert_eq!(
            m.dispatch_note(1).map(|note| (note.text, note.undo)),
            Some(("Snooze undone · you said “snooze the rebase”".into(), Some("Redo")))
        );
        tick(&mut m, 10_000);
        // A second Undo, sent before Redo was drawn, does not redo.
        m.update(undo.clone().sent_by(Origin::User));
        assert_eq!(m.tasks.get(1).and_then(crate::tasks::Task::snoozed_until), None);
        m.update(redo.clone().sent_by(Origin::User));
        assert_eq!(m.tasks.get(1).and_then(crate::tasks::Task::snoozed_until), Some(3_610_000));
        // Snoozed again by the user since, even back to the same time: not this snooze, no Undo again.
        m.tasks.snooze(1, 99_000_000);
        tick(&mut m, 1_000);
        m.tasks.snooze(1, 3_610_000);
        tick(&mut m, 1_000);
        assert_eq!(m.dispatch_note(1).unwrap().undo, None);
        m.update(undo.sent_by(Origin::User));
        assert_eq!(m.tasks.get(1).and_then(crate::tasks::Task::snoozed_until), Some(3_610_000));
    }

    #[test]
    fn esc_moves_a_waiting_ask_only_while_no_terminal_has_the_keys() {
        let mut m = with_task();
        submit(&mut m, "what is next?");
        assert!(m.ask_keys().escape);
        let open = Action::Open { kind: crate::model::Kind::Terminal, axis: crate::layout::Axis::Right, beside: None };
        m.update(open.sent_by(Origin::User));
        assert!(m.focused.and_then(|id| m.pane(id)).is_some_and(|p| p.kind == crate::model::Kind::Terminal));
        assert!(!m.ask_keys().escape);
    }

    fn submit_open(m: &mut Model, text: &str) -> Vec<Effect> {
        m.update(Action::AskBarOpen.sent_by(Origin::User));
        submit(m, text)
    }

    #[test]
    fn known_words_move_windows_at_once_even_the_one_the_user_is_in() {
        let mut m = model();
        let effects = submit(&mut m, "tile slack and zoom");
        assert!(matches!(&effects[..], [Effect::MoveWindows { moves, .. }] if moves.len() == 2), "{effects:?}");
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Tiled Slack and Zoom"));
        assert!(matches!(&submit(&mut m, "undo")[..], [Effect::MoveWindows { .. }]));
        // The user's ask: the app comes to the front, not behind the window they are in.
        assert_eq!(submit(&mut m, "open slack"), [Effect::OpenApp { app: "slack".into(), front: true }]);
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Opened Slack"));
        // Nothing left to undo: it says so.
        assert_eq!(submit(&mut m, "undo"), []);
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Nothing to move"));
    }

    #[test]
    fn an_app_it_does_not_know_and_one_window_named_twice_are_the_dispatchers() {
        let mut m = model();
        let asked = "open the PR Sam sent";
        assert!(dispatched(&submit(&mut m, asked), asked));
        routed(&mut m, 1, "prose");
        assert!(dispatched(&submit(&mut m, "tile slack and slack"), "tile slack and slack"));
        // Installed and not running: known.
        m.installed.0.push(crate::settings::Installed { name: "Notes".into(), path: "/Applications/Notes.app".into() });
        assert_eq!(submit(&mut m, "open notes"), [Effect::OpenApp { app: "notes".into(), front: true }]);
        // Said by the app's own name, not the words typed.
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Opened Notes"));
        // Running with no window here: known by its bundle's name.
        m.installed.1.push("/Applications/Linear.app".into());
        assert_eq!(submit(&mut m, "open linear"), [Effect::OpenApp { app: "linear".into(), front: true }]);
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Opened Linear"));
    }

    #[test]
    fn clear_the_card_closes_the_panel_with_no_dispatcher() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        assert_eq!(submit(&mut m, "Clear the card."), []);
        assert_eq!(m.ask_bar, None);
        // While an ask waits: dropped with it, its answer finds no panel.
        submit_open(&mut m, "what is next?");
        assert_eq!(submit(&mut m, "never mind"), []);
        assert_eq!(routed(&mut m, 2, r#"{"do":"reply","task":null,"text":"Nothing."}"#), []);
        assert_eq!(m.ask_bar, None);
        // Not a whole phrase: the dispatcher's.
        submit_open(&mut m, "clear the flaky test");
        assert!(m.ask_bar.as_ref().is_some_and(AskBar::waiting));
    }

    #[test]
    fn the_rest_goes_to_the_dispatcher() {
        let mut m = model();
        let asked = "what did Sam ask me in Slack?";
        assert!(dispatched(&submit(&mut m, asked), asked));
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.asked.is_some() && bar.said.is_none()));
        // A window it names that is not there: the dispatcher's too.
        routed(&mut m, 1, "prose");
        assert!(dispatched(&submit(&mut m, "notes left"), "notes left"));
        assert_eq!(submit(&mut m, "  "), []);
    }

    #[test]
    fn only_the_user_asks() {
        let mut m = model();
        for action in [
            Action::AskBarOpen,
            Action::AskBarClose,
            Action::AskBarLater,
            Action::AskBarHover { over: true },
            Action::AskBarSubmit { text: "open slack".into() },
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(USERS_ALONE));
            assert_eq!(m.update(action.sent_by(Origin::Socket)), []);
        }
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(m.ask_bar, None);
    }
}
