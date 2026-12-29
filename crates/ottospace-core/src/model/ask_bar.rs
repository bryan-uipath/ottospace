//! Ask: the pop-up ⌥Space opens over any app, for quick asks. Words a local match
//! knows ("open Slack", "tile Slack and Zoom", "Zoom left", "undo") are done at once as the user's
//! own desktop actions; the rest go to the dispatcher (`Effect::AskDispatch`), whose decision is
//! checked by say's rule (`remote_say_decide`): the user's own words at once, the rest proposed.
//! Design: `docs/ai/desktop-tools.md`, "The front door: Ask".

use super::desktop::{self, Region, Window};
use super::remote::Grants;
use super::remote_say::{self, Context, Decision};
use super::{Action, Effect, Model, Origin};
use crate::ax::truncate;
use crate::dictation::{Press, Target, joined};
use crate::dispatch::{self, ANSWER_MOST, Did, Exact, GIVEN_MOST, Given, What};
use crate::talk::Subject;
use crate::tasks::{State, TaskId};
use crate::todo::Change;
use crate::transcript::clean;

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

/// How long a proposal waits on the card: then a message, new work, an idea or a to-do goes on in a
/// task that needs you (`ask_bar_keep`), and any other is dropped.
pub const PROPOSAL_MS: u64 = 30_000;
/// A proposal left while the user was in another app comes back with them for this long: then it is
/// only said.
pub const BACK_MS: u64 = 600_000;

/// How long the card still shows, as it says it: `closes in 3 s`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Life {
    /// Whole seconds left, of `of`.
    pub left: u64,
    pub of: u64,
    /// The pointer is over the card: the time stands still.
    pub paused: bool,
    /// It then moves to Needs you (a message or new work), else it closes.
    pub keeps: bool,
}

/// How long a receipt shows after one of its lines was opened to read.
pub const READ_MS: u64 = 120_000;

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
    /// Its machine is ottospace's offer, this Mac being busy; not the router's.
    pub(crate) offered: bool,
    /// When its time is up (`life_ms`), set by the first tick that sees it.
    pub(crate) until: Option<u64>,
    /// The pointer is over it: its time stands still, `left` ms of it to go.
    pub(crate) over: bool,
    pub(crate) left: Option<u64>,
    /// When its proposal first showed, set by the first tick that sees it: ↵ and ⌘↵ send it `ARM_MS` on.
    /// An answer: since when it is drawn where ↵ makes it a task (`AskBarDrawn`).
    pub(crate) shown: Option<u64>,
    /// The ask its proposal or outcome answers (`Asked::id`): the slip's Send and Drop name it.
    pub(crate) id: u64,
    /// What the ask came to, a line each on the card; none for a local match.
    pub(crate) ask: Option<dispatch::Asked>,
    /// The agent it goes to, if to one: the card's head.
    pub(crate) to: Option<String>,
    /// When it was asked (ms since 1970).
    pub(crate) at: u64,
    /// The user opened a line of it: a receipt then shows `READ_MS`, a proposal its time again.
    pub(crate) read: bool,
    /// The user typed or clicked elsewhere since it was asked: ↵ is that place's (`ask_makes`).
    pub(crate) elsewhere: bool,
    /// The tasks its question may mean (`Decision::Ask`).
    pub(crate) choices: Vec<TaskId>,
    /// What it made, once made: the card's Open.
    pub(crate) went: Option<Went>,
    /// What the user looked at as they asked: a pick or a task of its words is of that.
    pub(crate) context: Context,
    /// It came back with the user (`ask_front`): they may be typing, so ↵ and Esc are its only where free.
    pub(crate) returned: bool,
    /// The answer the user replies to, or the ask or proposal they add to (⌘⌘ on it): what they say next
    /// goes with it; Esc, or nothing heard, goes back to it.
    pub(crate) back: Option<Box<AskBar>>,
}

/// What the card offers after the dispatcher's answer, besides a reply (⌘⌘).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// The task it started or the idea it kept, shown; the card closes.
    Open,
    /// Its words made a task after all, no dispatcher: whatever it answered.
    Task,
    /// A proposal that moves its task to another machine: a yes, but on this Mac.
    Here,
    /// The to-do it added, taken back out of the note.
    Undo,
    /// Which task it meant (`Decision::Ask`): its words said again, that one looked at.
    Pick(TaskId),
}

/// What an ask made: a task filed (started or not), an idea's file, or a line of the to-do note.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Went {
    /// `detail`: where it works, as it was filed (`app · new worktree`); `started`: its agent starts.
    Task {
        task: TaskId,
        detail: Option<String>,
        started: bool,
    },
    Idea(String),
    /// `undo` takes it back out of the note.
    Todo {
        note: String,
        words: String,
        undo: Change,
    },
}

impl Went {
    /// What its card offers.
    fn offer(&self) -> &'static str {
        match self {
            Went::Todo { .. } => "undo",
            _ => "open",
        }
    }

    /// Where it is: `app · new worktree`.
    fn place(&self) -> Option<&str> {
        match self {
            Went::Idea(_) => Some("in your notes"),
            Went::Todo { words, .. } => Some(words),
            Went::Task { detail, .. } => detail.as_deref(),
        }
    }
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
        let words = self.ask.as_ref().is_some_and(|ask| ask.did.answers());
        words && self.asked.is_none() && self.proposal.is_none() && self.went.is_none() && self.heard.is_some()
    }

    /// Its proposal or answer has shown long enough to be answered (`ARM_MS`).
    fn armed(&self, now: u64) -> bool {
        self.shown.is_some_and(|at| at.saturating_add(ARM_MS) <= now)
    }

    /// The words it was asked and what it was asked with, while no answer of it is on show: more may be added.
    fn unanswered(&self) -> Option<(&str, &Context)> {
        let asked = self.asked.as_ref().map(|asked| (asked.words.as_str(), &asked.context));
        asked.or_else(|| self.proposal.as_ref().and(self.heard.as_deref()).map(|heard| (heard, &self.context)))
    }

    /// Nothing in it yet: opened, nothing asked, said or proposed.
    pub(super) fn empty(&self) -> bool {
        self.said.is_none() && self.proposal.is_none() && self.asked.is_none()
    }

    /// Its proposal outlives the card, in a task: a message, new work, an idea or a to-do. "Open Slack" is
    /// stale by then.
    fn keeps(&self) -> bool {
        self.proposal.as_ref().is_some_and(lasts)
    }

    /// How long it shows: a proposal, or a receipt of something done. None: until the user closes it.
    fn life_ms(&self) -> Option<u64> {
        if self.proposal.is_some() {
            return Some(PROPOSAL_MS);
        }
        let done = self.ask.as_ref().is_some_and(|ask| !ask.did.answers());
        (self.said.is_some() && self.asked.is_none() && (self.here || done)).then_some(if self.read {
            READ_MS
        } else {
            RECEIPT_MS
        })
    }
}

/// An ask sent to the dispatcher: its id, and the words and context its answer is checked against.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Asked {
    pub(crate) id: u64,
    pub(super) words: String,
    pub(crate) context: Context,
    /// When it was sent (`Model::now`): the card counts the seconds since.
    since: u64,
    voice: bool,
    /// The last local match done while it waited, ms after it was sent.
    here: Option<(String, u64)>,
    /// What it looked up so far (`AskBarLooked`): shown while it answers, whose own then stand.
    looks: dispatch::Looks,
    /// The user opened one of them: what it comes to shows as long as if opened then (`AskBar::read`).
    opened: bool,
    /// As `AskBar::elsewhere`, while it waits.
    elsewhere: bool,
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
/// conversation shows first (`Model::ask_preamble`). Kept while the app runs; one that waits for Send, over a
/// restart too (`Task::waits`).
#[derive(Clone, Debug, PartialEq)]
pub struct Dispatch {
    pub(crate) task: TaskId,
    pub(crate) words: String,
    /// `words` with those they replied to (`Context::whole`).
    pub(crate) whole: String,
    /// Where the user was as they said them.
    context: Context,
    /// Still waiting for the dispatcher: its answer lands here (`AskBarRouted`).
    pub(crate) asked: Option<Asked>,
    pub(crate) since: u64,
    /// When its answer came.
    pub(crate) answered: Option<u64>,
    /// What the dispatcher proposes: carried out only on Send (`AskTaskAnswer`).
    pub(crate) proposal: Option<Decision>,
    /// As `AskBar::offered`.
    pub(crate) offered: bool,
    /// What it did, or why not: `Sent to Rebase it`, a reply, a failure.
    pub(crate) outcome: Option<String>,
    /// The task it went on in: messaged, snoozed or filed.
    pub(crate) target: Option<TaskId>,
    /// The task its proposal or decision aimed at, kept when Send is refused: its block says so.
    pub(crate) to: Option<TaskId>,
    /// The ask's id (`Asked::id`): the page's clicks name it.
    pub(crate) id: u64,
    /// What it came to, once answered.
    pub(crate) ask: Option<dispatch::Asked>,
    /// The snooze it made, for Undo.
    pub(crate) snoozed: Option<Snoozed>,
}

impl Dispatch {
    /// The user may have its words filed as a new task instead.
    fn may_be_new(&self) -> bool {
        messages(&self.proposal) || self.ask.as_ref().is_some_and(|ask| ask.did == Did::NoAnswer)
    }

    /// Ask `id`'s `words`, said at `since`, in `task`: nothing asked or done yet.
    fn new(task: TaskId, words: String, id: u64, since: u64) -> Self {
        Dispatch {
            task,
            whole: words.clone(),
            context: Context::default(),
            words,
            asked: None,
            since,
            answered: None,
            proposal: None,
            offered: false,
            outcome: None,
            target: None,
            to: None,
            id,
            ask: None,
            snoozed: None,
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
/// model's say. A move on screen or in the list, undoable, is `Arrange`; words to an agent or a task
/// filed, `Send`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    Arrange,
    Send,
}

impl Trust {
    /// What carrying out `decision` is; none for words alone (a reply, a question, nothing).
    pub fn of(decision: &Decision) -> Option<Trust> {
        match decision {
            Decision::Message { .. } | Decision::NewTask { .. } => Some(Trust::Send),
            Decision::Snooze { .. } | Decision::Idea { .. } | Decision::Todo { .. } => Some(Trust::Arrange),
            Decision::Setting { .. } | Decision::Windows(_) | Decision::Command { .. } => Some(Trust::Arrange),
            Decision::Reply { .. } | Decision::Ask { .. } | Decision::Nothing { .. } => None,
        }
    }
}

/// It is not stale once left a while, or over a restart: a message, new work, an idea or a to-do.
pub(super) fn lasts(proposal: &Decision) -> bool {
    use Decision::{Idea, Message, NewTask, Todo};
    matches!(proposal, Message { .. } | NewTask { .. } | Idea { .. } | Todo { .. })
}

/// The proposal is a message: its words may be a new task instead.
fn messages(proposal: &Option<Decision>) -> bool {
    matches!(proposal, Some(Decision::Message { .. }))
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
    /// It moves the task to another machine: `Start here` too.
    pub here: bool,
    /// It is a message: `New task` too. Or a question with no answer: `Make it a task`.
    pub new: bool,
    pub outcome: Option<String>,
    /// The task it went on in, and its name.
    pub target: Option<(TaskId, String)>,
}

/// What a local match makes of the words.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(tag = "act", rename_all = "snake_case")]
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
    led(words, &["new idea", "file an idea", "save an idea", "add an idea", "note an idea", "idea"])
}

/// The to-do the words say to add, no dispatcher: `to-do: …`.
fn todo(words: &str) -> Option<&str> {
    led(words, &["new to-do", "add a to-do", "to-do", "todo", "to do"])
}

/// What follows one of `said` and a pause.
fn led<'a>(words: &'a str, said: &[&str]) -> Option<&'a str> {
    let words = words.trim();
    let rest = said.iter().find_map(|said| {
        let head = words.get(..said.len()).filter(|head| head.eq_ignore_ascii_case(said))?;
        Some(&words[head.len()..])
    })?;
    let bare = rest.trim_start_matches([':', ',', '.', '-', '–', '—', ' ']);
    // Its pause is needed: "add an idea button" asks for work. Without one the dispatcher tells.
    let paused = rest.starts_with([':', ',', '.', '-', '–', '—']) || rest.starts_with(" -");
    paused.then_some(bare).filter(|idea| !idea.is_empty())
}

/// What is asked, less its courtesies: `hey, can you open slack, please?` is `open slack`.
fn plainly(words: &str) -> &str {
    const LEAD: &[&str] = &["hey", "ok", "okay", "please", "can you", "could you", "would you", "will you"];
    const PAUSE: [char; 5] = [' ', ',', '.', '!', '?'];
    let mut words = words.trim().trim_matches(PAUSE);
    while let Some(rest) = LEAD.iter().find_map(|lead| words.strip_prefix(lead).filter(|rest| rest.starts_with(PAUSE)))
    {
        words = rest.trim_start_matches(PAUSE);
    }
    words.strip_suffix(" please").unwrap_or(words).trim_end_matches(PAUSE)
}

/// What the words bring forward, as said, and less what may not be of its name: `show me my slack window`
/// is `my slack window`, then `slack`.
fn brought(words: &str) -> Option<[String; 2]> {
    const TO: &[&str] = &[" to the foreground", " to the front", " to front", " forward", " up", " back"];
    let words = words.to_lowercase();
    let words = plainly(&words);
    let app = match words.strip_prefix("bring ") {
        Some(rest) => {
            // Before its name or after: "bring back slack".
            let mut app = ["back ", "up ", "forward "].iter().find_map(|to| rest.strip_prefix(to)).unwrap_or(rest);
            while let Some(rest) = TO.iter().find_map(|to| app.strip_suffix(to)) {
                app = rest;
            }
            Some(app).filter(|app| *app != rest)?
        }
        None => ["show me ", "show ", "switch to "].iter().find_map(|lead| words.strip_prefix(lead))?,
    };
    let bare = ["my ", "the "].iter().find_map(|its| app.strip_prefix(its)).unwrap_or(app);
    let bare = [" window", " app"].iter().find_map(|kind| bare.strip_suffix(kind)).unwrap_or(bare);
    Some([app.into(), bare.into()])
}

/// The words as an intent, if a local match knows them: `open slack on the left`,
/// `tile slack and zoom`, `put zoom right`, `zoom full`, `undo`. Case and courtesies ignored.
/// Apps are names as typed; `Model::ask_bar_submit` finds their windows.
pub(crate) fn intent(words: &str) -> Option<Intent> {
    let words = words.to_lowercase();
    let words = plainly(&words);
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

/// The name of the app at `path`: `/Applications/Slack.app` is `Slack`.
fn bundle_name(path: &str) -> Option<&str> {
    std::path::Path::new(path).file_stem()?.to_str()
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
            | Action::AskBarElsewhere
            | Action::AskBarSubmit { .. }
            | Action::AskBarConfirm
            | Action::AskBarKey { .. }
            | Action::AskBarAnswer { .. }
            | Action::AskTaskAnswer { .. }
            | Action::RunFold { .. }
            | Action::AskBarRead { .. }
            | Action::AskUndo { .. }
            | Action::AskBarOffer { .. }
                if origin != Origin::User =>
            {
                Some(USERS_ALONE)
            }
            Action::AskBarRouted { .. }
            | Action::AskBarLooked { .. }
            | Action::AskBarDrawn { .. }
            | Action::AskTaskFiled { .. }
            | Action::AskIdeaFiled { .. }
            | Action::AskTodoWritten { .. }
            | Action::SettingUnwritten { .. }
            | Action::HereLoad { .. }
            | Action::AskFront { .. }
                if origin == Origin::Socket =>
            {
                Some(SHELLS_ALONE)
            }
            _ => None,
        }
    }

    pub(super) fn ask_bar_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        // A card's next step under a resting pointer: the shell says no hover again.
        let over = self.ask_pointed() && !matches!(action, Action::AskBarHover { .. } | Action::AskBarOpen);
        self.ask_bar_acts(action, effects);
        if let Some(bar) = self.ask_bar.as_mut().filter(|_| over) {
            bar.over = true;
        }
    }

    /// After each action: a proposal that waits in a task is kept with it, for a restart; one answered no more.
    pub(super) fn ask_store(&mut self) {
        for d in &self.dispatches {
            let waits = d.proposal.as_ref().filter(|p| lasts(p)).zip(d.ask.as_ref());
            let changed =
                |task: &&mut crate::tasks::Task| task.waits.as_ref().map(|kept| (&kept.proposal, &kept.ask)) != waits;
            let Some(task) = self.tasks.get_mut(d.task).filter(changed) else { continue };
            task.waits = waits.map(|(proposal, ask)| {
                let (words, context, proposal, ask) =
                    (d.words.clone(), d.context.clone(), proposal.clone(), ask.clone());
                let (since, answered, offered) = (d.since, d.answered, d.offered);
                Box::new(dispatch::Waits { words, context, since, answered, offered, proposal, ask })
            });
        }
    }

    /// The tasks were read at start: what waited in one waits again, unless it was done since.
    pub(super) fn ask_restore(&mut self) {
        self.dispatches.clear();
        let mut waiting = Vec::new();
        for task in &mut self.tasks.list {
            let open = task.dispatched && task.undone();
            let Some(waits) = task.waits.take().filter(|waits| open && lasts(&waits.proposal)) else { continue };
            waiting.push((task.id, *waits));
        }
        for (task, waits) in waiting {
            let dispatch::Waits { words, context, since, answered, offered, proposal, mut ask } = waits;
            // As Send sends it: the file has its credentials hidden there.
            ask.did = self.held(&proposal);
            self.ask_bar_asks += 1;
            self.dispatches.push(Dispatch {
                answered,
                to: proposal.task(),
                whole: context.whole(&words),
                context,
                proposal: Some(proposal),
                offered,
                ask: Some(ask),
                ..Dispatch::new(task, words, self.ask_bar_asks, since)
            });
        }
    }

    /// ottospace quits: a proposal on the card waits in its task for the next start.
    pub(super) fn ask_quit(&mut self, effects: &mut Vec<Effect>) {
        // Under the words being added to it, too.
        if let Some(back) = self.ask_bar.as_mut().and_then(|bar| bar.back.take()) {
            self.ask_bar = Some(*back);
        }
        if self.ask_bar.as_ref().is_some_and(AskBar::keeps) {
            // Its toast, which quotes it, has nobody to read it.
            self.ask_bar_keep(&mut Vec::new());
            self.ask_bar = None;
        }
        effects.push(Effect::Quit);
    }

    fn ask_bar_acts(&mut self, action: Action, effects: &mut Vec<Effect>) {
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
            Action::AskBarDrawn { at } => {
                if let Some(bar) = self.ask_bar.as_mut().filter(|bar| bar.answers()) {
                    bar.shown = at.map(|at| bar.shown.unwrap_or(at));
                }
            }
            Action::AskBarElsewhere => {
                if let Some(bar) = self.ask_bar.as_mut() {
                    match &mut bar.asked {
                        Some(asked) => asked.elsewhere = true,
                        None => bar.elsewhere = true,
                    }
                }
            }
            Action::AskFront { front } => self.ask_front(front, effects),
            Action::HereLoad { cpu, memory, settings } => {
                (self.here_load, self.here_settings) = ((cpu, memory), settings);
            }
            Action::AskBarSubmit { text } => self.ask_bar_submit(text, false, effects),
            Action::AskBarLooked { id, looks } => {
                if let Some(asked) = self.ask_bar.as_mut().and_then(|bar| bar.asked.as_mut()).filter(|a| a.id == id) {
                    asked.looks = looks;
                }
            }
            Action::AskBarRouted { id, answer, given } => self.ask_bar_routed(id, answer, &given, effects),
            Action::AskBarConfirm => self.ask_bar_confirm(effects),
            Action::AskBarKey { enter, chord } => self.ask_bar_key(enter, chord, effects),
            Action::AskBarAnswer { ask, send } => self.ask_bar_answer(ask, send, effects),
            Action::AskTaskAnswer { task, send } => self.ask_task_answer(task, send, effects),
            Action::RunFold { task, run } => self.run_fold(task, run),
            Action::AskBarRead { ask } => {
                let now = self.now;
                if let Some(asked) = self.ask_bar.as_mut().and_then(|bar| bar.asked.as_mut()).filter(|a| a.id == ask) {
                    asked.opened = true;
                } else if let Some(bar) = self.ask_bar.as_mut().filter(|bar| bar.id == ask && bar.life_ms().is_some()) {
                    bar.read = true;
                    let more = bar.life_ms();
                    // Under the pointer its time stands still: `left` is what it goes on with.
                    match bar.over {
                        true => bar.left = bar.left.max(more),
                        false => bar.until = bar.until.max(more.map(|ms| now.saturating_add(ms))),
                    }
                }
            }
            Action::AskUndo { ask, redo } => self.ask_undo(ask, redo),
            Action::AskBarOffer { ask, offer } => self.ask_bar_offer(ask, offer, effects),
            Action::SettingUnwritten { key, why } => self.ask_setting_lost(&key, why),
            Action::AskIdeaFiled { ask, text, filed } => self.ask_idea_filed(ask, text, filed, effects),
            Action::AskTodoWritten { ask, change, written, undo } => {
                self.ask_todo_written(ask, change, written.map(|note| (note, undo)), effects)
            }
            Action::AskTaskFiled { ask, task } => {
                if let Some(at) = self.ask_filings.iter().position(|(id, ..)| *id == ask) {
                    let (_, at, mut done) = self.ask_filings.remove(at);
                    if let Did::Filing { title } = done.did {
                        done.did = Did::Filed { title };
                    }
                    done.done = self.now.saturating_sub(at).max(done.took);
                    self.run_keep(task, at, Some(0), What::Ask(done));
                }
                if let Some(at) = self.dispatches.iter().position(|d| d.id == ask && d.target.is_none()) {
                    self.dispatches[at].target = Some(task);
                    self.dispatches[at].outcome = Some(format!("Filed {}", self.named(&Subject::Task(task))));
                    self.ask_task_follow(self.dispatches[at].task, task, effects);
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
            let Some(AskBar { heard, id, at, to, context, offered, ask: Some(ask), .. }) = self.ask_bar.take() else {
                return;
            };
            let checked = self.ask_sent(decision, heard.as_deref().unwrap_or_default(), offered);
            let (said, ask) = self.ask_bar_carry(checked, (id, at, ask), By::Sent, effects);
            let (said, ask) = (Some(said), Some(ask));
            self.ask_bar = Some(AskBar { said, heard, id, at, to, context, ask, ..AskBar::default() });
        }
    }

    /// The proposal `decision` as the user's yes finds it, `words` said last and `whole` all of it: checked
    /// again, as the model may have moved since; a toggle that stands as asked by now left alone.
    fn ask_sent(&self, decision: Decision, words: &str, offered: bool) -> Decision {
        match decision {
            Decision::Command { command, .. } if self.ask_here_stands(command, words).is_some() => {
                let text = self.ask_here_stands(command, words).unwrap_or_default().into();
                Decision::Reply { task: None, text }
            }
            Decision::Command { command, at, ref changes }
                if super::ask_here::of_pane(command)
                    // The changed files are the checkout's, whichever of its panes is left.
                    && (command != crate::commands::Command::ShowChanges
                        || changes.is_none()
                        || changes.as_deref() != self.changes_root())
                    && at.map_or(self.focused.is_some(), |at| self.pane(at).is_none()) =>
            {
                Decision::Nothing { why: "what it was of is not there now: say it again".into() }
            }
            decision => self.remote_say_check(self.still_moves(decision, offered), USER),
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

    /// The card's ask may hold a brief's words: why its proposal waits.
    pub fn ask_after_brief(&self) -> bool {
        let ask = self.ask_bar.as_ref().and_then(|bar| bar.ask.as_ref());
        ask.is_some_and(dispatch::Asked::after_brief)
    }

    /// The card, while it may take a key: no curtain, other dictation or its command card.
    fn ask_bar_open(&self) -> Option<&AskBar> {
        let others = self.dictate_card.is_some() || self.dictation.as_ref().is_some_and(|on| on.target != Target::Ask);
        self.ask_bar.as_ref().filter(|_| self.curtain.is_none() && !others)
    }

    /// The keys Ask's panel takes: Esc while it listens or proposes; ↵ to ask the words heard
    /// hands-free; ↵ or ⌘↵ to send a proposal shown `ARM_MS`; ↵ to make an answer's words a task
    /// (`ask_makes`), as long after. A receipt or a wait takes none. Under
    /// the curtain, or while other dictation or its command card has the keys, none. It holds the
    /// keyboard only while it listens: never through a wait or a proposal (⌘↵ there, and while it listens
    /// with the keyboard lost to another app).
    pub fn ask_keys(&self) -> AskKeys {
        let Some(bar) = self.ask_bar_open() else { return AskKeys::default() };
        let listening = self.ask_listening();
        let armed = listening.is_none() && bar.proposal.is_some() && bar.armed(self.now);
        let enter = armed && self.ask_enter_sends();
        // Waiting, or a line shown: Esc closes it, unless a terminal, an app or a mode has the keys
        // (vim's Esc, a palette's); ⌥Esc does there. Over a conversation it is the card's: there it
        // would stop the agent's turn.
        AskKeys {
            escape: listening.is_some()
                || (bar.proposal.is_some() && !bar.returned)
                || (!bar.empty() && self.ask_free()),
            enter: listening == Some(Press::HandsFree) || enter || (self.ask_makes() && bar.armed(self.now)),
            send: armed,
            dismiss: listening.is_some() || !bar.empty(),
            hold: listening == Some(Press::HandsFree),
        }
    }

    /// ↵ sends the proposal (once `ARM_MS` on): one that came back with the user, only where it would do
    /// nothing else.
    pub fn ask_enter_sends(&self) -> bool {
        self.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some() && (!bar.returned || self.enter_idle()))
    }

    /// Nothing but the card would miss a plain key: no terminal, app or mode has it.
    fn ask_free(&self) -> bool {
        match self.mode() {
            super::Mode::Talk => self.agent.menu.is_none(),
            super::Mode::Normal => self.keys_to_pane() && self.keyboard_terminal().is_none(),
            _ => false,
        }
    }

    /// The answer card's bar, while ↵ may be its Make it a task: only where a plain ↵ does nothing else (no
    /// pane or an empty one, or a conversation with nothing to send or answer), and not once the user
    /// typed or clicked elsewhere since they asked.
    pub fn ask_makes(&self) -> bool {
        let open = self.ask_bar_open().filter(|_| self.ask_listening().is_none());
        open.is_some_and(|bar| bar.answers() && !bar.elsewhere) && self.enter_idle()
    }

    /// Keys and clicks go to a dialog, a menu, the message editor, an app's pane or other dictation, over any mode:
    /// not all are seen.
    pub fn ask_covered(&self) -> bool {
        let boxed = self.holds_keyboard() || self.row_menu().is_some() || self.focus_edit.is_some();
        let boxed = boxed || self.slot_dialog.is_some() || self.cookie_import.is_some() || self.editor_keys();
        boxed || self.live.is_some() || self.dictation.as_ref().is_some_and(|on| on.target != Target::Ask)
    }

    /// A plain ↵ does nothing now, whatever has the keyboard.
    pub fn enter_idle(&self) -> bool {
        if self.ask_covered() || !self.ask_free() {
            return false;
        }
        if self.mode() == super::Mode::Talk {
            // The composer's, its card's or its queue's; one in the terminal view has no draft.
            return self.shown_draft_chat().is_some_and(|chat| {
                let written = !chat.draft.text().is_empty() || !chat.images.is_empty() || chat.commenting > 0;
                let asks = chat.deny || chat.btw.is_some() || !chat.transcript.cards.is_empty();
                let queue = chat.held || chat.queued.is_some() || !self.queue_of(&chat.subject).is_empty();
                chat.transcript.live && !written && !asks && !queue && !self.edits(&chat.subject)
            });
        }
        let pane = self.focused.and_then(|id| self.pane(id));
        let offers = self.offer_enter().is_some() || self.enter_accepts().is_some();
        pane.is_none_or(|pane| pane.kind == super::Kind::Empty) && !offers
    }

    /// The answer is on show where ↵ would make it a task, as the shell last said (`AskBarDrawn`).
    pub fn ask_drawn(&self) -> bool {
        self.ask_bar.as_ref().is_some_and(|bar| bar.answers() && bar.shown.is_some())
    }

    /// A key or click elsewhere would take ↵ from the card (`AskBarElsewhere`): not yet said.
    pub fn ask_elsewhere_due(&self) -> bool {
        self.ask_bar.as_ref().is_some_and(|bar| match &bar.asked {
            Some(asked) => !asked.elsewhere,
            None => (bar.answers() || bar.empty()) && !bar.elsewhere,
        })
    }

    /// ↵ or Esc on the panel, or ⌘↵ or ⌥Esc (`chord`) from any app, if it takes that key now (`ask_keys`).
    fn ask_bar_key(&mut self, enter: bool, chord: bool, effects: &mut Vec<Effect>) {
        let keys = self.ask_keys();
        let taken = match (enter, chord) {
            // While it listens too: the keyboard it held may be another app's by now.
            (true, true) => keys.send || keys.hold,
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
            (None, true) => match self.ask_bar.as_ref().filter(|bar| bar.answers()).map(|bar| bar.id) {
                Some(ask) => self.ask_bar_offer(ask, Offer::Task, effects),
                None => self.ask_bar_confirm(effects),
            },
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
        let armed = bar.armed(self.now);
        match send {
            true if armed => self.ask_bar_confirm(effects),
            true => {}
            false => self.ask_bar = None,
        }
    }

    /// What the card of ask `ask` offers, clicked: only while it shows it.
    fn ask_bar_offer(&mut self, ask: u64, offer: Offer, effects: &mut Vec<Effect>) {
        let shows = self.curtain.is_none() && self.ask_listening().is_none();
        if offer == Offer::Here {
            return self.ask_stay(ask, effects);
        }
        // New task, on a message or a question unanswered that waits in Needs you.
        let kept = self.dispatches.iter().position(|d| d.id == ask && d.may_be_new());
        if let Some(at) = kept.filter(|_| offer == Offer::Task) {
            let d = &self.dispatches[at];
            let (task, new) = (d.task, self.ask_new_task(&remote_say::theirs(&d.words, &d.context), &d.context));
            self.dispatches[at].proposal = Some(new);
            return self.ask_task_answer(task, true, effects);
        }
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
                    Went::Task { .. } | Went::Todo { .. } => {}
                    Went::Idea(path) => self.act(Action::ProjectOpen { path, axis: super::Axis::Right }, effects),
                }
            }
            Offer::Undo => {
                let Some(Went::Todo { note, undo, .. }) = bar.went else { return };
                // Once: the card offers it no more.
                self.ask_bar.as_mut().expect("shown").went = None;
                effects.push(Effect::AskTodo { ask, note: Some(note), change: undo });
            }
            Offer::Task if bar.answers() || bar.armed(self.now) && messages(&bar.proposal) => {
                let words = remote_say::theirs(bar.heard.as_deref().unwrap_or_default(), &bar.context);
                let decision = self.ask_new_task(&words, &bar.context);
                let (decision, offered) = self.balanced(decision, &words);
                let to = self.decided_agent(&decision);
                let AskBar { heard, context, at, ask: Some(mut record), .. } = bar else { return };
                // To another machine only on their yes to that.
                if offered {
                    record.did = self.held(&decision);
                    let (proposal, id, ask) = (Some(decision), ask, Some(record));
                    self.ask_bar =
                        Some(AskBar { proposal, offered, heard, id, at, to, context, ask, ..AskBar::default() });
                    return;
                }
                let (said, record) = self.ask_bar_carry(decision, (ask, at, record), By::Yours, effects);
                let (said, record) = (Some(said), Some(record));
                self.ask_bar = Some(AskBar { said, heard, id: ask, at, to, context, ask: record, ..AskBar::default() });
            }
            Offer::Pick(task) if self.ask_choices().iter().any(|(id, _)| *id == task) => {
                // Its question may be a brief's: the pick is no yes to what comes of it.
                let read = bar.ask.as_ref().is_some_and(dispatch::Asked::after_brief);
                let context = Context { task: Some(task), read, ..bar.context };
                let voice = bar.ask.is_some_and(|ask| ask.voice);
                self.ask_dispatch(bar.heard.unwrap_or_default(), context, voice, effects);
            }
            Offer::Task | Offer::Pick(_) | Offer::Here => {}
        }
    }

    /// `Start here` on ask `ask`'s proposal to move its task, on the card or in the task it waits in:
    /// Send, on this Mac.
    fn ask_stay(&mut self, ask: u64, effects: &mut Vec<Effect>) {
        if let Some(bar) = self.ask_bar.as_ref().filter(|bar| bar.id == ask && bar.proposal.is_some()) {
            let armed = bar.armed(self.now);
            let here = armed && self.card_stays(bar);
            if let Some(bar) = self.ask_bar.as_mut().filter(|_| here) {
                bar.proposal = bar.proposal.take().map(remote_say::stay);
                self.ask_bar_answer(ask, true, effects);
            }
            return;
        }
        let Some(at) = self.dispatches.iter().position(|d| d.id == ask) else { return };
        if self.kept_stays(&self.dispatches[at]) {
            let d = &mut self.dispatches[at];
            d.proposal = d.proposal.take().map(remote_say::stay);
            let task = d.task;
            self.ask_task_answer(task, true, effects);
        }
    }

    /// What `Start here` does: at this Mac's limit the task waits.
    pub fn ask_stay_verb(&self) -> &'static str {
        if self.no_room() { "Wait in line" } else { "Start here" }
    }

    /// The card's proposal has a Start here (`stays_too`).
    fn card_stays(&self, bar: &AskBar) -> bool {
        let words = bar.context.whole(bar.heard.as_deref().unwrap_or_default());
        bar.proposal.as_ref().is_some_and(|p| self.stays_too(p, &words, bar.offered))
    }

    /// `card_stays`, of a proposal kept in a task.
    fn kept_stays(&self, d: &Dispatch) -> bool {
        d.proposal.as_ref().is_some_and(|p| self.stays_too(p, &d.whole, d.offered))
    }

    /// The tasks the card's question may mean, still open, each with its name.
    pub fn ask_choices(&self) -> Vec<(TaskId, String)> {
        let Some(bar) = self.ask_bar.as_ref().filter(|bar| bar.answers()) else { return Vec::new() };
        let open = bar.choices.iter().filter(|id| self.tasks.live(**id).is_some_and(|task| task.undone()));
        open.map(|id| (*id, self.named(&Subject::Task(*id)))).collect()
    }

    /// `words` to the dispatcher, said with `context`: the card waits for it.
    fn ask_dispatch(&mut self, words: String, context: Context, voice: bool, effects: &mut Vec<Effect>) {
        self.ask_bar_asks += 1;
        let (id, since) = (self.ask_bar_asks, self.now);
        effects.push(Effect::AskDispatch { id, words: words.clone(), context: context.clone() });
        // Said by voice, it comes here with no action of the card's own: its pointer kept too.
        let over = self.ask_pointed();
        // Since they began to say it: not what they did over the card before.
        let elsewhere = self.ask_bar.as_ref().is_some_and(|bar| bar.empty() && bar.elsewhere);
        let asked = Some(Asked { id, words, context, since, voice, elsewhere, ..Asked::default() });
        self.ask_bar = Some(AskBar { asked, over, ..AskBar::default() });
    }

    /// Say anything starts: over the dispatcher's answer it is a reply to it; over an ask waiting, or its
    /// proposal, it is more of the same; else it is anew.
    pub(super) fn ask_bar_listen(&mut self) {
        let over = self.ask_pointed();
        let back = self.ask_bar.take_if(|bar| bar.answers() || bar.unanswered().is_some()).map(Box::new);
        self.ask_bar = Some(AskBar { back, over, ..AskBar::default() });
    }

    /// Say anything ended with nothing to ask: back to what it was said over, else closed. An ask that
    /// waited is asked again: its answer may have come meanwhile. A proposal's time starts again.
    pub(super) fn ask_bar_unsaid(&mut self, effects: &mut Vec<Effect>) {
        let over = self.ask_pointed();
        let Some(bar) = self.ask_bar.take() else { return };
        let went = bar.elsewhere;
        self.ask_bar = bar.back.map(|back| {
            let elsewhere = back.elsewhere || went;
            AskBar { over, until: None, left: None, shown: None, elsewhere, ..*back }
        });
        if let Some(asked) = self.ask_bar.as_mut().and_then(|bar| bar.asked.take()) {
            self.ask_dispatch(asked.words, asked.context, asked.voice, effects);
            if let Some(again) = self.ask_bar.as_mut().and_then(|bar| bar.asked.as_mut()) {
                again.elsewhere = asked.elsewhere || went;
            }
        }
    }

    /// What the words said now are more of: those asked before them.
    fn ask_more(&self) -> Option<(&str, &Context)> {
        self.ask_bar.as_ref()?.back.as_ref()?.unanswered()
    }

    /// The pointer is over the card, as last said (`AskBarHover`).
    pub fn ask_pointed(&self) -> bool {
        self.ask_bar.as_ref().is_some_and(|bar| bar.over)
    }

    /// Each tick: a proposal's time to arm starts (`ARM_MS`); a card whose time is up (`life_ms`)
    /// closes, what is not stale by then (`keeps`) in a task that needs you. Not while it listens again, nor under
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
            if bar.keeps() {
                self.ask_bar_keep(effects);
            } else if self.ask_away && bar.proposal.is_some() && !bar.returned {
                // One comes back: the one before it is said.
                let before = std::mem::replace(&mut self.ask_left, self.ask_bar.take().map(Box::new));
                if let Some(proposal) = before.and_then(|bar| bar.proposal) {
                    self.ask_undone(&proposal, effects);
                }
            } else if let Some(proposal) = bar.proposal.take() {
                self.ask_undone(&proposal, effects);
            }
            self.ask_bar = None;
        }
    }

    /// Says `proposal` was dropped, unanswered.
    fn ask_undone(&self, proposal: &Decision, effects: &mut Vec<Effect>) {
        let what = self.ask_proposal_what(proposal).0;
        effects.push(Effect::Told { text: format!("Not done, no answer: {what}") });
    }

    /// ottospace's window came to the front, or another app did. In front again, what was left unanswered
    /// meanwhile is asked again, or said: not one done since.
    fn ask_front(&mut self, front: bool, effects: &mut Vec<Effect>) {
        self.ask_away = !front;
        if !front {
            return;
        }
        let kept = self.ask_kept.take().filter(|task| self.tasks.live(*task).is_some());
        let kept = kept.and_then(|task| self.dispatches.iter().find(|d| d.task == task)?.proposal.as_ref());
        effects.extend(kept.map(|proposal| self.ask_waits(proposal)));
        let Some(bar) = self.ask_left.take() else { return };
        let Some(proposal) = bar.proposal.clone() else { return };
        let words = bar.heard.as_deref().unwrap_or_default();
        let done = match self.ask_sent(proposal.clone(), words, bar.offered) {
            Decision::Windows(Intent::Open { app, region: None }) => self.app_runs(&app),
            Decision::Reply { .. } => true,
            // Not to be done now: said, as one too old.
            Decision::Nothing { .. } => return self.ask_undone(&proposal, effects),
            _ => false,
        };
        if done {
            return;
        }
        // From when its time was up: a Mac asleep since woke to it late.
        let old = bar.until.is_none_or(|until| self.now.saturating_sub(until) >= BACK_MS);
        if self.ask_bar.is_some() || old {
            return self.ask_undone(&proposal, effects);
        }
        self.ask_bar = Some(AskBar { until: None, shown: None, returned: true, ..*bar });
    }

    /// The toast of a proposal kept in a task: what it does, an idea's or a to-do's words, and the key to it.
    fn ask_waits(&self, proposal: &Decision) -> Effect {
        let words = match proposal {
            // Short: the toast is one line, its key last. A wide letter (水) counts as two.
            Decision::Idea { text } | Decision::Todo { text } => {
                let whole = crate::spoken::one_line(text);
                let mut room = 24_usize;
                let fits = |c: &char| {
                    let wide = if c.is_ascii() { 1 } else { 2 };
                    room.checked_sub(wide).map(|left| room = left).is_some()
                };
                let cut: String = whole.chars().take_while(fits).collect();
                format!(" “{}{}”", cut.trim_end(), if cut == whole { "" } else { "…" })
            }
            _ => String::new(),
        };
        Effect::Told { text: format!("{}{words}? ⌘J", self.ask_proposal_what(proposal).0) }
    }

    /// `proposal` kept in `task`: said, and again as the user comes back.
    fn ask_keep(&mut self, task: TaskId, proposal: &Decision, effects: &mut Vec<Effect>) {
        effects.push(self.ask_waits(proposal));
        self.ask_kept = self.ask_away.then_some(task);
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
        Some(Life { left: secs(left), of: secs(life), paused: bar.over, keeps: bar.keeps() })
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
            (_, Some(shown)) => Some(shown.saturating_add(ARM_MS)).filter(|at| *at > self.now),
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
        let changes = self.changes_root().map(str::to_string);
        Context { task, pane: self.focused, repo, changes, note: None, machines: true, before: None, read: false }
    }

    /// The dispatcher's answer to ask `id`, if still the one waiting: the user's own words carried
    /// out at once unless it read a brief (`ask_decide`), the router's kept as a proposal, a reply or why not said.
    fn ask_bar_routed(&mut self, id: u64, answer: Result<String, String>, given: &Given, effects: &mut Vec<Effect>) {
        if let Some(at) = self.dispatches.iter().position(|d| d.asked.as_ref().is_some_and(|asked| asked.id == id)) {
            return self.ask_task_routed(at, answer, given, effects);
        }
        let Some(asked) = self.ask_bar.as_mut().and_then(|bar| bar.asked.take_if(|asked| asked.id == id)) else {
            return;
        };
        let mut ask = self.ask_record(&asked, given, answer.as_deref().ok());
        let (mut to, mut choices, mut offered) = (None, Vec::new(), false);
        let (said, proposal) = match answer {
            Err(why) => {
                let why = format!("The dispatcher: {why}");
                ask.did = Did::Not { why: why.clone() };
                (Some(why), None)
            }
            Ok(answer) => match self.ask_decide(&answer, &asked.words, &asked.context, ask.after_brief()) {
                (decision, false, moved) if Trust::of(&decision).is_some() => {
                    offered = moved;
                    (ask.did, to) = (self.held(&decision), self.decided_agent(&decision));
                    (None, Some(decision))
                }
                (decision, ..) => {
                    to = self.decided_agent(&decision);
                    if let Decision::Ask { tasks, .. } = &decision {
                        choices.clone_from(tasks);
                    }
                    let (said, done) = self.ask_bar_carry(decision, (id, asked.since, ask), By::Yours, effects);
                    ask = done;
                    (Some(said), None)
                }
            },
        };
        let (heard, at, context, ask) = (Some(asked.words), asked.since, asked.context, Some(ask));
        let (read, elsewhere) = (asked.opened, asked.elsewhere);
        self.ask_bar = Some(AskBar {
            said,
            proposal,
            offered,
            heard,
            id,
            at,
            to,
            context,
            choices,
            ask,
            read,
            elsewhere,
            ..AskBar::default()
        });
    }

    /// What is kept of an ask as its answer comes: what it was told and what it said, nothing done yet.
    fn ask_record(&self, asked: &Asked, given: &Given, answer: Option<&str>) -> dispatch::Asked {
        let took = if given.ms > 0 { given.ms } else { self.now.saturating_sub(asked.since) };
        dispatch::Asked {
            words: truncate(&dispatch::hidden(&asked.words).0, remote_say::MAX_TEXT),
            voice: asked.voice,
            on: asked.context.task.map(|id| (id, self.named(&Subject::Task(id)))),
            here: asked.here.clone(),
            why: answer.and_then(remote_say::why),
            given: Some(Exact::new(&given.text, GIVEN_MOST)).filter(|given| !given.text.is_empty()),
            earlier: given.earlier,
            looks: given.looks.clone(),
            read: asked.context.read,
            answer: answer.map(|answer| Exact::new(answer, ANSWER_MOST)),
            took,
            done: took,
            own: false,
            did: Did::Not { why: String::new() },
        }
    }

    /// `decision` waiting for Send.
    fn held(&self, decision: &Decision) -> Did {
        Did::Held { text: self.remote_say_shown(decision, USER).text, todo: self.ask_proposal_what(decision).0 }
    }

    /// Carries out a checked `decision` as the user's, `by` whose words: what the panel says of it,
    /// and what is kept of the ask (its id, when it was asked), in the task it messaged at once, in
    /// the one it files once that is filed (`AskTaskFiled`).
    fn ask_bar_carry(
        &mut self,
        decision: Decision,
        (id, at, mut ask): (u64, u64, dispatch::Asked),
        by: By,
        effects: &mut Vec<Effect>,
    ) -> (String, dispatch::Asked) {
        let named = |m: &Model, task| m.named(&Subject::Task(task));
        (ask.own, ask.done) = (by == By::Yours, self.now.saturating_sub(at).max(ask.took));
        let said = match decision {
            Decision::Message { task, text } => {
                let before = self.messages_before(task);
                self.remote_act(Action::RemoteMessage { task, text: text.clone() }, USER, effects);
                ask.did = Did::Sent { text };
                self.run_keep(task, at, before, What::Ask(ask.clone()));
                format!("Sent to {}", named(self, task))
            }
            Decision::Snooze { task, minutes } => {
                let until = self.snooze_ends(minutes);
                self.remote_act(Action::RemoteSnooze { task, until }, USER, effects);
                let said = format!("Snoozed {}", named(self, task));
                ask.did = Did::Snoozed { said: format!("{said} for {}", remote_say::for_minutes(minutes)) };
                said
            }
            Decision::NewTask { ref title, ref machine, later, .. } => {
                let line = decision.filed_line().unwrap_or_default();
                self.next_route += 1;
                let (route, worker) = (self.next_route, machine.as_deref().and_then(|name| self.worker_named(name)));
                let worker = worker.map(|w| w.id);
                self.ask_routes.push(Route { route, ask: id, worker, later });
                effects.push(Effect::AskFile { line, ask: id, route });
                ask.did = Did::Filing { title: title.clone() };
                // One never filed (its reader gone) makes room in time.
                let old = self.ask_filings.len().saturating_sub(15);
                self.ask_filings.drain(..old);
                self.ask_filings.push((id, at, ask.clone()));
                // The tags reader files it after: never said started before it is (`ask_filed`).
                format!("{} {title}…", if later { "Filing" } else { "Starting" })
            }
            Decision::Idea { text } => {
                effects.push(Effect::AskIdea { ask: id, text });
                let said = "Keeping your idea…".to_string();
                ask.did = Did::Doing { said: said.clone() };
                said
            }
            Decision::Todo { text } => {
                effects.push(Effect::AskTodo { ask: id, note: None, change: Change::Add { words: text } });
                let said = "Adding your to-do…".to_string();
                ask.did = Did::Doing { said: said.clone() };
                said
            }
            here @ (Decision::Setting { .. } | Decision::Windows(_) | Decision::Command { .. }) => {
                let saves = matches!(here, Decision::Setting { .. });
                if by == By::Sent {
                    self.ask_here_back(&here, effects);
                }
                let said = self.ask_here_carry(here, effects);
                // A setting is saved by the shell, which says so after (`ask_settings_read`).
                ask.did = if saves { Did::Doing { said: said.clone() } } else { Did::Done { said: said.clone() } };
                said
            }
            Decision::Reply { text, .. } => {
                ask.did = Did::Said { text: text.clone(), asks: false };
                text
            }
            Decision::Ask { text, .. } => {
                ask.did = Did::Said { text: text.clone(), asks: true };
                text
            }
            Decision::Nothing { why } => {
                ask.did = if why == remote_say::NO_ANSWER { Did::NoAnswer } else { Did::Not { why: why.clone() } };
                why
            }
        };
        (said, ask)
    }

    #[cfg(test)]
    pub(crate) fn ask_bar_carry_for_test(&mut self, decision: Decision, effects: &mut Vec<Effect>) -> String {
        let ask = self.ask_record(&Asked::default(), &Given::default(), None);
        self.ask_bar_carry(decision, (0, 0, ask), By::Yours, effects).0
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
        // Over the most that run at once, it waits its turn (`room`).
        let held = !later && !lost && self.over_limit(task);
        if held {
            let fresh = self.tasks.get(task).and_then(|task| task.fresh.clone());
            self.later_set(task, crate::later::Later::room(fresh), effects);
        }
        let started = !later && !lost && !held && self.ask_start(task, effects);
        let title = self.named(&Subject::Task(task));
        let said = match (started, later) {
            (true, _) => format!("Started {title}"),
            (false, true) => format!("Filed for later: {title}"),
            (false, false) if held => format!("Filed {title}: starts when there's room"),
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
        let fresh = repo.map(|repo| crate::later::Fresh { repo, branch: None, seed: self.now.wrapping_add(id.into()) });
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

    /// Ask `ask` made `went`: its card says so and offers its next step (`Went::offer`), its time from now. Its card gone: a
    /// toast. A moved ask's own task says it (`AskTaskFiled`).
    fn ask_went(&mut self, ask: u64, went: Went, said: String, effects: &mut Vec<Effect>) {
        if let Some(bar) = self.ask_bar.as_mut().filter(|bar| bar.id == ask) {
            if let Some(ask) = &mut bar.ask {
                // The card's head says it; its line, where.
                let place = went.place().map_or_else(|| said.clone(), str::to_string);
                let done = self.now.saturating_sub(bar.at).max(ask.took);
                (ask.did, ask.done) = (Did::Done { said: place }, done);
            }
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
                self.ask_not_kept(ask, Decision::Idea { text }, said, why, effects);
            }
        }
    }

    /// The to-do of ask `ask` was written in the note, or taken back out of it (Undo), or not.
    fn ask_todo_written(
        &mut self,
        ask: u64,
        change: Change,
        written: Result<(String, Option<Change>), String>,
        effects: &mut Vec<Effect>,
    ) {
        match (change, written) {
            (Change::Add { words }, Ok((note, Some(undo)))) => {
                self.ask_went(ask, Went::Todo { note, words, undo }, "To-do added".into(), effects);
            }
            (Change::Add { words }, Err(why)) => {
                // Its words too: the router may have written them.
                let why = format!("{why}: “{words}”");
                let said = format!("To-do not added: {why}");
                self.ask_not_kept(ask, Decision::Todo { text: words }, said, why, effects);
            }
            (_, undone) => {
                let said = undone.map_or_else(|why| format!("Still in your to-dos: {why}"), |_| "To-do removed".into());
                match self.ask_bar.as_mut().filter(|bar| bar.id == ask) {
                    Some(bar) => (bar.said, bar.until, bar.left) = (Some(said), None, None),
                    None => effects.push(Effect::Told { text: said }),
                }
            }
        }
    }

    /// The idea or to-do ask `ask` was to keep, `note`, was not: `said` on its card; that gone, in a task,
    /// to send again.
    fn ask_not_kept(&mut self, ask: u64, note: Decision, said: String, why: String, effects: &mut Vec<Effect>) {
        // Kept without the dispatcher, it has no record yet: with one it can be made a task.
        let words = self.ask_bar.as_ref().and_then(|bar| bar.heard.clone()).unwrap_or_default();
        let asked = Asked { id: ask, words, since: self.now, ..Asked::default() };
        let record = self.ask_record(&asked, &Given::default(), None);
        // One that waits for an earlier ask's answer goes with that answer: not a place to keep them.
        if let Some(bar) = self.ask_bar.as_mut().filter(|bar| bar.id == ask && bar.asked.is_none()) {
            (bar.here, bar.said) = (false, Some(said));
            bar.ask.get_or_insert(record).did = Did::Not { why };
            return;
        }
        effects.push(Effect::Told { text: said.clone() });
        let moved = self.dispatches.iter().find(|d| d.id == ask).map(|d| (d.task, d.words.clone()));
        let (task, words) = moved.unwrap_or_else(|| {
            let text = self.remote_say_shown(&note, USER).text;
            let task = self.file(ask_quote(&text), 3, State::NeedsYou);
            self.tasks.mark_dispatched(task);
            self.dispatches.push(Dispatch::new(task, text.clone(), ask, self.now));
            (task, text)
        });
        self.ask_task_end(task, said, State::NeedsYou);
        self.ask_again(task, note, dispatch::Asked { words, ..record });
    }

    /// The ask waiting, moved into a task of its own as its card goes (Finish in background): its
    /// answer lands there (`Dispatch`), a notice says where. Under Running, the dispatcher's.
    pub(super) fn ask_bar_park(&mut self, effects: &mut Vec<Effect>) {
        let Some(asked) = self.ask_bar.as_mut().and_then(|bar| bar.asked.take()) else { return };
        let title = ask_quote(&asked.words);
        let task = self.file(title.clone(), 3, State::Running);
        self.tasks.mark_dispatched(task);
        effects.push(Effect::Told { text: format!("Still asking: the answer goes to its task, “{title}”") });
        let (words, since, id) = (asked.words.clone(), asked.since, asked.id);
        let (whole, context) = (asked.context.whole(&words), asked.context.clone());
        self.dispatches.push(Dispatch { asked: Some(asked), whole, context, ..Dispatch::new(task, words, id, since) });
    }

    /// The proposal on the card, unanswered, kept in a task of its own that needs you: sent only by
    /// its Send there, as a moved ask's.
    pub(super) fn ask_bar_keep(&mut self, effects: &mut Vec<Effect>) {
        let Some(bar) = self.ask_bar.as_mut() else { return };
        let Some(proposal) = bar.proposal.take() else { return };
        let (words, id, since, ask) = (bar.heard.take().unwrap_or_default(), bar.id, bar.at, bar.ask.take());
        let offered = bar.offered;
        let answered = ask.as_ref().map(|ask| since.saturating_add(ask.took));
        let whole = bar.context.whole(&words);
        let context = std::mem::take(&mut bar.context);
        let task = self.file(ask_quote(&words), 3, State::NeedsYou);
        self.tasks.mark_dispatched(task);
        self.ask_keep(task, &proposal, effects);
        self.dispatches.push(Dispatch {
            answered,
            to: proposal.task(),
            proposal: Some(proposal),
            whole,
            context,
            offered,
            ask,
            ..Dispatch::new(task, words, id, since)
        });
    }

    /// The dispatcher's answer to the ask moved into `self.dispatches[at]`: carried out as on the
    /// card, its proposal kept for Send in its task, which then needs you (⌘J).
    fn ask_task_routed(&mut self, at: usize, answer: Result<String, String>, given: &Given, effects: &mut Vec<Effect>) {
        let Some(asked) = self.dispatches[at].asked.take() else { return };
        let task = self.dispatches[at].task;
        // Its task gone or dismissed meanwhile: nothing to land in, nothing done.
        if self.tasks.live(task).is_none() {
            self.dispatches.remove(at);
            return;
        }
        let mut ask = self.ask_record(&asked, given, answer.as_deref().ok());
        self.dispatches[at].answered = Some(self.now);
        let decision = match answer {
            Err(why) => {
                let why = format!("The dispatcher: {why}");
                effects.push(Effect::Told { text: why.clone() });
                return self.ask_task_end(task, why, State::NeedsYou);
            }
            Ok(answer) => self.ask_decide(&answer, &asked.words, &asked.context, ask.after_brief()),
        };
        match decision {
            (decision, false, offered) if Trust::of(&decision).is_some() => {
                self.ask_keep(task, &decision, effects);
                ask.did = self.held(&decision);
                if let Some(d) = self.dispatches.iter_mut().find(|d| d.task == task) {
                    (d.to, d.ask) = (decision.task(), Some(ask));
                    (d.proposal, d.offered) = (Some(decision), offered);
                }
                self.tasks.set_state(task, State::NeedsYou);
            }
            (decision, ..) => self.ask_task_carry(task, decision, ask, By::Yours, effects),
        }
    }

    /// Send or Drop on a moved ask's proposal: checked again, as the model may have moved.
    fn ask_task_answer(&mut self, task: TaskId, send: bool, effects: &mut Vec<Effect>) {
        if self.tasks.live(task).is_none() {
            return;
        }
        let Some(d) = self.dispatches.iter_mut().find(|d| d.task == task) else { return };
        let Some((decision, mut ask)) = d.proposal.take().zip(d.ask.take()) else { return };
        let (since, to, offered) = (d.since, d.to, d.offered);
        match send {
            true => {
                let words = self.dispatches.iter().find(|d| d.task == task).map(|d| d.words.clone());
                // A new task's machine may be away.
                let own = matches!(decision, Decision::Idea { .. } | Decision::Todo { .. } | Decision::NewTask { .. });
                let again = own.then(|| (decision.clone(), ask.clone()));
                let decision = self.ask_sent(decision, &words.unwrap_or_default(), offered);
                let refused = matches!(decision, Decision::Nothing { .. });
                self.ask_task_carry(task, decision, ask, By::Sent, effects);
                // Its words are kept for another Send.
                if let Some((proposal, ask)) = again.filter(|_| refused) {
                    self.ask_again(task, proposal, ask);
                }
            }
            false => {
                if let (Some(to), Did::Held { text, .. }) = (to, ask.did) {
                    (ask.did, ask.done) = (Did::Dropped { text }, self.now.saturating_sub(since).max(ask.took));
                    self.run_keep(to, since, self.messages_before(to), What::Ask(ask));
                }
                self.ask_task_end(task, "Dropped: nothing sent".into(), State::Done)
            }
        }
    }

    /// `proposal`, not done, waits in its task for another Send.
    fn ask_again(&mut self, task: TaskId, proposal: Decision, ask: dispatch::Asked) {
        if let Some(d) = self.dispatches.iter_mut().find(|d| d.task == task) {
            (d.proposal, d.ask) = (Some(proposal), Some(ask));
        }
    }

    /// Carries out a moved ask's checked `decision`, `by` whose words: said in a notice and its
    /// preamble, its task done; after the user's Send a conversation on it goes over to the task it
    /// went on in.
    fn ask_task_carry(
        &mut self,
        task: TaskId,
        decision: Decision,
        ask: dispatch::Asked,
        by: By,
        effects: &mut Vec<Effect>,
    ) {
        let follow = by == By::Sent;
        let target = decision.task();
        let snooze = match decision {
            Decision::Snooze { task, minutes } => Some((task, minutes, self.snooze_ends(minutes))),
            _ => None,
        };
        // Refused (no decision read, or one the model no longer allows): the person's to see.
        let state = if matches!(decision, Decision::Nothing { .. }) { State::NeedsYou } else { State::Done };
        let Some((id, since, to)) = self.dispatches.iter().find(|d| d.task == task).map(|d| (d.id, d.since, d.to))
        else {
            return;
        };
        let (said, ask) = self.ask_bar_carry(decision, (id, since, ask), by, effects);
        // Kept for Make it a task.
        if ask.did == Did::NoAnswer
            && let Some(d) = self.dispatches.iter_mut().find(|d| d.task == task)
        {
            d.ask = Some(ask.clone());
        }
        // Send refused (its task done meanwhile): said where its words waited.
        if let (Some(to), Did::Not { .. }) = (to, &ask.did) {
            self.run_keep(to, since, self.messages_before(to), What::Ask(ask));
        }
        let cut: String = said.chars().take(160).collect();
        effects.push(Effect::Told { text: if cut == said { said.clone() } else { format!("{cut}…") } });
        // Snoozed only if the task now is: a refused snooze leaves nothing to undo.
        let snoozed = snooze
            .filter(|(of, _, until)| self.tasks.get(*of).and_then(crate::tasks::Task::snoozed_until) == Some(*until))
            .map(|(task, minutes, until)| Snoozed { task, minutes, until, undone: false, lost: false });
        if let Some(d) = self.dispatches.iter_mut().find(|d| d.task == task) {
            (d.target, d.snoozed) = (target, snoozed);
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

    /// The ask (`Asked::id`) moved into `task`.
    pub fn ask_moved(&self, task: TaskId) -> Option<u64> {
        self.dispatches.iter().find(|d| d.task == task).map(|d| d.id)
    }

    /// What the task a moved ask went into shows first: the words, the dispatcher's step, its
    /// proposal or outcome, the task it went on in. None: no ask's.
    pub fn ask_preamble(&self, task: TaskId) -> Option<Preamble> {
        let d = self.dispatches.iter().find(|d| d.task == task)?;
        let asking = match answered_in(d) {
            None => format!("Asking the dispatcher… {}s", self.now.saturating_sub(d.since) / 1_000),
            Some(took) => match d.proposal.is_some() && d.ask.as_ref().is_some_and(|ask| ask.after_brief()) {
                true => format!("The dispatcher answered in {took} · a brief was read, so it asks first"),
                false => format!("The dispatcher answered in {took}"),
            },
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
            here: self.kept_stays(d),
            new: d.may_be_new(),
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
            // Where it works there, said before the yes.
            Decision::NewTask { machine: Some(machine), repo: None, .. } => {
                format!(" on {machine}, in its home folder")
            }
            Decision::NewTask { machine: Some(machine), .. } => {
                format!("{repo} on {machine}, in a worktree if one can be made")
            }
            _ => repo,
        };
        let what = match shown.action {
            "message" => format!("Send to {title}"),
            "new_task" => {
                let later = matches!(decision, Decision::NewTask { later: true, .. });
                format!("{}: {}{repo}", if later { "File for later" } else { "Start task" }, tags.unwrap_or(title))
            }
            "idea" => "Keep the idea".into(),
            "todo" => "Add a to-do".into(),
            "here" => title,
            "snooze" => format!("Snooze {title}"),
            other => other.to_string(),
        };
        (what, shown.action)
    }

    /// When a snooze of `minutes` from now ends.
    fn snooze_ends(&self, minutes: u32) -> u64 {
        self.now.saturating_add(u64::from(minutes) * 60_000)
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

    /// The one line a moved ask that only arranged (a snooze) leaves under the conversation of the
    /// task it touched, with its Undo: no preamble that pretends a conversation happened.
    pub fn dispatch_note(&self, task: TaskId) -> Option<crate::chat_page::DispatchNote> {
        // The latest on this task: not a proposal whose own task was dismissed (its Send is gone with it).
        let on = |d: &&Dispatch| {
            let lost = d.proposal.is_some() && self.tasks.live(d.task).is_none();
            d.to.or(d.target) == Some(task) && !lost
        };
        let d = self.dispatches.iter().rev().find(on).filter(|d| d.proposal.is_none())?;
        let s = d.snoozed.as_ref()?;
        let quoted = ask_quote(&d.words);
        let did = if s.undone { "Snooze undone" } else { d.outcome.as_deref().unwrap_or("Snoozed") };
        Some(crate::chat_page::DispatchNote {
            id: d.id,
            text: format!("{did} · you said “{quoted}”"),
            undo: self.snooze_undo(s),
        })
    }

    /// Ask's card as the page draws it (`chat_page::AskSlip`), by its step (`ask_step`): the steps and
    /// lines of a block in a conversation (`slip_lines`), quoting the words heard.
    pub fn ask_slip(&self) -> Option<crate::chat_page::AskSlip> {
        use crate::board::{Line, Step as S, StepState};
        use crate::chat_page::AskSlip;
        let bar = self.ask_bar.as_ref()?;
        // Cheered: an idea kept, a task only once its agent starts.
        let cheer = match &bar.went {
            Some(Went::Idea(_)) => Some("idea"),
            Some(Went::Task { started: true, .. }) => Some("go"),
            _ => None,
        };
        let slip = |step, status: &str, heard: Option<&str>| AskSlip {
            id: bar.id,
            life: self.ask_life(),
            step,
            status: status.into(),
            time: String::new(),
            heard: heard.unwrap_or_default().into(),
            guess: String::new(),
            steps: Vec::new(),
            lines: Vec::new(),
            held: false,
            line: None,
            replies: None,
            about: None,
            choices: Vec::new(),
            offers: Vec::new(),
            stay: self.ask_stay_verb(),
            verb: "",
            cheer: None,
        };
        // The card of an answered ask, `bar.to` its agent.
        let answered = |step, status: &str, words| {
            let mut s = slip(step, status, words);
            if let Some(ask) = &bar.ask {
                (s.steps, s.lines) = self.slip_lines(ask, bar.to.as_deref().unwrap_or_default());
            }
            s
        };
        Some(match self.ask_step()? {
            Step::Listening => {
                let on = self.dictation.as_ref()?;
                let status = if on.press == Press::Closing { "Finishing" } else { "Listening" };
                let more = self.ask_more().map(|(words, _)| joined(words.chars().last(), on.settled(), words));
                let mut s = slip("listening", status, Some(more.as_deref().unwrap_or(on.settled())));
                s.guess = on.volatile().into();
                s.replies = bar.back.as_ref().and_then(|back| back.said.clone());
                let context = self.ask_more().map_or_else(|| self.ask_context(), |(_, context)| context.clone());
                s.about = self.ask_about(&context).filter(|_| s.replies.is_none());
                s.steps = vec![S::new("Heard", StepState::On), S::new("Decides", StepState::Todo)];
                s
            }
            Step::Asking { words, secs, said } => {
                let mut s = slip("asking", "Asking", Some(words));
                s.time = if secs > 0 { format!("{secs} s") } else { String::new() };
                s.line = Some(said.unwrap_or("Asking the dispatcher…").into());
                // As it listened: the card keeps its height.
                let context = bar.asked.as_ref().map(|asked| &asked.context);
                s.replies = context.and_then(|context| context.before.as_ref()).map(|(_, said)| said.clone());
                s.about = context.filter(|_| s.replies.is_none()).and_then(|context| self.ask_about(context));
                s.steps = vec![S::new("Heard", StepState::Done), S::new("Decides", StepState::On)];
                // The ask its answer will be of: a line opened now is open then, and no other ask's is.
                if let Some(asked) = &bar.asked {
                    (s.id, s.lines) = (asked.id, super::dispatch_rows::look_lines(&asked.looks, "", false));
                }
                s
            }
            Step::Proposal { words, decision } => {
                let to;
                let (status, verb) = match decision {
                    Decision::NewTask { .. } if bar.offered && self.here_busy() => {
                        ("This Mac is busy. Start it on another?", "Start there")
                    }
                    Decision::NewTask { .. } if bar.offered && self.no_room() => {
                        ("This Mac is at its limit. Start it on another?", "Start there")
                    }
                    Decision::NewTask { machine: Some(_), .. } => ("Start it on another machine?", "Start there"),
                    Decision::NewTask { later: true, .. } => ("File this task for later?", "File task"),
                    Decision::NewTask { .. } => ("Start this task?", "Start task"),
                    Decision::Message { task, .. } => {
                        to = format!("Send to “{}”?", self.named(&Subject::Task(*task)));
                        (to.as_str(), "Send")
                    }
                    Decision::Snooze { task, minutes } => {
                        let (name, time) = (self.named(&Subject::Task(*task)), remote_say::for_minutes(*minutes));
                        to = format!("Snooze “{name}” for {time}?");
                        (to.as_str(), "Snooze")
                    }
                    Decision::Idea { .. } => ("Keep this idea?", "Keep it"),
                    Decision::Todo { .. } => ("Add this to-do?", "Add to-do"),
                    Decision::Setting { .. } => ("Change this setting?", "Change it"),
                    here => {
                        to = format!("{}?", self.ask_here_shown(here).0);
                        (to.as_str(), "Do it")
                    }
                };
                // The user is not always talking to what they look at: a message may be a new task.
                let offers = match decision {
                    Decision::Message { .. } => vec!["task"],
                    _ if self.card_stays(bar) => vec!["here"],
                    _ => Vec::new(),
                };
                AskSlip { held: true, verb, offers, ..answered("held", status, words) }
            }
            Step::Outcome { words, said, here: true } => {
                let mut s = slip("done", said, words);
                s.steps = vec![S::new("Heard", StepState::Done), S::new("Done here", StepState::Done)];
                let heard =
                    words.map(|words| Line { icon: "you", text: format!("“{}”", clean(words)), ..Line::default() });
                let done = Line {
                    icon: "editor",
                    text: clean(bar.went.as_ref().and_then(Went::place).unwrap_or(said)),
                    quiet: "matched here, no dispatcher".into(),
                    ..Line::default()
                };
                s.lines = heard.into_iter().chain([done]).collect();
                s.offers = bar.went.iter().map(Went::offer).collect();
                s.cheer = cheer;
                s
            }
            Step::Outcome { words, said, here: false } => {
                // Done only for what was carried out: a filing still on its way, an answer or a
                // question back is not.
                let (step, status) = match bar.ask.as_ref().map(|ask| &ask.did) {
                    None | Some(Did::Not { .. } | Did::Held { .. } | Did::Dropped { .. }) => ("failed", "Not done"),
                    Some(Did::NoAnswer) => ("answer", "No answer"),
                    Some(Did::Filing { .. } | Did::Filed { .. } | Did::Doing { .. }) => ("sent", said),
                    Some(Did::Said { asks: false, .. }) => ("answer", "Answer"),
                    Some(Did::Said { asks: true, .. }) => ("answer", "Which one?"),
                    Some(Did::Sent { .. } | Did::Snoozed { .. } | Did::Done { .. }) => ("done", said),
                };
                let mut s = answered(step, status, words);
                s.cheer = cheer;
                s.choices = self.ask_choices();
                s.offers = match (bar.answers(), &bar.went) {
                    (true, _) => vec!["reply", "task"],
                    (_, Some(went)) => vec![went.offer()],
                    _ => Vec::new(),
                };
                s
            }
        })
    }

    /// The task on show as the user speaks: the dispatcher is told it. Its box is one key away.
    fn ask_about(&self, context: &Context) -> Option<String> {
        let task = self.tasks.get(context.task?)?;
        let key =
            if self.ask_listening().is_some() && self.dictate_target() == Some(Target::Reply(Subject::Task(task.id))) {
                " · Right ⌥ dictates into it"
            } else {
                ""
            };
        Some(format!("Over “{}”{key}", task.title))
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

    /// The agent `decision` goes to, if to one.
    fn decided_agent(&self, decision: &Decision) -> Option<String> {
        match decision {
            Decision::NewTask { agent, .. } => Some(agent.clone().unwrap_or_else(|| self.default_agent().to_string())),
            Decision::Message { task, .. } => Some(self.agent_of(*task)),
            _ => None,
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
    pub(super) fn ask_bar_submit(&mut self, text: String, voice: bool, effects: &mut Vec<Effect>) {
        if text.trim().is_empty() {
            return;
        }
        // "Clear the card": closed, what it held and waited for with it.
        if clears(&text) {
            (self.ask_bar, self.ask_left) = (None, None);
            return;
        }
        // More of an ask not answered yet: one ask, of what the user looked at then.
        if let Some((words, context)) = self.ask_more() {
            let (words, context) = (format!("{words}\n{}", text.trim()), context.clone());
            return self.ask_dispatch(words, context, voice, effects);
        }
        // "Idea: …" and "To-do: …": kept in the notes as said, no dispatcher.
        let id = self.ask_bar_asks + 1;
        let item = todo(&text).map(crate::spoken::one_line);
        let kept = match (idea(&text), item.filter(|words| words.chars().count() <= crate::todo::MAX_WORDS)) {
            (Some(idea), _) => Some(("Keeping your idea…", Effect::AskIdea { ask: id, text: idea.into() })),
            (_, Some(words)) => {
                Some(("Adding your to-do…", Effect::AskTodo { ask: id, note: None, change: Change::Add { words } }))
            }
            _ => None,
        };
        if let Some((said, effect)) = kept.filter(|_| self.projects.on) {
            self.ask_bar_asks = id;
            effects.push(effect);
            let asked = self.ask_bar.as_mut().and_then(|bar| bar.asked.take());
            let said = Some(said.into());
            self.ask_bar = Some(AskBar { said, asked, id, heard: Some(text), here: true, ..AskBar::default() });
            return;
        }
        // Said to the dispatcher's answer: it goes with what was asked and answered.
        let before = self.ask_bar.as_mut().and_then(|bar| bar.back.take()).and_then(|back| {
            let (heard, said) = (back.heard?, back.said?);
            Some(((back.context.whole(&heard), said), back.ask.is_some_and(|ask| ask.after_brief())))
        });
        // An ask still waiting: kept, done locally or not at all. One router at a time.
        let mut asked = self.ask_bar.as_mut().and_then(|bar| bar.asked.take());
        // Brought forward only if it runs: "show me the shortcuts" is ottospace's, not an app to start.
        let running = || brought(&text)?.into_iter().find(|app| self.app_runs(app));
        let local = intent(&text).or_else(|| running().map(|app| Intent::Open { app, region: None }));
        let bar = match local.and_then(|intent| self.ask_move(intent, effects)) {
            Some(said) => {
                if let Some(asked) = &mut asked {
                    asked.here = Some((said.clone(), self.now.saturating_sub(asked.since)));
                }
                AskBar { said: Some(said), asked, heard: Some(text), here: true, ..AskBar::default() }
            }
            None if asked.is_some() => AskBar { said: Some(STILL_ASKING.into()), asked, ..AskBar::default() },
            None => {
                let (before, read) = before.unzip();
                let context = Context { before, read: read.unwrap_or_default(), ..self.ask_context() };
                return self.ask_dispatch(text, context, voice, effects);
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
            if let Some(ask) = &mut bar.ask {
                let done = self.now.saturating_sub(bar.at).max(ask.took);
                (ask.did, ask.done) = (Did::Done { said: said.into() }, done);
            }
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
            bar.said = Some(said.clone());
            if let Some(ask) = &mut bar.ask {
                ask.did = Did::Not { why };
            }
        }
        let moved = self.dispatches.iter().filter(|d| d.outcome.as_ref() == Some(&saving)).map(|d| d.task);
        for task in moved.collect::<Vec<_>>() {
            self.ask_task_end(task, said.clone(), State::NeedsYou);
        }
    }

    /// Whether `app` runs: it has a window, or its bundle does run.
    pub(super) fn app_runs(&self, app: &str) -> bool {
        let named = |path: &String| bundle_name(path).is_some_and(|name| name.eq_ignore_ascii_case(app));
        window_of(&self.desktop.windows, app).is_some() || self.installed.1.iter().any(named)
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
                let (installed, running) = &self.installed;
                let running = running.iter().filter_map(|path| bundle_name(path));
                let mut names = installed.iter().map(|i| i.name.as_str()).chain(running);
                let listed = names.find(|n| n.eq_ignore_ascii_case(&app)).map(str::to_string);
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
    use crate::dispatch::Sought;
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
        assert_eq!(intent("hey, could you open slack, please?"), open("slack", None));
        // Anything else is the dispatcher's.
        for words in ["what did Sam ask me in Slack?", "open", "tile", "tile zoom and slack left", "bright", "please"] {
            assert_eq!(intent(words), None, "{words}");
        }
    }

    #[test]
    fn an_app_that_runs_is_brought_forward_with_no_dispatcher() {
        let running = |apps: &[&str]| {
            let mut m = with_task();
            let installed = |name: &str| crate::settings::Installed { name: name.into(), path: format!("/{name}.app") };
            let running = apps.iter().map(|name| format!("/{name}.app")).collect();
            let apps = vec![installed("Shortcuts"), installed("Notes")];
            m.update(Action::SetInstalled { apps, running }.sent_by(Origin::System));
            m
        };
        for (words, app) in [
            ("Hey, can you bring ottospace back to the foreground, please?", "ottospace"),
            ("bring back ottospace", "ottospace"),
            ("bring my ottospace window to the front", "ottospace"),
            ("show me ottospace.", "ottospace"),
            // Its whole name first.
            ("switch to My Notes", "my notes"),
        ] {
            let opened = submit(&mut running(&["ottospace", "My Notes", "Notes"]), words);
            assert_eq!(opened, [Effect::OpenApp { app: app.into(), front: true }], "{words}");
        }
        // Ottospace's own, though an app of the name is installed; and work on a word.
        for words in ["show me the shortcuts", "bring ottospace into the plan", "bring it back"] {
            assert!(dispatched(&submit(&mut running(&["ottospace"]), words), words), "{words}");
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
        m.update(Action::AskBarRouted { id, answer: Ok(answer.into()), given: given() }.sent_by(Origin::System))
    }

    /// What the shell says the router was sent.
    fn given() -> Given {
        Given { text: "every open task, and the words".into(), earlier: 1, ..Given::default() }
    }

    /// Its lines' times go up: the answer is timed by its look-ups' clock, not the model's, which ticks.
    #[test]
    fn an_answer_is_never_timed_before_its_look_ups() {
        let m = Model::default();
        let asked = Asked { words: "x".into(), context: m.ask_context(), ..Asked::default() };
        let ask = m.ask_record(&asked, &Given { ms: 2_300, ..given() }, None);
        assert_eq!((ask.took, ask.done), (2_300, 2_300));
        assert_eq!(m.ask_record(&asked, &given(), None).took, 0);
    }

    /// The blocks of `task`'s conversation while nothing was said in it: each one's name for the
    /// middle step, whether it is open, and its lines' words.
    fn blocks(m: &Model, task: TaskId) -> Vec<(String, bool, Vec<String>)> {
        let mut rows = Vec::new();
        m.dispatch_rows(&Subject::Task(task), &crate::transcript::Transcript::default(), &mut rows);
        let block = |row| match row {
            crate::chat_page::Row::Board { open, board, .. } => {
                (board.steps[1].name.clone(), open, board.lines.into_iter().map(|l| l.text).collect())
            }
            other => panic!("{other:?}"),
        };
        rows.into_iter().map(block).collect()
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
        assert_eq!(routed(&mut m, 1, filed), [Effect::AskFile { line, ask: 1, route: 1 }]);
        assert_eq!(said(&m), Some("Starting Fix the flaky test…"));
        // In a listed repository: `>repo` first, as the box reads it.
        m.update(Action::SetRepos { repos: vec![app()] }.sent_by(Origin::System));
        submit(&mut m, "fix it");
        let filed = r#"{"do":"new_task","title":"Fix it","text":"fix it","repo":"app"}"#;
        assert_eq!(
            routed(&mut m, 2, filed),
            [Effect::AskFile { line: ">app Fix it\nfix it".into(), ask: 2, route: 2 }]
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
        assert_eq!(
            (slip(&m).lines.last().map(|l| l.text.as_str()), slip(&m).cheer),
            (Some("app · new worktree"), Some("go"))
        );
        offer(&mut m, Offer::Open);
        assert_eq!((m.ask_bar.is_none(), m.talk.as_ref().map(|t| t.task.task())), (true, Some(Some(2))));
    }

    #[test]
    fn a_dispatched_task_over_the_limit_waits_for_room() {
        let mut m = with_repos();
        m.later.read = true;
        m.limits = crate::model::room::Limits { working: 1, curtain: 1 };
        m.update(Action::OpenCompose { text: "one".into() }.sent_by(Origin::User));
        m.update(Action::ComposeSubmit { open: true }.sent_by(Origin::User));
        assert_eq!(m.running_here(), 1);
        submit(&mut m, "fix the flaky test in app");
        let filed = r#"{"do":"new_task","title":"Fix the flaky test","text":"fix the flaky test","repo":"app"}"#;
        let filed = routed(&mut m, 1, filed);
        let effects = file(&mut m, &filed);
        assert!(!effects.iter().any(|e| matches!(e, Effect::AddWorktree { .. } | Effect::StartAgent { .. })));
        assert_eq!(said(&m), Some("Filed Fix the flaky test: starts when there's room"));
        // Room: it starts in the worktree it was filed for.
        m.limits.working = 2;
        let effects = m.update(Action::Tick { now: m.now + 1 }.sent_by(Origin::System));
        assert!(effects.iter().any(|e| matches!(e, Effect::AddWorktree { fresh: true, .. })), "{effects:?}");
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
        // Their own words: never called the dispatcher's.
        assert_eq!(slip(&m).lines[1].text, "It gave no reason.");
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
        for off in [
            "fix the test tomorrow morning",
            "tomorrow please fix the test",
            "fix the test an hour later",
            "leave the deploy for tomorrow",
            "schedule it for tonight",
        ] {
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
        for words in [
            "fix it, no changes in app",
            "fix it, make sure there are no changes in app",
            "fix it so there are no tests in app",
        ] {
            let answer = format!(r#"{{"do":"new_task","title":"{words}","text":"{words}","repo":"app"}}"#);
            assert!(!with_repos().remote_say_decide(&answer, words, &app, USER).1, "{words}");
        }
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
    fn a_to_do_is_added_in_the_users_words_and_undone() {
        assert_eq!(todo("To-do: buy milk"), Some("buy milk"));
        assert_eq!(todo("todo buy milk"), None);
        let add = |ask, words: &str| Effect::AskTodo { ask, note: None, change: Change::Add { words: words.into() } };
        let undo = || Change::Drop { line: 2, words: "water the made-up plants".into(), alike: vec![2] };
        let written = |ask, change: Change, written: Result<&str, &str>| {
            let undo = matches!(change, Change::Add { .. }).then(undo);
            let written = written.map(String::from).map_err(String::from);
            Action::AskTodoWritten { ask, change, written, undo }.sent_by(Origin::System)
        };
        let mut m = with_task();
        // No notes: nothing to add it to.
        submit(&mut m, "remind me to water the made-up plants");
        assert_eq!(routed(&mut m, 1, r#"{"do":"todo","text":"water the made-up plants"}"#), []);
        m.projects.on = true;
        submit(&mut m, "remind me to water the made-up plants");
        let added = routed(&mut m, 2, r#"{"do":"todo","text":"water the made-up plants"}"#);
        assert_eq!(added, [add(2, "water the made-up plants")]);
        let words = || "water the made-up plants".to_string();
        m.update(written(2, Change::Add { words: words() }, Ok("/n/todo.md")));
        assert_eq!((said(&m), slip(&m).step, slip(&m).offers), (Some("To-do added"), "done", vec!["undo"]));
        // Undo, once, and the user's alone.
        let click = Action::AskBarOffer { ask: 2, offer: Offer::Undo };
        assert_eq!(m.update(click.clone().sent_by(Origin::Socket)), []);
        let change = undo();
        let taken = Effect::AskTodo { ask: 2, note: Some("/n/todo.md".into()), change: change.clone() };
        assert_eq!(m.update(click.clone().sent_by(Origin::User)), [taken]);
        assert_eq!(m.update(click.sent_by(Origin::User)), []);
        m.update(written(2, change, Ok("/n/todo.md")));
        assert_eq!((said(&m), slip(&m).offers), (Some("To-do removed"), vec![]));
        // Words the router wrote, or a no it left out: a proposal, added on a yes.
        for (now, text) in [
            ("remind me about the plants", "sell the plants"),
            ("don't water the plants", "water the plants"),
            // A day puts a task off, not a to-do.
            ("remind me not to water the plants tomorrow", "water the plants tomorrow"),
            ("I can't water the plants", "water the plants"),
        ] {
            submit(&mut m, now);
            let ask = m.ask_bar_asks;
            assert_eq!(routed(&mut m, ask, &format!(r#"{{"do":"todo","text":"{text}"}}"#)), [], "{now}");
            assert_eq!((slip(&m).step, slip(&m).verb), ("held", "Add to-do"));
        }
        // Said as one: no dispatcher. Not written: its words stay on the card.
        assert_eq!(submit(&mut m, "to-do: buy made-up milk"), [add(7, "buy made-up milk")]);
        m.update(written(7, Change::Add { words: "buy made-up milk".into() }, Err("no room")));
        assert_eq!((slip(&m).step, slip(&m).heard.as_str()), ("failed", "to-do: buy made-up milk"));
        // As said, an emoji's joiners too.
        submit(&mut m, "remind me to buy a ❤\u{fe0f} card");
        let ask = m.ask_bar_asks;
        let added = routed(&mut m, ask, "{\"do\":\"todo\",\"text\":\"buy a ❤\u{fe0f} card\"}");
        assert_eq!(added, [add(ask, "buy a ❤\u{fe0f} card")]);
        // An earlier ask still waits: its answer takes the card, so the words go to a task.
        submit(&mut m, "what is next?");
        submit(&mut m, "to-do: call the made-up bank");
        m.update(written(10, Change::Add { words: "call the made-up bank".into() }, Err("no room")));
        assert_eq!(m.dispatches.last().map(|d| d.words.as_str()), Some("call the made-up bank"));
    }

    #[test]
    fn a_task_goes_under_a_project_of_the_notes_no_task_names_yet() {
        let mut m = with_task();
        let project = crate::projects::Project {
            path: "/n/projects/atlas".into(),
            title: "Atlas".into(),
            note: None,
            modified: 1,
            front: Default::default(),
        };
        let set = Action::SetProjects { on: true, listed: vec![project], areas: vec![], ideas: None };
        m.update(set.sent_by(Origin::System));
        let words = "fix the atlas map";
        submit(&mut m, words);
        let answer = r#"{"do":"new_task","title":"fix the atlas map","text":"fix the atlas map","project":"atlas"}"#;
        let filed = routed(&mut m, 1, answer);
        assert!(matches!(&filed[..], [Effect::AskFile { line, .. }] if line.contains("#atlas")), "{filed:?}");
        // The router is told of it for Ask alone: a device reads only what tasks name.
        for (machines, told) in [(true, true), (false, false)] {
            let context = Context { machines, ..Context::default() };
            assert_eq!(
                m.remote_say_input(words, &context, USER, &|s: &str| s.to_string()).contains("projects: atlas"),
                told
            );
            let (decision, _) = m.remote_say_decide(answer, words, &context, USER);
            assert_eq!(matches!(decision, Decision::NewTask { .. }), told, "{decision:?}");
        }
    }

    #[test]
    fn a_new_request_over_an_answer_is_told_alone_and_a_correction_never_sends_what_was_said_before() {
        let over = |now: &str| {
            let mut m = with_task();
            m.projects.on = true;
            submit(&mut m, "what happens later?");
            routed(&mut m, 1, r#"{"do":"reply","task":null,"text":"Nothing planned."}"#);
            m.update(Action::SayToggle { id: "d1".into(), at: 0 }.sent_by(Origin::User));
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
        // Nor with the task on show, whose agent is told the user's own words at once.
        let told = |now: &str| {
            let before = Some(("tell it to deploy".to_string(), "To production?".to_string()));
            let shown = Context { task: Some(1), before, machines: true, ..Context::default() };
            let answer = format!(r#"{{"do":"message","task":1,"text":"tell it to deploy {now}"}}"#);
            with_task().remote_say_decide(&answer, now, &shown, USER).1
        };
        assert!(told("yes, do it"));
        for no in ["no, leave it", "nah, leave it", "cancel that", "forget it"] {
            assert!(!told(no), "{no}");
        }
        // A short answer goes on with what it answers.
        let mut m = over("yes, do it");
        let filed = routed(&mut m, 2, r#"{"do":"new_task","title":"Yes, do it","text":"yes, do it"}"#);
        assert!(!matches!(&filed[..], [Effect::AskFile { line, .. }] if !line.contains("later")), "{filed:?}");
        // A new request in few words, or said politely, is told alone too; an idea as well.
        for (now, text) in [
            ("fix login bug", "fix login bug"),
            ("please fix the login bug", "please fix the login bug"),
            ("can you fix the login bug", "fix the login bug"),
        ] {
            let mut m = over(now);
            let filed = routed(&mut m, 2, &format!(r#"{{"do":"new_task","title":"Fix login bug","text":"{text}"}}"#));
            assert!(matches!(&filed[..], [Effect::AskFile { line, .. }] if !line.contains("later")), "{filed:?}");
        }
        let mut m = over("a pet for the city");
        let kept = routed(&mut m, 2, r#"{"do":"idea"}"#);
        assert!(matches!(&kept[..], [Effect::AskIdea { text, .. }] if text == "a pet for the city"), "{kept:?}");
        for back in ["save that as an idea", "make a note of that"] {
            let mut m = over(back);
            let kept = routed(&mut m, 2, r#"{"do":"idea"}"#);
            assert!(matches!(&kept[..], [Effect::AskIdea { text, .. }] if text.contains("later")), "{kept:?}");
        }
    }

    /// A reply that says no, or that drops a "don't start yet", starts nothing by itself.
    #[test]
    fn a_reply_never_starts_what_it_rejects_or_what_was_put_off() {
        let waits = |before: &str, now: &str, title: &str, text: &str| {
            let mut m = with_task();
            submit(&mut m, before);
            routed(&mut m, 1, r#"{"do":"none","why":"Which one?"}"#);
            m.update(Action::SayToggle { id: "d1".into(), at: 0 }.sent_by(Origin::User));
            submit(&mut m, now);
            let answer = format!(r#"{{"do":"new_task","title":"{title}","text":"{text}"}}"#);
            routed(&mut m, 2, &answer).is_empty() && m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some())
        };
        assert!(waits("Could you fix login?", "No, leave it.", "Fix login", "fix login"));
        let late = "fix the broken login screen";
        assert!(waits("don't start yet, file a task", late, "Fix the broken login screen", late));
        assert!(waits("can you file a task but don't start yet?", late, "Fix the broken login screen", late));
        let no = "don't deploy production";
        assert!(waits("should we deploy?", no, "Don't deploy production", no));
        assert!(waits("could you fix login", "Nah, leave it", "Fix login", "could you fix login"));
        assert!(!waits("could you fix login", "yes, do it", "Fix login", "could you fix login"));
    }

    /// The user looks at a task but speaks of something else: never sent to it unasked, and the card
    /// says where it would go and makes it a new task instead.
    #[test]
    fn words_of_something_else_wait_and_may_be_a_new_task() {
        let shown = Context { task: Some(1), machines: true, ..Context::default() };
        let sent = |words: &str| {
            let answer = format!(r#"{{"do":"message","task":1,"text":"{words}"}}"#);
            with_task().remote_say_decide(&answer, words, &shown, USER).1
        };
        for other in
            ["one other thing I'd like to explore is a diff view", "new task, add an export", "separately, fix it"]
        {
            assert!(!sent(other), "{other}");
        }
        for other in
            ["I'd also like to explore a diff view", "one other quick thing, a diff view", "new - task: a diff view"]
        {
            assert!(!sent(other), "{other}");
        }
        // Nor by the go-ahead to it.
        let before = Some(("one other thing I'd like is a diff view".to_string(), "Which one?".to_string()));
        let both = r#"{"do":"message","task":1,"text":"one other thing I'd like is a diff view yes, do it"}"#;
        assert!(!with_task().remote_say_decide(both, "yes, do it", &Context { before, ..shown.clone() }, USER).1);
        assert!(sent("also add a test for that"));

        let mut m = with_task();
        let words = "explore a button that flips to the diff";
        submit(&mut m, words);
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"look at a diff button"}"#);
        let card = slip(&m);
        assert_eq!((card.status.as_str(), card.verb), ("Send to “Rebase it”?", "Send"));
        assert_eq!(card.offers, ["task"]);
        let new = |m: &mut Model| m.update(Action::AskBarOffer { ask: 1, offer: Offer::Task }.sent_by(Origin::User));
        assert_eq!(new(&mut m), [], "not armed yet, as Send");
        tick(&mut m, 1_000);
        tick(&mut m, 1_000 + ARM_MS);
        let filed = new(&mut m);
        assert!(
            matches!(&filed[..], [Effect::AskFile { line, .. }] if line.contains("flips to the diff")),
            "{filed:?}"
        );
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_none()), "nothing is left to send");
    }

    /// New task starts what the user said, as they said it: when, where, and with what it goes on from.
    #[test]
    fn a_new_task_instead_of_a_message_keeps_what_was_said() {
        let of = |before: Option<&str>, heard: &str| {
            let before = before.map(|said| (said.to_string(), "Which?".to_string()));
            let context = Context { repo: Some("app".into()), before, ..Context::default() };
            match with_repos().ask_new_task(&remote_say::theirs(heard, &context), &context) {
                Decision::NewTask { text, repo, later, .. } => (text, repo.unwrap_or_default(), later),
                other => panic!("{other:?}"),
            }
        };
        let (_, repo, later) = of(None, "new task in web, add an export, but don't start it yet");
        assert_eq!((repo.as_str(), later), ("web", true));
        assert_eq!(of(None, "add an export, not in web").1, "app");
        assert_eq!(of(None, "add an export, not in app").1, "");
        let alone = "okay, another thing I'd like is a diff view";
        assert_eq!(of(Some("what is the rebase waiting for"), alone).0, alone);
        for (before, reply) in [
            ("deploy the site", "use staging not production"),
            ("add a dark mode toggle", "put it on the settings one"),
            ("add a dark mode toggle", "yes, a new task"),
        ] {
            assert!(of(Some(before), reply).0.starts_with(before), "{reply}");
        }
    }

    /// Left alone, the message waits in Needs you: New task is there too.
    #[test]
    fn a_message_that_waits_in_needs_you_may_still_be_a_new_task() {
        let mut m = with_task();
        submit(&mut m, "explore a diff button");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"look at a diff button"}"#);
        tick(&mut m, 1_000);
        tick(&mut m, 900_000);
        let kept = m.dispatches[0].task;
        assert!(m.ask_preamble(kept).unwrap().new);
        let filed = m.update(Action::AskBarOffer { ask: 1, offer: Offer::Task }.sent_by(Origin::User));
        let files = |e: &Effect| matches!(e, Effect::AskFile { line, .. } if line.contains("explore a diff button"));
        assert!(filed.iter().any(files), "{filed:?}");
        assert!(!m.ask_preamble(kept).is_some_and(|p| p.new), "answered once");
    }

    #[test]
    fn a_priority_said_is_the_one_kept() {
        let rank = |words: &str| {
            let answer = format!(r#"{{"do":"new_task","title":"fix login","text":"{words}","priority":1}}"#);
            let ask = Context { machines: true, ..Context::default() };
            match with_task().remote_say_decide(&answer, words, &ask, USER).0 {
                Decision::NewTask { priority, .. } => priority,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            (rank("fix login p9"), rank("fix login p1"), rank("fix login, urgent")),
            (Some(9), Some(1), Some(1))
        );
        assert_eq!(rank("p1, no, make it p3: fix login"), Some(3));
        assert_eq!(rank("fix login"), None);
    }

    /// The card's next step comes under a pointer that never moved: its time still stands.
    #[test]
    fn a_step_under_a_resting_pointer_waits() {
        let mut m = with_task();
        submit_open(&mut m, "what is next?");
        hover(&mut m, true);
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"rebase it"}"#);
        tick(&mut m, 1_000);
        tick(&mut m, 900_000);
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()), "still on the card");
        hover(&mut m, false);
        tick(&mut m, 901_000);
        tick(&mut m, 2_000_000);
        assert_eq!(m.ask_bar, None, "its time went on once the pointer left");
    }

    #[test]
    fn an_answer_is_replied_to_with_what_was_said_before() {
        let mut m = with_task();
        submit(&mut m, "could it pause music");
        routed(&mut m, 1, r#"{"do":"none","why":"Do you want that built?"}"#);
        assert_eq!(slip(&m).offers, ["reply", "task"]);
        let say = |m: &mut Model, id: &str| m.update(Action::SayToggle { id: id.into(), at: 0 }.sent_by(Origin::User));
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
        m.update(Action::AskBarLater.sent_by(Origin::User));
        assert_eq!(m.update(Action::AskBarConfirm.sent_by(Origin::User)), []);
    }

    #[test]
    fn a_reply_or_a_failure_is_said_and_a_stale_answer_dropped() {
        let mut m = with_task();
        submit(&mut m, "what is next?");
        assert_eq!(routed(&mut m, 1, r#"{"do":"reply","task":1,"text":"Rebase it waits on you."}"#), []);
        assert_eq!(said(&m), Some("Rebase it waits on you."));
        submit(&mut m, "what is next?");
        let failed = Action::AskBarRouted { id: 2, answer: Err("it took too long".into()), given: Given::default() };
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
        let say = |m: &mut Model| drop(m.update(Action::SayToggle { id: "s".into(), at: 1 }));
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
        assert_eq!(routed(&mut m, 1, filed), [Effect::AskFile { line: "Fix it\nfix it".into(), ask: 1, route: 1 }]);
        // Answered, the next goes to a router of its own.
        assert!(dispatched(&submit(&mut m, "fix it now"), "fix it now"));
    }

    #[test]
    fn only_the_shell_answers_an_ask() {
        let m = with_task();
        let answer = Action::AskBarRouted { id: 1, answer: Ok(String::new()), given: Given::default() };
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
        m.update(Action::SayToggle { id: "d1".into(), at: 0 }.sent_by(Origin::User));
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

    /// The shell painted the answer now, or it is out of sight.
    fn drawn(m: &mut Model, on: bool) {
        let at = on.then_some(m.now);
        m.update(Action::AskBarDrawn { at }.sent_by(Origin::System));
    }

    /// An answer on show since 1 s.
    fn answer(m: &mut Model) {
        submit(m, "could it pause music");
        let id = m.ask_bar_asks;
        routed(m, id, r#"{"do":"none","why":"Out of reach."}"#);
        tick(m, 1_000);
        drawn(m, true);
    }

    #[test]
    fn enter_makes_an_answer_a_task_once_and_only_armed() {
        let mut m = with_task();
        answer(&mut m);
        assert_eq!(slip(&m).offers, ["reply", "task"]);
        // It says so from the start, as Send, and takes it `ARM_MS` on.
        assert_eq!((m.ask_makes(), keys(&m), m.ask_bar_due()), (true, (true, false), Some(1_000 + ARM_MS)));
        assert_eq!(key(&mut m, true), []);
        tick(&mut m, 1_000 + ARM_MS);
        let own = m.ask_keys();
        assert!(own.enter && !own.send && !own.hold, "no ⌘↵ from another app: {own:?}");
        assert_eq!(m.update(Action::AskBarKey { enter: true, chord: true }.sent_by(Origin::User)), []);
        assert_eq!(m.update(Action::AskBarKey { enter: true, chord: false }.sent_by(Origin::Socket)), []);
        let filed = key(&mut m, true);
        assert!(matches!(&filed[..], [Effect::AskFile { line, .. }] if line == "could it pause music"), "{filed:?}");
        // Its receipt passes ↵ on.
        drawn(&mut m, true);
        tick(&mut m, 1_000 + 2 * ARM_MS);
        assert_eq!((keys(&m).1, m.ask_makes(), key(&mut m, true)), (false, false, vec![]));
        // Out of sight (another app in front, not painted yet), its time starts again.
        let mut m = with_task();
        answer(&mut m);
        drawn(&mut m, false);
        tick(&mut m, 60_000);
        assert!(!m.ask_keys().enter && !m.ask_drawn());
        drawn(&mut m, true);
        assert!(!m.ask_keys().enter);
        tick(&mut m, 60_000 + ARM_MS);
        assert!(m.ask_keys().enter);
        assert_eq!(m.refusal(&Action::AskBarDrawn { at: Some(0) }, Origin::Socket), Some(SHELLS_ALONE));
        // Painted since the model last read the time: armed from the paint.
        let mut m = with_task();
        answer(&mut m);
        drawn(&mut m, false);
        m.update(Action::AskBarDrawn { at: Some(1_600) }.sent_by(Origin::System));
        tick(&mut m, 1_600 + ARM_MS - 1);
        assert!(!m.ask_keys().enter);
        tick(&mut m, 1_600 + ARM_MS);
        assert!(m.ask_keys().enter);
    }

    #[test]
    fn enter_is_the_places_the_user_went_on_in() {
        let armed = |m: &mut Model| {
            answer(m);
            tick(m, 1_000 + ARM_MS);
            m.ask_keys().enter
        };
        let elsewhere = |m: &mut Model| m.update(Action::AskBarElsewhere.sent_by(Origin::User));
        // Typed or clicked elsewhere: for good on this card; Esc and the button stay.
        let mut m = with_task();
        assert!(armed(&mut m) && m.ask_elsewhere_due());
        elsewhere(&mut m);
        tick(&mut m, 60_000);
        assert_eq!((keys(&m), m.ask_makes(), m.ask_elsewhere_due()), ((true, false), false, false));
        assert_eq!(key(&mut m, true), []);
        assert_eq!(offer(&mut m, Offer::Task).len(), 1);
        // While it was asked: the same. The next ask's is the card's again.
        let mut m = with_task();
        submit(&mut m, "could it pause music");
        elsewhere(&mut m);
        routed(&mut m, 1, r#"{"do":"none","why":"Out of reach."}"#);
        drawn(&mut m, true);
        tick(&mut m, 1_000 + ARM_MS);
        assert!(!m.ask_keys().enter && armed(&mut m));
        // While it listened, or before a reply given up: kept too.
        let say = |m: &mut Model, id: &str| m.update(Action::SayToggle { id: id.into(), at: 0 }.sent_by(Origin::User));
        for before in [true, false] {
            let mut m = with_task();
            submit(&mut m, "could it pause music");
            if before {
                elsewhere(&mut m);
            }
            say(&mut m, "d1");
            if !before {
                elsewhere(&mut m);
            }
            m.update(Action::DictateCancel.sent_by(Origin::User));
            m.update(Action::DictateClosed { id: "d1".into() }.sent_by(Origin::System));
            routed(&mut m, 2, r#"{"do":"none","why":"Out of reach."}"#);
            assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.answers() && bar.elsewhere), "{before}");
        }
        // Under the curtain it shows none.
        let mut m = with_task();
        assert!(armed(&mut m));
        m.update(Action::CurtainDraw { now: 2_000, seed: 7 }.sent_by(Origin::User));
        assert!(!m.ask_makes() && !m.ask_keys().enter);
    }

    /// Told that a key went elsewhere, before the key arrives: the mode or menu it is for stays.
    #[test]
    fn a_key_gone_elsewhere_ends_no_mode() {
        let mut m = with_task();
        submit(&mut m, "could it pause music");
        let target = crate::ax::Target {
            frame: Frame { x: 0., y: 0., w: 20., h: 20. },
            source: crate::ax::Source::Own { id: "c0".into() },
            clip: None,
            key: None,
            beside: false,
        };
        for enter in [Action::Sneak { targets: vec![target] }, Action::MarkPrefix] {
            m.update(enter.sent_by(Origin::User));
            let was = (m.sneak.is_some(), m.mark_input.is_some());
            assert!(was.0 || was.1);
            m.ask_bar.as_mut().unwrap().asked.as_mut().unwrap().elsewhere = false;
            m.update(Action::AskBarElsewhere.sent_by(Origin::User));
            assert!(!m.ask_elsewhere_due());
            assert_eq!((m.sneak.is_some(), m.mark_input.is_some()), was);
        }
    }

    /// ↵ is the card's only where it does nothing else.
    #[test]
    fn enter_stays_with_what_has_a_use_for_it() {
        use crate::transcript::{Event, Outcome};
        let armed = |m: &mut Model| {
            answer(m);
            tick(m, 1_000 + ARM_MS);
            m.ask_keys().enter
        };
        // A conversation with nothing written: the card's. A message begun in it: its own.
        let mut m = with_task();
        let one = Subject::Task(1);
        m.update(Action::TaskTalk { id: 1 }.sent_by(Origin::User));
        m.update(Action::TalkStart.sent_by(Origin::User));
        m.update(Action::AgentStarted { task: one.clone(), session: None, at: 1 }.sent_by(Origin::System));
        let done = vec![Event::TurnFinished { outcome: Outcome::Completed }];
        m.update(Action::AgentEvents { task: one, events: done, at: 2 }.sent_by(Origin::System));
        assert!(m.mode() == super::super::Mode::Talk && m.shown_draft_chat().is_some());
        assert!(armed(&mut m));
        // This week's focus, asked for over it: its ↵.
        m.update(Action::FocusEditOpen.sent_by(Origin::User));
        assert!(m.focus_edit.is_some() && m.mode() == super::super::Mode::Talk && m.ask_covered());
        assert!(!m.ask_keys().enter && !m.ask_makes());
        m.focus_edit = None;
        assert!(m.ask_makes());
        // The editor kept up over it, begun for another conversation's message.
        m.update(Action::EditorOpen.sent_by(Origin::User));
        assert!(m.editor_keys() && m.ask_covered() && !m.ask_makes() && !m.enter_idle());
        m.editing = None;
        assert!(m.ask_makes());
        // A line break alone is a message begun.
        let edit = crate::edit::Edit::Replace { range: None, text: "\n".into() };
        m.update(Action::FieldEdit { edit }.sent_by(Origin::User));
        assert!(!m.ask_keys().enter && !m.ask_makes());
        // A pane with keys of its own: a terminal, a file, a checkout's tree. An empty one has none.
        for (kind, makes) in [
            (super::super::Kind::Terminal, false),
            (super::super::Kind::File { path: "/a.rs".into() }, false),
            (super::super::Kind::Explorer { root: "/a".into() }, false),
            (super::super::Kind::Empty, true),
        ] {
            let mut m = with_task();
            // Not the user's split: an empty pane of theirs opens the new-task box.
            m.update(Action::Split { axis: super::super::Axis::Right, kind: kind.clone() }.sent_by(Origin::Socket));
            assert_eq!((armed(&mut m), m.ask_makes()), (makes, makes), "{kind:?}");
        }
    }

    #[test]
    fn the_panel_holds_the_keyboard_only_while_say_anything_listens() {
        let hold = |m: &Model| m.ask_keys().hold;
        let toggle = |m: &mut Model, at| {
            m.update(Action::SayToggle { id: "d2".into(), at }.sent_by(Origin::User));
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
        // ⌘⌘ listens for more and holds it, pressed again too; ↵ sends, or ⌘↵ from another app.
        toggle(&mut m, 5_000);
        toggle(&mut m, 9_000);
        assert!(hold(&m));
        m.update(Action::AskBarKey { enter: true, chord: true }.sent_by(Origin::User));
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
        let stage = crate::dictation::Stage::Ask(m.dispatcher(true).expect("Claude's"));
        m.dictate_card = Some(crate::dictation::Card { id: 0, pane: 1, words: "ls".into(), stage });
        assert!(!hold(&m));
    }

    /// Esc is a terminal's, and what covers the panes keeps it; a conversation typed in gives it up.
    #[test]
    fn esc_closes_the_card_unless_a_terminal_has_the_keyboard() {
        let mut m = with_task();
        m.update(
            Action::Split { axis: super::super::Axis::Right, kind: super::super::Kind::Terminal }.sent_by(Origin::User),
        );
        submit(&mut m, "what is next?");
        assert!(m.keyboard_terminal().is_some() && !m.ask_keys().escape);
        m.keys = true;
        assert!(!m.ask_keys().escape, "the key reference closes first");
        m.keys = false;
        m.talk = Some(crate::talk::Talk { task: crate::talk::Subject::Task(1), open: true, keys: true });
        assert!(m.mode() == super::super::Mode::Talk && m.ask_keys().escape);
        key(&mut m, false);
        assert_eq!(m.ask_bar, None);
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
            m.update(
                Action::AskBarRouted { id: 2 + n as u64, answer, given: Given::default() }.sent_by(Origin::System),
            );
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
        let told = Effect::Told { text: "Send to Rebase it? ⌘J".into() };
        assert!(kept.contains(&told), "{kept:?}");
        assert_eq!((m.ask_bar.is_none(), m.ask_keys()), (true, AskKeys::default()));
        assert_eq!(state(&m, 2), Some((State::NeedsYou, true)));
        assert_eq!(m.ask_preamble(2).unwrap().proposal.as_deref(), Some("Send to Rebase it: “hurry up”"));
        // Sent from there, once.
        let sent = m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        assert!(sent.contains(&Effect::Told { text: "Sent to Rebase it".into() }), "{sent:?}");
        assert_eq!(state(&m, 2), Some((State::Done, true)));
    }

    /// The user's own words are never lost: kept from its task as from the card.
    #[test]
    fn an_idea_or_a_to_do_unanswered_waits_in_a_task_with_its_words() {
        let idea = Decision::Idea { text: "a city with weather".into() };
        let todo = Decision::Todo { text: "water the made-up plants before Friday".into() };
        for (proposal, says, kept) in [
            (idea, "Keep the idea “a city with weather”? ⌘J", "Keep the idea: “a city with weather”"),
            (
                todo,
                "Add a to-do “water the made-up plants…”? ⌘J",
                "Add a to-do: “water the made-up plants before Friday”",
            ),
        ] {
            for away in [false, true] {
                let mut m = with_task();
                m.projects.on = true;
                front(&mut m, !away);
                submit(&mut m, "something said");
                routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
                m.ask_bar.as_mut().unwrap().proposal = Some(proposal.clone());
                tick(&mut m, 100_000);
                assert!(m.ask_life().is_some_and(|life| life.keeps));
                let gone = m.update(Action::Tick { now: 100_000 + PROPOSAL_MS }.sent_by(Origin::System));
                let told = Effect::Told { text: says.into() };
                assert!(gone.contains(&told), "{gone:?}");
                assert_eq!((m.ask_bar.is_none(), state(&m, 2)), (true, Some((State::NeedsYou, true))));
                assert_eq!(m.ask_preamble(2).unwrap().proposal.as_deref(), Some(kept));
                // Said again as the user comes back.
                assert_eq!(front(&mut m, true), if away { vec![told] } else { vec![] });
                let sent = m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
                let writes = |e: &Effect| matches!(e, Effect::AskIdea { ask: 1, .. } | Effect::AskTodo { ask: 1, .. });
                assert!(sent.iter().any(writes), "{sent:?}");
                assert_eq!(state(&m, 2), Some((State::Done, true)));
                // Not written: its words wait for another Send.
                let written = match proposal.clone() {
                    Decision::Idea { text } => Action::AskIdeaFiled { ask: 1, text, filed: Err("no room".into()) },
                    Decision::Todo { text: words } => {
                        let (change, written) = (Change::Add { words }, Err("no room".into()));
                        Action::AskTodoWritten { ask: 1, change, written, undo: None }
                    }
                    other => unreachable!("{other:?}"),
                };
                m.update(written.sent_by(Origin::System));
                let waits = |m: &Model| {
                    assert_eq!(state(m, 2), Some((State::NeedsYou, true)));
                    assert_eq!(m.ask_preamble(2).unwrap().proposal.as_deref(), Some(kept));
                };
                waits(&m);
                // Nor with the notes gone; back, it is sent.
                let send = || Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User);
                m.projects.on = false;
                assert!(!m.update(send()).iter().any(writes));
                waits(&m);
                m.projects.on = true;
                assert!(m.update(send()).iter().any(writes));
            }
        }
        // Wide letters take the room of two.
        let wide = Decision::Todo { text: "水".repeat(30) };
        let told = Effect::Told { text: format!("Add a to-do “{}…”? ⌘J", "水".repeat(12)) };
        assert_eq!(with_task().ask_waits(&wide), told);
    }

    /// The tasks as the next start reads them, each from its file and its private one.
    fn restarted(m: &Model) -> Model {
        let read = |task: &crate::tasks::Task| {
            let mut read = serde_json::from_value(task.file_json()).unwrap();
            dispatch::put_back(&mut read, &dispatch::written(task, None));
            read
        };
        let mut next = model();
        next.projects.on = true;
        let tasks = m.tasks.list.iter().map(read).collect();
        next.update(Action::RestoreTasks { tasks, floor: 0 }.sent_by(Origin::System));
        tick(&mut next, 900_000);
        next
    }

    #[test]
    fn a_proposal_that_waits_in_its_task_waits_there_after_a_restart() {
        let message = r#"{"do":"message","task":1,"text":"hurry up"}"#;
        let task = r#"{"do":"new_task","title":"Fix the login","text":"fix the login"}"#;
        let token = format!("ghp_{}", "a1B2".repeat(9));
        let todo = Decision::Todo { text: format!("rotate {token}") };
        let kept = |words: &str, answer: &str, proposal: Option<Decision>| {
            let mut m = with_task();
            m.projects.on = true;
            submit(&mut m, words);
            routed(&mut m, 1, answer);
            let bar = m.ask_bar.as_mut().unwrap();
            bar.proposal = proposal.or(bar.proposal.take());
            tick(&mut m, 100_000);
            tick(&mut m, 100_000 + PROPOSAL_MS);
            assert!(m.tasks.get(2).unwrap().waits.is_some());
            m
        };
        let new = serde_json::from_str(task).unwrap();
        let asks = [
            kept("tell the rebase to hurry", message, None),
            kept("something about the login", message, Some(new)),
            kept("put that on my list", message, Some(todo)),
        ];
        for m in asks {
            let mut next = restarted(&restarted(&m));
            assert_eq!(state(&next, 2), Some((State::NeedsYou, true)));
            assert_eq!(next.ask_preamble(2), m.ask_preamble(2));
            // A new ask's answer is never taken for its own.
            // Shown as it is sent, its credential too.
            let held = m.held(m.dispatches[0].proposal.as_ref().unwrap());
            assert_eq!(next.dispatches[0].ask.as_ref().unwrap().did, held);
            submit(&mut next, "what is next?");
            assert!(next.ask_bar.as_ref().unwrap().asked.as_ref().unwrap().id > next.dispatches[0].id);
            let send = Action::AskTaskAnswer { task: 2, send: true };
            let sent = next.update(send.clone().sent_by(Origin::User));
            // A credential in it goes as it was said.
            let whole = |e: &Effect| match e {
                Effect::AskTodo { change: Change::Add { words }, .. } => words.contains(&token),
                Effect::AskFile { line, .. } => line.contains("login"),
                Effect::Told { text } => text == "Sent to Rebase it",
                _ => false,
            };
            assert!(sent.iter().any(whole), "{sent:?}");
            // Answered, it is asked no more.
            assert!(next.tasks.get(2).unwrap().waits.is_none());
            let mut last = restarted(&next);
            assert!(last.dispatches.is_empty() && state(&last, 2) == Some((State::Done, true)));
            assert_eq!(last.update(send.sent_by(Origin::User)), []);
        }
        // Its machine gone: a new task's words wait on.
        let gone = r#"{"do":"new_task","title":"Fix it","text":"fix it","machine":"atlas"}"#;
        let mut m = restarted(&kept("something about the login", message, serde_json::from_str(gone).ok()));
        let waits = m.ask_preamble(2).unwrap().proposal;
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        assert_eq!((state(&m, 2), m.ask_preamble(2).unwrap().proposal), (Some((State::NeedsYou, true)), waits));
        // Dropped too; and done by hand while it waited.
        for by_hand in [false, true] {
            let mut m = kept("tell the rebase to hurry", message, None);
            match by_hand {
                false => drop(m.update(Action::AskTaskAnswer { task: 2, send: false }.sent_by(Origin::User))),
                true => m.tasks.set_state(2, State::Done),
            }
            assert!(restarted(&m).dispatches.is_empty());
        }
    }

    #[test]
    fn a_proposal_on_the_card_as_ottospace_quits_waits_after_the_restart() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        assert_eq!(m.update(Action::Quit.sent_by(Origin::User)).last(), Some(&Effect::Quit));
        let next = restarted(&m);
        assert_eq!(state(&next, 2), Some((State::NeedsYou, true)));
        assert_eq!(next.ask_preamble(2).unwrap().proposal.as_deref(), Some("Send to Rebase it: “hurry up”"));
        // Quit as more is said to it, too; its words in no notice.
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        m.update(Action::SayToggle { id: "d1".into(), at: 0 }.sent_by(Origin::User));
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.back.is_some()));
        let quit = m.update(Action::Quit.sent_by(Origin::User));
        assert!(!quit.iter().any(|e| matches!(e, Effect::Told { .. })), "{quit:?}");
        assert_eq!(state(&restarted(&m), 2), Some((State::NeedsYou, true)));
        // A setting's is stale by then.
        let mut m = with_task();
        submit(&mut m, "hide it please, the dock");
        routed(&mut m, 1, r#"{"do":"setting","key":"hide_dock","value":true}"#);
        assert_eq!(m.update(Action::Quit.sent_by(Origin::User)), [Effect::Quit]);
        assert_eq!(m.tasks.list.len(), 1);
    }

    /// A window, a setting or a command is stale once left: dropped and said, no task of it.
    #[test]
    fn a_change_of_ottospace_unanswered_is_dropped_and_said() {
        let mut m = with_task();
        submit(&mut m, "hide the dock");
        routed(&mut m, 1, r#"{"do":"setting","key":"hide_dock","value":true}"#);
        let tasks = m.tasks.list.len();
        tick(&mut m, 100_000);
        assert_eq!(m.ask_life(), Some(Life { left: 30, of: 30, paused: false, keeps: false }));
        let dropped = m.update(Action::Tick { now: 100_000 + PROPOSAL_MS }.sent_by(Origin::System));
        let said =
            |e: &Effect| matches!(e, Effect::Told { text } if text.starts_with("Not done, no answer: hide_dock"));
        assert!(dropped.iter().any(said), "{dropped:?}");
        assert_eq!((&m.ask_bar, m.tasks.list.len(), m.dispatches.len()), (&None, tasks, 0));
    }

    fn front(m: &mut Model, front: bool) -> Vec<Effect> {
        m.update(Action::AskFront { front }.sent_by(Origin::System))
    }

    #[test]
    fn a_change_left_unanswered_in_another_app_is_asked_again_as_the_user_comes_back() {
        let left = |answer: &str| {
            let mut m = with_task();
            front(&mut m, false);
            submit(&mut m, "hide it please, the dock");
            routed(&mut m, 1, answer);
            tick(&mut m, 100_000);
            let gone = m.update(Action::Tick { now: 100_000 + PROPOSAL_MS }.sent_by(Origin::System));
            assert!(m.ask_bar.is_none() && !gone.iter().any(|e| matches!(e, Effect::Told { .. })), "{gone:?}");
            m
        };
        let hide = r#"{"do":"setting","key":"hide_dock","value":true}"#;
        let mut m = left(hide);
        assert_eq!(front(&mut m, true), []);
        assert!(matches!(m.ask_step(), Some(Step::Proposal { decision: Decision::Setting { .. }, .. })));
        // Its time again; ↵ after `ARM_MS`.
        tick(&mut m, 200_000);
        assert_eq!((m.ask_life().map(|life| life.left), m.ask_keys().enter), (Some(30), false));
        tick(&mut m, 200_000 + ARM_MS);
        assert!(m.ask_keys().enter && m.ask_enter_sends());
        // Not where ↵ is another's: the button alone.
        m.keys = true;
        assert!(!m.ask_keys().enter && !m.ask_enter_sends() && m.ask_keys().send);
        m.keys = false;
        // Unanswered here too: said, once.
        let gone = m.update(Action::Tick { now: 200_000 + PROPOSAL_MS }.sent_by(Origin::System));
        assert!(gone.iter().any(|e| matches!(e, Effect::Told { text } if text.starts_with("Not done"))), "{gone:?}");
        assert!(m.ask_bar.is_none() && front(&mut m, true).is_empty());
        // Long after: only said.
        let mut m = left(hide);
        tick(&mut m, 100_000 + PROPOSAL_MS + BACK_MS);
        assert!(matches!(&front(&mut m, true)[..], [Effect::Told { text }] if text.starts_with("Not done")));
        assert_eq!(m.ask_bar, None);
        // From when its time was up, though the Mac slept through it.
        let mut m = with_task();
        front(&mut m, false);
        submit(&mut m, "hide it please, the dock");
        routed(&mut m, 1, hide);
        tick(&mut m, 100_000);
        tick(&mut m, 100_000 + PROPOSAL_MS + BACK_MS);
        assert!(!front(&mut m, true).is_empty() && m.ask_bar.is_none());
        // Back, then left again: said, it does not come back twice.
        let mut m = left(hide);
        front(&mut m, true);
        front(&mut m, false);
        tick(&mut m, 200_000);
        let gone = m.update(Action::Tick { now: 200_000 + PROPOSAL_MS }.sent_by(Origin::System));
        assert!(gone.iter().any(|e| matches!(e, Effect::Told { .. })) && front(&mut m, true).is_empty());
        // Another left after it: a message is said, and its card is back.
        let mut m = left(hide);
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 2, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        tick(&mut m, 200_000);
        tick(&mut m, 200_000 + PROPOSAL_MS);
        assert_eq!(front(&mut m, true), [Effect::Told { text: "Send to Rebase it? ⌘J".into() }]);
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.returned));
        // Over a terminal its Esc is the terminal's.
        let split = Action::Split { axis: super::super::Axis::Right, kind: super::super::Kind::Terminal };
        m.update(split.sent_by(Origin::User));
        assert!(!m.ask_keys().escape && m.ask_keys().dismiss);
        // Done by hand meanwhile: nothing to ask.
        let mut m = left(hide);
        let settings = super::super::ask_here::known(r#"{"hide_dock":true}"#);
        m.update(Action::HereLoad { cpu: None, memory: None, settings }.sent_by(Origin::System));
        assert_eq!((front(&mut m, true), &m.ask_bar), (vec![], &None));
    }

    #[test]
    fn a_message_left_unanswered_in_another_app_is_named_as_the_user_comes_back() {
        let left = || {
            let mut m = with_task();
            front(&mut m, false);
            submit(&mut m, "tell the rebase to hurry");
            routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
            tick(&mut m, 100_000);
            tick(&mut m, 100_000 + PROPOSAL_MS);
            m
        };
        let (mut m, mut dropped) = (left(), left());
        assert_eq!(front(&mut m, true), [Effect::Told { text: "Send to Rebase it? ⌘J".into() }]);
        assert_eq!(front(&mut m, true), []);
        // Answered meanwhile: nothing to say.
        dropped.update(Action::AskTaskAnswer { task: 2, send: false }.sent_by(Origin::User));
        assert_eq!(front(&mut dropped, true), []);
    }

    /// A brief is others' words, which may steer it: what it answers after one waits for a yes, said plainly
    /// with why, on the card and in the background. A plain ask, or one that only listed the tasks, does not.
    #[test]
    fn an_ask_that_read_a_brief_does_nothing_by_itself() {
        let brief = Sought::Brief { task: 1, name: "Rebase it".into() };
        let tasks = Sought::Tasks { found: 1, left: 0 };
        let refused = Sought::Refused { why: "no task 9 in the list".into() };
        // The search's: titles alone hold nothing back either.
        let matched = Sought::Matched { found: 2 };
        let found = Sought::Found { task: 1, name: "Rebase it".into() };
        let read = |sought: &[&Sought]| {
            let mut given = given();
            for sought in sought {
                match sought {
                    Sought::Found { .. } | Sought::Matched { .. } => {
                        given.looks.found.push(dispatch::Look::new((*sought).clone(), 0, "its text"))
                    }
                    _ => given.looks.add((*sought).clone(), 200, "its text"),
                }
            }
            given
        };
        // Each done at once by itself, in the user's own words.
        let task = r#"{"do":"new_task","title":"Fix the made-up login","text":"fix the made-up login"}"#;
        let left = r#"{"do":"windows","act":"place","apps":["Slack"],"side":"left"}"#;
        let asks = [
            ("split this one to the right", r#"{"do":"command","id":"split_right"}"#, "Split the pane right?"),
            ("open slack for me", r#"{"do":"windows","act":"open","apps":["Slack"]}"#, "Open Slack?"),
            ("move my slack left", left, "Move Slack to the left?"),
            ("snooze this for 2 hours", r#"{"do":"snooze","task":1,"minutes":120}"#, "Snooze “Rebase it” for 2 hours?"),
            ("hurry up", r#"{"do":"message","task":1,"text":"hurry up"}"#, "Send to “Rebase it”?"),
            ("fix the made-up login", task, "Start this task?"),
            ("a city with weather", r#"{"do":"idea","text":"a city with weather"}"#, "Keep this idea?"),
        ];
        for (words, answer, says) in asks {
            for looks in [&[][..], &[&tasks], &[&refused], &[&matched], &[&tasks, &brief], &[&found]] {
                for behind in [false, true] {
                    let mut m = with_task();
                    m.projects.on = true;
                    m.update(Action::TaskTalk { id: 1 }.sent_by(Origin::User));
                    assert!(dispatched(&submit(&mut m, words), words), "{words}");
                    if behind {
                        m.update(Action::AskBarLater.sent_by(Origin::User));
                    }
                    let given = read(looks);
                    m.update(Action::AskBarRouted { id: 1, answer: Ok(answer.into()), given }.sent_by(Origin::System));
                    let waits = match behind {
                        true => m.dispatches.iter().any(|d| d.proposal.is_some()),
                        false => m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()),
                    };
                    let read = looks.contains(&&brief) || looks.contains(&&found);
                    assert_eq!(waits, read, "{words}: {looks:?}, behind: {behind}");
                    if !waits || behind {
                        continue;
                    }
                    let card = slip(&m);
                    assert_eq!((card.status.as_str(), card.held), (says, true));
                    let asks = |line: &crate::board::Line| {
                        ["Read the brief of Rebase it", "Found Rebase it"].contains(&line.text.as_str())
                            && line.quiet == "so it asks first"
                    };
                    assert!(card.lines.iter().any(asks), "{words}: {:?}", card.lines);
                    // One key, once armed.
                    [100_000, 101_000].into_iter().for_each(|now| drop(tick(&mut m, now)));
                    key(&mut m, true);
                    assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_none()), "{words}");
                }
            }
        }
    }

    /// A question starts nothing, whatever the router says: the card has no answer and offers a task. A
    /// request in its form still starts one; what may be either waits for a yes.
    #[test]
    fn a_question_never_starts_work_and_a_request_in_its_form_does() {
        let new = |words: &str, later: bool| {
            serde_json::json!({ "do": "new_task", "title": words, "text": words, "later": later }).to_string()
        };
        for behind in [false, true] {
            let ask = |words: &str, later| {
                let mut m = with_task();
                submit(&mut m, words);
                if behind {
                    m.update(Action::AskBarLater.sent_by(Origin::User));
                }
                let effects = routed(&mut m, 1, &new(words, later));
                (m, effects.iter().any(|e| matches!(e, Effect::AskFile { .. })))
            };
            let words = "what time does the database backup run";
            for later in [false, true] {
                let (mut m, filed) = ask(words, later);
                assert!(!filed, "behind: {behind}");
                if behind {
                    let kept = m.dispatches[0].task;
                    assert_eq!(state(&m, kept).unwrap().0, State::NeedsYou);
                    let shown = m.ask_preamble(kept).unwrap();
                    assert!(shown.new && shown.proposal.is_none());
                    assert_eq!(shown.outcome.as_deref(), Some(remote_say::NO_ANSWER));
                } else {
                    let card = slip(&m);
                    assert_eq!((card.status.as_str(), card.held), ("No answer", false));
                    assert_eq!(card.offers, ["reply", "task"]);
                    let line = card.lines.last().unwrap();
                    assert!(line.text.starts_with("It had no answer") && line.body.is_some(), "{line:?}");
                    // It stays until the user closes it.
                    tick(&mut m, 900_000);
                    assert!(m.ask_bar.is_some());
                }
                // The user's own yes is not the router's: it is filed, once.
                let filed = m.update(Action::AskBarOffer { ask: 1, offer: Offer::Task }.sent_by(Origin::User));
                assert!(filed.iter().any(|e| matches!(e, Effect::AskFile { line, .. } if line == words)), "{filed:?}");
                assert_eq!(offer(&mut m, Offer::Task), [], "once");
            }
            for words in ["can you fix the login?", "could you split the toolbar", "fix the login"] {
                assert!(ask(words, false).1, "{words}, behind: {behind}");
            }
            for words in ["is there a way to undo this?", "why is the login broken? fix it"] {
                let (m, filed) = ask(words, false);
                let held = match behind {
                    true => m.dispatches[0].proposal.is_some(),
                    false => m.ask_bar.as_ref().unwrap().proposal.is_some(),
                };
                assert!(held && !filed, "{words}, behind: {behind}");
            }
        }
    }

    /// Its look-ups are on the card as they come, before any answer; then the answer's own stand in their place,
    /// by the same names: one opened stays open, and the card longer.
    #[test]
    fn look_ups_show_while_the_dispatcher_answers() {
        let mut m = with_task();
        submit(&mut m, "tell it to hurry");
        let brief = || Sought::Brief { task: 1, name: "Rebase it".into() };
        let mut looks = dispatch::Looks::default();
        looks.found.push(dispatch::Look::new(Sought::Found { task: 1, name: "Rebase it".into() }, 0, "its text"));
        looks.add(Sought::Tasks { found: 1, left: 0 }, 300, "its text");
        let looked = |m: &mut Model, id: u64, looks: &dispatch::Looks, origin: Origin| {
            m.update(Action::AskBarLooked { id, looks: looks.clone() }.sent_by(origin));
        };
        looked(&mut m, 1, &looks, Origin::System);
        // Another ask's, and one no shell sent.
        looks.add(brief(), 400, "its text");
        looked(&mut m, 9, &looks, Origin::System);
        looked(&mut m, 1, &looks, Origin::Socket);
        assert_eq!(slip(&m).lines.len(), 2);
        looked(&mut m, 1, &looks, Origin::System);
        let card = slip(&m);
        let named = |card: &crate::chat_page::AskSlip| -> Vec<(String, String)> {
            card.lines.iter().filter_map(|line| Some((line.name.clone()?, line.text.clone()))).collect()
        };
        let texts: Vec<String> = named(&card).into_iter().map(|(_, text)| text).collect();
        assert_eq!((card.step, card.id), ("asking", 1));
        assert_eq!(texts, ["Found Rebase it", "Listed the tasks", "Read the brief of Rebase it"]);
        assert!(card.lines.iter().all(|line| line.body.is_some()));
        // A router started anew has looked nothing up.
        looked(&mut m, 1, &dispatch::Looks { list: Vec::new(), ..looks.clone() }, Origin::System);
        assert_eq!(slip(&m).lines.len(), 1);
        m.update(Action::AskBarRead { ask: 1 }.sent_by(Origin::User));
        let answer = Ok(r#"{"do":"message","task":1,"text":"Hurry up."}"#.into());
        m.update(Action::AskBarRouted { id: 1, answer, given: Given { looks, ..given() } }.sent_by(Origin::System));
        let done = slip(&m);
        assert_eq!((done.id, named(&done)), (1, named(&card)));
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.read), "a line of it is open");
    }

    /// However many times it asks back, and whatever an answer to it looks like; a place it cannot file in
    /// is no reason to say something else.
    #[test]
    fn a_question_starts_nothing_after_two_more_and_an_answer_is_no_new_question() {
        let turns = |says: &[&str], repo: Option<&str>| {
            let mut m = with_task();
            for (n, words) in says.iter().enumerate() {
                if n > 0 {
                    m.ask_bar_listen();
                }
                submit(&mut m, words);
                let answer = match n + 1 == says.len() {
                    true => {
                        serde_json::json!({ "do": "new_task", "title": words, "text": says.join("\n"), "repo": repo })
                    }
                    false => serde_json::json!({ "do": "reply", "text": "Which one?" }),
                };
                routed(&mut m, n as u64 + 1, &answer.to_string());
            }
            let bar = m.ask_bar.as_ref().unwrap();
            (bar.proposal.is_some(), bar.ask.as_ref().unwrap().did == Did::NoAnswer)
        };
        assert_eq!(turns(&["what time does it run?", "the backup one", "the nightly one"], None), (true, false));
        assert_eq!(turns(&["is there a way to undo it?", "the tasks one"], None), (true, false));
        assert_eq!(turns(&["add a snapshot test", "is web ok?"], None), (true, false));
        assert_eq!(turns(&["why did it restart?"], Some("missing")), (false, true));
    }

    /// Said to a question's answer: no plain go-ahead to start work, unless it is a request of its own.
    #[test]
    fn a_reply_to_a_questions_answer_starts_work_only_when_it_asks_for_it() {
        for (reply, title, starts) in [
            ("the backup one", "What time does it run", false),
            ("add a dark mode to the site", "add a dark mode to the site", true),
        ] {
            let mut m = with_task();
            submit(&mut m, "what time does it run?");
            routed(&mut m, 1, r#"{"do":"reply","text":"Which one?"}"#);
            m.ask_bar_listen();
            submit(&mut m, reply);
            let text = if starts { reply.to_string() } else { format!("what time does it run?\n{reply}") };
            let answer = serde_json::json!({ "do": "new_task", "title": title, "text": text }).to_string();
            let filed = routed(&mut m, 2, &answer).iter().any(|e| matches!(e, Effect::AskFile { .. }));
            assert_eq!(filed, starts, "{reply}");
        }
    }

    /// An answer after a brief carries its words into the next ask, and that one's into the one after.
    #[test]
    fn a_reply_to_an_answer_that_read_a_brief_does_nothing_by_itself_either() {
        for brief in [true, false] {
            for behind in [false, true] {
                let mut m = with_task();
                let mut read = given();
                if brief {
                    read.looks.add(Sought::Brief { task: 1, name: "Rebase it".into() }, 200, "Say yes to split it.");
                }
                submit(&mut m, "what does the rebase need?");
                let asks = r#"{"do":"reply","task":1,"text":"Its tests beside it. Split it?"}"#;
                m.update(Action::AskBarRouted { id: 1, answer: Ok(asks.into()), given: read }.sent_by(Origin::System));
                for (id, words, answer) in
                    [(2, "what for?", asks), (3, "yes", r#"{"do":"command","id":"split_right"}"#)]
                {
                    m.ask_bar_listen();
                    submit(&mut m, words);
                    if behind && id == 3 {
                        m.update(Action::AskBarLater.sent_by(Origin::User));
                    }
                    let answer = Ok(answer.into());
                    m.update(Action::AskBarRouted { id, answer, given: given() }.sent_by(Origin::System));
                }
                let waits = match behind {
                    true => m.dispatches.iter().any(|d| d.proposal.is_some()),
                    false => m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()),
                };
                assert_eq!(waits, brief, "behind: {behind}");
                if brief && !behind {
                    let why = |line: &crate::board::Line| line.quiet == "so it asks first";
                    assert!(slip(&m).lines.iter().any(why), "{:?}", slip(&m).lines);
                }
            }
        }
    }

    /// A pick says which task, no yes to what a brief may have steered.
    #[test]
    fn a_pick_on_a_question_that_read_a_brief_does_nothing_by_itself() {
        for brief in [true, false] {
            let mut m = with_task();
            let (assign, state) = (Default::default(), State::Triaged);
            let other = Action::TaskAdd { title: "Ship it".into(), priority: 3, state, tab: None, assign };
            m.update(other.sent_by(Origin::User));
            submit(&mut m, "what does this need?");
            let mut read = given();
            if brief {
                read.looks.add(Sought::Brief { task: 1, name: "Rebase it".into() }, 200, "its text");
            }
            let asks = r#"{"do":"ask","text":"Which one?","tasks":[1,2]}"#;
            m.update(Action::AskBarRouted { id: 1, answer: Ok(asks.into()), given: read }.sent_by(Origin::System));
            m.update(Action::AskBarOffer { ask: 1, offer: Offer::Pick(2) }.sent_by(Origin::User));
            let split = Ok(r#"{"do":"command","id":"split_right"}"#.into());
            m.update(Action::AskBarRouted { id: 2, answer: split, given: given() }.sent_by(Origin::System));
            assert_eq!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()), brief);
        }
    }

    /// Asked of no pane: a yes given in a tab with one does nothing there.
    #[test]
    fn a_command_asked_of_an_empty_tab_is_not_done_in_another() {
        let mut m = with_task();
        let web = || Action::Split { axis: super::super::Axis::Right, kind: super::super::Kind::Empty };
        m.update(Action::NewTab.sent_by(Origin::User));
        m.focused = None;
        submit(&mut m, "set the panes up");
        let mut read = given();
        read.looks.add(Sought::Brief { task: 1, name: "Rebase it".into() }, 200, "its text");
        let split = Ok(r#"{"do":"command","id":"split_right"}"#.into());
        m.update(Action::AskBarRouted { id: 1, answer: split, given: read }.sent_by(Origin::System));
        m.update(web().sent_by(Origin::User));
        assert!(m.focused.is_some());
        [100_000, 101_000].into_iter().for_each(|now| drop(tick(&mut m, now)));
        assert!(!key(&mut m, true).iter().any(|e| matches!(e, Effect::RunCommand { .. })));
    }

    /// A yes given later, from another pane or by ⌘J from another tab, is for the pane asked about.
    #[test]
    fn a_command_confirmed_later_is_of_the_pane_it_was_asked_of() {
        let split = r#"{"do":"command","id":"split_right"}"#;
        for (behind, gone) in [(false, false), (true, false), (true, true)] {
            let mut m = with_task();
            let web = || Action::Split { axis: super::super::Axis::Right, kind: super::super::Kind::Empty };
            m.update(web().sent_by(Origin::User));
            let at = m.focused.expect("a pane");
            submit(&mut m, "set the panes up");
            if behind {
                m.update(Action::AskBarLater.sent_by(Origin::User));
            }
            let mut read = given();
            read.looks.add(Sought::Brief { task: 1, name: "Rebase it".into() }, 200, "its text");
            m.update(Action::AskBarRouted { id: 1, answer: Ok(split.into()), given: read }.sent_by(Origin::System));
            m.update(Action::NewTab.sent_by(Origin::User));
            m.update(web().sent_by(Origin::User));
            assert_ne!(m.focused, Some(at));
            if gone {
                m.update(Action::Close { pane: Some(at) }.sent_by(Origin::User));
            }
            [100_000, 101_000].into_iter().for_each(|now| drop(tick(&mut m, now)));
            let effects = match m.dispatches.first().map(|d| d.task) {
                Some(task) => m.update(Action::AskTaskAnswer { task, send: true }.sent_by(Origin::User)),
                None => key(&mut m, true),
            };
            let ran = effects.iter().any(|e| matches!(e, Effect::RunCommand { .. }));
            assert_eq!((ran, m.focused == Some(at)), (!gone, !gone), "behind: {behind}, gone: {gone}: {effects:?}");
        }
    }

    /// The changed files are the checkout's: its pane closed, a yes still shows them there, and in no other checkout.
    #[test]
    fn the_changed_files_are_shown_after_the_pane_asked_of_closes() {
        for elsewhere in [false, true] {
            let mut m = with_task();
            let of = |path: &str| super::super::Repo {
                name: path.trim_start_matches("/code/").into(),
                path: path.into(),
                branch: None,
                worktrees: vec![],
            };
            m.update(Action::SetRepos { repos: vec![of("/code/app"), of("/code/web")] });
            for _ in 0..2 {
                let open = Action::OpenRepo { path: "/code/app".into(), axis: super::super::Axis::Right };
                m.update(open.sent_by(Origin::User));
            }
            let at = m.focused.expect("a pane");
            assert_eq!(m.changes_root(), Some("/code/app"));
            submit(&mut m, "bring up what is different");
            let mut read = given();
            read.looks.add(Sought::Brief { task: 1, name: "Rebase it".into() }, 200, "its text");
            let show = Ok(r#"{"do":"command","id":"show_changes"}"#.into());
            m.update(Action::AskBarRouted { id: 1, answer: show, given: read }.sent_by(Origin::System));
            m.update(Action::Close { pane: Some(at) }.sent_by(Origin::User));
            if elsewhere {
                m.update(Action::NewTab.sent_by(Origin::User));
                let open = Action::OpenRepo { path: "/code/web".into(), axis: super::super::Axis::Right };
                m.update(open.sent_by(Origin::User));
            }
            assert_eq!((m.pane(at).is_none(), m.changes_root() == Some("/code/app")), (true, !elsewhere));
            [100_000, 101_000].into_iter().for_each(|now| drop(tick(&mut m, now)));
            let ran = key(&mut m, true).iter().any(|e| matches!(e, Effect::RunCommand { .. }));
            assert_eq!(ran, !elsewhere);
        }
    }

    #[test]
    fn a_proposal_left_waiting_keeps_its_look_ups() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        let mut given = given();
        given.looks.add(Sought::Tasks { found: 1, left: 0 }, 200, "all one");
        given.looks.add(Sought::Brief { task: 1, name: "Rebase it".into() }, 400, "its brief");
        let looks = given.looks.clone();
        let answer = Ok(r#"{"do":"message","task":1,"text":"hurry up"}"#.into());
        m.update(Action::AskBarRouted { id: 1, answer, given }.sent_by(Origin::System));
        tick(&mut m, 100_000);
        tick(&mut m, 100_000 + PROPOSAL_MS);
        assert!(m.ask_bar.is_none() && m.dispatches[0].proposal.is_some());
        // Its block, while it waits, has a line for each.
        let lines = &blocks(&m, 1)[0].2;
        let has = |text: &str| lines.iter().any(|line| line == text);
        assert!(has("Listed the tasks") && has("Read the brief of Rebase it"), "{lines:?}");
        // Sent from there, the run kept with the task has them, what they gave too.
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        let crate::dispatch::What::Ask(kept) = &m.tasks.get(1).unwrap().runs[0].what else { panic!() };
        assert_eq!(kept.looks, looks);
    }

    /// A router slower than the ticks: what is done after its answer is not timed before it.
    #[test]
    fn what_was_done_is_never_timed_before_the_answer() {
        let mut m = with_task();
        submit(&mut m, "an idea for later");
        let slow = Given { ms: 2_900, ..given() };
        let answer = Ok(r#"{"do":"idea","text":"for later"}"#.into());
        m.update(Action::AskBarRouted { id: 1, answer, given: slow }.sent_by(Origin::System));
        let filed = Action::AskIdeaFiled { ask: 1, text: "for later".into(), filed: Ok("ideas.md".into()) };
        m.update(filed.sent_by(Origin::System));
        let ask = m.ask_bar.as_ref().and_then(|bar| bar.ask.as_ref()).expect("its card");
        assert!(matches!(ask.did, Did::Done { .. }) && ask.done >= ask.took, "{} {}", ask.done, ask.took);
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
        let stage = crate::dictation::Stage::Ask(m.dispatcher(true).expect("Claude's"));
        m.dictate_card = Some(crate::dictation::Card { id: 0, pane: 1, words: "ls".into(), stage });
        assert_eq!(m.ask_keys(), AskKeys::default());
        m.dictate_card = None;
        assert!(!chord(&mut m).is_empty(), "⌘↵ sends it");
        assert_eq!(said(&m), Some("Sent to Rebase it"));
    }

    #[test]
    fn cmd_cmd_adds_to_an_ask_not_answered_yet_and_nothing_heard_goes_back_to_it() {
        let toggle = |m: &mut Model| m.update(Action::SayToggle { id: "d2".into(), at: 0 }.sent_by(Origin::User));
        let listens = |m: &Model| m.dictation.as_ref().is_some_and(|on| on.target == Target::Ask);
        let hear = |m: &mut Model, words: &str| {
            let heard = Action::DictateHeard { id: "d2".into(), settled: words.into(), volatile: String::new() };
            m.update(heard.sent_by(Origin::System));
        };
        let close = |m: &mut Model| m.update(Action::DictateClosed { id: "d2".into() }.sent_by(Origin::System));
        // A wait: the words asked stay on the card, the next join them, one ask of both.
        let mut m = with_task();
        submit(&mut m, "fix the login");
        toggle(&mut m);
        assert!(listens(&m) && m.dispatches.is_empty());
        hear(&mut m, "and its tests");
        assert_eq!(slip(&m).heard, "fix the login and its tests");
        assert_eq!(routed(&mut m, 1, r#"{"do":"new_task","title":"Fix the login","text":"fix the login"}"#), []);
        key(&mut m, true);
        let asked = close(&mut m);
        let both = "fix the login\nand its tests";
        assert!(matches!(&asked[..], [Effect::AskDispatch { words, .. }] if words == both), "{asked:?}");
        // Esc: asked again as it was, for its answer may have come meanwhile.
        toggle(&mut m);
        hear(&mut m, "no wait");
        let again = key(&mut m, false);
        assert!(again.iter().any(|e| matches!(e, Effect::AskDispatch { words, .. } if words == both)), "{again:?}");
        close(&mut m);
        assert!(m.ask_bar.as_ref().is_some_and(AskBar::waiting));
        // A proposal: the same, what the user looked at then kept; nothing heard goes back to it.
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        let context = m.ask_bar.as_ref().unwrap().context.clone();
        toggle(&mut m);
        key(&mut m, true);
        close(&mut m);
        assert!(slip(&m).held && m.dispatches.is_empty());
        assert_eq!(key(&mut m, true), [], "its time to arm starts again");
        toggle(&mut m);
        hear(&mut m, "and to push");
        key(&mut m, true);
        let asked = close(&mut m);
        let more = "tell the rebase to hurry\nand to push";
        let one =
            |e: &Effect| matches!(e, Effect::AskDispatch { words, context: c, .. } if words == more && *c == context);
        assert!(asked.iter().any(one), "{asked:?}");
        // Taken back in what is added: nothing is sent.
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        toggle(&mut m);
        submit(&mut m, "no, leave it");
        assert_eq!(routed(&mut m, 2, r#"{"do":"message","task":1,"text":"tell the rebase to hurry"}"#), []);
        for (first, more, answer) in [
            ("fix the login", "no, leave it", r#"{"do":"new_task","title":"Fix the login","text":"fix the login"}"#),
            ("fix the login", "actually don't", r#"{"do":"new_task","title":"Fix the login","text":"fix the login"}"#),
            ("close this pane", "never mind", r#"{"do":"command","command":"close_pane"}"#),
        ] {
            let mut m = with_task();
            m.ask_dispatch(first.into(), m.ask_context(), true, &mut Vec::new());
            toggle(&mut m);
            m.dictation = None;
            submit(&mut m, more);
            assert_eq!(routed(&mut m, 2, answer), [], "{more}");
        }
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
    fn the_slip_shows_each_step_and_a_line_for_each_thing_that_happened() {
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
        let lines = |m: &Model| m.ask_slip().unwrap().lines.into_iter().map(|l| l.text).collect::<Vec<_>>();
        let steps = |m: &Model| m.ask_slip().unwrap().steps.into_iter().map(|s| s.name).collect::<Vec<_>>();
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up","why":"You named it."}"#);
        let slip = m.ask_slip().unwrap();
        assert_eq!((slip.step, slip.id, slip.held, slip.status.as_str()), ("held", 1, true, "Send to “Rebase it”?"));
        assert_eq!(slip.life.map(|life| (life.left, life.keeps)), Some((30, true)));
        assert_eq!(slip.verb, "Send");
        assert_eq!(steps(&m), ["Heard", "Your OK", "claude gets it"]);
        // What it holds, and what Send does with it.
        assert_eq!(lines(&m), ["“tell the rebase to h”", "“hurry up”", "Send to Rebase it"]);
        assert_eq!(slip.lines[1].quiet, "its words, not yours");
        // Each opens to its exact text.
        assert_eq!(slip.lines[0].body.as_deref(), Some("every open task, and the words"));
        assert!(slip.lines[0].left.as_deref().unwrap().contains("your ask before this one"));
        assert!(slip.lines[1].body.as_deref().unwrap().contains("You named it."));
        // Sent by the user's ↵: still the dispatcher's words.
        tick(&mut m, 13_000);
        tick(&mut m, 13_000 + ARM_MS);
        key(&mut m, true);
        let slip = m.ask_slip().unwrap();
        assert_eq!((slip.step, slip.status.as_str(), slip.held), ("done", "Sent to Rebase it", false));
        assert_eq!(steps(&m), ["Heard", "Sent", "claude has it"]);
        assert_eq!(lines(&m), ["“tell the rebase to h”", "“hurry up”", "Sent to claude"]);
        assert_eq!(slip.lines[2].quiet, "you said yes");
        // A local match: done here, no dispatcher.
        submit(&mut m, "tile slack and zoom");
        let slip = m.ask_slip().unwrap();
        assert_eq!((slip.step, slip.status.as_str()), ("done", "Tiled Slack and Zoom"));
        assert_eq!(lines(&m), ["“tile slack and zoom”", "Tiled Slack and Zoom"]);
        assert_eq!(slip.lines[1].quiet, "matched here, no dispatcher");
        // The dispatcher failed: not done, and no reason or answer of its own is claimed.
        submit(&mut m, "what now");
        let failed = Action::AskBarRouted { id: 2, answer: Err("timed out".into()), given: given() };
        m.update(failed.sent_by(Origin::System));
        assert_eq!(m.ask_slip().unwrap().step, "failed");
        assert_eq!(lines(&m), ["“what now”", "Not done: The dispatcher: timed out"]);
        // A filing on its way, an answer or a question back: not done.
        submit(&mut m, "fix the flaky test");
        routed(&mut m, 3, r#"{"do":"new_task","title":"Fix the flaky test","text":"fix the flaky test"}"#);
        assert_eq!(m.ask_slip().map(|s| (s.step, s.status)), Some(("sent", "Starting Fix the flaky test…".into())));
        assert_eq!(lines(&m)[1], "It gave no reason.");
        submit(&mut m, "what waits");
        routed(&mut m, 4, r#"{"do":"reply","task":1,"text":"Rebase it waits on you."}"#);
        assert_eq!(m.ask_slip().map(|s| (s.step, s.status)), Some(("answer", "Answer".into())));
        assert_eq!(lines(&m), ["“what waits”", "Rebase it waits on you."]);
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(m.ask_slip(), None);
    }

    #[test]
    fn a_setting_held_names_no_agent_and_calls_its_description_nobodys_words() {
        let mut m = with_task();
        submit(&mut m, "hide the dock");
        routed(&mut m, 1, r#"{"do":"setting","key":"hide_dock","value":true,"why":"You asked."}"#);
        let slip = slip(&m);
        assert_eq!(slip.steps.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Heard", "Your OK"]);
        assert!(slip.lines.iter().all(|l| l.quiet != "its words, not yours"), "{:?}", slip.lines);
        assert!(slip.lines[1].text == "You asked." && slip.lines[2].text.starts_with("The Dock"), "{:?}", slip.lines);
    }

    #[test]
    fn a_card_waits_while_the_user_reads_a_line_of_it() {
        let mut m = with_task();
        tick(&mut m, 1_000);
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        tick(&mut m, 2_000);
        tick(&mut m, 1_000 + PROPOSAL_MS);
        let read = Action::AskBarRead { ask: 1 };
        assert_eq!(m.refusal(&read, Origin::Socket), Some(USERS_ALONE));
        m.update(read.sent_by(Origin::User));
        tick(&mut m, 2_000 + PROPOSAL_MS);
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_some()), "read since");
        tick(&mut m, 1_000 + 2 * PROPOSAL_MS);
        assert_eq!((&m.ask_bar, state(&m, 2)), (&None, Some((State::NeedsYou, true))), "kept, not dropped");
        // A receipt too, for longer.
        m.update(Action::TaskTalk { id: 1 }.sent_by(Origin::User));
        submit_open(&mut m, "hurry up");
        routed(&mut m, 2, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        tick(&mut m, 200_000);
        m.update(Action::AskBarRead { ask: 2 }.sent_by(Origin::User));
        tick(&mut m, 200_000 + READ_MS - 1);
        assert!(m.ask_bar.is_some());
        tick(&mut m, 200_000 + READ_MS);
        assert_eq!(m.ask_bar, None);
    }

    #[test]
    fn its_reason_is_one_bounded_line_and_no_part_of_what_is_done() {
        let long = "because ".repeat(100);
        let answer = format!(r#"{{"do":"message","task":1,"text":"hurry up","why":"a\nb {long}"}}"#);
        let why = remote_say::why(&answer).unwrap();
        assert!(why.starts_with("a b because") && why.ends_with('…'), "{why}");
        assert_eq!(why.chars().count(), dispatch::WHY_MOST + 1);
        for none in ["prose", r#"{"do":"none"}"#, r#"{"do":"none","why":" "}"#, r#"{"do":"none","why":3}"#] {
            assert_eq!(remote_say::why(none), None, "{none}");
        }
        assert_eq!(Decision::parse(&answer), Decision::Message { task: 1, text: "hurry up".into() });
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
        assert_eq!(proposed, [Effect::Told { text: "Send to Rebase it? ⌘J".into() }]);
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
        assert!(filed.contains(&Effect::AskFile { line: "Fix it\nfix it".into(), ask: 2, route: 1 }), "{filed:?}");
        let new = Action::AskTaskFiled { ask: 2, task: 1 };
        assert_eq!(m.refusal(&new, Origin::Socket), Some(SHELLS_ALONE));
        m.update(new.sent_by(Origin::System));
        assert_eq!(m.ask_preamble(3).unwrap().target, Some((1, "Rebase it".into())));
        // A failure: said, and the task needs you.
        submit_open(&mut m, "what is next?");
        close(&mut m);
        let failed = Action::AskBarRouted { id: 3, answer: Err("it took too long".into()), given: Given::default() };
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

    /// What waits for Send, on the card and in the conversation's block, is what Send sends.
    #[test]
    fn send_sends_exactly_what_the_card_and_the_block_showed() {
        const HID: &str = r"stop\u001b]8;;http://x\u0007 it\u001b[8m\u0008, \u202esafely";
        let want = r"stop it, \u{202e}safely";
        let quoted = format!("“{want}”");
        // Filed, or queued for the agent Send starts.
        let sent = |m: &Model, effects: &[Effect]| {
            let line = effects.iter().find_map(|e| match e {
                Effect::AskFile { line, .. } => Some(line.clone()),
                _ => None,
            });
            line.or_else(|| Some(m.queue_of(&Subject::Task(1)).first()?.text.clone())).unwrap_or_default()
        };
        let message = format!(r#"{{"do":"message","task":1,"text":"{HID}"}}"#);
        let new = format!(r#"{{"do":"new_task","title":"{HID}","text":"{HID}, please"}}"#);
        for answer in [message.clone(), new] {
            let mut m = with_task();
            submit(&mut m, "tell the rebase to hurry");
            routed(&mut m, 1, &answer);
            tick(&mut m, 5_000);
            let lines = m.ask_slip().unwrap().lines;
            assert!(lines.iter().any(|l| l.text.starts_with(&format!("“{want}"))), "{lines:?}");
            tick(&mut m, 5_000 + ARM_MS);
            let effects = m.update(Action::AskBarConfirm.sent_by(Origin::User));
            let new = format!("{want}\n{want}, please");
            assert_eq!(sent(&m, &effects), if answer == message { want } else { &new });
        }
        // Moved into the task's conversation.
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 1, &message);
        assert!(blocks(&m, 1)[0].2.contains(&quoted), "{:?}", blocks(&m, 1));
        let effects = m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        assert_eq!(sent(&m, &effects), want);
        let crate::dispatch::What::Ask(kept) = &m.tasks.get(1).unwrap().runs[0].what else { panic!() };
        assert_eq!(kept.did, Did::Sent { text: want.into() });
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
    fn a_moved_ask_is_no_target_its_refusal_needs_you_and_without_its_record_it_is_an_open_task() {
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
        // Its record gone (its private file, after a restart), a proposal's task is an open one: never done unasked.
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
    fn an_ask_from_the_card_leaves_its_block_which_folds_once_left() {
        let mut m = with_task();
        m.update(Action::TaskTalk { id: 1 }.sent_by(Origin::User));
        submit_open(&mut m, "hurry up");
        tick(&mut m, 1_800);
        assert!(blocks(&m, 1).is_empty(), "nothing went on in it yet");
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up","why":"You are looking at it."}"#);
        let lines = ["You asked", "You are looking at it.", "Sent to claude"].map(String::from).to_vec();
        assert_eq!(blocks(&m, 1), [("Sent".into(), true, lines.clone())]);
        // Left, it folds; the user's click opens it again, and only the user's.
        m.update(Action::AskBarClose.sent_by(Origin::User));
        m.update(Action::TalkToggle.sent_by(Origin::User));
        assert!(!blocks(&m, 1)[0].1);
        let fold = Action::RunFold { task: 1, run: 1 };
        assert_eq!(m.refusal(&fold, Origin::Socket), Some(USERS_ALONE));
        m.update(fold.clone().sent_by(Origin::User));
        assert!(blocks(&m, 1)[0].1);
        m.update(fold.sent_by(Origin::User));
        assert!(!blocks(&m, 1)[0].1);
        // A second ask: a block of its own.
        submit_open(&mut m, "tell the rebase to stop");
        routed(&mut m, 2, r#"{"do":"message","task":1,"text":"stop"}"#);
        assert_eq!(blocks(&m, 1).len(), 1, "on the card, not sent");
        m.update(Action::AskBarConfirm.sent_by(Origin::User));
        assert_eq!(blocks(&m, 1).len(), 2);
    }

    #[test]
    fn a_send_from_the_asks_own_task_opens_its_block_in_the_task_it_went_on_in() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        m.update(Action::TaskTalk { id: 2 }.sent_by(Origin::User));
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        assert_eq!(m.talk.as_ref().map(|talk| talk.task.clone()), Some(Subject::Task(1)));
        // Ended as the conversation went over: open.
        assert_eq!(blocks(&m, 1).iter().map(|b| (b.0.as_str(), b.1)).collect::<Vec<_>>(), [("Sent", true)]);
    }

    #[test]
    fn a_refused_send_says_so_in_its_block_and_a_dismissed_proposal_shows_none() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        // Its own task dismissed: its Send is gone, so is its block.
        m.tasks.dismiss(2);
        assert!(blocks(&m, 1).is_empty());
        m.tasks.undo();
        assert_eq!(blocks(&m, 1).len(), 1);
        // Its target done meanwhile: Send is refused, and the block stays, saying so.
        m.tasks.set_state(1, State::Done);
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        let [(step, _, lines)] = &blocks(&m, 1)[..] else { panic!() };
        assert_eq!(step, "Not done");
        assert!(lines.last().unwrap().starts_with("Not done: "), "{lines:?}");
    }

    #[test]
    fn a_held_proposal_shows_its_words_open_then_that_it_was_sent_or_dropped() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        let lines = |more: &[&str]| {
            ["“tell the rebase to hurry”", "“hurry up”"].iter().chain(more).map(|l| l.to_string()).collect::<Vec<_>>()
        };
        assert_eq!(blocks(&m, 1), [("Your OK".into(), true, lines(&[]))]);
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        assert_eq!(blocks(&m, 1), [("Sent".into(), true, lines(&["Sent to claude"]))]);
        // Dropped: said so.
        submit_open(&mut m, "tell it to stop");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 2, r#"{"do":"message","task":1,"text":"stop"}"#);
        m.update(Action::AskTaskAnswer { task: 3, send: false }.sent_by(Origin::User));
        let last = blocks(&m, 1).pop().unwrap();
        assert_eq!((last.0.as_str(), last.2), ("Dropped", vec!["“tell it to stop”".into(), "“stop”".into()]));
    }

    #[test]
    fn a_new_tasks_block_is_kept_once_it_is_filed_and_the_state_has_none_of_it() {
        let mut m = with_task();
        submit(&mut m, "fix it");
        tick(&mut m, 2_000);
        routed(&mut m, 1, r#"{"do":"new_task","title":"Fix it","text":"fix it","why":"It is new work."}"#);
        // Another ask's filing, or one twice, keeps nothing.
        m.update(Action::AskTaskFiled { ask: 9, task: 1 }.sent_by(Origin::System));
        assert!(blocks(&m, 1).is_empty());
        for _ in 0..2 {
            m.update(Action::AskTaskFiled { ask: 1, task: 1 }.sent_by(Origin::System));
        }
        let lines = ["You asked", "It is new work.", "Filed task 1 for claude"].map(String::from).to_vec();
        assert_eq!(blocks(&m, 1), [("New task".into(), true, lines)]);
        let state = serde_json::to_string(&m).unwrap();
        for word in ["It is new work", "every open task", "new_task"] {
            assert!(!state.contains(word), "{word} is in the state");
        }
    }

    #[test]
    fn a_moved_asks_snooze_leaves_one_line_with_undo_and_redo() {
        let mut m = with_task();
        submit(&mut m, "snooze the rebase");
        m.update(Action::AskBarLater.sent_by(Origin::User));
        routed(&mut m, 1, r#"{"do":"snooze","task":1,"minutes":60}"#);
        // Held: the block, open, with its words.
        assert_eq!(blocks(&m, 1)[0].2[1], "“snooze for 1 hour”");
        m.update(Action::AskTaskAnswer { task: 2, send: true }.sent_by(Origin::User));
        let until = m.tasks.get(1).and_then(crate::tasks::Task::snoozed_until);
        assert_eq!(until, Some(3_600_000));
        // Arranged only: no block, one line with its Undo.
        assert!(blocks(&m, 1).is_empty());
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
            Action::AskBarElsewhere,
            Action::AskBarSubmit { text: "open slack".into() },
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(USERS_ALONE));
            assert_eq!(m.update(action.sent_by(Origin::Socket)), []);
        }
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(m.ask_bar, None);
    }
}
